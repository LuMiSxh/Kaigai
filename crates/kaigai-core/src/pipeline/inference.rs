use std::{sync::Mutex, time::Instant};

use tokio::sync::broadcast;

use crate::{
    events::{AppEvent, MetricsSnapshot},
    transcript::TranscriptLog,
};

use super::{
    Signals,
    audio_window::samples_to_ms,
    quality::CaptionQualityGate,
    queue::{ChunkQueue, QueuedWindow},
    stabilizer::{Stabilizer, squash},
    translator::LocalTranslator,
    whisper::{WhisperEngine, WhisperSegment},
};

pub(super) struct InferenceStage {
    pub(super) whisper: Option<WhisperEngine>,
    pub(super) translator: Option<LocalTranslator>,
    pub(super) stabilizer: Stabilizer,
    pub(super) quality_gate: CaptionQualityGate,
    /// Media time of sample 0, so captions carry absolute stream time.
    pub(super) media_offset_ms: u64,
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::too_many_lines,
    reason = "display metrics fit well inside u64/f64 and the stage reads linearly"
)]
pub(super) fn process(
    events: &broadcast::Sender<AppEvent>,
    stage: &mut InferenceStage,
    transcript: &Mutex<TranscriptLog>,
    queued: QueuedWindow,
    queue: &ChunkQueue,
    signals: &Signals,
) -> Result<(), String> {
    let window = queued.window;
    let chunk_ms = samples_to_ms(window.samples.len());
    let audio_ms = stage.media_offset_ms + samples_to_ms(window.start_sample);
    let queue_delay_ms = queued.queued_at.elapsed().as_millis() as u64;
    let capture_lag_ms = signals.capture_lag_ms(window.start_sample + window.samples.len());

    let Some(engine) = &mut stage.whisper else {
        let _ = events.send(AppEvent::Metrics(MetricsSnapshot {
            audio_ms,
            chunk_ms,
            inference_ms: None,
            realtime_factor: None,
            reason: window.reason.into(),
            queue_depth: queue.depth(),
            queue_delay_ms,
            pcm_gap_ms: window.pcm_gap_ms,
            capture_lag_ms,
        }));
        return Ok(());
    };

    let started = Instant::now();
    let segments = engine.transcribe(&window.samples)?;
    let inference_ms = started.elapsed().as_millis() as u64;
    let realtime_factor = inference_ms as f64 / chunk_ms.max(1) as f64;
    tracing::debug!(
        chunk_ms,
        speech_ms = window.speech_ms,
        inference_ms,
        realtime_factor,
        reason = window.reason,
        final_window = window.final_window,
        queue_delay_ms,
        pcm_gap_ms = window.pcm_gap_ms,
        capture_lag_ms,
        segments = segments.len(),
        "inference window completed"
    );
    let _ = events.send(AppEvent::Metrics(MetricsSnapshot {
        audio_ms,
        chunk_ms,
        inference_ms: Some(inference_ms),
        realtime_factor: Some(realtime_factor),
        reason: window.reason.into(),
        queue_depth: queue.depth(),
        queue_delay_ms,
        pcm_gap_ms: window.pcm_gap_ms,
        capture_lag_ms,
    }));

    let text = join_unique_segments(&segments);
    let quality = stage.quality_gate.evaluate_inference_text(
        &text,
        window.final_window,
        window.speech_ms,
        segments.len(),
    );
    if !quality.allow {
        tracing::debug!(
            reason = quality.reason,
            final_window = window.final_window,
            speech_ms = window.speech_ms,
            segments = segments.len(),
            "caption quality gate rejected inference output"
        );
        return Ok(());
    }

    if window.final_window {
        let mut final_text = stage.stabilizer.finalize(&text);
        if final_text.is_empty() {
            return Ok(());
        }
        if let Some(local_translator) = stage.translator.as_mut() {
            final_text = local_translator.translate(&final_text);
            if final_text.is_empty() {
                return Ok(());
            }
        }
        let (start_ms, end_ms) = caption_span(audio_ms, chunk_ms, &segments);
        tracing::debug!(text = %final_text, start_ms, end_ms, "final caption");
        stage.quality_gate.accept_final();
        transcript
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(start_ms, end_ms, final_text.clone());
        let _ = events.send(AppEvent::Subtitle {
            start_ms,
            end_ms,
            text: final_text,
            inference_ms,
        });
    } else {
        let hypothesis = stage.stabilizer.update(&text);
        let partial_quality = stage
            .quality_gate
            .evaluate_partial(&hypothesis.stable, &hypothesis.unstable);
        if !partial_quality.allow {
            tracing::debug!(
                reason = partial_quality.reason,
                stable_empty = hypothesis.stable.is_empty(),
                unstable_empty = hypothesis.unstable.is_empty(),
                "caption quality gate skipped partial update"
            );
            return Ok(());
        }
        let _ = events.send(AppEvent::Partial {
            stable_text: hypothesis.stable,
            unstable_text: hypothesis.unstable,
            revision: stage.stabilizer.revision(),
        });
    }
    Ok(())
}

/// Media-time span of a final caption: the window's start plus its first and
/// last segment, or the whole window when Whisper returned no timings.
fn caption_span(audio_ms: u64, chunk_ms: u64, segments: &[WhisperSegment]) -> (u64, u64) {
    let start_ms = audio_ms.saturating_add(segments.first().map_or(0, |segment| segment.start_ms));
    let end_ms =
        audio_ms.saturating_add(segments.last().map_or(chunk_ms, |segment| segment.end_ms));
    (start_ms, end_ms)
}

/// Drop adjacent duplicate segments — Whisper repetition-loops on long windows
/// re-emit the same phrase across several segments.
#[must_use]
pub fn join_unique_segments(segments: &[WhisperSegment]) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for segment in segments {
        let part = segment.text.trim();
        if part.is_empty() {
            continue;
        }
        if parts
            .last()
            .is_some_and(|previous| squash(previous) == squash(part))
        {
            continue;
        }
        parts.push(part);
    }
    parts.join(" ")
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, atomic::AtomicBool};

    use super::*;
    use crate::{
        pipeline::{audio_window::AudioWindow, queue::Recv},
        settings::AppSettings,
    };

    fn segment(start_ms: u64, end_ms: u64) -> WhisperSegment {
        WhisperSegment {
            start_ms,
            end_ms,
            text: "x".into(),
            no_speech_probability: 0.0,
        }
    }

    #[test]
    fn caption_span_is_absolute_media_time() {
        let segments = [segment(300, 900), segment(900, 1_700)];
        assert_eq!(
            caption_span(7_202_000, 2_000, &segments),
            (7_202_300, 7_203_700)
        );
        assert_eq!(caption_span(7_202_000, 2_000, &[]), (7_202_000, 7_204_000));
    }

    #[test]
    fn metrics_carry_absolute_media_time_after_an_offset() {
        let settings = AppSettings::default();
        let mut stage = InferenceStage {
            whisper: None,
            translator: None,
            stabilizer: Stabilizer::new(&settings),
            quality_gate: CaptionQualityGate::new(&settings),
            media_offset_ms: 7_200_000,
        };
        let (events, mut receiver) = broadcast::channel(4);
        let queue = ChunkQueue::new();
        queue.push(AudioWindow {
            start_sample: 32_000,
            reason: "silence",
            final_window: true,
            pcm_gap_ms: 0,
            speech_ms: 1_000,
            samples: vec![0.0; 16_000],
        });
        let Recv::Window(queued) = queue.recv_timeout(std::time::Duration::from_millis(10)) else {
            panic!("window was queued");
        };
        let signals = Signals::new(Arc::new(AtomicBool::new(false)));
        process(
            &events,
            &mut stage,
            &Mutex::new(TranscriptLog::new()),
            queued,
            &queue,
            &signals,
        )
        .unwrap();
        let Ok(AppEvent::Metrics(metrics)) = receiver.try_recv() else {
            panic!("expected metrics");
        };
        assert_eq!((metrics.audio_ms, metrics.chunk_ms), (7_202_000, 1_000));
    }
}
