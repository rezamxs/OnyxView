"""Click classifier for the libVLC video surface — PURE PYTHON, no Qt.

libvlc's child window swallows Qt mouse events, so the app polls the
cursor and the physical button state instead. This class turns those
polled samples into 'single' / 'double' click events.

Why a separate class: the old code counted clicks with the
GetAsyncKeyState "pressed since last call" bit (shared with every other
process that calls GetAsyncKeyState) sampled every 250 ms, so a fast
double-click was seen as ONE click. Here a click is a button EDGE
(up -> down) between two samples, which a 50 ms poll can't miss.
"""
from __future__ import annotations


class ClickDetector:
    def __init__(self, interval_s: float = 0.5) -> None:
        self.interval = max(0.1, float(interval_s))
        self._was_down = False
        self._pending = False
        self._t_first = 0.0

    def reset(self) -> None:
        """Forget a pending single click (file changed / media stopped)."""
        self._pending = False

    def feed(self, now: float, down: bool, hovering: bool, active: bool):
        """One poll sample -> 'single', 'double' or None.

        * A click is a press EDGE seen while the cursor is over the video
          (not over the control pill) and the window is active.
        * 'single' is reported only after the double-click interval passed
          without a second press (it may arrive in a later sample).
        * 'double' is reported at once on the second press and cancels the
          pending single.
        * A press made elsewhere (toolbar, pill, other window) is ignored,
          and a button that is merely HELD never repeats.
        """
        event = None
        if self._pending and now - self._t_first > self.interval:
            self._pending = False
            event = "single"
        pressed = bool(down) and not self._was_down
        self._was_down = bool(down)
        if pressed and hovering and active:
            if self._pending:
                self._pending = False
                event = "double"
            else:
                self._pending = True
                self._t_first = now
        return event


class ButtonClick:
    """One FULL press+release of a button that STARTED over the target.

    Used for the right button on the libVLC surface (its child window
    swallows Qt's context-menu events): Windows opens context menus on
    button RELEASE, so this fires on the release edge — but only if the
    press began over the video and the window was active.
    """

    def __init__(self) -> None:
        self._was_down = False
        self._armed = False

    def feed(self, down: bool, hovering: bool, active: bool) -> bool:
        fired = False
        if down and not self._was_down:                 # press edge
            self._armed = bool(hovering and active)
        elif not down and self._was_down:               # release edge
            fired = self._armed and bool(hovering) and bool(active)
            self._armed = False
        self._was_down = bool(down)
        return fired
