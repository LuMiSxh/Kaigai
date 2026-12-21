//! Wire protocol shared with `web/companion/src/lib/protocol.ts`.
//! Keep both files in sync; the server sends `protocol` in `hello`.

use kaigai_core::{
    events::{AppEvent, SessionStatus},
    runtime::AppSnapshot,
    settings::AppSettings,
    transcript::TranscriptEntry,
};
use serde::{Deserialize, Serialize};

/// Additive changes keep the version: `startMs` on `hello` and `status`, and
/// the `seek` command. A page detects them by `startMs` being present.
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
        /// Media time the session began transcribing at.
        start_ms: u64,
        appearance: Appearance,
        history: Vec<Cue>,
    },
    Status {
        status: SessionStatus,
        stream_url: Option<String>,
        start_ms: u64,
    },
    /// A chronological slice of the transcript, sent after `hello`.
    History {
        cues: Vec<Cue>,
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
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ClientMessage {
    Start {
        url: String,
    },
    /// Restart on-demand transcription of `url` at `from_ms` of media time.
    Seek {
        url: String,
        from_ms: u64,
    },
    StartSystemAudio,
    Stop,
}

/// Largest message the data channel carries. The WebRTC peer advertises it as
/// `a=max-message-size`, and the SCTP stack refuses to send anything larger.
pub(crate) const MAX_MESSAGE_BYTES: usize = 16 * 1024;
/// Largest serialized `history` message: the transcript never travels in one
/// message, and a chunk stays below [`MAX_MESSAGE_BYTES`].
const HISTORY_CHUNK_BYTES: usize = MAX_MESSAGE_BYTES * 3 / 4;
/// Serialized size of a `history` message without any cue.
const HISTORY_ENVELOPE_BYTES: usize = r#"{"type":"history","cues":[]}"#.len();

/// First message of every connection, and the resync after a lagged receiver.
/// The transcript follows in [`history_messages`]; `history` here is empty.
#[must_use]
pub fn hello(snapshot: &AppSnapshot) -> ServerMessage {
    ServerMessage::Hello {
        protocol: PROTOCOL_VERSION,
        version: env!("CARGO_PKG_VERSION").to_owned(),
        status: snapshot.session_status,
        stream_url: snapshot.stream_url.clone(),
        start_ms: snapshot.start_ms,
        appearance: Appearance::from(&snapshot.settings),
        history: Vec::new(),
    }
}

/// Splits the transcript into `history` messages in chronological order, each
/// at most [`HISTORY_CHUNK_BYTES`] serialized (a single cue larger than that travels alone).
#[must_use]
pub fn history_messages(history: &[TranscriptEntry]) -> Vec<ServerMessage> {
    let mut messages = Vec::new();
    let mut cues = Vec::new();
    let mut bytes = HISTORY_ENVELOPE_BYTES;
    for entry in history {
        let cue = Cue {
            start_ms: entry.start_ms,
            end_ms: entry.end_ms,
            text: entry.text.clone(),
        };
        // +1 for the separating comma.
        let cue_bytes = serde_json::to_string(&cue).map_or(0, |json| json.len()) + 1;
        if !cues.is_empty() && bytes + cue_bytes > HISTORY_CHUNK_BYTES {
            messages.push(ServerMessage::History {
                cues: std::mem::take(&mut cues),
            });
            bytes = HISTORY_ENVELOPE_BYTES;
        }
        bytes += cue_bytes;
        cues.push(cue);
    }
    if !cues.is_empty() {
        messages.push(ServerMessage::History { cues });
    }
    messages
}

/// Maps a runtime event to the message a client should see, if any.
///
/// `stream_url` and `start_ms` describe the current session and `appearance`
/// the last one sent to this client; a settings update that leaves it
/// unchanged maps to nothing.
#[must_use]
pub fn map_event(
    event: &AppEvent,
    stream_url: Option<&str>,
    start_ms: u64,
    appearance: &Appearance,
) -> Option<ServerMessage> {
    match event {
        AppEvent::SessionState(status) => Some(ServerMessage::Status {
            status: *status,
            stream_url: stream_url.map(str::to_owned),
            start_ms,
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
            7_200_000,
            &appearance(),
        )
        .unwrap();
        assert_eq!(
            json(&message),
            r#"{"type":"status","status":"running","streamUrl":"https://example.com/live","startMs":7200000}"#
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
            json(&map_event(&subtitle, None, 0, &a).unwrap()),
            r#"{"type":"subtitle","startMs":100,"endMs":900,"text":"hello"}"#
        );
        let partial = AppEvent::Partial {
            stable_text: "he".into(),
            unstable_text: "llo".into(),
            revision: 7,
        };
        assert_eq!(
            json(&map_event(&partial, None, 0, &a).unwrap()),
            r#"{"type":"partial","stable":"he","unstable":"llo","revision":7}"#
        );
        assert_eq!(
            json(&map_event(&AppEvent::ClearSubtitles, None, 0, &a).unwrap()),
            r#"{"type":"clear"}"#
        );
        let error = AppEvent::SessionError {
            message: "boom".into(),
            safari_permission_required: true,
        };
        assert_eq!(
            json(&map_event(&error, None, 0, &a).unwrap()),
            r#"{"type":"error","message":"boom"}"#
        );
    }

    #[test]
    fn metrics_become_progress() {
        let a = appearance();
        let with_inference = map_event(&AppEvent::Metrics(metrics(Some(500))), None, 0, &a);
        assert_eq!(
            with_inference,
            Some(ServerMessage::Progress {
                processed_ms: 12_000,
                latency_ms: 2_800
            })
        );
        let without_inference = map_event(&AppEvent::Metrics(metrics(None)), None, 0, &a);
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
        assert_eq!(map_event(&same, None, 0, &current), None);

        let changed = AppSettings {
            font_size_px: 48,
            ..AppSettings::default()
        };
        let message = map_event(
            &AppEvent::SettingsUpdated(Box::new(changed)),
            None,
            0,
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
            map_event(&AppEvent::Diagnostics("x".into()), None, 0, &appearance()),
            None
        );
    }

    #[test]
    fn hello_serializes_to_the_wire_shape() {
        let snapshot = AppSnapshot {
            session_status: SessionStatus::Idle,
            stream_url: None,
            start_ms: 0,
            settings: AppSettings::default(),
        };
        let text = json(&hello(&snapshot));
        assert_eq!(
            text,
            format!(
                r##"{{"type":"hello","protocol":1,"version":"{}","status":"idle","streamUrl":null,"startMs":0,"appearance":{{"fontSizePx":36,"fontWeight":600,"textColor":"#ffffff","backgroundColor":"#000000","backgroundOpacity":0.72}},"history":[]}}"##,
                env!("CARGO_PKG_VERSION")
            )
        );
    }

    fn entry(index: usize, text: String) -> TranscriptEntry {
        TranscriptEntry {
            index,
            start_ms: index as u64,
            end_ms: index as u64 + 1,
            text,
        }
    }

    #[test]
    fn history_message_wire_shape() {
        assert_eq!(
            json(&history_messages(&[entry(1, "hi".into())])[0]),
            r#"{"type":"history","cues":[{"startMs":1,"endMs":2,"text":"hi"}]}"#
        );
        assert_eq!(history_messages(&[]), Vec::new());
    }

    #[test]
    fn large_history_is_split_in_order_below_the_limit() {
        let entries: Vec<_> = (0..400).map(|i| entry(i, "あ".repeat(100))).collect();
        let messages = history_messages(&entries);
        assert_eq!(messages.len(), 12);
        let mut joined = Vec::new();
        for message in &messages {
            assert!(json(message).len() <= HISTORY_CHUNK_BYTES);
            let ServerMessage::History { cues } = message else {
                panic!("expected history");
            };
            joined.extend(cues.iter().map(|cue| cue.start_ms));
        }
        assert_eq!(joined, (0..400).collect::<Vec<u64>>());
    }

    #[test]
    fn client_messages_parse() {
        let start: ClientMessage = serde_json::from_str(r#"{"type":"start","url":"u"}"#).unwrap();
        assert_eq!(start, ClientMessage::Start { url: "u".into() });
        let seek: ClientMessage =
            serde_json::from_str(r#"{"type":"seek","url":"u","fromMs":7200000}"#).unwrap();
        assert_eq!(
            seek,
            ClientMessage::Seek {
                url: "u".into(),
                from_ms: 7_200_000
            }
        );
        let system: ClientMessage = serde_json::from_str(r#"{"type":"startSystemAudio"}"#).unwrap();
        assert_eq!(system, ClientMessage::StartSystemAudio);
        let stop: ClientMessage = serde_json::from_str(r#"{"type":"stop"}"#).unwrap();
        assert_eq!(stop, ClientMessage::Stop);
    }
}
