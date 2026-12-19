//! Application runtime facade coordinating settings, models, sidecars, and live sessions.

use std::{
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread::JoinHandle,
};

use tokio::sync::broadcast;

use crate::{
    cookies::{self, SafariCookieAccess},
    events::{AppEvent, SessionStatus},
    models::{self, ModelInfo},
    paths::AppPaths,
    pipeline::{self, AudioSource, PipelineError, translator},
    settings::{self, AppSettings},
    tools::{self, Tool, ToolStatus},
    transcript::{TranscriptEntry, TranscriptLog},
    updates::{self, AppUpdateInfo},
};

const EVENT_CAPACITY: usize = 256;

#[derive(Debug, Clone)]
pub struct AppSnapshot {
    pub session_status: SessionStatus,
    pub stream_url: Option<String>,
    pub settings: AppSettings,
}

struct SessionState {
    status: SessionStatus,
    generation: u64,
    stream_url: Option<String>,
    cancel: Option<Arc<AtomicBool>>,
    worker: Option<JoinHandle<()>>,
}

impl Default for SessionState {
    fn default() -> Self {
        Self {
            status: SessionStatus::Idle,
            generation: 0,
            stream_url: None,
            cancel: None,
            worker: None,
        }
    }
}

struct Inner {
    paths: AppPaths,
    settings: Mutex<AppSettings>,
    session: Mutex<SessionState>,
    transcript: Arc<Mutex<TranscriptLog>>,
    model_download: Mutex<Option<Arc<AtomicBool>>>,
    tool_download: Mutex<Option<Arc<AtomicBool>>>,
    events: broadcast::Sender<AppEvent>,
}

/// Cloneable handle to Kaigai's runtime services.
#[derive(Clone)]
pub struct AppServices {
    inner: Arc<Inner>,
}

impl AppServices {
    /// Initialize services for `paths`, migrating legacy storage if present.
    #[must_use]
    pub fn new(paths: AppPaths) -> Self {
        if let Err(error) = settings::migrate_legacy_storage(&paths) {
            tracing::warn!(%error, "could not migrate legacy Kaigai storage");
        }
        let current_settings = settings::load(&paths).unwrap_or_else(|error| {
            tracing::warn!(%error, "could not load settings; using defaults");
            AppSettings::default()
        });
        let (events, _) = broadcast::channel(EVENT_CAPACITY);
        Self {
            inner: Arc::new(Inner {
                paths,
                settings: Mutex::new(current_settings),
                session: Mutex::new(SessionState::default()),
                transcript: Arc::new(Mutex::new(TranscriptLog::new())),
                model_download: Mutex::new(None),
                tool_download: Mutex::new(None),
                events,
            }),
        }
    }

    #[must_use]
    pub fn paths(&self) -> &AppPaths {
        &self.inner.paths
    }

    #[must_use]
    pub fn subscribe(&self) -> broadcast::Receiver<AppEvent> {
        self.inner.events.subscribe()
    }

    #[must_use]
    pub fn settings(&self) -> AppSettings {
        self.lock_settings().clone()
    }

    #[must_use]
    pub fn snapshot(&self) -> AppSnapshot {
        let settings = self.settings();
        let session = self.lock_session();
        AppSnapshot {
            session_status: session.status,
            stream_url: session.stream_url.clone(),
            settings,
        }
    }

    /// Validate, persist, and broadcast updated settings.
    ///
    /// # Errors
    /// Returns an error if validation or disk writes fail.
    pub fn update_settings(&self, next: AppSettings) -> Result<AppSettings, String> {
        settings::save(&self.inner.paths, &next)?;
        *self.lock_settings() = next.clone();
        tracing::info!(
            model = %next.model,
            chunk_mode = %next.chunk_mode,
            cookie_mode = %next.cookie_mode,
            "settings updated"
        );
        let _ = self
            .inner
            .events
            .send(AppEvent::SettingsUpdated(Box::new(next.clone())));
        Ok(next)
    }

    /// Start a live transcription/translation session for `stream_url`.
    ///
    /// # Errors
    /// Returns an error if the URL is blank or a session is already running.
    pub fn start_session(&self, stream_url: &str) -> Result<(), String> {
        let stream_url = stream_url.trim().to_owned();
        if stream_url.is_empty() {
            return Err("stream URL cannot be empty".into());
        }
        self.start_source_session(AudioSource::StreamUrl(stream_url))
    }

    /// Start a live transcription/translation session capturing desktop / system audio.
    ///
    /// # Errors
    /// Returns an error if a session is already active.
    pub fn start_system_audio_session(&self) -> Result<(), String> {
        self.start_source_session(AudioSource::SystemAudio)
    }

    fn start_source_session(&self, source: AudioSource) -> Result<(), String> {
        let settings = self.settings();
        tracing::info!(
            cookie_mode = %settings.cookie_mode,
            browser = %settings.browser,
            model = %settings.model,
            translation_backend = %settings.translation_backend,
            system_audio = matches!(source, AudioSource::SystemAudio),
            "starting stream session"
        );

        let cancel = Arc::new(AtomicBool::new(false));
        let generation = {
            let mut session = self.lock_session();
            if session.status.is_active() {
                return Err("a stream session is already active".into());
            }
            session.generation = session.generation.wrapping_add(1);
            session.status = SessionStatus::Starting;
            session.stream_url = match &source {
                AudioSource::StreamUrl(url) => Some(url.clone()),
                AudioSource::SystemAudio => None,
            };
            session.cancel = Some(cancel.clone());
            session.generation
        };
        self.inner
            .transcript
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clear();
        let _ = self
            .inner
            .events
            .send(AppEvent::SessionState(SessionStatus::Starting));

        let services = self.clone();
        let transcript = self.inner.transcript.clone();
        let worker = std::thread::spawn(move || {
            let status_services = services.clone();
            let result = pipeline::run(
                &services.inner.paths,
                &services.inner.events,
                &source,
                &settings,
                cancel.clone(),
                &transcript,
                move |status| status_services.set_session_status(generation, status),
            );
            services.finish_session(generation, &cancel, result);
        });
        self.lock_session().worker = Some(worker);
        Ok(())
    }

    /// Snapshot of finalized subtitle entries from the active or most recent session.
    #[must_use]
    pub fn transcript_entries(&self) -> Vec<TranscriptEntry> {
        self.inner
            .transcript
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .entries()
            .to_vec()
    }

    /// Most recently finalized caption text, if any.
    #[must_use]
    pub fn last_caption(&self) -> Option<String> {
        self.inner
            .transcript
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .last_text()
            .map(str::to_owned)
    }

    /// Check GitHub Releases for a newer version of Kaigai.
    ///
    /// # Errors
    /// Returns an error if the network request or release parsing fails.
    pub async fn check_app_update(&self) -> Result<Option<AppUpdateInfo>, String> {
        updates::check_latest_release().await
    }

    /// Probe the configured local LLM translation endpoint.
    ///
    /// # Errors
    /// Returns an actionable error if the endpoint is unreachable or rejects the model.
    pub async fn test_local_llm(&self, endpoint: &str, model: &str) -> Result<String, String> {
        translator::test_connection(endpoint, model).await
    }

    /// Request graceful cancellation of the active session.
    pub fn stop_session(&self) {
        let should_emit = {
            let mut session = self.lock_session();
            if session.status.is_active() {
                session.status = SessionStatus::Stopping;
                if let Some(cancel) = &session.cancel {
                    cancel.store(true, Ordering::Relaxed);
                }
                true
            } else {
                false
            }
        };
        if should_emit {
            tracing::info!("stopping stream session");
            let _ = self
                .inner
                .events
                .send(AppEvent::SessionState(SessionStatus::Stopping));
        }
    }

    /// Stop any active session and join its worker thread so Whisper's Metal
    /// context drops cleanly before process exit.
    pub fn shutdown(&self) {
        let worker = {
            let mut session = self.lock_session();
            if let Some(cancel) = &session.cancel {
                cancel.store(true, Ordering::Relaxed);
            }
            session.worker.take()
        };
        if let Some(worker) = worker {
            let _ = worker.join();
        }
    }

    #[must_use]
    pub fn model_catalog(&self) -> Vec<ModelInfo> {
        let settings = self.settings();
        models::catalog(&self.inner.paths, &settings)
    }

    /// Download (if missing) and activate a Whisper model.
    ///
    /// # Errors
    /// Returns an error if another download is active or download/save fails.
    pub async fn install_model(&self, model_id: &str) -> Result<ModelInfo, String> {
        let cancel = self.begin_model_download()?;
        let events = self.inner.events.clone();
        let result = models::download_model(&self.inner.paths, model_id, cancel, move |event| {
            let _ = events.send(AppEvent::Download(event));
        })
        .await;
        self.finish_model_download();

        let (destination, backend) = result?;
        let mut current = self.settings();
        current.model = model_id.into();
        current.model_path = destination.to_string_lossy().into_owned();
        current.inference_backend = backend.into();
        self.update_settings(current)?;
        self.catalog_entry(model_id)
    }

    /// Enable or disable the macOS Core ML encoder for an installed model.
    ///
    /// # Errors
    /// Returns an error if another download is active, model is not installed, or download fails.
    pub async fn set_core_ml_enabled(
        &self,
        model_id: &str,
        enabled: bool,
    ) -> Result<ModelInfo, String> {
        let cancel = if enabled {
            Some(self.begin_model_download()?)
        } else {
            None
        };
        let events = self.inner.events.clone();
        let result = models::set_core_ml(
            &self.inner.paths,
            model_id,
            enabled,
            cancel.unwrap_or_else(|| Arc::new(AtomicBool::new(false))),
            move |event| {
                let _ = events.send(AppEvent::Download(event));
            },
        )
        .await;
        if enabled {
            self.finish_model_download();
        }

        let backend = result?;
        let mut current = self.settings();
        if current.model == model_id {
            current.inference_backend = backend.into();
            self.update_settings(current)?;
        }
        self.catalog_entry(model_id)
    }

    /// Remove a model's weights and unshared Core ML bundle.
    ///
    /// # Errors
    /// Returns an error if a session or download is active, or deletion fails.
    pub async fn uninstall_model(&self, model_id: &str) -> Result<ModelInfo, String> {
        if self.lock_session().status.is_active() {
            return Err("stop the active session before removing a model".into());
        }
        if self.lock_model_download().is_some() {
            return Err("wait for the active model download to finish".into());
        }

        let removed_path = models::delete_model(&self.inner.paths, model_id).await?;
        let mut current = self.settings();
        if !current.model_path.is_empty() && Path::new(&current.model_path) == removed_path {
            current.model_path.clear();
            current.inference_backend = models::fallback_backend().into();
            self.update_settings(current)?;
        }
        self.catalog_entry(model_id)
    }

    /// Cancel an in-flight model or Core ML download.
    ///
    /// # Errors
    /// Returns an error if no model download is active.
    pub fn cancel_model_download(&self) -> Result<(), String> {
        self.lock_model_download()
            .as_ref()
            .ok_or_else(|| "no model download is active".to_owned())?
            .store(true, Ordering::Relaxed);
        Ok(())
    }

    #[must_use]
    pub fn tool_statuses(&self) -> Vec<ToolStatus> {
        let settings = self.settings();
        tools::all_statuses(&self.inner.paths, &settings)
    }

    #[must_use]
    pub fn system_yt_dlp_available(&self) -> bool {
        tools::system_yt_dlp_available()
    }

    /// Return `Some(tag)` when a newer managed `yt-dlp` release is published.
    ///
    /// # Errors
    /// Returns an error if GitHub cannot be reached.
    pub async fn check_yt_dlp_update(&self) -> Result<Option<String>, String> {
        let latest = tools::latest_yt_dlp_version().await?;
        let current = tools::status(&self.inner.paths, &self.settings(), Tool::YtDlp).version;
        Ok((current.as_deref() != Some(latest.as_str())).then_some(latest))
    }

    /// Download and verify the latest managed `yt-dlp`.
    ///
    /// # Errors
    /// Returns an error if another tool download is active or installation fails.
    pub async fn install_yt_dlp(&self) -> Result<ToolStatus, String> {
        let cancel = self.begin_tool_download()?;
        let settings = self.settings();
        let events = self.inner.events.clone();
        let result = tools::install_yt_dlp(&self.inner.paths, &settings, cancel, move |event| {
            let _ = events.send(AppEvent::Download(event));
        })
        .await;
        self.finish_tool_download();
        result
    }

    /// Cancel an in-flight `yt-dlp` download.
    ///
    /// # Errors
    /// Returns an error if no tool download is active.
    pub fn cancel_tool_download(&self) -> Result<(), String> {
        self.lock_tool_download()
            .as_ref()
            .ok_or_else(|| "no tool download is active".to_owned())?
            .store(true, Ordering::Relaxed);
        Ok(())
    }

    /// Silently update managed `yt-dlp` in the background when enabled.
    pub async fn maybe_auto_update_yt_dlp(&self) {
        let settings = self.settings();
        if !settings.automatic_tool_updates || settings.yt_dlp_source != "managed" {
            return;
        }
        let Some(current) = tools::status(&self.inner.paths, &settings, Tool::YtDlp).version else {
            return;
        };
        let latest = match tools::latest_yt_dlp_version().await {
            Ok(latest) => latest,
            Err(error) => {
                tracing::warn!(%error, "failed to check for yt-dlp updates");
                return;
            }
        };
        if current == latest {
            return;
        }
        tracing::info!(%latest, "installing newer managed yt-dlp build");
        if let Err(error) = self.install_yt_dlp().await {
            tracing::warn!(%error, "automatic yt-dlp update failed");
        }
    }

    #[must_use]
    pub fn check_safari_cookie_access(&self) -> SafariCookieAccess {
        cookies::check_safari_cookie_access()
    }

    /// Probe the cookie source configured in `settings`.
    ///
    /// # Errors
    /// Returns an actionable explanation when access fails.
    pub fn test_cookie_access(&self, settings: &AppSettings) -> Result<String, String> {
        cookies::test_cookie_access(&self.inner.paths, settings)
    }

    /// Delete downloaded models and managed tools and reset settings to defaults.
    ///
    /// # Errors
    /// Returns an error if a session or download is active or cleanup fails.
    pub async fn reset_app(&self) -> Result<AppSettings, String> {
        if self.lock_session().status.is_active() {
            return Err("stop the active session before resetting".into());
        }
        if self.lock_model_download().is_some() || self.lock_tool_download().is_some() {
            return Err("wait for active downloads to finish before resetting".into());
        }

        remove_dir_if_exists(&self.inner.paths.models_dir()).await?;
        remove_dir_if_exists(&self.inner.paths.tools_dir()).await?;

        let fresh = AppSettings::default();
        self.update_settings(fresh)
    }

    fn set_session_status(&self, generation: u64, status: SessionStatus) {
        let mut session = self.lock_session();
        if session.generation != generation {
            return;
        }
        session.status = status;
        drop(session);
        let _ = self.inner.events.send(AppEvent::SessionState(status));
    }

    fn finish_session(
        &self,
        generation: u64,
        cancel: &AtomicBool,
        result: Result<(), PipelineError>,
    ) {
        let mut session = self.lock_session();
        if session.generation != generation {
            return;
        }
        session.cancel = None;
        if cancel.load(Ordering::Relaxed) {
            tracing::info!("stream session stopped");
            session.status = SessionStatus::Idle;
            session.stream_url = None;
            drop(session);
            let _ = self.inner.events.send(AppEvent::ClearSubtitles);
            let _ = self
                .inner
                .events
                .send(AppEvent::SessionState(SessionStatus::Idle));
        } else if let Err(error) = result {
            let safari_permission_required = error.is_safari_permission();
            let message = error.message().to_owned();
            tracing::error!(error = %message, safari_permission_required, "stream session failed");
            session.status = SessionStatus::Failed;
            drop(session);
            let _ = self
                .inner
                .events
                .send(AppEvent::Diagnostics(format!("[error] {message}")));
            let _ = self.inner.events.send(AppEvent::SessionError {
                message,
                safari_permission_required,
            });
            let _ = self
                .inner
                .events
                .send(AppEvent::SessionState(SessionStatus::Failed));
        } else {
            tracing::info!("stream session ended");
            session.status = SessionStatus::Idle;
            session.stream_url = None;
            drop(session);
            let _ = self
                .inner
                .events
                .send(AppEvent::SessionState(SessionStatus::Idle));
        }
    }

    fn catalog_entry(&self, model_id: &str) -> Result<ModelInfo, String> {
        self.model_catalog()
            .into_iter()
            .find(|entry| entry.id == model_id)
            .ok_or_else(|| "model is missing from catalog".into())
    }

    fn begin_model_download(&self) -> Result<Arc<AtomicBool>, String> {
        let mut active = self.lock_model_download();
        if active.is_some() {
            return Err("another model download is already active".into());
        }
        let cancel = Arc::new(AtomicBool::new(false));
        *active = Some(cancel.clone());
        Ok(cancel)
    }

    fn finish_model_download(&self) {
        *self.lock_model_download() = None;
    }

    fn begin_tool_download(&self) -> Result<Arc<AtomicBool>, String> {
        let mut active = self.lock_tool_download();
        if active.is_some() {
            return Err("another tool download is already active".into());
        }
        let cancel = Arc::new(AtomicBool::new(false));
        *active = Some(cancel.clone());
        Ok(cancel)
    }

    fn finish_tool_download(&self) {
        *self.lock_tool_download() = None;
    }

    fn lock_settings(&self) -> std::sync::MutexGuard<'_, AppSettings> {
        self.inner
            .settings
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn lock_session(&self) -> std::sync::MutexGuard<'_, SessionState> {
        self.inner
            .session
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn lock_model_download(&self) -> std::sync::MutexGuard<'_, Option<Arc<AtomicBool>>> {
        self.inner
            .model_download
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn lock_tool_download(&self) -> std::sync::MutexGuard<'_, Option<Arc<AtomicBool>>> {
        self.inner
            .tool_download
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

async fn remove_dir_if_exists(path: &Path) -> Result<(), String> {
    match tokio::fs::remove_dir_all(path).await {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!("failed to remove {}: {error}", path.display())),
    }
}
