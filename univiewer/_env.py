"""Environment overrides that must be applied BEFORE any Qt import.

Kept in its own module (no Qt imports) so both entry points — run.py
and `python -m univiewer` (__main__.py) — apply the same overrides.
"""
from __future__ import annotations

import os


def apply_media_backend_override() -> None:
    """Honour UNIVIEWER_MEDIA_BACKEND (\"windows\" or \"ffmpeg\").

    Qt reads QT_MEDIA_BACKEND when it picks its multimedia backend, so
    this must run before PySide6 is imported. Used for the stutter A/B
    test: `set UNIVIEWER_MEDIA_BACKEND=windows` then run the app.
    """
    backend = os.environ.get("UNIVIEWER_MEDIA_BACKEND", "").strip().lower()
    if backend in ("ffmpeg", "windows"):
        os.environ["QT_MEDIA_BACKEND"] = backend


def choose_video_engine(has_vlc: bool, env_value) -> str:
    """The video engine for the current machine: "vlc" or "qt".

    Measured 2026-11-17 on Intel HD Graphics 3000 (2015 driver): BOTH Qt
    backends block the GUI thread 400-600ms at a time while playing
    1080p H.264 (heartbeat.csv), and QVideoSink frames arrive in bursts
    every ~450ms (frames.csv) — the reported stutter. libVLC renders in
    its own thread via set_hwnd and bypasses Qt's video paint entirely,
    so VLC is the DEFAULT engine whenever python-vlc is importable.
    UNIVIEWER_VIDEO_ENGINE=qt forces the old Qt engine; =vlc forces VLC
    (play time falls back to Qt if libvlc errors on that file).
    """
    value = str(env_value or "").strip().lower()
    if value in ("qt", "vlc"):
        return value
    return "vlc" if has_vlc else "qt"
