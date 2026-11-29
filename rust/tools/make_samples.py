"""Sample media for the CI self-test of the built Rust app (selftest.rs):
one file per image format and a spread of video/audio codecs, plus broken
files that must FAIL cleanly.

    pip install pillow pillow-heif imageio-ffmpeg
    python rust/tools/make_samples.py <out_dir>
"""
import random
import subprocess
import sys
from pathlib import Path

import imageio_ffmpeg
import pillow_heif
from PIL import Image, ImageDraw


def main(out: Path) -> None:
    out.mkdir(parents=True, exist_ok=True)
    base = Image.new("RGB", (96, 64), (30, 90, 160))
    ImageDraw.Draw(base).ellipse((20, 10, 76, 54), fill=(240, 200, 40))
    for ext in ("jpg", "png", "bmp", "tiff", "webp", "avif"):
        base.save(out / f"sample.{ext}")
    base.save(out / "sample.ico", sizes=[(48, 48)])
    frames = [base.rotate(a) for a in (0, 90, 180)]
    frames[0].save(out / "sample.gif", save_all=True, append_images=frames[1:], duration=80)
    pillow_heif.register_heif_opener()
    base.save(out / "sample.heic")
    (out / "sample.svg").write_text(
        '<svg xmlns="http://www.w3.org/2000/svg" width="96" height="64">'
        '<rect width="96" height="64" fill="#1e5aa0"/><circle cx="48" cy="32" r="22" fill="#f0c828"/></svg>',
        encoding="utf-8")
    base.save(out / "عکس ۲.png")  # a Persian file name
    ff = imageio_ffmpeg.get_ffmpeg_exe()
    v = ["-f", "lavfi", "-i", "testsrc=duration=2:size=320x240:rate=25"]
    a = ["-f", "lavfi", "-i", "sine=duration=2"]
    jobs = {
        "clip.mp4": v + a + ["-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "aac"],
        "clip.webm": v + a + ["-c:v", "libvpx-vp9", "-c:a", "libopus"],
        "clip.mkv": v + a + ["-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "libmp3lame"],
        "clip.avi": v + a + ["-c:v", "mpeg4", "-c:a", "libmp3lame"],
        "tone.mp3": a, "tone.wav": a, "tone.flac": a, "tone.ogg": a + ["-c:a", "libvorbis"],
        "tone.opus": a, "tone.m4a": a + ["-c:a", "aac"],
    }
    for name, args in jobs.items():
        subprocess.run([ff, "-loglevel", "error", "-y", *args, "-shortest", str(out / name)], check=True)
    rnd = random.Random(1)
    (out / "broken.mp4").write_bytes(bytes(rnd.randrange(256) for _ in range(20000)))
    (out / "broken.jpg").write_bytes(b"not an image")
    for p in sorted(out.iterdir()):
        print(f"{p.name:16} {p.stat().st_size:8} bytes")


if __name__ == "__main__":
    main(Path(sys.argv[1] if len(sys.argv) > 1 else "selftest-media"))
