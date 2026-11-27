"""Video "format" (frame ratio) model — PURE PYTHON, no Qt, unit-tested.

The right-click menu lets the user pick a ratio (16:9, 9:16, 4:3, 21:9, a
custom one ...) and HOW the picture meets it:

  stretch  the picture is squeezed/stretched to the ratio (distorts)
           — like VLC's  Video > Aspect Ratio
  crop     the picture is cut to the ratio, no distortion (edges lost)
           — like VLC's  Video > Crop
  canvas   a frame with that ratio is laid in the window; the video sits
           inside it using the current Fit / Fill mode (video editors'
           "canvas ratio")

In every mode the frame itself is the largest rectangle of that ratio that
fits the media area (fit_rect); libVLC does the stretching / cropping inside
it (vlc_settings), so the same geometry code serves all three modes.
"""
from __future__ import annotations

import re
from dataclasses import dataclass
from fractions import Fraction
from math import gcd

MODE_STRETCH = "stretch"
MODE_CROP = "crop"
MODE_CANVAS = "canvas"
MODES = (MODE_STRETCH, MODE_CROP, MODE_CANVAS)

MIN_RATIO = 0.1     # width / height limits for a custom ratio
MAX_RATIO = 10.0

# (label, w, h) — grouped for the menu: landscape | portrait | square | cinema.
PRESET_GROUPS = (
    (("16:9", 16, 9), ("4:3", 4, 3), ("16:10", 16, 10), ("3:2", 3, 2),
     ("5:4", 5, 4), ("21:9", 21, 9), ("2:1", 2, 1)),
    (("9:16", 9, 16), ("3:4", 3, 4), ("10:16", 10, 16), ("2:3", 2, 3),
     ("4:5", 4, 5), ("9:21", 9, 21), ("1:2", 1, 2)),
    (("1:1", 1, 1),),
    (("1.85:1", 185, 100), ("2.35:1", 235, 100), ("2.39:1", 239, 100)),
)

# Persian (U+06F0..) and Arabic-Indic (U+0660..) digits -> ASCII
_DIGITS = str.maketrans("۰۱۲۳۴۵۶۷۸۹٠١٢٣٤٥٦٧٨٩", "01234567890123456789")
_NUM = r"\d+(?:\.\d+)?"


def _reduce(fr: Fraction) -> tuple[int, int]:
    fr = fr.limit_denominator(1000)
    return fr.numerator, fr.denominator


def parse_ratio(text) -> tuple[int, int] | None:
    """'16:9' '16/9' '16x9' '16×9' '1.85' '2.35:1' '۱۶:۹' '1080x1920'
    -> reduced (w, h), or None if it is not a usable ratio."""
    try:
        s = str(text).translate(_DIGITS).strip().lower()
    except Exception:
        return None
    s = s.replace("٫", ".").replace("،", ".").replace(",", ".")  # decimal separators
    s = re.sub(r"\s+", "", s)
    m = re.fullmatch(rf"({_NUM})[:/x×÷]({_NUM})", s)
    if m:
        a, b = Fraction(m.group(1)), Fraction(m.group(2))
    elif re.fullmatch(_NUM, s):
        a, b = Fraction(s), Fraction(1)
    else:
        return None
    if a <= 0 or b <= 0:
        return None
    r = a / b
    if not (Fraction(str(MIN_RATIO)) <= r <= Fraction(str(MAX_RATIO))):
        return None
    # Small whole numbers are kept as typed ("21:9" stays 21:9, not 7:3);
    # anything else (1.85, 1080x1920, ...) is reduced.
    if a.denominator == 1 and b.denominator == 1 and max(a, b) <= 32:
        return int(a), int(b)
    w, h = _reduce(r)
    return (w, h) if w > 0 and h > 0 else None


def format_ratio(w: int, h: int) -> str:
    """Display label: '16:9', '9:16', '2.35:1' (decimal when the reduced
    integers would be unwieldy, e.g. 47:20)."""
    if w <= 0 or h <= 0:
        return ""
    if max(w, h) <= 32:                 # as given: 21:9, 16:10, 32:18 ...
        return f"{int(w)}:{int(h)}"
    g = gcd(int(w), int(h))
    a, b = int(w) // g, int(h) // g
    if max(a, b) <= 32:                 # 1080x1920 -> 9:16
        return f"{a}:{b}"
    r = w / h
    text = f"{r:.2f}".rstrip("0").rstrip(".")
    return f"{text}:1" if r >= 1 else f"1:{(1 / r):.2f}".rstrip("0").rstrip(".")


def fit_rect(cw: int, ch: int, w: int, h: int) -> tuple[int, int, int, int]:
    """Largest (x, y, width, height) with aspect w:h inside a cw x ch area,
    centred. Degenerate input -> the whole area."""
    if cw <= 0 or ch <= 0 or w <= 0 or h <= 0:
        return (0, 0, max(0, cw), max(0, ch))
    s = min(cw / w, ch / h)
    tw = min(cw, max(1, int(w * s + 0.5)))
    th = min(ch, max(1, int(h * s + 0.5)))
    return ((cw - tw) // 2, (ch - th) // 2, tw, th)


@dataclass(frozen=True)
class Aspect:
    mode: str = ""      # "" = Auto: the video's own shape
    w: int = 0
    h: int = 0

    @property
    def active(self) -> bool:
        return self.mode in MODES and self.w > 0 and self.h > 0

    @property
    def label(self) -> str:
        return format_ratio(self.w, self.h) if self.active else ""

    def same_ratio(self, w: int, h: int) -> bool:
        return self.active and w > 0 and h > 0 and self.w * h == self.h * w

    def to_setting(self) -> str:
        return f"{self.mode}|{self.w}|{self.h}" if self.active else ""

    @staticmethod
    def from_setting(value) -> "Aspect":
        try:
            mode, w, h = str(value).split("|")
            a = Aspect(mode, int(w), int(h))
            return a if a.active else AUTO
        except Exception:
            return AUTO


AUTO = Aspect()


def vlc_ratio(w: int, h: int) -> str:
    """libVLC wants integer 'N:D' (decimal ratios are NOT understood)."""
    n, d = _reduce(Fraction(int(w), int(h)))
    return f"{n}:{d}"


def vlc_settings(aspect: Aspect, fill: bool) -> tuple[str | None, str | None]:
    """(aspect_ratio, crop_geometry) to hand to libVLC; None resets it.

    stretch -> aspect ratio only   (picture reshaped to fill the frame)
    crop    -> crop geometry only  (picture cut to the frame's ratio)
    canvas  -> nothing when the video is FITTED inside the frame (libVLC
               letterboxes it); the same as crop when Fill is on
               (the video covers the frame)
    """
    if not aspect.active:
        return (None, None)
    r = vlc_ratio(aspect.w, aspect.h)
    if aspect.mode == MODE_STRETCH:
        return (r, None)
    if aspect.mode == MODE_CROP:
        return (None, r)
    return (None, r if fill else None)   # canvas
