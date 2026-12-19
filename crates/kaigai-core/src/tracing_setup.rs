//! Structured application logging, panic reporting, and a bounded developer-console ring buffer.

use std::{
    backtrace::Backtrace,
    collections::VecDeque,
    io::{self, Write},
    path::Path,
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicU64, Ordering},
    },
};

use tracing_appender::{
    non_blocking::WorkerGuard,
    rolling::{RollingFileAppender, Rotation},
};
use tracing_subscriber::{EnvFilter, fmt, layer::SubscriberExt as _, util::SubscriberInitExt as _};

const LOG_FILE_PREFIX: &str = "kaigai";
const LOG_FILE_SUFFIX: &str = "log";
const LOG_MAX_FILES: usize = 14;
const MEMORY_LOG_LIMIT: usize = 500;

const OWN_CRATES: [&str; 2] = ["kaigai", "kaigai_core"];

static MEMORY_LOGS: OnceLock<Arc<Mutex<VecDeque<DeveloperLogEntry>>>> = OnceLock::new();
static NEXT_LOG_ID: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone)]
pub struct DeveloperLogEntry {
    pub id: u64,
    pub message: String,
}

/// Install the global tracing subscriber and panic hook.
///
/// Keep the returned [`WorkerGuard`] alive until shutdown so buffered log lines
/// flush to disk.
#[must_use]
pub fn init(log_dir: &Path) -> Option<WorkerGuard> {
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new(default_filter(cfg!(debug_assertions))));

    let memory = MEMORY_LOGS
        .get_or_init(|| Arc::new(Mutex::new(VecDeque::with_capacity(MEMORY_LOG_LIMIT))))
        .clone();

    let (file_writer, guard, file_error) = match open_file_writer(log_dir) {
        Ok((writer, guard)) => (Some(writer), Some(guard), None),
        Err(error) => (None, None, Some(error)),
    };

    tracing_subscriber::registry()
        .with(filter)
        .with(file_writer.map(|writer| fmt::layer().with_writer(writer).with_ansi(false)))
        .with(cfg!(debug_assertions).then(|| fmt::layer().with_writer(io::stderr).with_ansi(true)))
        .with(cfg!(debug_assertions).then(|| memory_layer(memory)))
        .init();
    install_panic_hook();

    if let Some(error) = file_error {
        tracing::warn!(%error, dir = %log_dir.display(), "file logging is unavailable");
    }
    guard
}

/// Return captured in-memory log lines newer than `after_id` (debug builds).
#[must_use]
pub fn recent(after_id: Option<u64>) -> Vec<DeveloperLogEntry> {
    let after_id = after_id.unwrap_or(0);
    MEMORY_LOGS
        .get()
        .and_then(|logs| {
            logs.lock().ok().map(|logs| {
                logs.iter()
                    .filter(|entry| entry.id > after_id)
                    .cloned()
                    .collect()
            })
        })
        .unwrap_or_default()
}

/// Redact secrets before a log line reaches disk, the developer console, or a
/// diagnostics event. Idempotent, so repeated passes are harmless.
#[must_use]
pub fn sanitize(message: &str) -> String {
    if message.contains("Cookie:") || message.contains("Authorization:") {
        return "[redacted authentication data]".into();
    }
    message
        .split_whitespace()
        .map(redact_token)
        .collect::<Vec<_>>()
        .join(" ")
}

fn open_file_writer(
    log_dir: &Path,
) -> Result<(tracing_appender::non_blocking::NonBlocking, WorkerGuard), String> {
    std::fs::create_dir_all(log_dir).map_err(|error| error.to_string())?;
    let appender = RollingFileAppender::builder()
        .rotation(Rotation::DAILY)
        .filename_prefix(LOG_FILE_PREFIX)
        .filename_suffix(LOG_FILE_SUFFIX)
        .max_log_files(LOG_MAX_FILES)
        .build(log_dir)
        .map_err(|error| error.to_string())?;
    Ok(tracing_appender::non_blocking(appender))
}

/// Own crates at `debug` in dev builds and `info` in release builds; third-party
/// crates stay at `warn` (and silence expected `gpui::text_system` probe warnings).
fn default_filter(debug: bool) -> String {
    let level = if debug { "debug" } else { "info" };
    let own = OWN_CRATES.map(|name| format!("{name}={level}")).join(",");
    format!("warn,{own},gpui::text_system=error")
}

fn install_panic_hook() {
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let location = info
            .location()
            .map_or_else(|| "unknown".to_owned(), ToString::to_string);
        tracing::error!(
            %location,
            message = info.payload_as_str().unwrap_or("non-string panic payload"),
            backtrace = %Backtrace::force_capture(),
            "panic"
        );
        default_hook(info);
    }));
}

fn redact_token(token: &str) -> String {
    if token.contains("://")
        && let Some(index) = token.find('?')
    {
        return format!("{}?[redacted-query]", &token[..index]);
    }
    token.to_owned()
}

fn memory_layer<S>(
    memory: Arc<Mutex<VecDeque<DeveloperLogEntry>>>,
) -> tracing_subscriber::fmt::Layer<
    S,
    tracing_subscriber::fmt::format::DefaultFields,
    tracing_subscriber::fmt::format::Format,
    MemoryMakeWriter,
>
where
    S: tracing::Subscriber + for<'lookup> tracing_subscriber::registry::LookupSpan<'lookup>,
{
    fmt::layer()
        .with_ansi(false)
        .with_target(true)
        .with_writer(MemoryMakeWriter { memory })
}

#[derive(Clone)]
struct MemoryMakeWriter {
    memory: Arc<Mutex<VecDeque<DeveloperLogEntry>>>,
}

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for MemoryMakeWriter {
    type Writer = MemoryWriter;

    fn make_writer(&'a self) -> Self::Writer {
        MemoryWriter {
            memory: self.memory.clone(),
        }
    }
}

struct MemoryWriter {
    memory: Arc<Mutex<VecDeque<DeveloperLogEntry>>>,
}

impl Write for MemoryWriter {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        let message = sanitize(&String::from_utf8_lossy(buffer));
        if let Ok(mut logs) = self.memory.lock() {
            for line in message.lines().filter(|line| !line.trim().is_empty()) {
                if logs.len() == MEMORY_LOG_LIMIT {
                    logs.pop_front();
                }
                logs.push_back(DeveloperLogEntry {
                    id: NEXT_LOG_ID.fetch_add(1, Ordering::Relaxed),
                    message: line.to_owned(),
                });
            }
        }
        Ok(buffer.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{default_filter, sanitize};

    #[test]
    fn redacts_authentication_headers_wholesale() {
        assert_eq!(
            sanitize("request Cookie: SID=secret; HSID=more"),
            "[redacted authentication data]"
        );
        assert_eq!(
            sanitize("Authorization: Bearer abc.def"),
            "[redacted authentication data]"
        );
    }

    #[test]
    fn strips_query_string_from_any_url() {
        assert_eq!(
            sanitize("fetching https://r1.googlevideo.com/videoplayback?sig=SECRET&ip=1.2.3.4"),
            "fetching https://r1.googlevideo.com/videoplayback?[redacted-query]"
        );
    }

    #[test]
    fn leaves_plain_text_and_query_free_urls_untouched() {
        assert_eq!(sanitize("decoded 320 frames ok"), "decoded 320 frames ok");
        assert_eq!(
            sanitize("opening https://example.com/path"),
            "opening https://example.com/path"
        );
    }

    #[test]
    fn default_filter_raises_only_own_crates() {
        assert_eq!(
            default_filter(false),
            "warn,kaigai=info,kaigai_core=info,gpui::text_system=error"
        );
        assert!(default_filter(true).contains("kaigai_core=debug"));
    }
}
