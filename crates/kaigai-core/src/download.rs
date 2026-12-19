//! Verified streaming HTTP downloads with SHA-256 and exact byte-length checks.

use std::{
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

use futures_util::StreamExt as _;
use sha2::{Digest as _, Sha256};
use tokio::{
    fs::{self, File},
    io::AsyncWriteExt as _,
};

use crate::events::DownloadEvent;

/// Download `url` into `temporary`, verifying both byte count and SHA-256, and
/// reporting progress through `on_event`.
///
/// # Errors
/// Returns an error on network failure, cancellation, I/O error, or hash mismatch.
pub async fn verified<F>(
    event_id: &str,
    url: &str,
    temporary: &Path,
    expected_size: u64,
    expected_hash: &str,
    cancel: &AtomicBool,
    mut on_event: F,
) -> Result<u64, String>
where
    F: FnMut(DownloadEvent),
{
    let _ = fs::remove_file(temporary).await;
    let result = download_and_verify(
        event_id,
        url,
        temporary,
        expected_size,
        expected_hash,
        cancel,
        &mut on_event,
    )
    .await;
    if result.is_err() {
        let _ = fs::remove_file(temporary).await;
    }
    result
}

#[expect(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "progress rates and ETAs are display estimates; sub-byte precision is irrelevant"
)]
async fn download_and_verify<F>(
    event_id: &str,
    url: &str,
    temporary: &Path,
    expected_size: u64,
    expected_hash: &str,
    cancel: &AtomicBool,
    on_event: &mut F,
) -> Result<u64, String>
where
    F: FnMut(DownloadEvent),
{
    let started = Instant::now();
    let response = reqwest::Client::new()
        .get(url)
        .header("User-Agent", "Kaigai")
        .send()
        .await
        .map_err(|error| format!("download request failed: {error}"))?
        .error_for_status()
        .map_err(|error| format!("download request failed: {error}"))?;
    let mut stream = response.bytes_stream();
    let mut file = File::create(temporary)
        .await
        .map_err(|error| format!("failed to create {}: {error}", temporary.display()))?;
    let mut hasher = Sha256::new();
    let mut downloaded = 0_u64;
    let mut last_emit = Instant::now()
        .checked_sub(Duration::from_secs(1))
        .unwrap_or_else(Instant::now);

    while let Some(chunk) = stream.next().await {
        if cancel.load(Ordering::Relaxed) {
            on_event(DownloadEvent::cancelled(event_id));
            return Err("download cancelled".into());
        }
        let chunk = chunk.map_err(|error| format!("download interrupted: {error}"))?;
        file.write_all(&chunk)
            .await
            .map_err(|error| format!("failed to write {}: {error}", temporary.display()))?;
        hasher.update(&chunk);
        downloaded += chunk.len() as u64;

        if last_emit.elapsed() >= Duration::from_millis(200) || downloaded == expected_size {
            let rate = downloaded as f64 / started.elapsed().as_secs_f64().max(0.001);
            let eta = (rate > 0.0)
                .then(|| ((expected_size.saturating_sub(downloaded)) as f64 / rate) as u64);
            on_event(DownloadEvent::progress(
                event_id,
                downloaded,
                expected_size,
                rate,
                eta,
            ));
            last_emit = Instant::now();
        }
    }
    file.flush()
        .await
        .map_err(|error| format!("failed to flush {}: {error}", temporary.display()))?;
    drop(file);
    on_event(DownloadEvent::verifying(
        event_id,
        downloaded,
        expected_size,
    ));
    let actual_hash = format!("{:x}", hasher.finalize());
    if actual_hash != expected_hash || downloaded != expected_size {
        return Err(format!(
            "download verification failed for {url}: expected {expected_size} bytes and {expected_hash}, got {downloaded} bytes and {actual_hash}"
        ));
    }
    Ok(downloaded)
}
