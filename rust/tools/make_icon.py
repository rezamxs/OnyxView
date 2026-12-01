"""Render the app icon from its SVG sources into rust/assets.

    pip install resvg-py pillow
    python rust/tools/make_icon.py

icon.svg is the full mark (48 px and up); icon-small.svg is the same mark
simplified for 16-32 px (no glow or facets, bigger play gem) so it stays
crisp in the taskbar and Explorer's small views. Writes icon.png (256 px,
the window icon) and icon.ico (16, 24, 32, 48, 64, 128, 256; the exe's icon,
build.rs fails without it).
"""

import io
from pathlib import Path

import resvg_py
from PIL import Image

ASSETS = Path(__file__).resolve().parents[1] / "assets"
SIZES = [16, 24, 32, 48, 64, 128, 256]


def render(svg: str, px: int) -> Image.Image:
    data = resvg_py.svg_to_bytes(svg_string=svg, width=px, height=px)
    return Image.open(io.BytesIO(bytes(data))).convert("RGBA")


def main() -> None:
    big = (ASSETS / "icon.svg").read_text(encoding="utf-8")
    small = (ASSETS / "icon-small.svg").read_text(encoding="utf-8")
    frames = [render(small if px <= 32 else big, px) for px in SIZES]
    frames[-1].save(ASSETS / "icon.png", optimize=True)
    # each size is its own rendering, not a downscale of the 256 px one
    frames[-1].save(
        ASSETS / "icon.ico",
        sizes=[(px, px) for px in SIZES],
        append_images=frames[:-1],
    )
    ico = Image.open(ASSETS / "icon.ico")
    got = sorted(s[0] for s in ico.info["sizes"])
    assert got == SIZES, got
    print("icon.png + icon.ico:", got)


if __name__ == "__main__":
    main()
