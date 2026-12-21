<div align="center">

<img src="crates/kaigai-app/icons/icon.png" width="112" height="112" alt="Kaigai app icon" />

# Kaigai

**Live English subtitles for Japanese streams, generated on your own device.** Paste a YouTube link or capture desktop audio directly. Speech detection, transcription, and translation run locally in a native GPUI overlay.

[![Release](https://img.shields.io/github/v/release/LuMiSxh/Kaigai?style=flat-square&labelColor=1f1f2a&color=d99b38)](https://github.com/LuMiSxh/Kaigai/releases)
[![CI](https://img.shields.io/github/actions/workflow/status/LuMiSxh/Kaigai/ci.yml?branch=main&style=flat-square&labelColor=1f1f2a&color=d99b38&label=CI)](https://github.com/LuMiSxh/Kaigai/actions/workflows/ci.yml)
[![macOS 15+](https://img.shields.io/badge/macOS-15%2B-d99b38?style=flat-square&labelColor=1f1f2a)](https://github.com/LuMiSxh/Kaigai/releases/latest)
[![License](https://img.shields.io/badge/license-MIT%20%7C%20Apache--2.0-d99b38?style=flat-square&labelColor=1f1f2a)](#license)

**[Download](https://github.com/LuMiSxh/Kaigai/releases/latest)** · [Models](#models) · [Development](#development) · [Benchmarks](docs/benchmarks/findings.md) · [Changelog](CHANGELOG.md)

</div>

## Get started

1. Download the package for your platform from the [latest release](https://github.com/LuMiSxh/Kaigai/releases/latest) (`.dmg` on Apple Silicon macOS 15+, `-setup.exe` on Windows, `.AppImage` or `.deb` on Linux).
2. Open Kaigai and pick a speech model. **Medium (Q5_0)** (~514 MB) with Apple Core ML Neural Engine acceleration is the recommended everyday balance.
3. Let Kaigai download its verified copy of `yt-dlp`, or point it at your system installation.
4. Paste a YouTube link and press **Enter** — or click the **System Audio** icon to subtitle any playing desktop audio directly without a URL.

Drag the floating bar over your video and resize from any corner at any time. Hover while live for icon controls, and press **⌘⇧L** (`Ctrl+Shift+L`) or use the menu-bar icon to lock or unlock click-through mode.

> [!NOTE]
> Kaigai is developed and tested on macOS with Apple Silicon. Windows and Linux installers are built automatically via `cargo-packager` but have not received end-to-end testing.
>
> All audio stays on your device — only stream resolution, model downloads, and optional update checks use the network.

## Features

- Pure Rust native desktop shell built with GPUI (`gpui-kit`), with no WebView or Node.js runtime.
- Stream URL input (`yt-dlp` + bundled `ffmpeg` and `QuickJS`) or one-click desktop audio capture via macOS ScreenCaptureKit and Windows WASAPI loopback.
- Local Whisper speech recognition and translation with Silero VAD v6.2 adaptive line cutting and hallucination filtering.
- Quantized `Q5_0` GGML models that cut disk and RAM use by ~65% while sharing Apple Core ML Neural Engine encoders.
- Optional two-stage local JA→EN translation pairing Whisper transcription (including `Large v3 Turbo Q5_0`) with any local OpenAI-compatible server (`TranslateGemma`, `PLaMo-2-Translate`, `Qwen3` via Ollama or `llama-server`).
- Frameless, always-on-top overlay with spring animations, hover icon HUD, live Appearance updates, persistent window bounds, and global shortcuts (**⌘⇧L** click-through, **⌘⇧K** show bar).
- Menu-bar / system-tray quick controls for output mode, source language, click-through, always-on-top, system audio capture, and session stop.
- Live session transcript log with one-click copy and `.srt` / `.txt` export.
- Authenticated stream support via browser cookies or `cookies.txt`, with built-in macOS Safari Full Disk Access diagnostics and cookie testing.
- Built-in Kaigai and `yt-dlp` release checks, daily-rotated logs, and a debug Developer Console.

## Models

| Model | Download | Notes | English translation |
| --- | ---: | --- | :---: |
| Tiny | 74 MB | Quick tests | Yes |
| Base | 141 MB | Light casual use | Yes |
| Small | 465 MB | Fastest full-precision VTuber benchmark result | Yes |
| **Medium (Q5_0)** | **514 MB** | **Recommended default; ~65% smaller than Medium** | Yes |
| Medium | 1.43 GB | Full-precision Medium | Yes |
| Large v2 (Q5_0) | 1.01 GB | High accuracy with fewer JA→EN loops than v3 | Yes |
| Large v2 | 2.88 GB | Full-precision Large v2 | Yes |
| Large v3 (Q5_0) | 1.01 GB | Accuracy first at ~1/3 the memory | Yes |
| Large v3 | 2.88 GB | Full-precision accuracy first | Yes |
| Large v3 Turbo (Q5_0) | 547 MB | Ultra-fast ASR; translates via Local LLM (2-stage) | 2-stage only |
| Large v3 Turbo | 1.51 GB | Full-precision fast ASR; translates via Local LLM (2-stage) | 2-stage only |

See [benchmark findings](docs/benchmarks/findings.md) for measurements and model trade-offs.

## Phone & tablet companion

Watch subtitles on an iPhone or iPad in any browser. Two views are available:

- **Subtitles**: a subtitle-only view.
- **Watch**: the YouTube player, synced to the subtitles. VOD sync uses media time. Live streams show subtitles as they arrive.

To pair a device:

1. In Kaigai, open **Settings → Access → Companion** and turn it on.
2. Scan the QR code with the phone camera. Both devices must be on the same Wi-Fi network.
3. The QR code opens `https://lumisxh.github.io/Kaigai/`. The phone then connects directly to the Mac over WebRTC. No server or account is involved, and the token in the QR code authenticates the pairing.

**New pairing code** in Settings signs out paired devices.

For an app-like view, use **Add to Home Screen** from Safari's **Share** menu. iOS keeps home-screen app storage separate from Safari, so scan the QR code again after adding the app.

The QR code screen also shows a direct `http://<mac-ip>:7317` link. The desktop app serves that page itself. It is not HTTPS, so it has no offline cache or wake lock. It is also unencrypted: the pairing token travels in clear text, so anyone on the same network who can sniff the traffic can control sessions until you make a new pairing code. Prefer the QR code and the WebRTC path.

The companion uses TCP `7317` for the local web page and WebSocket, and UDP `7318` for WebRTC. macOS may ask whether Kaigai can accept incoming connections. Allow it so the phone can connect.

The PWA lives in `web/companion` (SvelteKit, pnpm). The server lives in `crates/kaigai-companion`.

- `just web-dev`: PWA dev server; proxies `/ws` to a running app.
- `just web-build`: builds the PWA that the desktop app serves.
- `just check-web`: type-checks and tests the PWA.- `cargo run -p kaigai-companion --example serve`: runs the companion server headless.

## Development

You need Rust (edition 2024), [`just`](https://github.com/casey/just), [`cargo-nextest`](https://nexte.st/), and [`uv`](https://docs.astral.sh/uv/).

```sh
git clone https://github.com/LuMiSxh/Kaigai.git
cd Kaigai
just run
```

| Command | Purpose |
| --- | --- |
| `just check` | Run Rust fmt, clippy, nextest, machete, the PWA check and tests, and Python ruff, actionlint, pytest |
| `just test` | Run workspace tests with `cargo-nextest` |
| `just run` | Build and launch the native GPUI app |
| `just web-build` | Build the companion PWA that the desktop app serves |
| `just web-dev` | Run the companion PWA dev server |
| `just check-web` | Type-check and test the companion PWA |
| `just package` | Build platform installers with `cargo-packager` |
| `just icons` | Regenerate app icons from `crates/kaigai-app/assets/` |

Run `just --list` for all commands. Additional contributor docs live in [`docs/development.md`](docs/development.md), [`docs/benchmarks/README.md`](docs/benchmarks/README.md), and [`docs/maintainers/release-checklist.md`](docs/maintainers/release-checklist.md).

## License

Kaigai is dual-licensed under the [MIT License](LICENSE-MIT) or [Apache License 2.0](LICENSE-APACHE).

Copyright © 2026 LuMiSxh.
