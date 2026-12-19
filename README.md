<div align="center">

<img src="crates/kaigai-app/icons/icon.png" width="112" alt="Kaigai app icon">

# Kaigai

**Live English subtitles for Japanese streams, generated on your own device**

Paste a YouTube link into Kaigai and use its floating subtitle bar as an always-on-top native overlay.

[![Release](https://img.shields.io/github/v/release/LuMiSxh/Kaigai?include_prereleases&label=release)](https://github.com/LuMiSxh/Kaigai/releases)
[![CI](https://img.shields.io/github/actions/workflow/status/LuMiSxh/Kaigai/ci.yml?branch=main&label=CI)](https://github.com/LuMiSxh/Kaigai/actions/workflows/ci.yml)
[![License](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg)](#license)

[Overview](#overview) • [Features](#features) • [Installation](#installation) • [Quick Start](#quick-start) • [Development](#development)

</div>

---

## Overview

Kaigai captures livestream audio, detects speech, transcribes and translates it locally with Whisper, and renders readable captions in a native GPUI overlay without opening another video player. Speech recognition, translation, voice detection, and caption filtering run locally; the network is used only for the stream and required downloads.

```text
stream URL (yt-dlp → ffmpeg) OR system audio → Silero VAD → Whisper (+ optional local LLM) → quality filter → GPUI overlay
```

> [!WARNING]
> Kaigai is currently developed and tested only on macOS with Apple Silicon. Windows and Linux packages are built automatically via `cargo-packager` but have not received end-to-end testing.

## Features

- **Native GPUI desktop app:** Pure Rust UI powered by `gpui-kit` — no WebView, no Node.js runtime, instant startup, low memory footprint.
- **Local processing:** Stream audio is not uploaded to a transcription or translation API.
- **Floating overlay:** Move and resize the always-on-top subtitle bar at any time (including while loading or live), hover for icon controls, toggle click-through via **⌘⇧L** / **Ctrl+Shift+L** or the tray, and paste stream URLs in one click.
- **System audio capture:** Subtitle any playing desktop audio (Twitch, Discord, NicoNico, local video) with one click via macOS ScreenCaptureKit or Windows WASAPI loopback — no URL or browser cookies needed.
- **Two-stage local JA→EN translation:** Optionally pair fast Whisper transcription (including `Large v3 Turbo Q5_0`) with a local OpenAI-compatible translation model (`TranslateGemma`, `PLaMo-2-Translate`, `Qwen3` via Ollama or `llama-server`).
- **Transcript copy & export:** Copy the latest caption from the overlay or tray, or export the full session transcript to `.srt` or `.txt`.
- **Quick tray controls:** Switch click-through, always-on-top, output mode, language, capture system audio, export transcripts, check for Kaigai updates, or stop a session straight from the menu bar / system tray.
- **Stable and Live captions:** Choose calmer finalized lines or lower-latency rolling drafts.
- **Adaptive speech detection:** Natural pause detection (Silero VAD v6.2) and quality filters reduce repetition loops and common false captions.
- **Quantized & Neural Engine models:** Supports 5-bit quantized GGML models (`Q5_0`) with shared Apple Core ML encoders for fast Neural Engine inference at ~1/3 the disk and RAM footprint.
- **Managed tools:** Pinned ffmpeg and QuickJS builds are bundled; Kaigai can install and update a verified yt-dlp binary.
- **Restricted streams:** Optional browser-profile or `cookies.txt` access with built-in macOS Safari Full Disk Access diagnostics and cookie testing.

## Installation

Download the package for your platform from [GitHub Releases](https://github.com/LuMiSxh/Kaigai/releases):

| Platform | Package | Status |
| --- | --- | --- |
| macOS 15+, Apple Silicon | `.dmg` | Supported and tested |
| Windows, x86-64 | `-setup.exe` | Untested |
| Linux, x86-64 | `.AppImage` or `.deb` | Untested |

The first launch downloads a Whisper model and prepares yt-dlp. Model downloads range from ~74 MB to 2.9 GB. Once installed, transcription and translation work locally while the original stream still comes from its hosting site.

## Quick Start

1. Open Kaigai and choose a speech model. **Medium (Q5_0)** (~514 MB) with Core ML Neural Engine acceleration is the recommended balance on Apple Silicon.
2. Let Kaigai manage yt-dlp unless you already maintain a system installation.
3. Paste a YouTube URL into the floating bar and press **Enter**, or click the **System Audio** waveform icon to subtitle any playing desktop audio directly.
4. Move and resize the overlay over the video, hover for icon controls, and click the **Lock** icon (or press **⌘⇧L** / **Ctrl+Shift+L**) to toggle click-through mode.
5. Use the menu-bar or tray icon for quick toggles, transcript export (`.srt`/`.txt`), settings, logs, and session controls. Press **Esc** to stop an active session (or quit when idle).

Restricted streams can be configured under **Settings → Access** before starting a session. On macOS, **Firefox**, **Chrome**, and **`cookies.txt`** work without Full Disk Access; **Safari** requires granting Full Disk Access in System Settings (Kaigai checks and links directly to that pane).

## Choosing a Model

| Model | Download | Recommended use | English translation |
| --- | ---: | --- | :---: |
| Tiny | 74 MB | Quick tests | Yes |
| Base | 141 MB | Light casual use | Yes |
| Small | 465 MB | Fastest full-precision VTuber benchmark result | Yes |
| **Medium (Q5_0)** | **514 MB** | **Recommended everyday balance** | Yes |
| Medium | 1.43 GB | Full-precision Medium | Yes |
| Large v2 (Q5_0) | 1.01 GB | High accuracy, often fewer JA→EN hallucinations than v3 | Yes |
| Large v2 | 2.88 GB | Full-precision Large v2 | Yes |
| Large v3 (Q5_0) | 1.01 GB | Accuracy first at ~1/3 the memory | Yes |
| Large v3 | 2.88 GB | Full-precision accuracy first | Yes |
| Large v3 Turbo (Q5_0) | 547 MB | Ultra-fast source-language transcription | No |
| Large v3 Turbo | 1.51 GB | Full-precision source-language transcription | No |

Apple Silicon can additionally enable a Core ML encoder for Neural Engine acceleration (quantized `Q5_0` models share the base model's Core ML encoder automatically). See the [benchmark findings](docs/benchmarks/findings.md) for measurements, trade-offs, and late-2026 model candidates.

## Known Limitations

- Whisper's built-in translation target is English.
- Large v3 Turbo variants support transcription but not English translation.
- Speaker identification is not available.
- Names, slang, overlapping voices, and speech under music remain best effort.
- Streaming sites change frequently, so yt-dlp updates may be required.

## Development

Kaigai is a pure Rust workspace (`kaigai-core` + `kaigai-app` on `gpui-kit`) with `just`, `cargo-nextest`, `cargo-packager`, and `uv`-managed Python tooling for benchmarks and icon generation.

```sh
git clone https://github.com/LuMiSxh/Kaigai.git
cd Kaigai
just run
```

Run the project checks with:

```sh
just check       # Rust fmt, clippy, nextest, machete + Python ruff, actionlint, pytest
just test        # cargo nextest across the workspace
just package     # build OS installers with cargo-packager
```

## Documentation

- [Documentation index](docs/README.md)
- [Development guide](docs/development.md)
- [Benchmark workflow and findings](docs/benchmarks/README.md)
- [Release checklist](docs/maintainers/release-checklist.md)
- [Changelog](CHANGELOG.md)

## License

Kaigai is available under either the [MIT License](LICENSE-MIT) or the [Apache License 2.0](LICENSE-APACHE).
