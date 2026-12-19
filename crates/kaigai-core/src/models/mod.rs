//! Whisper GGML model catalog, verified downloads, and Core ML encoder management.

use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use tokio::fs;

use crate::{download, events::DownloadEvent, paths::AppPaths, settings::AppSettings};

pub mod coreml;
pub mod definitions;

pub use definitions::{MODELS, ModelDefinition, definition};

#[expect(
    clippy::struct_excessive_bools,
    reason = "flat UI view model describing installation, activation, translation, and Core ML flags"
)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelInfo {
    pub id: String,
    pub label: String,
    pub provider: String,
    pub description: String,
    pub file_name: String,
    pub size_bytes: u64,
    pub installed: bool,
    pub active: bool,
    pub supports_translate: bool,
    pub core_ml_available: bool,
    pub core_ml_installed: bool,
    pub core_ml_enabled: bool,
    pub core_ml_size_bytes: Option<u64>,
}

/// Backend label to report when Core ML is not installed/active.
#[must_use]
pub const fn fallback_backend() -> &'static str {
    if cfg!(target_os = "macos") {
        "metal"
    } else {
        "cpu"
    }
}

#[must_use]
pub fn catalog(paths: &AppPaths, settings: &AppSettings) -> Vec<ModelInfo> {
    let directory = paths.models_dir();
    MODELS
        .iter()
        .map(|model| model_info(model, &directory, &settings.model_path))
        .collect()
}

/// Download (if missing) and verify a Whisper GGML model file, returning its
/// local path and active backend label (`"coreml"`, `"metal"`, or `"cpu"`).
///
/// # Errors
/// Returns an error if the model id is unknown, download is cancelled/fails, or I/O fails.
pub async fn download_model<F>(
    paths: &AppPaths,
    model_id: &str,
    cancel: Arc<AtomicBool>,
    mut on_event: F,
) -> Result<(PathBuf, &'static str), String>
where
    F: FnMut(DownloadEvent),
{
    let model = definition(model_id)?;
    let directory = paths.models_dir();
    fs::create_dir_all(&directory)
        .await
        .map_err(|error| error.to_string())?;
    let destination = directory.join(file_name(model.id));

    on_event(DownloadEvent::started(model.id, model.size_bytes));
    if !destination.is_file() {
        let temporary = destination.with_extension("bin.part");
        let result = download::verified(
            model.id,
            &huggingface_url(model.repo, &file_name(model.id)),
            &temporary,
            model.size_bytes,
            model.sha256,
            &cancel,
            &mut on_event,
        )
        .await;
        if let Err(error) = result {
            cleanup_download(&directory, model.id).await;
            if !cancel.load(Ordering::Relaxed) {
                on_event(DownloadEvent::failed(model.id, &error));
            }
            return Err(error);
        }
        fs::rename(&temporary, &destination)
            .await
            .map_err(|error| error.to_string())?;
    }

    on_event(DownloadEvent::ready(
        model.id,
        model.size_bytes,
        model.size_bytes,
    ));
    let backend = active_backend_for(&directory, model);
    Ok((destination, backend))
}

/// Enable or disable the macOS Core ML encoder for an installed model, returning
/// the updated backend label.
///
/// # Errors
/// Returns an error on non-macOS hosts, unknown models, or download/extraction failure.
pub async fn set_core_ml<F>(
    paths: &AppPaths,
    model_id: &str,
    enabled: bool,
    cancel: Arc<AtomicBool>,
    mut on_event: F,
) -> Result<&'static str, String>
where
    F: FnMut(DownloadEvent),
{
    if !cfg!(target_os = "macos") {
        return Err("Core ML is only available on macOS".into());
    }
    let model = definition(model_id)?;
    let core_ml = model
        .core_ml
        .as_ref()
        .ok_or("this model has no Core ML build")?;
    let directory = paths.models_dir();
    if !directory.join(file_name(model.id)).is_file() {
        return Err("download the Whisper model before enabling Core ML".into());
    }

    if enabled && !coreml::installed(&directory, core_ml.encoder_id) {
        let result = coreml::install(model, &directory, cancel.clone(), &mut on_event).await;
        if let Err(error) = result {
            coreml::cleanup(&directory, core_ml.encoder_id).await;
            if !cancel.load(Ordering::Relaxed) {
                on_event(DownloadEvent::failed(model.id, &error));
            }
            return Err(error);
        }
    } else if !enabled {
        coreml::uninstall(&directory, core_ml.encoder_id).await?;
    }

    Ok(active_backend_for(&directory, model))
}

/// Delete a model's GGML weights, removing its Core ML encoder only if no other
/// installed sibling model shares that encoder.
///
/// # Errors
/// Returns an error if the model id is unknown or file deletion fails.
pub async fn delete_model(paths: &AppPaths, model_id: &str) -> Result<PathBuf, String> {
    let model = definition(model_id)?;
    let directory = paths.models_dir();
    let model_path = directory.join(file_name(model.id));
    if model_path.exists() {
        fs::remove_file(&model_path)
            .await
            .map_err(|error| error.to_string())?;
    }
    cleanup_download(&directory, model.id).await;

    if let Some(core_ml) = &model.core_ml {
        let shared_in_use = MODELS.iter().any(|other| {
            other.id != model.id
                && other
                    .core_ml
                    .is_some_and(|c| c.encoder_id == core_ml.encoder_id)
                && directory.join(file_name(other.id)).is_file()
        });
        if !shared_in_use {
            coreml::uninstall(&directory, core_ml.encoder_id).await?;
        }
    }

    Ok(model_path)
}

#[must_use]
pub fn active_backend_for(directory: &Path, model: &ModelDefinition) -> &'static str {
    if cfg!(target_os = "macos")
        && model
            .core_ml
            .is_some_and(|core_ml| coreml::installed(directory, core_ml.encoder_id))
    {
        "coreml"
    } else {
        fallback_backend()
    }
}

fn model_info(model: &ModelDefinition, directory: &Path, active_path: &str) -> ModelInfo {
    let path = directory.join(file_name(model.id));
    let core_ml_available = cfg!(target_os = "macos") && model.core_ml.is_some();
    let core_ml_installed = core_ml_available
        && model
            .core_ml
            .is_some_and(|core_ml| coreml::installed(directory, core_ml.encoder_id));
    ModelInfo {
        id: model.id.into(),
        label: model.label.into(),
        provider: model.provider.into(),
        description: model.description.into(),
        file_name: file_name(model.id),
        size_bytes: model.size_bytes,
        installed: path.is_file(),
        active: !active_path.is_empty() && path.as_path() == Path::new(active_path),
        supports_translate: model.supports_translate,
        core_ml_available,
        core_ml_installed,
        core_ml_enabled: core_ml_installed,
        core_ml_size_bytes: model.core_ml.as_ref().map(|core_ml| core_ml.size_bytes),
    }
}

async fn cleanup_download(directory: &Path, model_id: &str) {
    let _ = fs::remove_file(
        directory
            .join(file_name(model_id))
            .with_extension("bin.part"),
    )
    .await;
}

#[must_use]
pub fn file_name(id: &str) -> String {
    format!("ggml-{id}.bin")
}

/// Build a direct-download URL for a file in a Hugging Face model repo.
#[must_use]
pub(super) fn huggingface_url(repo: &str, remote_name: &str) -> String {
    format!("https://huggingface.co/{repo}/resolve/main/{remote_name}?download=true")
}
