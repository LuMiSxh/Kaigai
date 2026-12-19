use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::{Arc, atomic::AtomicBool},
};

use tokio::fs as async_fs;

use crate::{download, events::DownloadEvent};

use super::{definitions::ModelDefinition, huggingface_url};

#[derive(Debug, Clone, Copy)]
pub struct CoreMlDefinition {
    /// Base model id for the encoder bundle (for example `"medium"` for both
    /// `ggml-medium.bin` and `ggml-medium-q5_0.bin`, matching `whisper.cpp`'s
    /// encoder lookup).
    pub encoder_id: &'static str,
    pub size_bytes: u64,
    pub sha256: &'static str,
}

#[must_use]
pub fn archive_name(encoder_id: &str) -> String {
    format!("ggml-{encoder_id}-encoder.mlmodelc.zip")
}

#[must_use]
pub fn active_path(directory: &Path, encoder_id: &str) -> PathBuf {
    directory.join(format!("ggml-{encoder_id}-encoder.mlmodelc"))
}

#[must_use]
pub fn installed(directory: &Path, encoder_id: &str) -> bool {
    active_path(directory, encoder_id).is_dir()
}

/// Download and unpack the Core ML encoder bundle for `model`.
///
/// # Errors
/// Returns an error if the model has no Core ML build, download fails, or extraction fails.
pub async fn install<F>(
    model: &ModelDefinition,
    directory: &Path,
    cancel: Arc<AtomicBool>,
    mut on_event: F,
) -> Result<(), String>
where
    F: FnMut(DownloadEvent),
{
    let metadata = model.core_ml.as_ref().ok_or("model has no Core ML build")?;
    let archive = directory.join(archive_name(metadata.encoder_id));
    on_event(DownloadEvent::started(model.id, metadata.size_bytes));
    download::verified(
        model.id,
        &huggingface_url(model.repo, &archive_name(metadata.encoder_id)),
        &archive,
        metadata.size_bytes,
        metadata.sha256,
        &cancel,
        &mut on_event,
    )
    .await?;
    on_event(DownloadEvent::installing(
        model.id,
        metadata.size_bytes,
        metadata.size_bytes,
    ));
    let archive_for_extract = archive.clone();
    let destination = active_path(directory, metadata.encoder_id);
    tokio::task::spawn_blocking(move || extract_archive(&archive_for_extract, &destination))
        .await
        .map_err(|error| error.to_string())??;
    let _ = async_fs::remove_file(archive).await;
    on_event(DownloadEvent::ready(
        model.id,
        metadata.size_bytes,
        metadata.size_bytes,
    ));
    Ok(())
}

/// Remove an installed Core ML encoder bundle and any extraction staging directory.
///
/// # Errors
/// Returns an error if removing an existing directory fails.
pub async fn uninstall(directory: &Path, encoder_id: &str) -> Result<(), String> {
    let path = active_path(directory, encoder_id);
    if path.exists() {
        async_fs::remove_dir_all(path)
            .await
            .map_err(|error| error.to_string())?;
    }
    cleanup(directory, encoder_id).await;
    Ok(())
}

pub async fn cleanup(directory: &Path, encoder_id: &str) {
    let _ = async_fs::remove_file(directory.join(archive_name(encoder_id))).await;
    let staging = active_path(directory, encoder_id).with_extension("mlmodelc.extracting");
    let _ = async_fs::remove_dir_all(staging).await;
}

/// Unpack a `.mlmodelc.zip` safely into `destination`.
///
/// # Errors
/// Returns an error if the archive is corrupt, contains unsafe paths, or lacks `.mlmodelc`.
pub fn extract_archive(archive: &Path, destination: &Path) -> Result<(), String> {
    let staging = destination.with_extension("mlmodelc.extracting");
    let _ = fs::remove_dir_all(&staging);
    fs::create_dir_all(&staging).map_err(|error| error.to_string())?;

    let file = fs::File::open(archive).map_err(|error| error.to_string())?;
    let mut zip = zip::ZipArchive::new(file).map_err(|error| error.to_string())?;
    for index in 0..zip.len() {
        let mut entry = zip.by_index(index).map_err(|error| error.to_string())?;
        let relative = entry
            .enclosed_name()
            .ok_or("Core ML archive contains an unsafe path")?;
        let output = staging.join(relative);
        if entry.is_dir() {
            fs::create_dir_all(&output).map_err(|error| error.to_string())?;
        } else {
            if let Some(parent) = output.parent() {
                fs::create_dir_all(parent).map_err(|error| error.to_string())?;
            }
            let mut out = fs::File::create(&output).map_err(|error| error.to_string())?;
            io::copy(&mut entry, &mut out).map_err(|error| error.to_string())?;
        }
    }

    let extracted = find_bundle(&staging)?;
    let _ = fs::remove_dir_all(destination);
    fs::rename(&extracted, destination).map_err(|error| error.to_string())?;
    let _ = fs::remove_dir_all(staging);
    Ok(())
}

fn find_bundle(directory: &Path) -> Result<PathBuf, String> {
    if directory
        .extension()
        .is_some_and(|extension| extension == "mlmodelc")
    {
        return Ok(directory.to_owned());
    }
    for entry in fs::read_dir(directory).map_err(|error| error.to_string())? {
        let path = entry.map_err(|error| error.to_string())?.path();
        if path.is_dir() {
            if path
                .extension()
                .is_some_and(|extension| extension == "mlmodelc")
            {
                return Ok(path);
            }
            if let Ok(found) = find_bundle(&path) {
                return Ok(found);
            }
        }
    }
    Err("Core ML archive did not contain an .mlmodelc bundle".into())
}
