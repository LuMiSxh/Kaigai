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
    let audio_ms = samples_to_ms(window.start_sample);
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
        let start_ms =
            audio_ms.saturating_add(segments.first().map_or(0, |segment| segment.start_ms));
        let end_ms =
            audio_ms.saturating_add(segments.last().map_or(chunk_ms, |segment| segment.end_ms));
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
