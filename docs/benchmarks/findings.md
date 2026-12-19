# Benchmark findings

Last updated December 2026 on Apple Silicon macOS.

## Current recommendation

| Use            | Model                  | Backend | Download |
| -------------- | ---------------------- | ------- | -------: |
| Default        | **Medium (Q5_0)**      | Core ML |   514 MB |
| Full precision | Medium                 | Core ML |  1.43 GB |
| Fewer JA→EN loops | Large v2 (Q5_0)     | Core ML |  1.01 GB |
| Accuracy first | Large v3 (Q5_0) / v3   | Core ML | 1.01 / 2.88 GB |
| ASR reference  | Large v3 Turbo (Q5_0)  | Core ML |   547 MB |

Tiny and Base are fast but produce too many subtitle-like artifacts. Turbo v3
variants cannot translate to English by themselves. Quantized `Q5_0` GGML files
automatically load the matching base Core ML encoder (`ggml-<base>-encoder.mlmodelc`)
in `whisper.cpp`, preserving Apple Neural Engine acceleration while cutting
weight size and memory usage by ~65%.

On the 15-clip, 1,610-second VTuber set, Core ML beat Metal for every stock
model:

| Model          | Core ML RTF | Metal RTF |
| -------------- | ----------: | --------: |
| Tiny           |       0.015 |     0.017 |
| Base           |       0.025 |     0.029 |
| Small          |       0.045 |     0.063 |
| Medium         |       0.117 |     0.161 |
| Large v3       |       0.244 |     0.302 |
| Turbo v3 (ASR) |       0.110 |     0.215 |

## Pipeline changes

Stable translation used to decode rolling drafts and discard them. Skipping
those calls reduced one 45-second Watame clip from 21 Whisper calls to 9 and
from 24.35s to 9.30s of inference. The final text was unchanged. Live mode and
same-language transcription still use rolling hypotheses.

The reference baseline contains 24 FLEURS sentences in three variants:

| Audio | chrF2++ | Avg RTF |
| ----- | ------: | ------: |
| Clean |  36.139 |   0.211 |
| 15 dB |  36.287 |   0.224 |
| 5 dB  |  35.433 |   0.198 |

No final clip was empty and no strong artifact or repetition was found. This is
a regression set, not a general translation leaderboard.

## Experiments we are not shipping

| Experiment                | Result                                                     |
| ------------------------- | ---------------------------------------------------------- |
| Kotoba Bilingual Q5       | Real-time, but added meta text and inaccurate rewrites.    |
| Turbo ASR + OPUS-MT       | Fast enough, but amplified ASR errors.                     |
| Turbo ASR + NLLB 600M     | Fast enough, worse output, non-commercial checkpoint.      |
| Turbo ASR + Qwen 0.5B     | Too slow and too creative.                                 |
| 12-second Whisper windows | p95 rose from 1.53s to 5.85s; more loops and outro text.   |
| Medium + Large dual pass  | No reliable way to know when the correction is more right. |

The proposed correction gate accepted 278 of 308 Kotoba changes and 47 of 61
NLLB changes, including bad ones. Length, repetition and artifact checks are
safety filters; they cannot judge translation accuracy.

## Next-generation model candidates (late 2026)

Beyond `whisper.cpp`, the open local speech-translation ecosystem shifted in
2025–2026 toward Conformer/audio-encoder + LLM-decoder models and stronger
translation-specialized small LLMs. None drop directly into `whisper-rs`
without adding a second inference engine, so each needs a benchmark pass on the
FLEURS + VTuber corpus before shipping:

| Candidate | Architecture & license | Size / RAM | Why it is interesting for JA→EN | Integration cost |
| --- | --- | --- | --- | --- |
| **Qwen3-ASR (0.6B / 1.7B)** | Native audio + Qwen3 decoder (Apache-2.0) | ~1.5–2.5 GB (1.7B GGUF) | Strong Japanese/CJK recognition and native direct translation mode; beats stock Whisper on noisy/fast Asian speech | New GGUF/llama.cpp or MLX audio runtime |
| **Voxtral-Mini (3B / 4B Realtime)** | Mistral native streaming audio LLM | ~2.5–4 GB | Sub-500ms streaming latency and long context window for conversational continuity | `llama.cpp` GGUF or Rust `Burn` (`voxtral-mini-realtime-rs`) |
| **ASR + TranslateGemma (4B GGUF)** | Whisper Turbo / Qwen3-ASR → Google TranslateGemma | ~3–4 GB | Far stronger JA→EN nuance and subject-drop handling than OPUS-MT / NLLB / Qwen 0.5B | Cascaded `llama-cpp-2` / `mistral.rs` backend |
| **ASR + PLaMo-2-Translate (GGUF)** | ASR → Preferred Networks JA⇄EN specialist | ~4–8 GB | Purpose-built for Japanese cultural/colloquial nuance and long-context consistency | Cascaded `llama.cpp` (requires Mamba/SSM support) |
| **IBM Granite Speech / NVIDIA Canary-Qwen-2.5B** | Conformer + LLM hybrid | ~2.5–4 GB | Strong multilingual speech translation leaderboard scores | Non-GGML runtime / ONNX or custom inference |

### Next concrete experiments

1. Benchmark **`medium-q5_0`**, **`large-v2-q5_0`**, and **`large-v3-q5_0`** with Core ML on both the FLEURS baseline and the 15-clip VTuber set to confirm latency and chrF2++ parity against FP16.
2. Prototype **`Qwen3-ASR-1.7B`** (single-pass JA→EN) and **`Large v3 Turbo Q5_0` + `TranslateGemma-4B`** on the same corpus to see whether adding a second runtime beats Whisper Medium/Large v2 Q5_0 enough to justify the extra memory and binary size.
3. Continue evaluating a decoder-only LoRA on Whisper Medium (`scripts/fine-tune-whisper.py`) if single-engine `whisper.cpp` stays the latency/memory winner.

[Run the benchmarks](README.md) · [Documentation index](../README.md)
