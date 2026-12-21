use std::{
    fmt::Write as _,
    io::{BufRead as _, BufReader, Read},
    process::{Child, ChildStdout, Command, Stdio},
};

use serde::Deserialize;
use tokio::sync::broadcast;

use crate::{
    cookies,
    events::AppEvent,
    paths::AppPaths,
    settings::AppSettings,
    tools::{self, Tool},
};

use super::PipelineError;

pub struct MediaProcess {
    decoder: Child,
    is_live: bool,
}

impl MediaProcess {
    pub fn spawn(
        paths: &AppPaths,
        events: &broadcast::Sender<AppEvent>,
        stream_url: &str,
        start_ms: u64,
        settings: &AppSettings,
    ) -> Result<(Self, ChildStdout), PipelineError> {
        let source = resolve_source(paths, stream_url, settings)?;
        tracing::info!(protocol = %source.protocol, is_live = source.is_live, "resolved direct media source");
        ensure_seekable(&source, start_ms)?;

        let mut decoder =
            spawn_decoder(paths, settings, &source, start_ms).map_err(PipelineError::Other)?;
        pipe_stderr(events, "ffmpeg", decoder.stderr.take());
        let pcm = decoder
            .stdout
            .take()
            .ok_or_else(|| PipelineError::Other("ffmpeg stdout pipe was not created".into()))?;
        Ok((
            Self {
                decoder,
                is_live: source.is_live,
            },
            pcm,
        ))
    }

    /// Whether the resolved stream is live, so it cannot be restarted at an offset.
    #[must_use]
    pub fn is_live(&self) -> bool {
        self.is_live
    }

    pub fn stop(&mut self) {
        terminate(&mut self.decoder);
    }

    pub fn verify_exit(&mut self) -> Result<(), PipelineError> {
        let status = self
            .decoder
            .wait()
            .map_err(|error| PipelineError::Other(error.to_string()))?;
        status.success().then_some(()).ok_or_else(|| {
            PipelineError::Other(format!("media decoder exited unexpectedly ({status})"))
        })
    }
}

impl Drop for MediaProcess {
    fn drop(&mut self) {
        self.stop();
    }
}

struct MediaSource {
    protocol: String,
    url: String,
    headers: Vec<(String, String)>,
    is_live: bool,
}

#[derive(Deserialize)]
struct YtDlpInfo {
    protocol: Option<String>,
    url: String,
    is_live: Option<bool>,
    #[serde(default)]
    http_headers: std::collections::BTreeMap<String, String>,
}

fn resolve_source(
    paths: &AppPaths,
    stream_url: &str,
    settings: &AppSettings,
) -> Result<MediaSource, PipelineError> {
    if settings.cookie_mode == "browser" && settings.browser == "safari" {
        let access = cookies::check_safari_cookie_access();
        if let cookies::SafariCookieAccess::PermissionDenied { .. } = &access {
            return Err(PipelineError::SafariPermission(
                access.remediation_message(),
            ));
        }
    }

    let executable = tools::resolve(paths, settings, Tool::YtDlp).map_err(PipelineError::Other)?;
    tracing::debug!(path = %executable.display(), "resolved yt-dlp");
    let mut command = Command::new(executable);
    if let Some(path) = tools::login_shell_path() {
        command.env("PATH", path);
    }
    command.args([
        "--no-playlist",
        "--quiet",
        "--no-warnings",
        "--skip-download",
        "--format",
        "bestaudio/best",
        "--dump-single-json",
    ]);
    add_authentication(&mut command, settings);
    add_js_runtime(&mut command, paths, settings);
    let output = command
        .arg(stream_url)
        .stdin(Stdio::null())
        .output()
        .map_err(|error| {
            PipelineError::Other(format!("failed to resolve stream with yt-dlp: {error}"))
        })?;

    if !output.status.success() {
        let error = crate::tracing_setup::sanitize(&String::from_utf8_lossy(&output.stderr));
        if cookies::is_safari_cookie_permission_error(settings, &error) {
            return Err(PipelineError::SafariPermission(
                cookies::safari_permission_error_message(),
            ));
        }
        return Err(PipelineError::Other(format!(
            "yt-dlp could not resolve the stream: {}",
            error.trim()
        )));
    }

    let info: YtDlpInfo = serde_json::from_slice(&output.stdout).map_err(|error| {
        PipelineError::Other(format!("yt-dlp returned invalid stream metadata: {error}"))
    })?;
    Ok(MediaSource {
        protocol: info.protocol.unwrap_or_else(|| "unknown".into()),
        url: info.url,
        headers: info.http_headers.into_iter().collect(),
        is_live: info.is_live.unwrap_or(false),
    })
}

fn ensure_seekable(source: &MediaSource, start_ms: u64) -> Result<(), PipelineError> {
    if start_ms > 0 && source.is_live {
        return Err(PipelineError::Other(
            "a live stream cannot be transcribed from an offset".into(),
        ));
    }
    Ok(())
}

fn add_authentication(command: &mut Command, settings: &AppSettings) {
    match settings.cookie_mode.as_str() {
        "browser" => {
            let mut browser = settings.browser.clone();
            if !settings.browser_profile.trim().is_empty() {
                browser.push(':');
                browser.push_str(settings.browser_profile.trim());
            }
            command.args(["--cookies-from-browser", &browser]);
        }
        "file" if !settings.cookie_file.trim().is_empty() => {
            command.args(["--cookies", settings.cookie_file.trim()]);
        }
        _ => {}
    }
}

fn add_js_runtime(command: &mut Command, paths: &AppPaths, settings: &AppSettings) {
    if settings.js_runtime_source != "bundled" {
        return;
    }
    match tools::resolve(paths, settings, Tool::QuickJs) {
        Ok(path) => {
            command.arg("--js-runtimes");
            command.arg(format!("quickjs:{}", path.display()));
        }
        Err(error) => {
            tracing::warn!(
                error = %error,
                "bundled QuickJS runtime unavailable, falling back to yt-dlp's own runtime detection"
            );
        }
    }
}

fn spawn_decoder(
    paths: &AppPaths,
    settings: &AppSettings,
    source: &MediaSource,
    start_ms: u64,
) -> Result<Child, String> {
    let executable = tools::resolve(paths, settings, Tool::Ffmpeg)?;
    tracing::debug!(path = %executable.display(), "resolved ffmpeg");
    Command::new(executable)
        .args(decoder_args(source, start_ms))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("failed to start ffmpeg: {error}"))
}

fn decoder_args(source: &MediaSource, start_ms: u64) -> Vec<String> {
    let mut args: Vec<String> = [
        "-hide_banner",
        "-loglevel",
        "warning",
        "-fflags",
        "+nobuffer",
        "-flags",
        "+low_delay",
        "-probesize",
        "1M",
        "-analyzeduration",
        "1M",
        "-reconnect",
        "1",
        "-reconnect_streamed",
        "1",
        "-reconnect_delay_max",
        "2",
    ]
    .map(str::to_owned)
    .into();
    if !source.headers.is_empty() {
        let headers = source
            .headers
            .iter()
            .fold(String::new(), |mut acc, (name, value)| {
                let _ = write!(acc, "{name}: {value}\r\n");
                acc
            });
        args.extend(["-headers".to_owned(), headers]);
    }
    if start_ms > 0 {
        // Before `-i`, so ffmpeg seeks the container instead of decoding up to it.
        args.extend([
            "-ss".to_owned(),
            format!("{}.{:03}", start_ms / 1000, start_ms % 1000),
        ]);
    }
    args.extend(
        [
            "-i",
            &source.url,
            "-vn",
            "-ac",
            "1",
            "-ar",
            "16000",
            "-f",
            "s16le",
            "pipe:1",
        ]
        .map(str::to_owned),
    );
    args
}

fn pipe_stderr(
    events: &broadcast::Sender<AppEvent>,
    process: &'static str,
    stderr: Option<impl Read + Send + 'static>,
) {
    let Some(stderr) = stderr else {
        return;
    };
    let events = events.clone();
    std::thread::spawn(move || {
        for line in BufReader::new(stderr).lines().map_while(Result::ok) {
            let sanitized = crate::tracing_setup::sanitize(&line);
            tracing::info!(process, message = %sanitized, "sidecar output");
            let _ = events.send(AppEvent::Diagnostics(format!("[{process}] {sanitized}")));
        }
    });
}

fn terminate(child: &mut Child) {
    if child.try_wait().ok().flatten().is_none() {
        let _ = child.kill();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source(is_live: bool) -> MediaSource {
        MediaSource {
            protocol: "https".into(),
            url: "https://cdn.example/audio".into(),
            headers: Vec::new(),
            is_live,
        }
    }

    #[test]
    fn seeks_the_input_before_opening_it() {
        let args = decoder_args(&source(false), 7_200_250);
        let seek = args.iter().position(|arg| arg == "-ss").unwrap();
        let input = args.iter().position(|arg| arg == "-i").unwrap();
        assert_eq!(args[seek + 1], "7200.250");
        assert!(seek < input);
    }

    #[test]
    fn no_seek_from_the_start() {
        assert!(!decoder_args(&source(false), 0).contains(&"-ss".to_owned()));
    }

    #[test]
    fn live_streams_reject_an_offset() {
        assert!(ensure_seekable(&source(true), 1).is_err());
        assert!(ensure_seekable(&source(true), 0).is_ok());
        assert!(ensure_seekable(&source(false), 1).is_ok());
    }
}
