"""Merge near-simultaneous launches into ONE playlist — PURE PYTHON, no Qt.

Explorer's "Open with" on several selected files starts one OnyxView
process PER FILE, all at the same moment. The first becomes the running
instance; every sibling forwards its single path over the local socket.
Before this module each forwarded path called open_paths() on its own,
which REPLACES the playlist (and a single path expands to its whole
folder) — so selecting 5 files showed one folder (the last sibling's),
not the 5 files the user picked.

LaunchBatcher collects every launch that arrives within `window_s` of
the previous one and hands back the merged list, so the playlist is
exactly the selection. A launch that comes later (the user opens another
file a while afterwards) starts a fresh batch, as before.
"""
from __future__ import annotations


class LaunchBatcher:
    def __init__(self, window_s: float = 1.5) -> None:
        self.window = max(0.1, float(window_s))
        self._paths: list[str] = []
        self._last: float | None = None

    def start(self, paths, now: float) -> None:
        """Record the running instance's own launch (its argv)."""
        self._paths = [str(p) for p in (paths or []) if str(p).strip()]
        self._last = now

    def add(self, paths, now: float):
        """A forwarded launch. Returns the list to open, or None when the
        launch carried no paths (it only asks to raise the window)."""
        new = [str(p) for p in (paths or []) if str(p).strip()]
        if not new:
            return None
        if self._last is not None and now - self._last <= self.window:
            merged = list(self._paths)
        else:
            merged = []
        seen = set(merged)
        for p in new:
            if p not in seen:
                seen.add(p)
                merged.append(p)
        self._paths = merged
        self._last = now
        return list(merged)
