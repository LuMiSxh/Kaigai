"""Tests for icon generation and corpus preparation helpers."""

from pathlib import Path

import pytest
from generate_icons import IconSourceError, generate
from PIL import Image
from prepare_vtuber_corpus import add_seconds, parse_timestamp


def test_parse_and_add_timestamps() -> None:
    assert parse_timestamp("01:02:03") == 3723
    assert add_seconds("00:05:30", 45) == "00:06:15"
    assert add_seconds("00:59:50", 20) == "01:00:10"


def test_generate_icons_rejects_non_square_image(tmp_path: Path) -> None:
    bad = tmp_path / "wide.png"
    Image.new("RGBA", (1024, 512), (255, 160, 0, 255)).save(bad)
    with pytest.raises(IconSourceError, match="square"):
        generate(bad, tmp_path / "out")


def test_generate_icons_rejects_small_image(tmp_path: Path) -> None:
    small = tmp_path / "small.png"
    Image.new("RGBA", (512, 512), (255, 160, 0, 255)).save(small)
    with pytest.raises(IconSourceError, match="1024"):
        generate(small, tmp_path / "out")
