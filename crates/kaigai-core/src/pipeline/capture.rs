//! Native desktop / system audio capture feeding 16 kHz mono float PCM into
//! the shared VAD + Whisper pipeline.
//!
//! - **macOS 15+:** `ScreenCaptureKit` (`SCStream` audio-only capture excluding
//!   Kaigai's own process audio — no virtual audio driver required).
//! - **Windows:** `cpal` WASAPI loopback on the default output device.
//! - **Linux:** `cpal` default input/monitor device (`PipeWire` / `PulseAudio`).

use std::sync::mpsc::{self, Receiver};

use super::audio_window::SAMPLE_RATE;

/// Where a live subtitle session pulls its audio from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AudioSource {
    /// Resolve and stream a URL through `yt-dlp` + `ffmpeg`, decoding from
    /// `start_ms` of media time (only meaningful for on-demand video).
    StreamUrl { url: String, start_ms: u64 },
    /// Capture desktop / system audio directly from the OS audio stack.
    SystemAudio,
}

impl AudioSource {
    /// Media time of the first decoded sample.
    #[must_use]
    pub const fn start_ms(&self) -> u64 {
        match self {
            Self::StreamUrl { start_ms, .. } => *start_ms,
            Self::SystemAudio => 0,
        }
    }
}

/// Active native system audio capture stream. Dropping or calling `stop()`
/// tears down the OS audio callback cleanly.
pub(super) struct SystemAudioCapture {
    #[cfg(target_os = "macos")]
    stream: screencapturekit::stream::SCStream,
    #[cfg(not(target_os = "macos"))]
    stream: cpal::Stream,
}

impl SystemAudioCapture {
    pub(super) fn start() -> Result<(Self, Receiver<Vec<f32>>), String> {
        start_platform_capture()
    }

    pub(super) fn stop(self) {
        #[cfg(target_os = "macos")]
        {
            let _ = self.stream.stop_capture();
        }
        #[cfg(not(target_os = "macos"))]
        {
            drop(self.stream);
        }
    }
}

/// Mix planar channel slices (each channel in its own `f32` slice) to mono and
/// linearly resample to 16 kHz for Silero VAD + Whisper.
#[must_use]
pub fn resample_planar_to_16khz_mono(channels: &[&[f32]], sample_rate: u32) -> Vec<f32> {
    let Some(first) = channels.first() else {
        return Vec::new();
    };
    let frames = first.len();
    if frames == 0 || sample_rate == 0 {
        return Vec::new();
    }
    if channels.len() == 1 {
        return resample_mono(first, sample_rate);
    }
    #[expect(clippy::cast_precision_loss, reason = "channel count is tiny (1..=8)")]
    let inv = 1.0 / channels.len() as f32;
    let mut mono = Vec::with_capacity(frames);
    for frame in 0..frames {
        let mut sum = 0.0_f32;
        for ch in channels {
            if let Some(&sample) = ch.get(frame) {
                sum += sample;
            }
        }
        mono.push(sum * inv);
    }
    resample_mono(&mono, sample_rate)
}

/// Mix interleaved multi-channel `f32` PCM to mono and linearly resample to 16 kHz.
#[must_use]
pub fn resample_interleaved_to_16khz_mono(
    samples: &[f32],
    channels: usize,
    sample_rate: u32,
) -> Vec<f32> {
    if samples.is_empty() || channels == 0 || sample_rate == 0 {
        return Vec::new();
    }
    if channels == 1 {
        return resample_mono(samples, sample_rate);
    }
    let frames = samples.len() / channels;
    #[expect(clippy::cast_precision_loss, reason = "channel count is tiny (1..=8)")]
    let inv = 1.0 / channels as f32;
    let mut mono = Vec::with_capacity(frames);
    for frame in samples.chunks_exact(channels) {
        let sum: f32 = frame.iter().copied().sum();
        mono.push(sum * inv);
    }
    resample_mono(&mono, sample_rate)
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    reason = "audio frame counts and linear interpolation indices stay small and non-negative"
)]
fn resample_mono(mono: &[f32], sample_rate: u32) -> Vec<f32> {
    if mono.is_empty() {
        return Vec::new();
    }
    let target_rate = SAMPLE_RATE as u32;
    if sample_rate == target_rate {
        return mono.to_vec();
    }
    let ratio = f64::from(sample_rate) / f64::from(target_rate);
    let out_len = ((mono.len() as f64) / ratio).round().max(1.0) as usize;
    let mut out = Vec::with_capacity(out_len);
    for idx in 0..out_len {
        let src_pos = (idx as f64) * ratio;
        let left = (src_pos.floor() as usize).min(mono.len() - 1);
        let right = (left + 1).min(mono.len() - 1);
        let frac = (src_pos - left as f64) as f32;
        out.push(mono[left] * (1.0 - frac) + mono[right] * frac);
    }
    out
}

#[cfg(target_os = "macos")]
const CAPTURE_SAMPLE_RATE: i32 = 48_000;

#[cfg(target_os = "macos")]
struct ScAudioHandler {
    tx: mpsc::SyncSender<Vec<f32>>,
}

#[cfg(target_os = "macos")]
impl screencapturekit::prelude::SCStreamOutputTrait for ScAudioHandler {
    fn did_output_sample_buffer(
        &self,
        sample: screencapturekit::prelude::CMSampleBuffer,
        output_type: screencapturekit::prelude::SCStreamOutputType,
    ) {
        if output_type != screencapturekit::prelude::SCStreamOutputType::Audio {
            return;
        }
        let Ok(list) = sample.audio_buffer_list() else {
            return;
        };
        let buffers: Vec<Vec<f32>> = list
            .iter()
            .map(|buf| {
                let raw = buf.data();
                let (chunks, _) = raw.as_chunks::<4>();
                chunks
                    .iter()
                    .map(|bytes| f32::from_le_bytes(*bytes))
                    .collect()
            })
            .collect();
        if buffers.is_empty() {
            return;
        }
        let samples = if buffers.len() == 1 {
            resample_interleaved_to_16khz_mono(&buffers[0], 1, CAPTURE_SAMPLE_RATE.cast_unsigned())
        } else {
            let slices: Vec<&[f32]> = buffers.iter().map(Vec::as_slice).collect();
            resample_planar_to_16khz_mono(&slices, CAPTURE_SAMPLE_RATE.cast_unsigned())
        };
        if !samples.is_empty() {
            let _ = self.tx.try_send(samples);
        }
    }
}

#[cfg(target_os = "macos")]
fn start_platform_capture() -> Result<(SystemAudioCapture, Receiver<Vec<f32>>), String> {
    use screencapturekit::prelude::*;

    const CAPTURE_CHANNELS: i32 = 2;

    let content = SCShareableContent::get().map_err(|error| {
        format!(
            "Could not access macOS Screen & System Audio Recording ({error}). \
             Grant Kaigai permission in System Settings → Privacy & Security → \
             Screen & System Audio Recording, then retry."
        )
    })?;
    let display = content
        .displays()
        .into_iter()
        .next()
        .ok_or_else(|| "No active display found for macOS system audio capture.".to_owned())?;

    let filter = SCContentFilter::create()
        .with_display(&display)
        .with_excluding_windows(&[])
        .build()
        .map_err(|error| format!("Failed to build ScreenCaptureKit filter: {error}"))?;

    // Minimal 2x2 video frame with low framerate keeps GPU/CPU overhead near
    // zero while capturing full-quality system audio.
    let config = SCStreamConfiguration::new()
        .with_width(2)
        .with_height(2)
        .with_captures_audio(true)
        .with_excludes_current_process_audio(true)
        .with_sample_rate(CAPTURE_SAMPLE_RATE)
        .with_channel_count(CAPTURE_CHANNELS);

    let (tx, rx) = mpsc::sync_channel::<Vec<f32>>(64);
    let mut stream = SCStream::new(&filter, &config)
        .map_err(|error| format!("Failed to create ScreenCaptureKit stream: {error}"))?;

    stream
        .add_output_handler(ScAudioHandler { tx }, SCStreamOutputType::Audio)
        .map_err(|error| format!("Failed to register ScreenCaptureKit audio handler: {error}"))?;
    stream.start_capture().map_err(|error| {
        format!(
            "Failed to start macOS system audio capture ({error}). \
             Check Screen & System Audio Recording permission in System Settings."
        )
    })?;

    Ok((SystemAudioCapture { stream }, rx))
}

#[cfg(not(target_os = "macos"))]
fn start_platform_capture() -> Result<(SystemAudioCapture, Receiver<Vec<f32>>), String> {
    use cpal::traits::{DeviceTrait as _, HostTrait as _, StreamTrait as _};

    let host = cpal::default_host();

    #[cfg(target_os = "windows")]
    let device = host.default_output_device().ok_or_else(|| {
        "No default Windows playback device found for WASAPI loopback.".to_owned()
    })?;

    #[cfg(not(target_os = "windows"))]
    let device = host.default_input_device().ok_or_else(|| {
        "No default audio input/monitor device found. Select a PipeWire/PulseAudio monitor source."
            .to_owned()
    })?;

    #[cfg(target_os = "windows")]
    let supported = device
        .default_output_config()
        .map_err(|error| format!("Failed to query WASAPI loopback format: {error}"))?;

    #[cfg(not(target_os = "windows"))]
    let supported = device
        .default_input_config()
        .map_err(|error| format!("Failed to query Linux audio input format: {error}"))?;

    let sample_rate = supported.sample_rate();
    let channels = usize::from(supported.channels());
    let config: cpal::StreamConfig = supported.into();
    let (tx, rx) = mpsc::sync_channel::<Vec<f32>>(64);

    let err_fn = |error: cpal::Error| {
        tracing::warn!(%error, "system audio capture stream error");
    };

    let stream = match supported.sample_format() {
        cpal::SampleFormat::F32 => device.build_input_stream(
            config,
            move |data: &[f32], _| {
                let resampled = resample_interleaved_to_16khz_mono(data, channels, sample_rate);
                if !resampled.is_empty() {
                    let _ = tx.try_send(resampled);
                }
            },
            err_fn,
            None,
        ),
        cpal::SampleFormat::I16 => device.build_input_stream(
            config,
            move |data: &[i16], _| {
                let floats: Vec<f32> = data
                    .iter()
                    .map(|&sample| f32::from(sample) / 32_768.0)
                    .collect();
                let resampled = resample_interleaved_to_16khz_mono(&floats, channels, sample_rate);
                if !resampled.is_empty() {
                    let _ = tx.try_send(resampled);
                }
            },
            err_fn,
            None,
        ),
        other => {
            return Err(format!("Unsupported system audio sample format: {other:?}"));
        }
    }
    .map_err(|error| format!("Failed to open system audio capture stream: {error}"))?;

    stream
        .play()
        .map_err(|error| format!("Failed to start system audio capture stream: {error}"))?;

    Ok((SystemAudioCapture { stream }, rx))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn downsamples_48khz_stereo_interleaved_to_16khz_mono() {
        // 6 stereo frames at 48 kHz -> 2 mono frames at 16 kHz.
        let stereo = [
            0.2_f32, 0.4, 0.2, 0.4, 0.2, 0.4, // avg = 0.3
            0.6, 0.8, 0.6, 0.8, 0.6, 0.8, // avg = 0.7
        ];
        let out = resample_interleaved_to_16khz_mono(&stereo, 2, 48_000);
        assert_eq!(out.len(), 2);
        assert!((out[0] - 0.3).abs() < 1e-5);
        assert!((out[1] - 0.7).abs() < 1e-5);
    }

    #[test]
    fn mixes_planar_channels_to_mono_at_16khz() {
        let left = [0.2_f32, 0.4, 0.6];
        let right = [0.6_f32, 0.8, 1.0];
        let out = resample_planar_to_16khz_mono(&[&left, &right], 16_000);
        assert_eq!(out.len(), 3);
        assert!((out[0] - 0.4).abs() < 1e-5);
        assert!((out[1] - 0.6).abs() < 1e-5);
        assert!((out[2] - 0.8).abs() < 1e-5);
    }
}
