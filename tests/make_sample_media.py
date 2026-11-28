"""Write one small sample file per image format OnyxView supports, for the
frozen-app self-test in CI (onyxview/selftest.py).

    python tests/make_sample_media.py <out_dir>

Fails loudly if a format cannot be written, so a missing encoder is
noticed instead of silently testing fewer formats."""
import sys
from pathlib import Path

from PIL import Image, ImageDraw


def main(out: Path) -> None:
    out.mkdir(parents=True, exist_ok=True)
    base = Image.new("RGB", (96, 64), (30, 90, 160))
    ImageDraw.Draw(base).ellipse((20, 10, 76, 54), fill=(240, 200, 40))
    for ext, kw in (("jpg", {}), ("png", {}), ("bmp", {}), ("tiff", {}),
                    ("webp", {}), ("ico", {"sizes": [(48, 48)]})):
        base.save(out / f"sample.{ext}", **kw)
    frames = [base.rotate(a) for a in (0, 90, 180)]
    frames[0].save(out / "sample.gif", save_all=True, append_images=frames[1:], duration=80)
    base.save(out / "sample.avif")          # Pillow's own AVIF support
    import pillow_heif
    pillow_heif.register_heif_opener()
    base.save(out / "sample.heic")
    (out / "sample.svg").write_text(
        '<svg xmlns="http://www.w3.org/2000/svg" width="96" height="64">'
        '<rect width="96" height="64" fill="#1e5aa0"/>'
        '<circle cx="48" cy="32" r="22" fill="#f0c828"/></svg>', encoding="utf-8")
    for p in sorted(out.iterdir()):
        print(f"{p.name:14} {p.stat().st_size:7} bytes")


if __name__ == "__main__":
    main(Path(sys.argv[1] if len(sys.argv) > 1 else "selftest-media"))
