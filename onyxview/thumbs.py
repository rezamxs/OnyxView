"""Lazy thumbnail loading for the file list (section E2) — Qt code.

Thumbnails (48px) are built on a background thread pool (max 2 threads)
with QImageReader, so decoding never runs on the UI thread and never
affects playback smoothness. The main window owns the cache and only
queues rows that are actually visible (plus a few neighbours).

Threading rule: the worker emits a QImage, and the GUI thread converts
it to a QPixmap/QIcon (in _on_thumb_loaded). QPixmap is a GUI-thread-only
class — creating it inside run() was undefined behaviour (P1-3).

Video/audio items get no thumbnail — extracting a video frame would
need a decoder run per file — they keep their kind icon.
"""
from __future__ import annotations

import logging

from PySide6.QtCore import QObject, QRunnable, Qt, Signal
from PySide6.QtGui import QImage, QImageReader

log = logging.getLogger("onyxview")

THUMB_PX = 48


class ThumbSignals(QObject):
    """Emitted on the UI thread when a thumbnail is ready."""

    loaded = Signal(str, QImage)  # path, image (converted to QIcon on the GUI thread)
    failed = Signal(str)          # path that could not be decoded (not retried)


class ThumbTask(QRunnable):
    """Read one image at 48px in a worker thread."""

    def __init__(self, path: str, signals: ThumbSignals):
        super().__init__()
        self.path = path
        self.signals = signals
        self.setAutoDelete(True)

    def run(self):
        try:
            reader = QImageReader(self.path)
            # Same as the main view: portrait phone photos must not show
            # a sideways thumbnail next to an upright photo.
            reader.setAutoTransform(True)
            size = reader.size()
            # Some formats cannot report a size before decoding: a null
            # scaledSize would make read() fail or return the full image.
            if size.isValid() and size.width() > 0 and size.height() > 0:
                reader.setScaledSize(size.scaled(
                    THUMB_PX, THUMB_PX, Qt.AspectRatioMode.KeepAspectRatio))
            img = reader.read()
            if img.isNull():
                log.debug("no thumbnail for %s: %s", self.path, reader.errorString())
                self.signals.failed.emit(self.path)
                return
            self.signals.loaded.emit(self.path, img)
        except Exception:
            log.debug("thumbnail task failed for %s", self.path, exc_info=True)
            try:
                self.signals.failed.emit(self.path)
            except Exception:
                pass   # signals object already gone (app shutting down)
