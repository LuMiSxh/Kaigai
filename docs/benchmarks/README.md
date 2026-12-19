# Benchmarking

Kaigai has two local benchmark sets:

- VTuber clips for realistic latency, noise and hallucination checks;
- FLEURS Japanese audio with English references for chrF2++ scoring.

Generated audio and reports are ignored by Git. The VTuber manifest only stores
public URLs and timestamps. FLEURS is pinned to a dataset revision and licensed
CC-BY-4.0.

## Prepare data

```sh
# VTuber clips. Requires yt-dlp and ffmpeg.
just bench-prepare

# 24 FLEURS sentences, clean plus 15 dB and 5 dB noise variants.
uv run scripts/prepare-fleurs-corpus.py
```

Useful overrides:

```sh
KAIGAI_BENCH_REBUILD=1 just bench-prepare
KAIGAI_BENCH_CORPUS=/path/to/corpus.json just bench-prepare

uv run scripts/prepare-fleurs-corpus.py \
  --split dev --limit 100 --snr-db 20,10,5 \
  --output benchmarks/reference/generated/fleurs-dev.json
```

## Run models

```sh
just bench-corpus
```

The runner finds models in Kaigai's data directory. Limit a run with environment
variables:

```sh
KAIGAI_BENCH_MODELS=medium-q5_0,medium,large-v2-q5_0,large-v3-q5_0 \
KAIGAI_BENCH_TASKS=translate \
KAIGAI_BENCH_BACKENDS=coreml \
KAIGAI_BENCH_OUTPUT=benchmarks/results/q5-compare.json \
just bench-corpus
```

Decode modes:

| Mode        | Use                                                          |
| ----------- | ------------------------------------------------------------ |
| `streaming` | Fixed 6s windows; stresses decoder hallucinations.           |
| `pipeline`  | Runs VAD, adaptive windows, stabilization and quality gates. |
| `whole`     | Diagnostic only; not how the app runs.                       |

Use `pipeline` before making a product recommendation:

```sh
KAIGAI_BENCH_DECODE=pipeline \
KAIGAI_BENCH_MODELS=medium-q5_0 \
KAIGAI_BENCH_TASKS=translate \
KAIGAI_BENCH_BACKENDS=coreml \
just bench-corpus
```

The pipeline report includes finalization reasons, speech time, decoded text,
quality decisions and emitted text. Window size, overlap, VAD sensitivity and
silence timing can be overridden with the corresponding `KAIGAI_BENCH_*`
variables in `crates/kaigai-core/examples/bench_corpus.rs`.

## Custom models

```sh
KAIGAI_BENCH_MODEL_PATH=/path/to/ggml-model.bin \
KAIGAI_BENCH_MODEL_ID=my-model \
KAIGAI_BENCH_MODELS=my-model \
KAIGAI_BENCH_TASKS=translate \
KAIGAI_BENCH_BACKENDS=metal \
KAIGAI_BENCH_LANGUAGE=ja \
just bench-corpus
```

Set `KAIGAI_BENCH_MODEL_SUPPORTS_TRANSLATE=false` for ASR-only models.

For repeated timing of one model, run Criterion directly:

```sh
cargo bench -p kaigai-core --features benchmark --bench translation_corpus
```

## Score and compare

Run a model on the reference set and score chrF2++:

```sh
KAIGAI_BENCH_CORPUS=benchmarks/reference/generated/fleurs-ja-en.json \
KAIGAI_BENCH_DECODE=pipeline \
KAIGAI_BENCH_MODELS=medium-q5_0 \
KAIGAI_BENCH_TASKS=translate \
KAIGAI_BENCH_BACKENDS=coreml \
KAIGAI_BENCH_OUTPUT=benchmarks/results/fleurs-medium-q5.json \
just bench-corpus

uv run --with sacrebleu scripts/score-benchmark-report.py \
  --input benchmarks/results/fleurs-medium-q5.json \
  --output benchmarks/results/fleurs-medium-q5-scores.json
```

Compare aligned model reports with:

```sh
uv run scripts/compare-benchmark-reports.py \
  --baseline benchmarks/results/medium.json \
  --candidate benchmarks/results/candidate.json \
  --output benchmarks/results/comparison.json
```

## Fine-tuning probe

Prepare separate FLEURS splits and run `scripts/fine-tune-whisper.py` with
`uv run --with torch --with transformers --with peft --with soundfile`.

A candidate only moves forward if it improves clean and noisy reference scores,
does not add empty or hallucinated captions, stays real-time, and looks better
on the VTuber clips. Ship it as an optional model first.

The ASR-to-MT and local-LLM scripts remain under `scripts/` for experiments.
See [current findings](findings.md) for measurements and late-2026 candidates.
