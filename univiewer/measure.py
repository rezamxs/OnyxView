"""Playback measurement helpers for UniViewer — PURE PYTHON, no Qt imports.

Section (A) of the QA brief: measure first, change second. These recorders
are the part that can be tested without a GUI; the Qt wiring (QVideoSink
hookup, heartbeat timer) lives in app.py and is gated behind env vars so
it costs nothing in normal playback.

  UNIVIEWER_FRAME_LOG=<path.csv>      log every video-frame arrival time
  UNIVIEWER_HEARTBEAT_LOG=<path.csv>  log UI-thread heartbeat delays

A frame log line is: <perf_counter seconds>,<frame width>,<frame height>
The heartbeat log records the worst timer delay in each 5s window.
"""
from __future__ import annotations

import csv
import os
from pathlib import Path


def frame_log_path() -> Path | None:
    v = os.environ.get("UNIVIEWER_FRAME_LOG", "").strip()
    return Path(v) if v else None


def heartbeat_log_path() -> Path | None:
    v = os.environ.get("UNIVIEWER_HEARTBEAT_LOG", "").strip()
    return Path(v) if v else None


class FrameLog:
    """Arrival times of video frames; summarises fps and large gaps."""

    def __init__(self) -> None:
        self.times: list[float] = []

    def add(self, t: float) -> None:
        self.times.append(float(t))

    def __len__(self) -> int:
        return len(self.times)

    def summarize(self, nominal_fps: float) -> dict:
        """Raw numbers: real fps, gaps > 1.5x the nominal frame interval,
        worst gap. Returns {} when there are too few frames to judge."""
        if len(self.times) < 2 or nominal_fps <= 0:
            return {}
        ts = self.times
        span = ts[-1] - ts[0]
        nominal = 1.0 / nominal_fps
        threshold = 1.5 * nominal
        gaps = []
        for a, b in zip(ts, ts[1:]):
            d = b - a
            if d > threshold:
                gaps.append(d)
        return {
            "frames": len(ts),
            "span_s": round(span, 3),
            "fps_real": round((len(ts) - 1) / span, 2) if span > 0 else 0.0,
            "nominal_fps": nominal_fps,
            "gaps_over_1_5x": len(gaps),
            "gap_rate": round(len(gaps) / max(1, len(ts) - 1), 4),
            "worst_gap_ms": round(max((b - a) for a, b in zip(ts, ts[1:])) * 1000, 1) if len(ts) > 1 else 0.0,
            "worst_gap_frames": round(max((b - a) for a, b in zip(ts, ts[1:])) / nominal, 2) if len(ts) > 1 else 0.0,
        }

    def write_csv(self, path: Path) -> None:
        # Diagnostic-only writer: the destination comes from the operator's
        # own environment (UNIVIEWER_FRAME_LOG). Normalise it to a resolved
        # absolute path so a relative or traversal-style value cannot land
        # somewhere unexpected.
        p = Path(path).expanduser()
        if not p.is_absolute():
            p = Path.cwd() / p
        with p.resolve().open("w", newline="", encoding="utf-8") as f:
            w = csv.writer(f)
            w.writerow(["t_seconds"])
            for t in self.times:
                w.writerow([f"{t:.6f}"])


class HeartbeatLog:
    """16ms UI-thread timer: records the worst delay in each 5s window.

    If the UI thread is blocked for >50ms, the timer fires late and the
    worst delay in that window shows it. Delays are in milliseconds.
    """

    WINDOW_S = 5.0

    def __init__(self) -> None:
        self.worst_in_window_ms: float = 0.0
        self.windows: list[dict] = []

    def add(self, delay_ms: float) -> None:
        if delay_ms > self.worst_in_window_ms:
            self.worst_in_window_ms = float(delay_ms)

    def close_window(self, window_start_s: float) -> None:
        self.windows.append({
            "window_start_s": round(window_start_s, 3),
            "worst_delay_ms": round(self.worst_in_window_ms, 1),
            "blocked_over_50ms": self.worst_in_window_ms > 50.0,
        })
        self.worst_in_window_ms = 0.0

    def write_csv(self, path: Path) -> None:
        # Same operator-supplied diagnostic destination as FrameLog.write_csv:
        # normalise to a resolved absolute path before writing.
        p = Path(path).expanduser()
        if not p.is_absolute():
            p = Path.cwd() / p
        with p.resolve().open("w", newline="", encoding="utf-8") as f:
            w = csv.writer(f)
            w.writerow(["window_start_s", "worst_delay_ms", "blocked_over_50ms"])
            for row in self.windows:
                w.writerow([row["window_start_s"], row["worst_delay_ms"],
                            int(row["blocked_over_50ms"])])


def format_bytes(n: int) -> str:
    """Human file size: 2.4 MB, 800 KB, 512 B. (Used by the file list.)"""
    try:
        n = int(n)
    except (TypeError, ValueError):
        return "—"
    if n < 0:
        return "—"
    size = float(n)
    for unit in ("B", "KB", "MB", "GB"):
        if unit == "B":
            if size < 1024:
                return f"{int(size)} B"
        # compare the ROUNDED value: 1048575 B is "1.0 MB", not "1024.0 KB"
        elif round(size, 1) < 1024 or unit == "GB":
            return f"{size:.1f} {unit}"
        size /= 1024
    return f"{size:.1f} GB"


def is_tall_or_wide(w: int, h: int) -> bool:
    """The 'long photo' exception (section C2): taller than 1:2 or
    wider than 3:1 — e.g. a full web-page screenshot."""
    if w <= 0 or h <= 0:
        return False
    return h / w > 2.0 or w / h > 3.0
