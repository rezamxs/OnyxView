"""Thumbnail bookkeeping for the playlist sidebar — PURE PYTHON, no Qt.

The window used to find the row of every finished thumbnail by scanning
the WHOLE list (``for row in range(count())``) and set each icon right
away. In a folder of a few thousand photos that is O(rows) per thumbnail,
O(rows x thumbnails) overall, plus one repaint per icon while scrolling.

``ThumbBook`` keeps what the window needs to avoid that:

* ``row_of``: path -> row, filled while the rows are built, so a finished
  thumbnail finds its row in O(1);
* an LRU cache of finished icons (re-opening the folder reuses them);
* ``queued`` / ``failed`` sets, so a file is decoded at most once and a
  file that cannot be decoded is not retried on every scroll;
* ``pending``: icons that finished since the last UI update, handed out in
  one batch by ``take_pending`` (the window applies them on a short timer
  instead of once per icon).

Icons are opaque here (QIcon in the app, any object in tests).
"""
from __future__ import annotations

from collections import OrderedDict
from typing import Any, Iterable, Optional


class ThumbBook:
    def __init__(self, cache_max: int = 600) -> None:
        self.cache_max = max(1, int(cache_max))
        self.cache: "OrderedDict[str, Any]" = OrderedDict()
        self.row_of: dict[str, int] = {}
        self.queued: set[str] = set()
        self.failed: set[str] = set()
        self.pending: "OrderedDict[str, Any]" = OrderedDict()

    # --- rows ---------------------------------------------------------
    def reset_rows(self) -> None:
        """The list is being rebuilt: old rows are gone. Results still in
        flight are kept in the cache when they arrive."""
        self.row_of.clear()
        self.pending.clear()

    def add_row(self, path: str, row: int) -> None:
        self.row_of[path] = row

    # --- cache --------------------------------------------------------
    def get(self, path: str) -> Optional[Any]:
        icon = self.cache.get(path)
        if icon is not None:
            self.cache.move_to_end(path)
        return icon

    def _put(self, path: str, icon: Any) -> None:
        self.cache[path] = icon
        self.cache.move_to_end(path)
        while len(self.cache) > self.cache_max:
            self.cache.popitem(last=False)

    # --- work ---------------------------------------------------------
    def to_queue(self, paths: Iterable[str]) -> list[str]:
        """The paths (in order) that still need a decode, marked queued."""
        out = []
        for p in paths:
            if p in self.cache or p in self.queued or p in self.failed:
                continue
            self.queued.add(p)
            out.append(p)
        return out

    def forget_queued(self) -> None:
        """The worker queue was cleared (stale off-screen work dropped):
        those paths may be queued again when they come into view."""
        self.queued.clear()

    def loaded(self, path: str, icon: Any) -> None:
        self.queued.discard(path)
        self._put(path, icon)
        if path in self.row_of:
            self.pending[path] = icon

    def load_failed(self, path: str) -> None:
        self.queued.discard(path)
        self.failed.add(path)

    def take_pending(self) -> list[tuple[int, str, Any]]:
        """(row, path, icon) for every icon finished since the last call."""
        out = []
        for path, icon in self.pending.items():
            row = self.row_of.get(path)
            if row is not None:
                out.append((row, path, icon))
        self.pending.clear()
        return out
