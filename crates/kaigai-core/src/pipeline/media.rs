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
}

impl MediaProcess {
    pub fn spawn(
        paths: &AppPaths,
        events: &broadcast::Sender<AppEvent>,
        stream_url: &str,
        settings: &AppSettings,
    ) -> Result<(Self, ChildStdout), PipelineError> {
        let source = resolve_source(paths, stream_url, settings)?;
        tracing::info!(protocol = %source.protocol, "resolved direct media source");

        let mut decoder = spawn_decoder(paths, settings, &source).map_err(PipelineError::Other)?;
        pipe_stderr(events, "ffmpeg", decoder.stderr.take());
        let pcm = decoder
            .stdout
            .take()
            .ok_or_else(|| PipelineError::Other("ffmpeg stdout pipe was not created".into()))?;
        Ok((Self { decoder }, pcm))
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
}

#[derive(Deserialize)]
struct YtDlpInfo {
    protocol: Option<String>,
    url: String,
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
    })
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
) -> Result<Child, String> {
    let executable = tools::resolve(paths, settings, Tool::Ffmpeg)?;
    tracing::debug!(path = %executable.display(), "resolved ffmpeg");
    let mut command = Command::new(executable);
    command.args([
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
    ]);
    if !source.headers.is_empty() {
        let headers = source
            .headers
            .iter()
            .fold(String::new(), |mut acc, (name, value)| {
                let _ = write!(acc, "{name}: {value}\r\n");
                acc
            });
        command.args(["-headers", &headers]);
    }
    command
        .args([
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
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("failed to start ffmpeg: {error}"))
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
