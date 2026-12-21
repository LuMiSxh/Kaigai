set shell := ["bash", "-euo", "pipefail", "-c"]

uv := "uv run --locked"
default_formats := if os() == "macos" { "app,dmg" } else if os() == "windows" { "nsis" } else { "deb,appimage" }

# List the available commands.
default:
    @just --list

# Run the desktop app in a debug build.
[group('Development')]
run:
    cargo run -p kaigai-app

# Run the companion PWA dev server; it proxies /ws to a running desktop app.
[group('Development')]
web-dev:
    pnpm --dir web/companion dev

# Build the companion PWA that the desktop app embeds and serves.
[group('Development')]
web-build:
    pnpm --dir web/companion install --frozen-lockfile
    pnpm --dir web/companion build

# Type-check and test the companion PWA.
[group('Checks')]
check-web:
    pnpm --dir web/companion check
    pnpm --dir web/companion test

# Format Rust and Python sources.
[group('Checks')]
fmt:
    cargo fmt --all
    {{ uv }} ruff format scripts

# Run every check CI runs on the Rust workspace, the PWA and the tooling scripts.
[group('Checks')]
check: check-rust check-web check-scripts

# Check Rust formatting, lints, tests and unused dependencies.
[group('Checks')]
check-rust:
    cargo fmt --all --check
    KAIGAI_SKIP_RESOURCE_DOWNLOADS=1 cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
    KAIGAI_SKIP_RESOURCE_DOWNLOADS=1 cargo nextest run --workspace --all-features --locked
    cargo machete

# Lint and test the Python tooling and the GitHub workflows.
[group('Checks')]
check-scripts:
    {{ uv }} ruff check scripts
    {{ uv }} ruff format --check scripts
    {{ uv }} actionlint .github/workflows/*.yml
    {{ uv }} pytest -q

# Run Rust tests, optionally only those matching FILTER.
[group('Checks')]
test *filter:
    KAIGAI_SKIP_RESOURCE_DOWNLOADS=1 cargo nextest run --workspace --all-features --locked {{ filter }}

# Run everything the CI workflow runs.
[group('Checks')]
ci: check

# Build installers with cargo-packager; defaults to the formats of this OS.
[group('Packaging')]
package formats=default_formats:
    cargo packager --release -p kaigai-app --formats {{ formats }}

# Generate the app icon set from a square PNG of at least 1024px.
[group('Packaging')]
icon source out_dir="crates/kaigai-app/icons":
    {{ uv }} scripts/generate_icons.py {{ quote(source) }} --out-dir {{ quote(out_dir) }}

# Prepare the local VTuber benchmark audio corpus.
[group('Benchmarks')]
bench-prepare:
    {{ uv }} scripts/prepare_vtuber_corpus.py

# Run the corpus benchmark matrix in release mode.
[group('Benchmarks')]
bench-corpus:
    cargo run --release -p kaigai-core --features benchmark --example bench_corpus
