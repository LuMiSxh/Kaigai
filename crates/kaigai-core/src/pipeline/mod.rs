//! Live audio capture, VAD windowing, Whisper inference, and stall watchdog.

use std::{
    fmt,
    io::Read,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use tokio::sync::broadcast;

use crate::{
    events::{AppEvent, SessionStatus},
    paths::AppPaths,
    settings::AppSettings,
};

use self::{
    audio_window::{AudioWindow, RollingWindow, SAMPLE_RATE, decode_pcm_into, samples_to_ms},
    inference::process,
    media::MediaProcess,
    quality::CaptionQualityGate,
    queue::{ChunkQueue, Recv},
    stabilizer::Stabilizer,
    vad::SpeechDetector,
    whisper::WhisperEngine,
};

pub mod audio_window;
pub mod inference;
mod media;
pub mod quality;
mod queue;
pub mod stabilizer;
pub mod vad;
pub mod whisper;

/// PCM bytes read per syscall (~100 ms of 16 kHz mono `s16le`).
const BYTES_PER_READ: usize = SAMPLE_RATE / 10 * 2;
const RECV_POLL: Duration = Duration::from_millis(200);
const WATCHDOG_POLL: Duration = Duration::from_millis(500);
const STALL_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, Clone)]
pub enum PipelineError {
    SafariPermission(String),
    Other(String),
}

impl PipelineError {
    #[must_use]
    pub const fn is_safari_permission(&self) -> bool {
        matches!(self, Self::SafariPermission(_))
    }

    #[must_use]
    pub fn message(&self) -> &str {
        match self {
            Self::SafariPermission(message) | Self::Other(message) => message,
        }
    }
}

impl fmt::Display for PipelineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.message())
    }
}

pub(super) struct Signals {
    cancel: Arc<AtomicBool>,
    abort: AtomicBool,
    finished: AtomicBool,
    stalled: AtomicBool,
    last_data_ms: AtomicU64,
    first_data_ms: AtomicU64,
    epoch: Instant,
}

impl Signals {
    fn new(cancel: Arc<AtomicBool>) -> Self {
        Self {
            cancel,
            abort: AtomicBool::new(false),
            finished: AtomicBool::new(false),
            stalled: AtomicBool::new(false),
            last_data_ms: AtomicU64::new(0),
            first_data_ms: AtomicU64::new(0),
            epoch: Instant::now(),
        }
    }

    fn stop_requested(&self) -> bool {
        self.cancel.load(Ordering::Relaxed) || self.abort.load(Ordering::Relaxed)
    }

    #[expect(
        clippy::cast_possible_truncation,
        reason = "u128 -> u64 millis is safe up to ~584M years of capture"
    )]
    fn capture_lag_ms(&self, audio_end_sample: usize) -> u64 {
        let first = self.first_data_ms.load(Ordering::Relaxed);
        if first == 0 {
            return 0;
        }
        let wall_audio_ms = self
            .epoch
            .elapsed()
            .as_millis()
            .saturating_sub(u128::from(first)) as u64;
        wall_audio_ms.saturating_sub(samples_to_ms(audio_end_sample))
    }
}

/// Run a live capture + inference session until `cancel` is set or the stream ends.
///
/// # Errors
/// Returns a [`PipelineError`] when stream resolution, decoding, VAD, or Whisper fails.
pub fn run<F>(
    paths: &AppPaths,
    events: &broadcast::Sender<AppEvent>,
    stream_url: &str,
    settings: &AppSettings,
    cancel: Arc<AtomicBool>,
    mut on_status: F,
) -> Result<(), PipelineError>
where
    F: FnMut(SessionStatus) + Send + Sync + Clone + 'static,
{
    tracing::debug!(
        chunk_mode = %settings.chunk_mode,
        model_configured = !settings.model_path.trim().is_empty(),
        "initializing media pipeline"
    );
    let (mut media_process, pcm) = MediaProcess::spawn(paths, events, stream_url, settings)?;
    if !settings.model_path.trim().is_empty() {
        on_status(SessionStatus::Loading);
    }
    let mut whisper =
        WhisperEngine::load(settings, cancel.clone()).map_err(PipelineError::Other)?;
    let speech_detector = SpeechDetector::load(paths, settings).map_err(PipelineError::Other)?;
    tracing::info!(
        whisper_enabled = whisper.is_some(),
        vad = "silero-v6.2.0",
        vad_sensitivity = %settings.vad_sensitivity,
        "media pipeline is receiving PCM"
    );
    on_status(SessionStatus::Buffering);

    let signals = Arc::new(Signals::new(cancel));
    let queue = Arc::new(ChunkQueue::new());

    let reader = thread::spawn({
        let events = events.clone();
        let signals = signals.clone();
        let queue = queue.clone();
        let settings = settings.clone();
        let mut on_status = on_status.clone();
        move || {
            read_pcm(
                &events,
                pcm,
                &settings,
                &signals,
                &queue,
                speech_detector,
                &mut on_status,
            )
        }
    });
    let watchdog = thread::spawn({
        let events = events.clone();
        let signals = signals.clone();
        let mut on_status = on_status;
        move || watch_for_stall(&events, &signals, &mut on_status)
    });

    let mut result = Ok(());
    let mut stabilizer = Stabilizer::new(settings);
    let mut quality_gate = CaptionQualityGate::new(settings);
    loop {
        if signals.stop_requested() {
            break;
        }
        match queue.recv_timeout(RECV_POLL) {
            Recv::Window(queued) => {
                if let Err(error) = process(
                    events,
                    &mut whisper,
                    queued,
                    &queue,
                    &signals,
                    &mut stabilizer,
                    &mut quality_gate,
                ) {
                    result = Err(PipelineError::Other(error));
                    signals.abort.store(true, Ordering::Relaxed);
                    break;
                }
            }
            Recv::Empty => {}
            Recv::Closed => break,
        }
    }

    signals.abort.store(true, Ordering::Relaxed);
    queue.close();
    media_process.stop();
    let read_result = reader
        .join()
        .unwrap_or_else(|_| Err("PCM reader thread panicked".into()))
        .map_err(PipelineError::Other);
    let _ = watchdog.join();

    if signals.cancel.load(Ordering::Relaxed) {
        return Ok(());
    }
    result?;
    read_result?;
    media_process.verify_exit()
}

fn read_pcm<F: FnMut(SessionStatus)>(
    events: &broadcast::Sender<AppEvent>,
    pcm: impl Read,
    settings: &AppSettings,
    signals: &Signals,
    queue: &ChunkQueue,
    speech_detector: SpeechDetector,
    on_status: &mut F,
) -> Result<(), String> {
    let result = read_pcm_until_finished(
        events,
        pcm,
        settings,
        signals,
        queue,
        speech_detector,
        on_status,
    );
    signals.finished.store(true, Ordering::Relaxed);
    queue.close();
    result
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "u128 -> u64 millis is safe up to ~584M years of capture"
)]
fn read_pcm_until_finished<F: FnMut(SessionStatus)>(
    events: &broadcast::Sender<AppEvent>,
    mut pcm: impl Read,
    settings: &AppSettings,
    signals: &Signals,
    queue: &ChunkQueue,
    mut speech_detector: SpeechDetector,
    on_status: &mut F,
) -> Result<(), String> {
    let mut windows = RollingWindow::new(settings);
    let mut bytes = vec![0_u8; BYTES_PER_READ];
    let mut decoded: Vec<f32> = Vec::with_capacity(BYTES_PER_READ / 2);
    let mut running = false;
    let mut read_error = None;
    let mut last_read = Instant::now();

    loop {
        if signals.stop_requested() {
            break;
        }
        let read = match pcm.read(&mut bytes) {
            Ok(read) => read,
            Err(error) => {
                read_error = Some(format!("failed reading ffmpeg PCM: {error}"));
                break;
            }
        };
        if read == 0 {
            break;
        }
        let pcm_gap_ms = last_read.elapsed().as_millis() as u64;
        last_read = Instant::now();
        mark_alive(events, signals, &mut running, on_status);

        decode_pcm_into(&bytes[..read], &mut decoded);
        let speaking = speech_detector.is_speech(&decoded)?;
        for mut window in windows.push_with_activity(&decoded, speaking) {
            window.pcm_gap_ms = pcm_gap_ms;
            enqueue(events, queue, window);
        }
    }

    if !signals.stop_requested()
        && let Some(window) = windows.flush()
    {
        enqueue(events, queue, window);
    }

    read_error.map_or(Ok(()), Err)
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "u128 -> u64 millis is safe up to ~584M years of capture"
)]
fn mark_alive<F: FnMut(SessionStatus)>(
    events: &broadcast::Sender<AppEvent>,
    signals: &Signals,
    running: &mut bool,
    on_status: &mut F,
) {
    let now = signals.epoch.elapsed().as_millis() as u64;
    signals.last_data_ms.store(now, Ordering::Relaxed);
    let _ =
        signals
            .first_data_ms
            .compare_exchange(0, now.max(1), Ordering::Relaxed, Ordering::Relaxed);
    if !*running {
        on_status(SessionStatus::Running);
        *running = true;
    } else if signals.stalled.swap(false, Ordering::Relaxed) {
        let _ = events.send(AppEvent::Diagnostics("[pipeline] stream resumed".into()));
        on_status(SessionStatus::Running);
    }
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "u128 -> u64 millis is safe up to ~584M years of capture"
)]
fn watch_for_stall<F: FnMut(SessionStatus)>(
    events: &broadcast::Sender<AppEvent>,
    signals: &Signals,
    on_status: &mut F,
) {
    while !signals.stop_requested() && !signals.finished.load(Ordering::Relaxed) {
        thread::sleep(WATCHDOG_POLL);
        let last = signals.last_data_ms.load(Ordering::Relaxed);
        if last == 0 {
            continue;
        }
        let elapsed = signals.epoch.elapsed().as_millis() as u64 - last;
        if elapsed >= STALL_TIMEOUT.as_millis() as u64
            && !signals.stalled.swap(true, Ordering::Relaxed)
        {
            tracing::warn!(stall_ms = elapsed, "stream stalled, awaiting more PCM");
            let _ = events.send(AppEvent::Diagnostics(
                "[pipeline] no audio received, reconnecting".into(),
            ));
            on_status(SessionStatus::Reconnecting);
        }
    }
}

fn enqueue(events: &broadcast::Sender<AppEvent>, queue: &ChunkQueue, window: AudioWindow) {
    let replaced = queue.push(window);
    if replaced > 0 {
        tracing::debug!(replaced, "replaced stale rolling inference window");
        let _ = events.send(AppEvent::Diagnostics(format!(
            "[pipeline] replaced {replaced} stale rolling window(s)"
        )));
    }
}
