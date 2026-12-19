//! Typed runtime events pushed from background workers to the GPUI frontend.

use serde::{Deserialize, Serialize};

use crate::settings::AppSettings;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SessionStatus {
    Idle,
    Starting,
    Loading,
    Buffering,
    Running,
    Reconnecting,
    Stopping,
    Failed,
}

impl SessionStatus {
    #[must_use]
    pub const fn is_active(self) -> bool {
        !matches!(self, Self::Idle | Self::Failed)
    }

    #[must_use]
    pub const fn loading_label(self) -> Option<&'static str> {
        match self {
            Self::Starting => Some("Starting…"),
            Self::Loading => Some("Loading model…"),
            Self::Buffering => Some("Buffering audio…"),
            Self::Reconnecting => Some("Reconnecting…"),
            Self::Stopping => Some("Stopping…"),
            Self::Idle | Self::Running | Self::Failed => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DownloadPhase {
    Started,
    Progress,
    Verifying,
    Installing,
    Ready,
    Cancelled,
    Failed,
}

impl DownloadPhase {
    #[must_use]
    pub const fn is_terminal(self) -> bool {
        matches!(self, Self::Ready | Self::Cancelled | Self::Failed)
    }
}

#[derive(Debug, Clone)]
pub struct DownloadEvent {
    pub target_id: String,
    pub phase: DownloadPhase,
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
    pub bytes_per_second: Option<f64>,
    pub eta_seconds: Option<u64>,
    pub error: Option<String>,
}

impl DownloadEvent {
    #[must_use]
    pub fn started(target_id: &str, total_bytes: u64) -> Self {
        Self {
            target_id: target_id.into(),
            phase: DownloadPhase::Started,
            downloaded_bytes: 0,
            total_bytes,
            bytes_per_second: None,
            eta_seconds: None,
            error: None,
        }
    }

    #[must_use]
    pub fn progress(
        target_id: &str,
        downloaded_bytes: u64,
        total_bytes: u64,
        bytes_per_second: f64,
        eta_seconds: Option<u64>,
    ) -> Self {
        Self {
            target_id: target_id.into(),
            phase: DownloadPhase::Progress,
            downloaded_bytes,
            total_bytes,
            bytes_per_second: Some(bytes_per_second),
            eta_seconds,
            error: None,
        }
    }

    #[must_use]
    pub fn verifying(target_id: &str, downloaded_bytes: u64, total_bytes: u64) -> Self {
        Self {
            target_id: target_id.into(),
            phase: DownloadPhase::Verifying,
            downloaded_bytes,
            total_bytes,
            bytes_per_second: None,
            eta_seconds: None,
            error: None,
        }
    }

    #[must_use]
    pub fn installing(target_id: &str, downloaded_bytes: u64, total_bytes: u64) -> Self {
        Self {
            target_id: target_id.into(),
            phase: DownloadPhase::Installing,
            downloaded_bytes,
            total_bytes,
            bytes_per_second: None,
            eta_seconds: None,
            error: None,
        }
    }

    #[must_use]
    pub fn ready(target_id: &str, downloaded_bytes: u64, total_bytes: u64) -> Self {
        Self {
            target_id: target_id.into(),
            phase: DownloadPhase::Ready,
            downloaded_bytes,
            total_bytes,
            bytes_per_second: None,
            eta_seconds: None,
            error: None,
        }
    }

    #[must_use]
    pub fn cancelled(target_id: &str) -> Self {
        Self {
            target_id: target_id.into(),
            phase: DownloadPhase::Cancelled,
            downloaded_bytes: 0,
            total_bytes: 0,
            bytes_per_second: None,
            eta_seconds: None,
            error: None,
        }
    }

    #[must_use]
    pub fn failed(target_id: &str, error: &str) -> Self {
        Self {
            target_id: target_id.into(),
            phase: DownloadPhase::Failed,
            downloaded_bytes: 0,
            total_bytes: 0,
            bytes_per_second: None,
            eta_seconds: None,
            error: Some(error.into()),
        }
    }
}

#[derive(Debug, Clone)]
pub struct MetricsSnapshot {
    pub audio_ms: u64,
    pub chunk_ms: u64,
    pub inference_ms: Option<u64>,
    pub realtime_factor: Option<f64>,
    pub reason: String,
    pub queue_depth: usize,
    pub queue_delay_ms: u64,
    pub pcm_gap_ms: u64,
    pub capture_lag_ms: u64,
}

#[derive(Debug, Clone)]
pub enum AppEvent {
    SessionState(SessionStatus),
    SettingsUpdated(Box<AppSettings>),
    Subtitle {
        start_ms: u64,
        end_ms: u64,
        text: String,
        inference_ms: u64,
    },
    Partial {
        stable_text: String,
        unstable_text: String,
        revision: u64,
    },
    ClearSubtitles,
    SessionError {
        message: String,
        safari_permission_required: bool,
    },
    Metrics(MetricsSnapshot),
    Diagnostics(String),
    Download(DownloadEvent),
}
