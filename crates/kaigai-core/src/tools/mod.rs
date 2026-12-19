//! Bundled and managed sidecar tools (`yt-dlp`, `ffmpeg`, `QuickJS`).

use std::{
    env,
    path::{Path, PathBuf},
    process::Command,
    sync::Arc,
    sync::atomic::AtomicBool,
    time::{Duration, Instant},
};

use crate::{events::DownloadEvent, paths::AppPaths, settings::AppSettings};

pub mod ytdlp;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    YtDlp,
    Ffmpeg,
    QuickJs,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolSource {
    Managed,
    Bundled,
    Path,
    Missing,
}

impl ToolSource {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Managed => "managed",
            Self::Bundled => "bundled",
            Self::Path => "path",
            Self::Missing => "missing",
        }
    }
}

#[derive(Debug, Clone)]
pub struct ToolStatus {
    pub tool: Tool,
    pub source: ToolSource,
    pub path: Option<String>,
    pub version: Option<String>,
}

impl Tool {
    #[must_use]
    pub const fn base_name(self) -> &'static str {
        match self {
            Self::YtDlp => "yt-dlp",
            Self::Ffmpeg => "ffmpeg",
            Self::QuickJs => "qjs",
        }
    }

    #[must_use]
    pub fn platform_file_name(self) -> String {
        let suffix = if env::consts::OS == "windows" {
            ".exe"
        } else {
            ""
        };
        format!(
            "{}-{}{}",
            self.base_name(),
            env!("KAIGAI_TARGET_TRIPLE"),
            suffix
        )
    }

    const fn version_arg(self) -> &'static str {
        match self {
            Self::YtDlp | Self::QuickJs => "--version",
            Self::Ffmpeg => "-version",
        }
    }
}

#[must_use]
pub fn yt_dlp_managed_path(paths: &AppPaths) -> PathBuf {
    paths.tools_dir().join(Tool::YtDlp.platform_file_name())
}

/// Locate a system `yt-dlp` binary on `PATH` (via a login shell on Unix so
/// Homebrew paths are visible when launched from Finder/Dock).
#[must_use]
pub fn find_system_yt_dlp() -> Option<PathBuf> {
    let output = if cfg!(target_os = "windows") {
        Command::new("where").arg("yt-dlp").output()
    } else {
        Command::new("/bin/sh")
            .args(["-lc", "which yt-dlp"])
            .output()
    };
    let out = output.ok().filter(|o| o.status.success())?;
    let path = PathBuf::from(String::from_utf8(out.stdout).ok()?.trim());
    executable(&path).then_some(path)
}

#[must_use]
pub fn system_yt_dlp_available() -> bool {
    find_system_yt_dlp().is_some()
}

/// The `PATH` computed by the user's interactive login shell, so GUI launches
/// from Finder/Dock can see Homebrew/nvm/pyenv binaries yt-dlp may invoke.
#[cfg(not(target_os = "windows"))]
#[must_use]
pub fn login_shell_path() -> Option<String> {
    const BEGIN: &str = "__KAIGAI_PATH_BEGIN__";
    const END: &str = "__KAIGAI_PATH_END__";

    let shell = env::var("SHELL").unwrap_or_else(|_| "/bin/zsh".into());
    let command = format!("printf '%s%s%s' {BEGIN} \"$PATH\" {END}");
    let mut child = Command::new(&shell)
        .args(["-ilc", &command])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .ok()?;

    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(20));
            }
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
            Err(_) => return None,
        }
    }

    let output = child.wait_with_output().ok()?;
    let text = String::from_utf8(output.stdout).ok()?;
    let start = text.find(BEGIN)? + BEGIN.len();
    let end = start + text[start..].find(END)?;
    let path = &text[start..end];
    (!path.is_empty()).then(|| path.to_owned())
}

#[cfg(target_os = "windows")]
#[must_use]
pub fn login_shell_path() -> Option<String> {
    None
}

/// Query GitHub for the latest `yt-dlp` release tag.
///
/// # Errors
/// Returns an error if the GitHub API request fails.
pub async fn latest_yt_dlp_version() -> Result<String, String> {
    ytdlp::latest_version().await
}

/// Download and verify the latest `yt-dlp` into the managed tools directory.
///
/// # Errors
/// Returns an error if the download, checksum verification, or install fails.
pub async fn install_yt_dlp<F>(
    paths: &AppPaths,
    settings: &AppSettings,
    cancel: Arc<AtomicBool>,
    on_event: F,
) -> Result<ToolStatus, String>
where
    F: FnMut(DownloadEvent),
{
    ytdlp::install(paths, settings, cancel, on_event).await
}

/// Resolve the executable path for `tool` without spawning a version probe.
///
/// # Errors
/// Returns an error if the tool is missing or not executable.
pub fn resolve(paths: &AppPaths, settings: &AppSettings, tool: Tool) -> Result<PathBuf, String> {
    resolve_path_and_source(paths, settings, tool).map(|(_, path)| path)
}

#[must_use]
pub fn status(paths: &AppPaths, settings: &AppSettings, tool: Tool) -> ToolStatus {
    match resolve_path_and_source(paths, settings, tool) {
        Ok((source, path)) => status_for(tool, source, &path),
        Err(_) => ToolStatus {
            tool,
            source: ToolSource::Missing,
            path: None,
            version: None,
        },
    }
}

#[must_use]
pub fn all_statuses(paths: &AppPaths, settings: &AppSettings) -> Vec<ToolStatus> {
    [Tool::YtDlp, Tool::Ffmpeg, Tool::QuickJs]
        .into_iter()
        .map(|tool| status(paths, settings, tool))
        .collect()
}

fn resolve_path_and_source(
    paths: &AppPaths,
    settings: &AppSettings,
    tool: Tool,
) -> Result<(ToolSource, PathBuf), String> {
    match tool {
        Tool::Ffmpeg | Tool::QuickJs => resolve_bundled(paths, tool),
        Tool::YtDlp => resolve_yt_dlp(paths, settings),
    }
}

fn resolve_bundled(paths: &AppPaths, tool: Tool) -> Result<(ToolSource, PathBuf), String> {
    let file_name = tool.platform_file_name();
    let relative = Path::new("bin").join(&file_name);
    if let Some(bundled) = paths.find_resource(&relative)
        && executable(&bundled)
    {
        return Ok((ToolSource::Bundled, bundled));
    }
    Err(format!("required bundled tool is missing: {file_name}"))
}

fn resolve_yt_dlp(
    paths: &AppPaths,
    settings: &AppSettings,
) -> Result<(ToolSource, PathBuf), String> {
    if settings.yt_dlp_source == "system" {
        return match find_system_yt_dlp() {
            Some(path) => Ok((ToolSource::Path, path)),
            None => Err("system yt-dlp not found — install it (e.g. brew install yt-dlp)".into()),
        };
    }

    let managed = yt_dlp_managed_path(paths);
    if executable(&managed) {
        return Ok((ToolSource::Managed, managed));
    }
    Err("yt-dlp has not been installed yet".into())
}

fn executable(path: &Path) -> bool {
    if !path.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        path.metadata()
            .is_ok_and(|metadata| metadata.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(unix))]
    {
        true
    }
}

fn status_for(tool: Tool, source: ToolSource, path: &Path) -> ToolStatus {
    let version = Command::new(path)
        .arg(tool.version_arg())
        .output()
        .ok()
        .filter(|output| output.status.success())
        .map(|output| String::from_utf8_lossy(&output.stdout).into_owned())
        .and_then(|output| output.lines().next().map(str::to_owned));
    ToolStatus {
        tool,
        source,
        path: Some(path.to_string_lossy().into_owned()),
        version,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(not(target_os = "windows"))]
    #[test]
    fn login_shell_path_resolves_a_nonempty_colon_separated_path() {
        let path = login_shell_path().expect("a login shell should resolve some PATH");
        assert_ne!(path, "");
        assert!(path.contains('/'));
    }
}
