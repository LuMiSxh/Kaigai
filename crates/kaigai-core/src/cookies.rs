//! Browser cookie diagnostics and macOS Full Disk Access helpers.
//!
//! On macOS, Safari stores its cookies inside a TCC-protected container
//! (`~/Library/Containers/com.apple.Safari/Data/Library/Cookies/Cookies.binarycookies`).
//! macOS denies reading that file — and any child process like `yt-dlp` — until
//! the responsible application holds Full Disk Access. Probing the file handle
//! up front lets the UI report the exact status and guide the user before a
//! stream fails.

use std::{
    fs::File,
    path::Path,
    process::{Command, Stdio},
};
#[cfg(any(target_os = "macos", test))]
use std::{io::ErrorKind, path::PathBuf};

use crate::{
    paths::AppPaths,
    settings::AppSettings,
    tools::{self, Tool},
};

/// Result of checking whether this process can read Safari's cookie database.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SafariCookieAccess {
    /// Safari's cookie file is readable by this process and its children.
    Granted,
    /// macOS TCC blocked opening Safari's cookie file.
    PermissionDenied {
        /// True when launched from a packaged `.app` bundle; false when
        /// launched from a terminal/IDE (`cargo run`), where macOS attributes
        /// TCC permissions to the parent terminal instead of Kaigai.
        running_from_app_bundle: bool,
        /// Best-effort name of the app that needs Full Disk Access.
        responsible_app: String,
    },
    /// No Safari cookie file exists on disk (Safari has not been used yet).
    SafariNotFound,
    /// Non-macOS platform where Safari cookies are not applicable.
    NotApplicable,
}

impl SafariCookieAccess {
    #[must_use]
    pub const fn is_granted(&self) -> bool {
        matches!(self, Self::Granted)
    }

    /// Actionable message shown both in Settings → Access and on session errors.
    #[must_use]
    pub fn remediation_message(&self) -> String {
        match self {
            Self::Granted => "Safari cookie access is granted.".into(),
            Self::PermissionDenied {
                running_from_app_bundle: true,
                ..
            } => "macOS blocked reading Safari's cookies. Open System Settings → Privacy & \
                  Security → Full Disk Access, enable Kaigai, then restart Kaigai. If Kaigai \
                  is already enabled after an update or rebuild, remove (−) and re-add (+) it. \
                  Or switch to Firefox, Chrome, or a cookies.txt file to avoid Full Disk Access."
                .into(),
            Self::PermissionDenied {
                running_from_app_bundle: false,
                responsible_app,
            } => format!(
                "macOS blocked reading Safari's cookies. Because Kaigai was launched from \
                 {responsible_app}, grant Full Disk Access to {responsible_app} in System \
                 Settings → Privacy & Security → Full Disk Access and restart it — or switch \
                 to Firefox, Chrome, or a cookies.txt file."
            ),
            Self::SafariNotFound => {
                "Safari's cookie database was not found. Open Safari and sign in first, or choose \
                 another browser."
                    .into()
            }
            Self::NotApplicable => "Safari cookies are only available on macOS.".into(),
        }
    }
}

/// Probe whether Safari's cookie store can be opened on this machine without
/// reading any cookie data.
#[must_use]
pub fn check_safari_cookie_access() -> SafariCookieAccess {
    #[cfg(not(target_os = "macos"))]
    {
        SafariCookieAccess::NotApplicable
    }
    #[cfg(target_os = "macos")]
    {
        let Some(home) = dirs::home_dir() else {
            return SafariCookieAccess::SafariNotFound;
        };
        probe_safari_paths(&safari_cookie_paths(&home))
    }
}

#[cfg(target_os = "macos")]
fn safari_cookie_paths(home: &Path) -> [PathBuf; 2] {
    [
        home.join("Library/Containers/com.apple.Safari/Data/Library/Cookies/Cookies.binarycookies"),
        home.join("Library/Cookies/Cookies.binarycookies"),
    ]
}

#[cfg(any(target_os = "macos", test))]
fn probe_safari_paths(candidates: &[PathBuf]) -> SafariCookieAccess {
    let mut saw_permission_denied = false;
    for path in candidates {
        match File::open(path) {
            Ok(_) => return SafariCookieAccess::Granted,
            Err(error) if error.kind() == ErrorKind::PermissionDenied => {
                saw_permission_denied = true;
            }
            Err(_) => {}
        }
    }
    if saw_permission_denied {
        let (running_from_app_bundle, responsible_app) = detect_responsible_app();
        SafariCookieAccess::PermissionDenied {
            running_from_app_bundle,
            responsible_app,
        }
    } else {
        SafariCookieAccess::SafariNotFound
    }
}

/// Determine whether the current executable lives inside a `.app` bundle or is
/// being run from a terminal / IDE.
#[must_use]
pub fn detect_responsible_app() -> (bool, String) {
    let in_bundle = std::env::current_exe().is_ok_and(|path| {
        path.components()
            .any(|component| component.as_os_str().to_string_lossy().ends_with(".app"))
    });
    if in_bundle {
        return (true, "Kaigai".into());
    }
    let host = std::env::var("TERM_PROGRAM")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| "your terminal".into());
    (false, host)
}

/// Open macOS System Settings directly to Privacy & Security → Full Disk Access.
///
/// # Errors
/// Returns an error if the platform is not macOS or `open` fails to launch.
pub fn open_full_disk_access_settings() -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        let status = Command::new("open")
            .arg("x-apple.systempreferences:com.apple.preference.security?Privacy_AllFiles")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map_err(|error| format!("failed to open System Settings: {error}"))?;
        status
            .success()
            .then_some(())
            .ok_or_else(|| format!("System Settings exited with status {status}"))
    }
    #[cfg(not(target_os = "macos"))]
    {
        Err("Full Disk Access settings are only available on macOS".into())
    }
}

/// Format an actionable error message when `yt-dlp` fails to read Safari
/// cookies with macOS `Operation not permitted`.
#[must_use]
pub fn safari_permission_error_message() -> String {
    let access = check_safari_cookie_access();
    match access {
        SafariCookieAccess::PermissionDenied { .. } => access.remediation_message(),
        // Even if the probe couldn't see the file (or saw Granted while the
        // child binary was denied), still give concrete guidance.
        SafariCookieAccess::Granted
        | SafariCookieAccess::SafariNotFound
        | SafariCookieAccess::NotApplicable => {
            let (in_bundle, host) = detect_responsible_app();
            SafariCookieAccess::PermissionDenied {
                running_from_app_bundle: in_bundle,
                responsible_app: host,
            }
            .remediation_message()
        }
    }
}

/// Returns true when `yt-dlp` stderr indicates macOS denied reading Safari's
/// `Cookies.binarycookies`.
#[must_use]
pub fn is_safari_cookie_permission_error(settings: &AppSettings, stderr: &str) -> bool {
    settings.cookie_mode == "browser"
        && settings.browser == "safari"
        && (stderr.contains("Operation not permitted") || stderr.contains("Permission denied"))
        && stderr.contains("Cookies.binarycookies")
}

/// Verify the configured cookie source without fetching any stream.
///
/// # Errors
/// Returns an actionable explanation when cookie access is misconfigured or denied.
pub fn test_cookie_access(paths: &AppPaths, settings: &AppSettings) -> Result<String, String> {
    match settings.cookie_mode.as_str() {
        "none" => Ok("No cookie authentication configured (public streams only).".into()),
        "file" => {
            let file = settings.cookie_file.trim();
            if file.is_empty() {
                return Err("Choose a cookies.txt file first.".into());
            }
            let path = Path::new(file);
            if !path.is_file() {
                return Err(format!("Cookie file does not exist: {file}"));
            }
            File::open(path).map_err(|error| format!("Cannot read cookie file: {error}"))?;
            Ok(format!("Cookie file is readable: {file}"))
        }
        "browser" => {
            if settings.browser == "safari" {
                let access = check_safari_cookie_access();
                if !access.is_granted() {
                    return Err(access.remediation_message());
                }
            }
            let executable = tools::resolve(paths, settings, Tool::YtDlp)?;
            let mut browser = settings.browser.clone();
            if !settings.browser_profile.trim().is_empty() {
                browser.push(':');
                browser.push_str(settings.browser_profile.trim());
            }
            let mut command = Command::new(executable);
            if let Some(path) = tools::login_shell_path() {
                command.env("PATH", path);
            }
            let output = command
                .args(["--cookies-from-browser", &browser, "--version"])
                .stdin(Stdio::null())
                .output()
                .map_err(|error| format!("failed to run yt-dlp: {error}"))?;
            if output.status.success() {
                Ok(format!(
                    "Browser cookie access for {} looks ready.",
                    settings.browser
                ))
            } else {
                let stderr =
                    crate::tracing_setup::sanitize(&String::from_utf8_lossy(&output.stderr));
                if is_safari_cookie_permission_error(settings, &stderr) {
                    return Err(safari_permission_error_message());
                }
                Err(format!("yt-dlp cookie check failed: {}", stderr.trim()))
            }
        }
        other => Err(format!("unsupported cookie mode: {other}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_safari_cookie_permission_stderr() {
        let settings = AppSettings {
            cookie_mode: "browser".into(),
            browser: "safari".into(),
            ..AppSettings::default()
        };
        let stderr = "ERROR: [Errno 1] Operation not permitted: '/Users/x/Library/Containers/com.apple.Safari/Data/Library/Cookies/Cookies.binarycookies'";
        assert!(is_safari_cookie_permission_error(&settings, stderr));

        let firefox = AppSettings {
            browser: "firefox".into(),
            ..settings
        };
        assert!(!is_safari_cookie_permission_error(&firefox, stderr));
    }

    #[test]
    fn probe_reports_granted_when_candidate_file_is_readable() {
        let temp = tempfile::tempdir().expect("tempdir");
        let file = temp.path().join("Cookies.binarycookies");
        std::fs::write(&file, b"cook").expect("write");
        assert_eq!(probe_safari_paths(&[file]), SafariCookieAccess::Granted);
    }

    #[test]
    fn probe_reports_not_found_when_no_candidate_exists() {
        let temp = tempfile::tempdir().expect("tempdir");
        let missing = temp.path().join("missing.binarycookies");
        assert_eq!(
            probe_safari_paths(&[missing]),
            SafariCookieAccess::SafariNotFound
        );
    }
}
