"""Download and normalize the local VTuber benchmark audio corpus to 16 kHz mono WAV."""

from __future__ import annotations

import json
import os
import shutil
import subprocess
from datetime import UTC, datetime
from pathlib import Path
from typing import Any


def parse_timestamp(timestamp: str) -> int:
    total = 0
    for part in timestamp.split(":"):
        total = total * 60 + int(part)
    return total


def add_seconds(timestamp: str, seconds_to_add: float) -> str:
    rounded = round(parse_timestamp(timestamp) + float(seconds_to_add))
    hours = rounded // 3600
    minutes = (rounded % 3600) // 60
    seconds = rounded % 60
    return f"{hours:02d}:{minutes:02d}:{seconds:02d}"


def resolve_ffmpeg(repo_root: Path) -> str:
    candidates: list[str | None] = [
        os.environ.get("FFMPEG"),
        shutil.which("ffmpeg"),
        str(repo_root / "crates/kaigai-core/resources/bin/ffmpeg-aarch64-apple-darwin"),
        str(
            repo_root
            / "crates/kaigai-core/resources/bin/ffmpeg-x86_64-unknown-linux-gnu"
        ),
        "ffmpeg",
    ]
    for candidate in candidates:
        if not candidate:
            continue
        if candidate == "ffmpeg":
            return candidate
        path = Path(candidate)
        if path.is_file() and os.access(path, os.X_OK):
            return str(path)
    return "ffmpeg"


def find_downloaded_source(cache_dir: Path, clip_id: str) -> Path | None:
    for entry in sorted(cache_dir.iterdir()):
        if entry.name.startswith(f"{clip_id}.") and not entry.name.endswith(".part"):
            return entry
    return None


def ensure_source(
    clip: dict[str, Any],
    *,
    cache_dir: Path,
    yt_dlp: str,
    ffmpeg: str,
) -> Path:
    clip_id = str(clip["id"])
    existing = find_downloaded_source(cache_dir, clip_id)
    if existing is not None:
        return existing

    end_ts = add_seconds(str(clip["start"]), float(clip["durationSeconds"]))
    ffmpeg_location = "ffmpeg" if ffmpeg == "ffmpeg" else str(Path(ffmpeg).parent)
    args = [
        yt_dlp,
        "--no-playlist",
        "--ffmpeg-location",
        ffmpeg_location,
        "--no-mtime",
        "--force-keyframes-at-cuts",
        "--download-sections",
        f"*{clip['start']}-{end_ts}",
        "-f",
        "bestaudio/best",
        "--paths",
        str(cache_dir),
        "-o",
        f"{clip_id}.%(ext)s",
        str(clip["url"]),
    ]
    subprocess.run(args, check=True)

    downloaded = find_downloaded_source(cache_dir, clip_id)
    if downloaded is None:
        raise RuntimeError(
            f"yt-dlp finished but no source file was found for {clip_id}"
        )
    return downloaded


def main() -> None:
    repo_root = Path(__file__).resolve().parent.parent
    corpus_path = Path(
        os.environ.get(
            "KAIGAI_BENCH_CORPUS",
            str(repo_root / "benchmarks/corpus/jp-vtuber-corpus.json"),
        )
    ).resolve()
    corpus_dir = corpus_path.parent
    cache_dir = Path(
        os.environ.get("KAIGAI_BENCH_CACHE", str(corpus_dir / "cache"))
    ).resolve()
    audio_dir = Path(
        os.environ.get("KAIGAI_BENCH_AUDIO", str(corpus_dir / "audio"))
    ).resolve()
    generated_dir = (corpus_dir / "generated").resolve()

    corpus = json.loads(corpus_path.read_text(encoding="utf-8"))
    sample_rate_hz = int(corpus.get("sampleRateHz", 16_000))

    cache_dir.mkdir(parents=True, exist_ok=True)
    audio_dir.mkdir(parents=True, exist_ok=True)
    generated_dir.mkdir(parents=True, exist_ok=True)

    yt_dlp = os.environ.get("YT_DLP", "yt-dlp")
    ffmpeg = resolve_ffmpeg(repo_root)
    rebuild = os.environ.get("KAIGAI_BENCH_REBUILD") == "1"

    for clip in corpus["clips"]:
        source = ensure_source(clip, cache_dir=cache_dir, yt_dlp=yt_dlp, ffmpeg=ffmpeg)
        destination = audio_dir / f"{clip['id']}.wav"
        if not destination.exists() or rebuild:
            subprocess.run(
                [
                    ffmpeg,
                    "-hide_banner",
                    "-loglevel",
                    "error",
                    "-y",
                    "-i",
                    str(source),
                    "-vn",
                    "-ac",
                    "1",
                    "-ar",
                    str(sample_rate_hz),
                    "-c:a",
                    "pcm_s16le",
                    str(destination),
                ],
                check=True,
            )

    generated_manifest = {
        "version": corpus["version"],
        "sampleRateHz": sample_rate_hz,
        "corpus": str(corpus_path),
        "generatedAt": datetime.now(tz=UTC).isoformat(),
        "clips": [
            {**clip, "audioPath": str(audio_dir / f"{clip['id']}.wav")}
            for clip in corpus["clips"]
        ],
    }

    manifest_path = generated_dir / "manifest.json"
    manifest_path.write_text(
        f"{json.dumps(generated_manifest, indent=4)}\n", encoding="utf-8"
    )
    print(manifest_path)


if __name__ == "__main__":
    main()
