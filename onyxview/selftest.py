"""Smoke self-test for the BUILT app (CI only).

`ONYXVIEW_SELFTEST=<report.json> OnyxView.exe <folder>` starts the app
normally, opens <folder>, then checks that what the frozen build ships is
enough to do its job, writes a JSON report and exits (0 = all good,
1 = something required is missing). It exists so CI can prove that
trimming Qt plugins / DLLs from the build did not break anything:

* the Qt platform plugin loaded and the window was shown;
* every image file in the folder decodes through the app's own loader
  (Qt first, Pillow fallback), and which decoder handled it;
* the Qt image plugins the app relies on are present;
* the SVG icons render (qsvgicon / QtSvg);
* Pillow has HEIF and AVIF openers (pillow-heif, Pillow's own AVIF);
* Qt Multimedia's backend loads and can decode audio.

Never used by a normal launch: without the environment variable this
module is not even imported.
"""
from __future__ import annotations

import json
import logging
import os
import traceback
from pathlib import Path

log = logging.getLogger("onyxview")

ENV = "ONYXVIEW_SELFTEST"
# Qt image plugins the app depends on (playlist.py image/animated formats
# that Qt decodes itself; HEIC/AVIF go through Pillow).
REQUIRED_QT_FORMATS = ("jpeg", "png", "bmp", "gif", "ico", "svg", "tiff", "webp")


def wanted() -> str | None:
    return os.environ.get(ENV) or None


def run(app, window, report_path: str, delay_ms: int = 2500) -> None:
    """Schedule the checks once the event loop has opened the files."""
    from PySide6.QtCore import QTimer

    def _go():
        code = 1
        report: dict = {"ok": False}
        try:
            report = collect(app, window)
            code = 0 if report["ok"] else 1
        except Exception:
            report["error"] = traceback.format_exc()
        try:
            Path(report_path).write_text(
                json.dumps(report, indent=2, ensure_ascii=False), encoding="utf-8")
        except OSError:
            log.exception("self-test report could not be written")
        app.exit(code)

    QTimer.singleShot(delay_ms, _go)


def collect(app, window) -> dict:
    from PySide6.QtGui import QGuiApplication, QImageReader

    from . import app as appmod
    from .playlist import KIND_ANIMATED, KIND_IMAGE, classify

    problems: list[str] = []
    report: dict = {
        "platform": QGuiApplication.platformName(),
        "window_visible": bool(window.isVisible()),
    }
    if not report["window_visible"]:
        problems.append("main window not visible")

    fmts = sorted({bytes(f).decode() for f in QImageReader.supportedImageFormats()})
    report["qt_image_formats"] = fmts
    missing = [f for f in REQUIRED_QT_FORMATS if f not in fmts]
    if missing:
        problems.append(f"Qt image formats missing: {missing}")

    icon = appmod._qicon("play")
    icon_ok = (not icon.isNull()) and not icon.pixmap(24, 24).isNull()
    report["svg_icon"] = icon_ok
    if not icon_ok:
        problems.append("SVG icon did not render")

    appmod._ensure_pil_plugins()
    from PIL import Image, features
    exts = Image.registered_extensions()
    report["pil_heif"] = ".heic" in exts
    report["pil_avif"] = ".avif" in exts and bool(features.check("avif"))
    for key in ("pil_heif", "pil_avif"):
        if not report[key]:
            problems.append(f"{key} unavailable")

    files: dict = {}
    for p in window.playlist:
        if classify(p) not in (KIND_IMAGE, KIND_ANIMATED):
            continue
        r = QImageReader(str(p))
        by_qt = r.canRead() and not r.read().isNull()
        pix = window._load_pixmap(p)
        ok = pix is not None and not pix.isNull()
        files[p.name] = {"ok": ok, "decoder": "qt" if by_qt else ("pillow" if ok else None)}
        if not ok:
            problems.append(f"could not decode {p.name}")
    report["files"] = files
    if not files:
        problems.append("no image files were opened")

    try:
        from PySide6.QtMultimedia import QMediaFormat
        dec = QMediaFormat().supportedFileFormats(QMediaFormat.ConversionMode.Decode)
        report["qt_multimedia_decode_formats"] = len(dec)
        if not dec:
            problems.append("Qt Multimedia backend has no decoders")
    except Exception as e:  # pragma: no cover - reported, not raised
        report["qt_multimedia_decode_formats"] = 0
        problems.append(f"Qt Multimedia failed: {e!r}")

    report["libvlc"] = appmod._load_vlc() is not None   # informational: not bundled
    report["problems"] = problems
    report["ok"] = not problems
    return report
