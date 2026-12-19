//! Lightweight GitHub Releases update check for Kaigai itself.

use std::time::Duration;

use reqwest::header::USER_AGENT;
use serde::Deserialize;

const RELEASES_API_URL: &str = "https://api.github.com/repos/LuMiSxh/Kaigai/releases/latest";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppUpdateInfo {
    pub version: String,
    pub release_url: String,
    pub summary: Option<String>,
}

#[derive(Deserialize)]
struct GitHubRelease {
    tag_name: String,
    html_url: String,
    body: Option<String>,
}

/// Check GitHub Releases for a newer stable version of Kaigai.
///
/// # Errors
/// Returns an error if the GitHub API request fails or returns an invalid payload.
pub async fn check_latest_release() -> Result<Option<AppUpdateInfo>, String> {
    let client = reqwest::Client::builder()
        .timeout(REQUEST_TIMEOUT)
        .build()
        .map_err(|error| format!("failed to build HTTP client: {error}"))?;
    let response = client
        .get(RELEASES_API_URL)
        .header(USER_AGENT, concat!("Kaigai/", env!("CARGO_PKG_VERSION")))
        .send()
        .await
        .map_err(|error| format!("could not check for updates: {error}"))?;
    if !response.status().is_success() {
        return Err(format!(
            "GitHub release check returned HTTP {}",
            response.status().as_u16()
        ));
    }
    let release: GitHubRelease = response
        .json()
        .await
        .map_err(|error| format!("could not parse release metadata: {error}"))?;

    let current = env!("CARGO_PKG_VERSION");
    if !is_newer_version(current, &release.tag_name) {
        return Ok(None);
    }

    let summary = release
        .body
        .as_deref()
        .and_then(|body| body.lines().map(str::trim).find(|line| !line.is_empty()))
        .map(str::to_owned);
    Ok(Some(AppUpdateInfo {
        version: release.tag_name.trim_start_matches('v').to_owned(),
        release_url: release.html_url,
        summary,
    }))
}

/// Compare two `major.minor.patch` version strings (ignoring leading `v` and
/// treating a stable release as newer than a pre-release of the same triple).
#[must_use]
pub fn is_newer_version(current: &str, candidate: &str) -> bool {
    let (Some(curr), Some(cand)) = (parse_version(current), parse_version(candidate)) else {
        return false;
    };
    cand > curr
}

fn parse_version(raw: &str) -> Option<(u64, u64, u64, bool)> {
    let trimmed = raw.trim().trim_start_matches('v');
    let (core, is_stable) = match trimmed.split_once('-') {
        Some((prefix, _)) => (prefix, false),
        None => (trimmed, true),
    };
    let mut parts = core.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next().unwrap_or("0").parse().ok()?;
    let patch = parts.next().unwrap_or("0").parse().ok()?;
    Some((major, minor, patch, is_stable))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_semver_tags_including_v_prefix_and_prerelease() {
        assert!(is_newer_version("2.0.0", "v2.0.1"));
        assert!(is_newer_version("2.0.0", "v2.1.0"));
        assert!(is_newer_version("2.0.0-alpha.1", "v2.0.0"));
        assert!(!is_newer_version("2.0.0", "v2.0.0"));
        assert!(!is_newer_version("2.0.0", "v1.9.9"));
        assert!(!is_newer_version("2.0.0", "v2.0.0-rc.1"));
        assert!(!is_newer_version("2.0.0", "not-a-version"));
    }
}
