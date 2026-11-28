"""Diagnostic logging — PURE PYTHON, no Qt.

The app has >100 `except Exception: pass` blocks, so real bugs vanish
silently (e.g. the shadowed _checker_pixmap TypeError that was only found
by accident). This module gives them somewhere to go:

  * rotating log file: %LOCALAPPDATA%\\OnyxView\\onyxview.log
  * sys.excepthook / threading.excepthook -> log (PySide6 routes uncaught
    slot exceptions through sys.excepthook, and a windowed .exe has no
    console to show them)
  * ONYXVIEW_LOG=debug  -> verbose
"""
from __future__ import annotations

import logging
import logging.handlers
import os
import sys
import threading
from pathlib import Path

LOG_NAME = "onyxview"


def log_path() -> Path:
    base = os.environ.get("LOCALAPPDATA") or os.path.join(
        os.path.expanduser("~"), ".local", "state")
    return Path(base) / "OnyxView" / "onyxview.log"


_IGNORED_LIMIT = 3
_ignored_counts: dict = {}


def log_ignored(limit: int = _IGNORED_LIMIT) -> None:
    """Call inside an ``except`` block whose error is deliberately ignored
    (the app keeps going), instead of a bare ``pass``.

    The error is logged at INFO with its traceback and the function/line
    it came from, at most ``limit`` times per call site per run, so a
    failure inside a 50 ms poll can't flood the log."""
    log = logging.getLogger(LOG_NAME)
    if not log.isEnabledFor(logging.INFO):
        return
    try:
        f = sys._getframe(1)
        key = (f.f_code.co_filename, f.f_lineno)
        where = f"{f.f_code.co_name}:{f.f_lineno}"
    except Exception:  # pragma: no cover - no frame support
        key, where = ("?", 0), "?"
    n = _ignored_counts.get(key, 0)
    if n >= limit:
        return
    _ignored_counts[key] = n + 1
    more = " (further errors here are not logged)" if n + 1 == limit else ""
    log.info("ignored error in %s%s", where, more, exc_info=True)


def init_logging() -> logging.Logger:
    log = logging.getLogger(LOG_NAME)
    if log.handlers:                      # already initialised
        return log
    debug = os.environ.get("ONYXVIEW_LOG", "").strip().lower() == "debug"
    log.setLevel(logging.DEBUG if debug else logging.INFO)
    try:
        p = log_path()
        p.parent.mkdir(parents=True, exist_ok=True)
        handler = logging.handlers.RotatingFileHandler(
            p, maxBytes=512_000, backupCount=2, encoding="utf-8")
        handler.setFormatter(logging.Formatter(
            "%(asctime)s %(levelname)s %(name)s: %(message)s"))
        log.addHandler(handler)
    except OSError:
        log.addHandler(logging.NullHandler())

    def _excepthook(exc_type, exc, tb):
        log.critical("Unhandled exception", exc_info=(exc_type, exc, tb))
        try:                              # stderr is None in a windowed exe
            sys.__excepthook__(exc_type, exc, tb)
        except Exception:
            pass

    def _thread_hook(args):
        log.critical("Unhandled exception in thread %s", args.thread,
                     exc_info=(args.exc_type, args.exc_value, args.exc_traceback))

    sys.excepthook = _excepthook
    threading.excepthook = _thread_hook
    return log
