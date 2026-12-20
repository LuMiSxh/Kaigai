//! Wire protocol shared with `web/companion/src/lib/protocol.ts`.
//! Keep both files in sync; the server sends `protocol` in `hello`.

use kaigai_core::{
    events::{AppEvent, SessionStatus},
    runtime::AppSnapshot,
    settings::AppSettings,
    transcript::TranscriptEntry,
};
use serde::{Deserialize, Serialize};

pub const PROTOCOL_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Cue {
    pub start_ms: u64,
    pub end_ms: u64,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Appearance {
    pub font_size_px: u32,
    pub font_weight: u32,
    pub text_color: String,
    pub background_color: String,
    pub background_opacity: f32,
}

impl From<&AppSettings> for Appearance {
    fn from(settings: &AppSettings) -> Self {
        Self {
            font_size_px: settings.font_size_px,
            font_weight: settings.font_weight,
            text_color: settings.text_color.clone(),
            background_color: settings.background_color.clone(),
            background_opacity: settings.background_opacity,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ServerMessage {
    Hello {
        protocol: u32,
        version: String,
        status: SessionStatus,
        stream_url: Option<String>,
        appearance: Appearance,
        history: Vec<Cue>,
    },
    Status {
        status: SessionStatus,
        stream_url: Option<String>,
    },
    Subtitle(Cue),
    Partial {
        stable: String,
        unstable: String,
        revision: u64,
    },
    Clear,
    Error {
        message: String,
    },
    Progress {
        processed_ms: u64,
        latency_ms: u64,
    },
    Appearance {
        appearance: Appearance,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ClientMessage {
    Start { url: String },
    StartSystemAudio,
    Stop,
}

/// First message of every connection, and the resync after a lagged receiver.
#[must_use]
pub fn hello(snapshot: &AppSnapshot, history: &[TranscriptEntry]) -> ServerMessage {
    ServerMessage::Hello {
        protocol: PROTOCOL_VERSION,
        version: env!("CARGO_PKG_VERSION").to_owned(),
        status: snapshot.session_status,
        stream_url: snapshot.stream_url.clone(),
        appearance: Appearance::from(&snapshot.settings),
        history: history
            .iter()
            .map(|entry| Cue {
                start_ms: entry.start_ms,
                end_ms: entry.end_ms,
                text: entry.text.clone(),
            })
            .collect(),
    }
}

/// Maps a runtime event to the message a client should see, if any.
///
/// `stream_url` is the current stream and `appearance` the last one sent to
/// this client; a settings update that leaves it unchanged maps to nothing.
#[must_use]
pub fn map_event(
    event: &AppEvent,
    stream_url: Option<&str>,
    appearance: &Appearance,
) -> Option<ServerMessage> {
    match event {
        AppEvent::SessionState(status) => Some(ServerMessage::Status {
            status: *status,
            stream_url: stream_url.map(str::to_owned),
        }),
        AppEvent::Subtitle {
            start_ms,
            end_ms,
            text,
            ..
        } => Some(ServerMessage::Subtitle(Cue {
            start_ms: *start_ms,
            end_ms: *end_ms,
            text: text.clone(),
        })),
        AppEvent::Partial {
            stable_text,
            unstable_text,
            revision,
        } => Some(ServerMessage::Partial {
            stable: stable_text.clone(),
            unstable: unstable_text.clone(),
            revision: *revision,
        }),
        AppEvent::ClearSubtitles => Some(ServerMessage::Clear),
        AppEvent::SessionError { message, .. } => Some(ServerMessage::Error {
            message: message.clone(),
        }),
        AppEvent::Metrics(metrics) => Some(ServerMessage::Progress {
            processed_ms: metrics.audio_ms + metrics.chunk_ms,
            latency_ms: metrics.chunk_ms
                + metrics.capture_lag_ms
                + metrics.inference_ms.unwrap_or(0),
        }),
        AppEvent::SettingsUpdated(settings) => {
            let next = Appearance::from(settings.as_ref());
            (next != *appearance).then_some(ServerMessage::Appearance { appearance: next })
        }
        AppEvent::Diagnostics(_) | AppEvent::Download(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use kaigai_core::events::MetricsSnapshot;

    use super::*;

    fn appearance() -> Appearance {
        Appearance::from(&AppSettings::default())
    }

    fn metrics(inference_ms: Option<u64>) -> MetricsSnapshot {
        MetricsSnapshot {
            audio_ms: 10_000,
            chunk_ms: 2_000,
            inference_ms,
            realtime_factor: None,
            reason: String::new(),
            queue_depth: 0,
            queue_delay_ms: 0,
            pcm_gap_ms: 0,
            capture_lag_ms: 300,
        }
    }

    fn json(message: &ServerMessage) -> String {
        serde_json::to_string(message).unwrap()
    }

    #[test]
    fn session_state_carries_stream_url() {
        let message = map_event(
            &AppEvent::SessionState(SessionStatus::Running),
            Some("https://example.com/live"),
            &appearance(),
        )
        .unwrap();
        assert_eq!(
            json(&message),
            r#"{"type":"status","status":"running","streamUrl":"https://example.com/live"}"#
        );
    }

    #[test]
    fn subtitle_partial_clear_error_map_one_to_one() {
        let a = appearance();
        let subtitle = AppEvent::Subtitle {
            start_ms: 100,
            end_ms: 900,
            text: "hello".into(),
            inference_ms: 42,
        };
        assert_eq!(
            json(&map_event(&subtitle, None, &a).unwrap()),
            r#"{"type":"subtitle","startMs":100,"endMs":900,"text":"hello"}"#
        );
        let partial = AppEvent::Partial {
            stable_text: "he".into(),
            unstable_text: "llo".into(),
            revision: 7,
        };
        assert_eq!(
            json(&map_event(&partial, None, &a).unwrap()),
            r#"{"type":"partial","stable":"he","unstable":"llo","revision":7}"#
        );
        assert_eq!(
            json(&map_event(&AppEvent::ClearSubtitles, None, &a).unwrap()),
            r#"{"type":"clear"}"#
        );
        let error = AppEvent::SessionError {
            message: "boom".into(),
            safari_permission_required: true,
        };
        assert_eq!(
            json(&map_event(&error, None, &a).unwrap()),
            r#"{"type":"error","message":"boom"}"#
        );
    }

    #[test]
    fn metrics_become_progress() {
        let a = appearance();
        let with_inference = map_event(&AppEvent::Metrics(metrics(Some(500))), None, &a);
        assert_eq!(
            with_inference,
            Some(ServerMessage::Progress {
                processed_ms: 12_000,
                latency_ms: 2_800
            })
        );
        let without_inference = map_event(&AppEvent::Metrics(metrics(None)), None, &a);
        assert_eq!(
            without_inference,
            Some(ServerMessage::Progress {
                processed_ms: 12_000,
                latency_ms: 2_300
            })
        );
    }

    #[test]
    fn settings_update_maps_only_when_appearance_changed() {
        let current = appearance();
        let same = AppEvent::SettingsUpdated(Box::default());
        assert_eq!(map_event(&same, None, &current), None);

        let changed = AppSettings {
            font_size_px: 48,
            ..AppSettings::default()
        };
        let message = map_event(
            &AppEvent::SettingsUpdated(Box::new(changed)),
            None,
            &current,
        );
        assert_eq!(
            message,
            Some(ServerMessage::Appearance {
                appearance: Appearance {
                    font_size_px: 48,
                    ..current
                }
            })
        );
    }

    #[test]
    fn progress_and_appearance_serialize_to_the_wire_shape() {
        assert_eq!(
            json(&ServerMessage::Progress {
                processed_ms: 12_000,
                latency_ms: 2_800
            }),
            r#"{"type":"progress","processedMs":12000,"latencyMs":2800}"#
        );
        assert_eq!(
            json(&ServerMessage::Appearance {
                appearance: appearance()
            }),
            r##"{"type":"appearance","appearance":{"fontSizePx":36,"fontWeight":600,"textColor":"#ffffff","backgroundColor":"#000000","backgroundOpacity":0.72}}"##
        );
    }

    #[test]
    fn unrelated_events_map_to_nothing() {
        assert_eq!(
            map_event(&AppEvent::Diagnostics("x".into()), None, &appearance()),
            None
        );
    }

    #[test]
    fn hello_serializes_to_the_wire_shape() {
        let snapshot = AppSnapshot {
            session_status: SessionStatus::Idle,
            stream_url: None,
            settings: AppSettings::default(),
        };
        let history = [TranscriptEntry {
            index: 0,
            start_ms: 1,
            end_ms: 2,
            text: "hi".into(),
        }];
        let text = json(&hello(&snapshot, &history));
        assert_eq!(
            text,
            format!(
                r##"{{"type":"hello","protocol":1,"version":"{}","status":"idle","streamUrl":null,"appearance":{{"fontSizePx":36,"fontWeight":600,"textColor":"#ffffff","backgroundColor":"#000000","backgroundOpacity":0.72}},"history":[{{"startMs":1,"endMs":2,"text":"hi"}}]}}"##,
                env!("CARGO_PKG_VERSION")
            )
        );
    }

    #[test]
    fn client_messages_parse() {
        let start: ClientMessage = serde_json::from_str(r#"{"type":"start","url":"u"}"#).unwrap();
        assert_eq!(start, ClientMessage::Start { url: "u".into() });
        let system: ClientMessage = serde_json::from_str(r#"{"type":"startSystemAudio"}"#).unwrap();
        assert_eq!(system, ClientMessage::StartSystemAudio);
        let stop: ClientMessage = serde_json::from_str(r#"{"type":"stop"}"#).unwrap();
        assert_eq!(stop, ClientMessage::Stop);
    }
}
