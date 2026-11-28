"""What to do when a file cannot be played — PURE PYTHON, no Qt.

Two small pieces the main window uses so a broken file never leaves a
black screen and never starts a retry loop:

* ``AttemptGate`` numbers every play attempt. A failure is handled once
  per attempt, however many error signals the engine fires for it
  (libVLC's 250 ms poll, Qt's errorOccurred). The old guard was "has this
  INDEX failed before?", so a file that failed a second time (the user
  went back to it, or loop replayed it) was ignored and libVLC stayed on
  a black surface.
* ``next_unfailed`` picks the file to skip to: the next index after the
  current one that has not failed yet, wrapping around. ``None`` means
  every file failed, so the caller stops instead of cycling.
"""
from __future__ import annotations

from typing import Iterable, Optional


def next_unfailed(index: int, n: int, failed: Iterable[int]) -> Optional[int]:
    """Next index after ``index`` (wrapping) that is not in ``failed``.

    Returns None when the list is empty or every file has failed. The
    current index itself is only returned when it is the one file left
    that has not failed (it is never returned when it has failed)."""
    if n <= 0:
        return None
    bad = set(failed)
    start = index if 0 <= index < n else -1
    for step in range(1, n + 1):
        cand = (start + step) % n
        if cand not in bad:
            return cand
    return None


class AttemptGate:
    """Counts play attempts; lets each attempt's failure through once."""

    def __init__(self) -> None:
        self.seq = 0
        self._handled = -1

    def begin(self) -> int:
        """A new file (or the same file again) starts playing."""
        self.seq += 1
        return self.seq

    def claim_failure(self) -> bool:
        """True the first time the CURRENT attempt reports a failure,
        False for every repeat of it (duplicate engine signals)."""
        if self._handled == self.seq:
            return False
        self._handled = self.seq
        return True

    def is_current(self, seq: int) -> bool:
        """Has nothing new started since attempt ``seq``?"""
        return seq == self.seq
