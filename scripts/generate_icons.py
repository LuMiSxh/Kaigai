"""Generate the Kaigai app icon set from one square source image."""

import argparse
import shutil
import subprocess
import tempfile
from collections.abc import Sequence
from pathlib import Path

from PIL import Image

MIN_SOURCE_SIZE = 1024
PNG_SIZES = {
    "32x32.png": 32,
    "128x128.png": 128,
    "128x128@2x.png": 256,
    "icon.png": 1024,
}
ICO_SIZES = [(size, size) for size in (16, 24, 32, 48, 64, 128, 256)]
ICNS_POINT_SIZES = (16, 32, 128, 256, 512)
DEFAULT_OUT_DIR = Path(__file__).resolve().parent.parent / "crates/kaigai-app/icons"


class IconSourceError(ValueError):
    """The source image cannot produce a sharp icon set."""


def load_source(path: Path) -> Image.Image:
    with Image.open(path) as opened:
        source = opened.convert("RGBA")
    width, height = source.size
    if width != height:
        raise IconSourceError(f"{path} must be square, got {width}x{height}")
    if width < MIN_SOURCE_SIZE:
        raise IconSourceError(
            f"{path} must be at least {MIN_SOURCE_SIZE}px, got {width}px"
        )
    return source


def scaled(source: Image.Image, size: int) -> Image.Image:
    return source.resize((size, size), Image.Resampling.LANCZOS)


def write_icns(source: Image.Image, target: Path) -> None:
    """Use iconutil for the full size set; Pillow's writer covers 32px and up."""
    if shutil.which("iconutil") is None:
        scaled(source, 1024).save(
            target, append_images=[scaled(source, s) for s in (128, 256, 512)]
        )
        return
    with tempfile.TemporaryDirectory() as tmp:
        iconset = Path(tmp) / "icon.iconset"
        iconset.mkdir()
        for size in ICNS_POINT_SIZES:
            scaled(source, size).save(iconset / f"icon_{size}x{size}.png")
            scaled(source, size * 2).save(iconset / f"icon_{size}x{size}@2x.png")
        subprocess.run(
            ["iconutil", "--convert", "icns", "--output", str(target), str(iconset)],
            check=True,
        )


def generate(source_path: Path, out_dir: Path) -> list[Path]:
    """Write the icon set into out_dir and return the files written."""
    source = load_source(source_path)
    out_dir.mkdir(parents=True, exist_ok=True)

    written = []
    for name, size in PNG_SIZES.items():
        target = out_dir / name
        scaled(source, size).save(target)
        written.append(target)

    ico = out_dir / "icon.ico"
    scaled(source, 256).save(ico, sizes=ICO_SIZES)
    written.append(ico)

    icns = out_dir / "icon.icns"
    write_icns(source, icns)
    written.append(icns)
    return written


def main(argv: Sequence[str] | None = None) -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path, help="square PNG, at least 1024px")
    parser.add_argument("--out-dir", type=Path, default=DEFAULT_OUT_DIR)
    args = parser.parse_args(argv)
    for path in generate(args.source, args.out_dir):
        print(path)


if __name__ == "__main__":
    main()
