//! Managed yt-dlp installation and updates.

use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use serde::Deserialize;
use tokio::fs;

use crate::{download, events::DownloadEvent, paths::AppPaths, settings::AppSettings};

use super::{Tool, ToolStatus, status, yt_dlp_managed_path};

const REPO: &str = "yt-dlp/yt-dlp";

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
    size: u64,
}

fn platform_asset_name() -> Result<&'static str, String> {
    match env!("KAIGAI_TARGET_TRIPLE") {
        "aarch64-apple-darwin" => Ok("yt-dlp_macos"),
        "x86_64-pc-windows-msvc" => Ok("yt-dlp.exe"),
        "x86_64-unknown-linux-gnu" => Ok("yt-dlp_linux"),
        other => Err(format!("no managed yt-dlp build for target {other}")),
    }
}

/// The latest published yt-dlp release tag.
///
/// # Errors
/// Returns an error if GitHub cannot be reached or returns invalid JSON.
pub async fn latest_version() -> Result<String, String> {
    Ok(fetch_release().await?.tag_name)
}

/// Download, verify, and install the latest yt-dlp into the managed directory.
///
/// # Errors
/// Returns an error on network failure, checksum mismatch, cancellation, or I/O error.
pub async fn install<F>(
    paths: &AppPaths,
    settings: &AppSettings,
    cancel: Arc<AtomicBool>,
    mut on_event: F,
) -> Result<ToolStatus, String>
where
    F: FnMut(DownloadEvent),
{
    let release = fetch_release().await?;
    let asset = find_asset(&release, platform_asset_name()?)?;
    let sums_asset = find_asset(&release, "SHA2-256SUMS")?;

    let sums_text = reqwest::Client::new()
        .get(&sums_asset.browser_download_url)
        .header("User-Agent", "Kaigai")
        .send()
        .await
        .map_err(|error| format!("failed to fetch yt-dlp checksums: {error}"))?
        .error_for_status()
        .map_err(|error| format!("failed to fetch yt-dlp checksums: {error}"))?
        .text()
        .await
        .map_err(|error| format!("failed to read yt-dlp checksums: {error}"))?;
    let expected_hash = checksum_for(&sums_text, &asset.name)?;
    let size = asset_size(asset)?;

    let directory = paths.tools_dir();
    fs::create_dir_all(&directory)
        .await
        .map_err(|error| error.to_string())?;
    let destination = yt_dlp_managed_path(paths);
    let temporary = destination.with_extension("part");

    on_event(DownloadEvent::started("yt-dlp", size));
    let result = download::verified(
        "yt-dlp",
        &asset.browser_download_url,
        &temporary,
        size,
        &expected_hash,
        &cancel,
        &mut on_event,
    )
    .await;
    if let Err(error) = result {
        if !cancel.load(Ordering::Relaxed) {
            on_event(DownloadEvent::failed("yt-dlp", &error));
        }
        return Err(error);
    }

    fs::rename(&temporary, &destination)
        .await
        .map_err(|error| error.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        fs::set_permissions(&destination, std::fs::Permissions::from_mode(0o755))
            .await
            .map_err(|error| error.to_string())?;
    }
    on_event(DownloadEvent::ready("yt-dlp", size, size));
    Ok(status(paths, settings, Tool::YtDlp))
}

fn find_asset<'a>(release: &'a Release, name: &str) -> Result<&'a Asset, String> {
    release
        .assets
        .iter()
        .find(|asset| asset.name == name)
        .ok_or_else(|| format!("yt-dlp release {} is missing {name}", release.tag_name))
}

fn asset_size(asset: &Asset) -> Result<u64, String> {
    if asset.size == 0 {
        return Err(format!(
            "yt-dlp release asset {} reports a size of 0 bytes",
            asset.name
        ));
    }
    Ok(asset.size)
}

async fn fetch_release() -> Result<Release, String> {
    reqwest::Client::new()
        .get(format!(
            "https://api.github.com/repos/{REPO}/releases/latest"
        ))
        .header("User-Agent", "Kaigai")
        .send()
        .await
        .map_err(|error| format!("failed to check for yt-dlp updates: {error}"))?
        .error_for_status()
        .map_err(|error| format!("failed to check for yt-dlp updates: {error}"))?
        .json()
        .await
        .map_err(|error| format!("yt-dlp release response was malformed: {error}"))
}

fn checksum_for(sums_text: &str, asset_name: &str) -> Result<String, String> {
    sums_text
        .lines()
        .find_map(|line| {
            let mut parts = line.split_whitespace();
            let hash = parts.next()?;
            let name = parts.next()?.trim_start_matches('*');
            (name == asset_name).then(|| hash.to_lowercase())
        })
        .ok_or_else(|| format!("no checksum found for {asset_name} in SHA2-256SUMS"))
}

#[cfg(test)]
mod tests {
    use super::{Asset, asset_size, checksum_for};

    #[test]
    fn uses_release_api_size_for_every_platform_asset() {
        for name in ["yt-dlp_macos", "yt-dlp.exe", "yt-dlp_linux"] {
            let asset = Asset {
                name: name.into(),
                browser_download_url: format!("https://example.com/{name}"),
                size: 38_256_544,
            };
            assert_eq!(asset_size(&asset).expect("valid size"), 38_256_544);
        }
    }

    #[test]
    fn rejects_empty_release_assets() {
        let asset = Asset {
            name: "yt-dlp_macos".into(),
            browser_download_url: "https://example.com/yt-dlp_macos".into(),
            size: 0,
        };
        assert!(asset_size(&asset).is_err());
    }

    #[test]
    fn parses_binary_and_text_sha256_lines() {
        let sums = "AABB  *yt-dlp_macos\nccdd  yt-dlp_linux\n";
        assert_eq!(checksum_for(sums, "yt-dlp_macos").as_deref(), Ok("aabb"));
        assert_eq!(checksum_for(sums, "yt-dlp_linux").as_deref(), Ok("ccdd"));
    }
}
