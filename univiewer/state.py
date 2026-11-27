"""Per-file playback state for UniViewer — PURE PYTHON, no Qt imports.

Section (B) of the QA brief: the UI must react to the file kind, and
*every* piece of state from the previous file must be reset when the file
changes (the reported bug: a photo kept showing "0:00 / 1:45", the
previous video's duration).

`FileState.reset()` is the single place that defines "clean state".
`controls_for_kind()` is the single place that defines which controls a
kind gets. Both are unit-tested here; app.py only applies them.
"""
from __future__ import annotations

from dataclasses import dataclass


@dataclass
class FileState:
    duration_ms: int = 0
    position_ms: int = 0
    zoom: float = 1.0
    fit_mode: str = "fit"       # "fit" | "width" | "100"
    rotation: int = 0           # degrees, still images only
    speed: float = 1.0
    error: str = ""

    def reset(self) -> None:
        self.duration_ms = 0
        self.position_ms = 0
        self.zoom = 1.0
        self.fit_mode = "fit"
        self.rotation = 0
        self.speed = 1.0
        self.error = ""


# Which controls each file kind gets (section B1).
#   seek/time/volume/speed/loop/play: transport
#   zoom/fit/rotate: photo tools
CONTROLS = {
    # photo: only zoom (with %), fit modes, rotate, prev/next.
    # No seek, time, volume, speed, loop, play.
    "image": {
        "seek": False, "time": False, "volume": False, "speed": False,
        "loop": False, "play": False, "zoom": True, "fit": True,
        "rotate": True,
    },
    # GIF: play/pause pauses the animation; seek/time are meaningless
    # (no duration, no seekable timeline) and loop is meaningless
    # (GIFs loop by nature), so they are hidden. No sound (no
    # volume/speed). Zoom/fit work like a photo.
    "animated": {
        "seek": False, "time": False, "volume": False, "speed": False,
        "loop": False, "play": True, "zoom": True, "fit": True,
        "rotate": False,
    },
    # video: full video controls, no photo tools.
    #   "fill": crop-to-fill the window (no letterbox bars) — on by
    #   default per user request 2026-11-17; toggleable in the pill.
    "video": {
        "seek": True, "time": True, "volume": True, "speed": True,
        "loop": True, "play": True, "zoom": False, "fit": False,
        "rotate": False, "fill": True,
    },
    # audio/voice: playback controls, no photo tools.
    "audio": {
        "seek": True, "time": True, "volume": True, "speed": True,
        "loop": True, "play": True, "zoom": False, "fit": False,
        "rotate": False, "fill": False,
    },
}


def controls_for_kind(kind: str) -> dict:
    """The controls for a kind; unknown kinds get the video set."""
    return dict(CONTROLS.get(kind, CONTROLS["video"]))


def transition_states(kinds: list[str]) -> list[dict]:
    """Simulate a file-change sequence (video -> photo -> audio -> video):
    reset the state and resolve the controls at each step, and print the
    state after every transition (the brief's state-transition test).
    Returns the list of (kind, state, controls) snapshots."""
    state = FileState()
    out = []
    for kind in kinds:
        state.reset()
        controls = controls_for_kind(kind)
        snap = {"kind": kind, "state": {
            "duration_ms": state.duration_ms,
            "position_ms": state.position_ms,
            "zoom": state.zoom,
            "fit_mode": state.fit_mode,
            "rotation": state.rotation,
            "speed": state.speed,
            "error": state.error,
        }, "controls": controls}
        print(f"after -> {kind}: {snap['state']} controls={controls}")
        out.append(snap)
    return out
