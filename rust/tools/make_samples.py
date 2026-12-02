"""Sample media for the CI self-test of the built Rust app (selftest.rs):
one file per image format and a spread of video/audio codecs and containers
(incl. ts, wmv, rmvb, HEVC 10-bit, AV1, a 4K clip, an mkv with two audio
tracks and embedded SRT + ASS subtitles, a Windows-1256 .srt sidecar), plus
broken files that must FAIL cleanly. Formats this ffmpeg cannot encode are
listed in SKIPPED.txt instead of failing the run.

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

    # Optional formats: an encoder this ffmpeg build lacks -> SKIPPED.txt
    srt = "1\n00:00:00,000 --> 00:00:02,000\n{}\n"
    (out / "embedded.srt").write_text(srt.format("embedded SRT"), encoding="utf-8")
    (out / "embedded.ass").write_text(
        "[Script Info]\nScriptType: v4.00+\n\n[V4+ Styles]\n"
        "Format: Name, Fontname, Fontsize, PrimaryColour, Alignment\nStyle: Default,Arial,20,&H00FFFFFF,2\n\n"
        "[Events]\nFormat: Layer, Start, End, Style, Text\nDialogue: 0,0:00:00.00,0:00:02.00,Default,embedded ASS\n",
        encoding="utf-8")
    a2 = ["-f", "lavfi", "-i", "sine=frequency=880:duration=2"]
    v4k = ["-f", "lavfi", "-i", "testsrc2=duration=1:size=3840x2160:rate=25"]
    optional = {
        # H.264 + MP2 in TS, once alone and once with a sidecar subtitle
        # (clip-sub.srt); clip.srt belongs to the 2 s clips
        "clip-h264.ts": [["-f", "lavfi", "-i", "testsrc=duration=5:size=320x240:rate=25", "-f", "lavfi", "-i", "sine=duration=5"] + ["-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "mp2"]],
        "clip-sub.ts": [["-f", "lavfi", "-i", "testsrc=duration=5:size=320x240:rate=25", "-f", "lavfi", "-i", "sine=duration=5"] + ["-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "mp2"]],
        "clip-mpeg2.ts": [["-f", "lavfi", "-i", "testsrc=duration=5:size=320x240:rate=25", "-f", "lavfi", "-i", "sine=duration=5"] + ["-c:v", "mpeg2video", "-c:a", "mp2"]],
        "clip.wmv": [v + a + ["-c:v", "wmv2", "-c:a", "wmav2"]],
        "clip.rmvb": [v + a + ["-c:v", "rv20", "-c:a", "ac3", "-f", "rm"]],
        "clip-hevc10.mkv": [v + ["-c:v", "libx265", "-pix_fmt", "yuv420p10le", "-x265-params", "log-level=error"]],
        "clip-av1.mkv": [v + ["-c:v", enc, *extra] for enc, extra in (
            ("libsvtav1", ["-preset", "12"]), ("libaom-av1", ["-cpu-used", "8"]), ("librav1e", ["-speed", "10"]))],
        "clip-4k.mp4": [v4k + ["-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p"]],
        # real-time playback checks (self-test check_realtime): film-like
        # 1080p24 and 4K30 H.264 with grain (a real decode load) and sound
        "perf-1080p24.mp4": [["-f", "lavfi", "-i", "testsrc2=duration=12:size=1920x1080:rate=24,noise=alls=12:allf=t",
                              "-f", "lavfi", "-i", "sine=duration=12"]
                             + ["-c:v", "libx264", "-preset", "veryfast", "-b:v", "8M", "-pix_fmt", "yuv420p", "-c:a", "aac"]],
        "perf-2160p30.mp4": [["-f", "lavfi", "-i", "testsrc2=duration=8:size=3840x2160:rate=30,noise=alls=8:allf=t",
                              "-f", "lavfi", "-i", "sine=duration=8"]
                             + ["-c:v", "libx264", "-preset", "ultrafast", "-b:v", "25M", "-pix_fmt", "yuv420p", "-c:a", "aac"]],
        "tracks.mkv": [v + a + a2 + ["-i", str(out / "embedded.srt"), "-i", str(out / "embedded.ass"),
                                     "-map", "0:v", "-map", "1:a", "-map", "2:a", "-map", "3", "-map", "4",
                                     "-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "aac", "-c:s:0", "srt", "-c:s:1", "ass"]],
    }
    skipped = []
    for name, attempts in optional.items():
        errors = []
        for args in attempts:
            r = subprocess.run([ff, "-loglevel", "error", "-y", *args, "-shortest", str(out / name)],
                               capture_output=True, text=True)
            if r.returncode == 0:
                break
            errors.append(r.stderr.strip().splitlines()[-1:] or [f"exit {r.returncode}"])
            (out / name).unlink(missing_ok=True)
        else:
            skipped.append(f"{name}: {' | '.join(e[0] for e in errors)}")
    for f in ("embedded.srt", "embedded.ass"):
        (out / f).unlink()
    if skipped:
        (out / "SKIPPED.txt").write_text("\n".join(skipped) + "\n", encoding="utf-8")
    # a Persian sidecar for clip.mp4 in Windows-1256 (no BOM, not UTF-8;
    # Arabic yeh: Windows-1256 has no Persian yeh)
    (out / "clip.srt").write_bytes(srt.format("سلام دنيا").encode("cp1256"))
    (out / "clip-sub.srt").write_text(srt.format("TS sidecar"), encoding="utf-8")
    rnd = random.Random(1)
    (out / "broken.mp4").write_bytes(bytes(rnd.randrange(256) for _ in range(20000)))
    (out / "broken.jpg").write_bytes(b"not an image")
    for p in sorted(out.iterdir()):
        print(f"{p.name:20} {p.stat().st_size:9} bytes")


if __name__ == "__main__":
    main(Path(sys.argv[1] if len(sys.argv) > 1 else "selftest-media"))
