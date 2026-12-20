# Changelog

All notable changes to Kaigai are documented in this file.

## [Unreleased]

### Added

- Phone and tablet companion: watch subtitles on iPhone and iPad in any browser, in a subtitle-only view or a Watch mode with the YouTube player synced to subtitles. Pairs by QR code over WebRTC.
- Watch mode follows VOD seeks: jumping ahead restarts transcription at the new position instead of waiting for it to catch up.
- "Show subtitles on this Mac" setting to run Kaigai only as a companion server without the desktop subtitle bar.

## [2.0.0] - 2026-12-19

### Added

- Native GPUI desktop application (`kaigai-app` + `kaigai-core` pure Rust workspace), replacing Tauri, Svelte, and Node.js.
- System / desktop audio capture (macOS 15+ ScreenCaptureKit, Windows WASAPI loopback, Linux monitor input) for subtitling any playing audio without a stream URL or cookies.
- Five quantized `Q5_0` Whisper GGML models (`medium-q5_0` as new default, `large-v2-q5_0`, `large-v3-q5_0`, `large-v3-turbo-q5_0`, plus `large-v2`) with shared Apple Core ML Neural Engine encoders.
- Optional two-stage local JA→EN translation backend pairing Whisper transcription with any local OpenAI-compatible server (`TranslateGemma`, `PLaMo-2-Translate`, `Qwen3` via Ollama or `llama-server`).
- Global hotkeys (`⌘⇧L` / `Ctrl+Shift+L` to toggle click-through, `⌘⇧K` / `Ctrl+Shift+K` to show the subtitle bar) and Win32 always-on-top / click-through support.
- Live session transcript history with one-click copy and `.srt` / `.txt` export from the tray and Settings.
- macOS Safari Full Disk Access diagnostics (detecting app-bundle vs terminal execution), one-click link to System Settings, native `cookies.txt` file picker, and an in-app cookie access tester.
- Lightweight GitHub Releases update check for Kaigai in Settings and the menu-bar tray.
- `justfile` workflows, `cargo-nextest`, `cargo-machete`, `cargo-packager`, and `uv`-managed Python tooling (`ruff`, `pytest`, `actionlint`).
- Full-pipeline benchmark mode covering Silero VAD, adaptive finalization, stabilization and caption quality decisions, plus automated FLEURS reference preparation and chrF2++ scoring.

### Changed

- Overlay bar now renders with a truly transparent window backdrop, GPU-driven spring/easing animations for caption entrance/fade and hover icon HUD, persistent window bounds, and full drag/resize availability while loading or unlocked.
- Settings window uses a native sidebar + fixed header layout, compact 2-column model picker, instant live-apply for Appearance changes, and non-blocking async sidecar version probing.
- Updated pinned sidecars to FFmpeg 7.1 (macOS arm64) / FFmpeg 9.1 LGPL (Windows/Linux), QuickJS-NG v0.18.0, and Silero VAD v6.2.0.
- Stable translation skips rolling Whisper calls that cannot be shown, cutting inference work by >55% on long clips.

### Removed

- Removed Tauri, Svelte, Node.js, pnpm, Vite, and TypeScript binding generation in favor of a pure Rust GPUI workspace.

## [1.0.0] - 2026-07-13

### Added

- Local Whisper transcription and translation with Silero voice detection.
- Adaptive live subtitles, model management and Apple Core ML support.
- Managed yt-dlp, bundled ffmpeg and authenticated stream access.
- Bundled QuickJS-NG runtime so yt-dlp can solve YouTube's "n" signature
  challenge without needing Deno/Node on the user's PATH.
- Tray controls, onboarding, settings and a debug-only developer console.
- VTuber-focused translation benchmark suite with Watame-heavy long-form clips,
  Core ML vs. Metal model matrix tooling and Criterion hooks.
- Experimental ASR-to-MT benchmark tooling for `large-v3-turbo` ASR with OPUS-MT
  and Qwen translation candidates.
- Stable caption mode for translated streams, with Live mode available when
  lower latency is preferred over caption stability.
- Release quality-gate documentation and an architecture plan for future
  dual-pass Accuracy mode.
- Linux release builds (AppImage/deb), alongside macOS and Windows.

### Changed

- Updated the UI to Anasthasia 0.2.0 and its namespaced design tokens.
- Changed the default model recommendation to Medium with Core ML after the
  VTuber corpus showed it is the best balanced default.
- Tightened Whisper hallucination filtering for short pauses, subtitle outro
  artifacts, translator credits and repeated decoder loops.
- Suppressed unstable rolling translation drafts in Stable caption mode so final
  utterance captions are favored over low-latency churn.
- Improved model setup copy to describe Fast, Balanced and Accuracy tradeoffs.
- The caption bar now keeps up to two lines on screen (newest at the bottom)
  instead of flash-replacing a caption before it can be read.
- Raised the default end-of-utterance silence cut from 250ms to 600ms so
  breath pauses no longer split sentences across captions.

### Fixed

- Managed yt-dlp installs on Linux now fetch the Linux binary instead of the
  macOS one.
- The inference backend shown in the developer console now reports CPU
  correctly on Windows/Linux instead of always claiming Metal.
- Windows/Linux ffmpeg pins now point at an immutable BtbN build instead of
  their rolling `latest` tag, whose contents change in place and broke the
  checksum pin without warning.

### Removed

- Removed Kotoba Whisper from the selectable model catalog because it does not
  support English translation.
