"""OnyxView — a simple, robust Windows media viewer (PySide6 QWidget).

Design decisions (learned from the old GlassViewer):
  * Plain QMainWindow with the native window frame — no QML, no frameless
    window, no aspect-ratio lock, no native event filters. Free resize.
  * ONE playlist for mixed selections: images, GIFs, video and audio live
    in the same list and Next/Prev walks through all of them.
  * Nothing the user opens can crash the app: every open path is wrapped
    in try/except. A corrupt file shows a friendly toast and auto-advances
    to the next file. Unsupported files are skipped silently (count in toast).
  * Single instance: a second launch forwards its files to the running
    instance instead of opening a second window.
"""
from __future__ import annotations

import json
import logging
import os
import sys
import time
from pathlib import Path

from PySide6.QtCore import (
    QEasingCurve, QEvent, QPoint, QPropertyAnimation, QSettings, QSize, Qt,
    QThreadPool, QTimer, QUrl,
)
from PySide6.QtNetwork import QLocalServer, QLocalSocket
from PySide6.QtGui import (
    QAction, QCursor, QGuiApplication, QIcon, QImage, QImageReader,
    QKeySequence, QPalette, QPixmap, QShortcut, QTransform,
)
try:
    import PySide6.QtSvg  # noqa: F401  (needed so SVG icons load in the frozen exe)
except Exception:
    pass
from PySide6.QtWidgets import (
    QApplication, QDialog, QFileDialog, QHBoxLayout, QLabel, QLineEdit,
    QListWidget, QListWidgetItem, QMainWindow, QMenu, QPushButton,
    QScrollArea, QSizePolicy, QSlider, QSplitter, QStackedWidget,
    QStyledItemDelegate, QToolBar, QVBoxLayout, QWidget,
)

# --- heavy optional dependencies are loaded ON FIRST USE, not at start-up ---
# (every one of these used to be imported eagerly: libheif, libvlc and Qt
# Multimedia cost start-up time and RAM even in a photo-only session)
_vlc = None            # python-vlc module, set by _load_vlc()
_vlc_loaded = False
_pil_plugins_done = False


def _qmp():
    """The QMediaPlayer class (enums), imported lazily — see _ensure_qt_media."""
    from PySide6.QtMultimedia import QMediaPlayer
    return QMediaPlayer


def _load_vlc():
    """python-vlc, imported on the first video. `import vlc` loads libvlc.dll
    (a big DLL and a noticeable delay). Returns the module or None; the app
    then falls back to the Qt engine, exactly as before."""
    global _vlc, _vlc_loaded
    if not _vlc_loaded:
        _vlc_loaded = True
        try:
            import vlc as mod  # type: ignore
            _vlc = mod
        except Exception:
            # No VLC on this PC (or a 32-bit one): the Qt engine is used.
            logging.getLogger("onyxview").info(
                "libVLC not available, using Qt Multimedia", exc_info=True)
            _vlc = None
    return _vlc


def _ensure_pil_plugins():
    """Register the HEIC/HEIF (and, on an old Pillow, AVIF) Pillow plugins
    on first use (importing pillow_heif loads libheif: slow, RAM-hungry, and it used to
    run at every launch even if no such file was ever opened)."""
    global _pil_plugins_done
    if _pil_plugins_done:
        return
    _pil_plugins_done = True
    try:
        import pillow_heif  # type: ignore
        pillow_heif.register_heif_opener()
    except Exception:
        log_ignored()
    # Pillow >= 11.2 reads AVIF itself (the built app ships only that);
    # the old pillow-avif-plugin is only tried for an older Pillow.
    try:
        from PIL import features
        has_avif = bool(features.check("avif"))
    except Exception:
        has_avif = False
    if not has_avif:
        try:
            import pillow_avif  # type: ignore  # noqa: F401
        except Exception:
            log_ignored()

from .i18n import get_strings, to_persian_digits
from ._env import choose_video_engine
from .measure import (
    FrameLog, HeartbeatLog, format_bytes, frame_log_path,
    heartbeat_log_path, is_tall_or_wide,
)
from .state import controls_for_kind
from .aspect import (
    AUTO, MODE_CANVAS, MODE_CROP, MODE_STRETCH, PRESET_GROUPS, Aspect,
    fit_rect, format_ratio, parse_ratio, vlc_settings,
)
from .playlist import (
    KIND_ANIMATED, KIND_AUDIO, KIND_IMAGE, KIND_VIDEO,
    SUPPORTED_EXTS, build_playlist, classify, count_unsupported,
    display_name, start_index,
)
from .thumbs import THUMB_PX, ThumbSignals, ThumbTask
from .thumbindex import ThumbBook
from .failover import AttemptGate, next_unfailed
from .clicks import ButtonClick, ClickDetector
from .logsetup import init_logging, log_ignored
from .launchbatch import LaunchBatcher

log = logging.getLogger("onyxview")

SPEED_STEPS = [0.25, 0.5, 0.75, 1.0, 1.25, 1.5, 2.0, 3.0, 4.0]
SINGLE_INSTANCE_NAME = "OnyxViewSingleInstance"
KIND_ICON = {KIND_VIDEO: "clapperboard", KIND_AUDIO: "music",
             KIND_IMAGE: "image", KIND_ANIMATED: "image-play"}

# --- Win32 helpers (VLC surface mouse polling, Windows only) ------------
# libvlc's embedded child window swallows every mouse event over the
# video, so Qt never sees MouseMove/clicks there. A WH_MOUSE_LL hook was
# tried first: its Python callback ran on EVERY mouse move system-wide
# and slowed the whole desktop on this old CPU — removed. Instead the
# 250ms engine tick polls the cursor: wake on move, click = play/pause,
# double-click = fullscreen. No global hook, no system-wide overhead.
if sys.platform == "win32":
    try:
        import ctypes
        _user32 = ctypes.WinDLL("user32", use_last_error=True)
        # Explicit prototypes: GetAsyncKeyState returns a SHORT (bit 15 = down).
        _user32.GetAsyncKeyState.argtypes = [ctypes.c_int]
        _user32.GetAsyncKeyState.restype = ctypes.c_short
        _user32.GetSystemMetrics.argtypes = [ctypes.c_int]
        _user32.GetSystemMetrics.restype = ctypes.c_int

        class _POINT(ctypes.Structure):
            _fields_ = [("x", ctypes.c_long), ("y", ctypes.c_long)]

        class _WRECT(ctypes.Structure):
            _fields_ = [("l", ctypes.c_long), ("t", ctypes.c_long),
                        ("r", ctypes.c_long), ("b", ctypes.c_long)]
    except Exception:
        _user32 = None
else:
    _user32 = None


def _resource_file(rel: str) -> Path | None:
    """A bundled file (icons/, icon.png) — works from source and frozen."""
    if getattr(sys, "frozen", False) and hasattr(sys, "_MEIPASS"):
        p = Path(sys._MEIPASS) / "onyxview" / rel
        if p.is_file():
            return p
    p = Path(__file__).parent / rel
    return p if p.is_file() else None


def _qicon(name: str) -> QIcon:
    """A Lucide SVG icon (lucide-static, ISC licence), or empty if missing."""
    p = _resource_file(f"icons/{name}.svg")
    return QIcon(str(p)) if p else QIcon()

# One accent colour only — the reference sample's blue.
ACCENT = "#3B82F6"

# Dark "liquid glass" theme. QWidget has no real blur API, so the glass
# look is composed from translucent surfaces (rgba backgrounds that let
# the media show through), hairline top-lit borders and one accent.
# Tokens: base #0A0A0C · surface glass rgba(255,255,255,0.05-0.10) over
# #131318/#1A1A20 · hairline rgba(255,255,255,0.14) · text #F4F4F5 /
# muted #A1A1AA · accent #3B82F6. Text keeps >= 4.5:1 contrast.
APP_QSS = """
QMainWindow { background: #0A0A0C; }
QWidget { color: #F4F4F5; font-family: "Segoe UI", "Vazirmatn", sans-serif; font-size: 14px; }
QToolBar { background: transparent; border: none; spacing: 4px; padding: 5px 8px; }
QToolBar::separator { background: rgba(255,255,255,0.14); width: 1px; margin: 6px 5px; }
/* Text-only toolbar buttons (names instead of icons): a quiet glass
   pill that lights up on hover and shows the accent when checked. */
QToolButton {
  background: transparent; color: #D4D4D8; border: 1px solid transparent;
  border-radius: 10px; padding: 5px 11px; font-size: 12px;
  font-family: "Segoe UI", "Vazirmatn", sans-serif; font-weight: 500;
}
QToolButton:hover { background: rgba(255,255,255,0.09);
  border-color: rgba(255,255,255,0.16); color: #FFFFFF; }
QToolButton:pressed { background: rgba(59,130,246,0.40); color: #FFFFFF; }
QToolButton:checked { background: rgba(59,130,246,0.24);
  border-color: rgba(59,130,246,0.60); color: #FFFFFF; }
QListWidget { background: rgba(255,255,255,0.04); border: 1px solid rgba(255,255,255,0.10);
  border-radius: 14px; padding: 6px; outline: none; }
QListWidget::item { padding: 6px 10px; border-radius: 9px; color: #E4E4E7; }
QListWidget::item:hover { background: rgba(255,255,255,0.08); }
QListWidget::item:selected { background: rgba(59,130,246,0.24); color: #FFFFFF;
  border: 1px solid rgba(59,130,246,0.60); }
QSplitter::handle { background: transparent; width: 2px; }
/* Floating control pill — translucent glass card over the media:
   the video/photo shows through the 82% ink, hairline top-lit border. */
QWidget#controlPill {
  background: rgba(19,19,24,0.82);
  border: 1px solid rgba(255,255,255,0.16);
  border-radius: 20px;
}
/* Circular icon buttons — glass circles, accent on press/checked. */
QPushButton#iconButton {
  background: rgba(255,255,255,0.07); border: 1px solid rgba(255,255,255,0.14);
  border-radius: 20px; min-width: 40px; max-width: 40px; min-height: 40px; max-height: 40px;
  font-size: 16px; padding: 0px;
}
QPushButton#iconButton:hover { background: rgba(255,255,255,0.13);
  border: 1px solid rgba(255,255,255,0.24); }
QPushButton#iconButton:pressed { background: #3B82F6; }
QPushButton#iconButton:checked { background: rgba(59,130,246,0.30);
  border: 1px solid rgba(59,130,246,0.65); }
QPushButton#iconButton:disabled { color: #5B5B63; background: rgba(255,255,255,0.04); }
/* Play = the one emphasized control: accent-glass circle. */
QPushButton#playButton {
  background: qlineargradient(x1:0, y1:0, x2:0, y2:1,
      stop:0 #4C8DF2, stop:1 #2E6BE0);
  border: 1px solid rgba(255,255,255,0.35); border-radius: 24px;
  min-width: 48px; max-width: 48px; min-height: 48px; max-height: 48px;
  font-size: 18px; color: #FFFFFF; padding: 0px;
}
QPushButton#playButton:hover { background: qlineargradient(x1:0, y1:0, x2:0, y2:1,
      stop:0 #5E9AF4, stop:1 #3B79E8); }
QPushButton#playButton:pressed { background: #245CC0; }
QComboBox { background: rgba(255,255,255,0.07); border: 1px solid rgba(255,255,255,0.14);
  border-radius: 10px; padding: 4px 8px; min-height: 28px; }
QComboBox:hover { border: 1px solid rgba(255,255,255,0.24); }
QComboBox::drop-down { border: none; }
QComboBox QAbstractItemView { background: #131318; border: 1px solid rgba(255,255,255,0.14);
  border-radius: 10px; selection-background-color: rgba(59,130,246,0.35); }
QSlider::groove:horizontal { background: rgba(255,255,255,0.16); height: 5px; border-radius: 2px; }
QSlider::handle:horizontal { background: #FFFFFF; border: 1px solid rgba(59,130,246,0.8);
  width: 14px; height: 14px; margin: -5px 0; border-radius: 7px; }
QSlider::sub-page:horizontal { background: #3B82F6; height: 5px; border-radius: 2px; }
QSlider::groove:horizontal:hover { background: rgba(255,255,255,0.24); }
QMenu { background: rgba(19,19,24,0.94); border: 1px solid rgba(255,255,255,0.14);
  border-radius: 12px; padding: 6px; }
QMenu::item { padding: 7px 24px 7px 14px; border-radius: 8px; color: #F4F4F5;
  background: transparent; }
QMenu::item:selected { background: rgba(59,130,246,0.35); }
QMenu::item:disabled { color: #8A8A93; }
QMenu::separator { height: 1px; background: rgba(255,255,255,0.10);
  margin: 5px 8px; }
QMenu::right-arrow { width: 0px; height: 0px; }
QToolTip { background: rgba(19,19,24,0.94); color: #F4F4F5; padding: 4px 8px;
  border: 1px solid rgba(255,255,255,0.16); }
"""


def _all_media_filter() -> str:
    exts = " ".join("*." + e for e in sorted(SUPPORTED_EXTS))
    return f"Media files ({exts});;All files (*)"


def _fit_size(w: int, h: int, avail=None):
    """Native media size, 1 media px = 1 physical px, capped at 90% of
    the screen with a uniform downscale (section C1). Never stretches."""
    try:
        if avail is None:                       # caller passes the window's own screen
            screen = QGuiApplication.primaryScreen()
            avail = screen.availableGeometry() if screen else None
        aw, ah = (avail.width(), avail.height()) if avail else (1920, 1080)
    except Exception:
        aw, ah = 1920, 1080
    if w <= 0 or h <= 0:
        return 800, 600
    scale = min(1.0, 0.90 * aw / w, 0.90 * ah / h)
    if w * scale < 360:
        scale = min(360 / w, 0.90 * aw / w, 0.90 * ah / h)
    return max(60, int(w * scale)), max(60, int(h * scale))


class _CurrentItemDelegate(QStyledItemDelegate):
    """Draws a 3px accent bar on the leading edge of the currently
    playing row (section E4) — on top of the stronger selected
    background from the stylesheet."""

    def __init__(self, parent=None):
        super().__init__(parent)
        self.current_row = -1

    def paint(self, painter, option, index):
        super().paint(painter, option, index)
        if index.row() != self.current_row:
            return
        from PySide6.QtGui import QColor
        bar = option.rect
        if option.direction == Qt.LayoutDirection.RightToLeft:
            bar.setLeft(bar.right() - 3)
        else:
            bar.setWidth(3)
        painter.fillRect(bar, QColor(ACCENT))


class MainWindow(QMainWindow):
    def __init__(self, initial_paths=None):
        super().__init__()
        self.setStyleSheet(APP_QSS)
        self.settings = QSettings("OnyxView", "OnyxView")
        if os.environ.get("ONYXVIEW_SETTINGS_INI"):
            # Test/smoke isolation: point prefs at a disposable INI file so
            # automated runs never touch the real registry (PySide6 6.12's
            # QSettings(org, app) ignores setDefaultFormat/setPath — the
            # env var is the reliable hook).
            self.settings = QSettings(
                os.environ["ONYXVIEW_SETTINGS_INI"], QSettings.Format.IniFormat)
        # Decision 2026-11-23: the saved language is honoured again.
        # First launch is English; toggle_lang() persists the choice, so
        # a Persian user keeps Persian across launches.
        self.lang = "en"
        try:
            saved_lang = str(self.settings.value("lang", "en") or "en")
            if saved_lang in ("en", "fa"):
                self.lang = saved_lang
        except Exception:
            log_ignored()
        self.strings = get_strings(self.lang)

        self.playlist: list[Path] = []
        self.index = -1
        self._failed: set[int] = set()   # indexes that failed to open (avoid loops)
        self._seeking = False
        # Qt Multimedia is created on first use (audio files / fallback video
        # engine) — see _ensure_qt_media. Photo and libVLC sessions never pay
        # for it.
        self._player = None
        self._audio_out = None
        self.video_widget = None
        # GIF/APNG animation: Pillow frames shown one at a time on a timer.
        # (QMovie was removed: calling setScaledSize() on a running QMovie
        # from resizeEvent froze/crashed the app on some GIFs, and it also
        # displayed them cropped/oversized instead of fitted.)
        self._anim_im = None       # open Pillow image, kept for lazy seeking
        self._anim_n = 0           # number of frames
        self._anim_index = 0
        self._anim_timer = QTimer(self)
        self._anim_timer.timeout.connect(self._advance_anim_frame)
        self._anim_fails = 0       # consecutive broken frames -> stop, not spin
        self._current_pixmap = None  # original still-image pixmap (refit on resize)
        self._zoom = 1.0            # photo zoom multiplier (1.0 = fit window)
        self._pending_pan = None    # (fraction, zoom) waiting to re-apply after zoom
        self._fit_mode = "fit"      # photo fit: "fit" | "width" | "100"
        self._tall_mode = False     # long-photo mode (C2): fit-to-width+scroll
        self._checker_on = False
        # NOT "_checker_pixmap": an attribute with that name shadowed the
        # _checker_pixmap() method, so every call raised TypeError (swallowed
        # by _apply_photo_background's except) and the checkerboard never
        # appeared behind transparent images.
        self._checker_cache = None  # checkerboard tile, built on demand
        self._rotation = 0          # photo rotation in degrees (still only)
        self._dragging = False
        self._drag_pos = None
        self._last_time_sec = -1    # throttles the time label to 1 update/sec
        self._last_slider_ms = 0.0  # seek slider: max 4 updates/sec (A)
        self._video_sized_index = -1  # video window-sizing guard (C1)
        self._failed_index = -1     # file a pending failure-advance is for
        # Each play attempt gets a number: a failure is handled once per
        # attempt, and a pending skip-ahead belongs to one attempt only.
        self._attempts = AttemptGate()
        self._failed_seq = -1
        self._scaled_pixmap = None  # _refit_image cache: last scaled pixmap
        self._scaled_key = None     # (source cacheKey, w, h) of the cache
        self._base_pixmap = None    # downscaled source for giant photos
        self._base_src = None       # which original the base was built from
        self._pl_gen = 0            # chunked playlist build generation
        self._pl_pos = 0            # next row to build in this generation
        self._pl_items: list = []   # snapshot (index, path) being built
        self._seek_click = False    # groove-click seek in progress (P2-1)
        self._pill_anim = None      # running slide animation of the pill
        self._pill_anim_is_hide = False  # the running slide is a hide
        self._pill_rest = None      # the pill's rest position (centre-relative)
        self._pill_anim_after = False  # auto-fullscreen after the hide slide
        self._bottom_bar_on = True  # manual show/hide of the bottom bar
        # --- video engine: libVLC renders in its OWN thread, so Qt's GUI
        # thread is never blocked by video painting. Measured 2026-11-17
        # on this machine (Intel HD 3000): both Qt backends stalled the
        # GUI thread 400-600ms per present (heartbeat.csv) and frames
        # arrived in bursts (frames.csv) — the reported stutter. VLC is
        # the default engine when python-vlc is importable; env
        # ONYXVIEW_VIDEO_ENGINE=qt forces the old Qt engine.
        # python-vlc is imported on the first video (_load_vlc), so whether it
        # is usable is decided THERE; a failed import falls back to Qt exactly
        # as a missing module always did.
        self._video_engine = choose_video_engine(
            True, os.environ.get("ONYXVIEW_VIDEO_ENGINE"))
        self._vlc_inst = None
        self._vlc_player = None
        self._vlc_media_active = False
        self._last_vlc_dur = 0
        self._vlc_video_sized = False
        self._last_vlc_state = None
        self._muted = False
        self._vlc_timer = QTimer(self)
        self._vlc_timer.setInterval(250)
        self._vlc_timer.timeout.connect(self._vlc_tick)
        # started by _vlc_play, stopped by _stop_vlc: no idle wake-ups
        # Cursor polling state for the libvlc surface (replaces the LL
        # mouse hook that slowed the whole desktop — see module note).
        self._cursor_prev = None
        self._active_prev = False    # window was active last poll
        self._last_wake = 0.0        # throttle: wake-on-move at most every 80 ms
        self._clicks = ClickDetector(QApplication.doubleClickInterval() / 1000.0)
        # 50 ms poll, running ONLY while libVLC owns the media (2 cheap calls:
        # cursor position + button state). See _poll_video_mouse.
        self._mouse_timer = QTimer(self)
        self._mouse_timer.setInterval(50)
        self._mouse_timer.timeout.connect(self._poll_video_mouse)
        # Right-click "format" menu (frame ratio) — see aspect.py. The ratio
        # is per file unless "keep for the next videos" is ticked.
        self._aspect = AUTO
        self._aspect_remember = bool(
            self.settings.value("aspectRemember", False, type=bool))
        if self._aspect_remember:
            self._aspect = Aspect.from_setting(
                self.settings.value("aspect", "", type=str))
        self._last_custom_ratio = str(
            self.settings.value("aspectCustom", "", type=str) or "")
        self._video_menu = None
        self._menu_click = ButtonClick()   # right button on the polled VLC surface
        self._fill_apply_timer = QTimer(self)
        self._fill_apply_timer.setSingleShot(True)
        self._fill_apply_timer.setInterval(120)
        self._fill_apply_timer.timeout.connect(self._vlc_fill_apply)
        # --- section (A) measurement, off unless env vars are set ---
        self._frame_log_path = frame_log_path()
        self._frame_log = FrameLog() if self._frame_log_path else None
        self._nominal_fps = 0.0
        self._hb_log_path = heartbeat_log_path()
        self._hb_log = HeartbeatLog() if self._hb_log_path else None
        self._hb_last = 0.0
        self._hb_window_start = 0.0
        self._is_fullscreen = False
        self._auto_fs = False      # auto-fullscreen entered by the idle timer
        self._video_fill = bool(self.settings.value("videoFill", True, type=bool))
        self._loop = bool(self.settings.value("loop", False, type=bool))

        self._build_ui()
        self._apply_lang()
        self._restore_prefs()
        self.setAcceptDrops(True)
        if initial_paths:
            self.open_paths(list(initial_paths))
        else:
            self._show_welcome()

    # ------------------------------------------------------------------ UI
    def _build_ui(self):
        self.setWindowTitle("OnyxView")
        icon_png = _resource_file("icon.png")
        if icon_png:
            self.setWindowIcon(QIcon(str(icon_png)))
        # The media fills the window (90% of the screen at first open).
        # The window then sizes itself to each file in normal state
        # (1 media px = 1 physical px, capped at 90% of the screen) —
        # never in fullscreen/maximized.
        try:
            avail = QGuiApplication.primaryScreen().availableGeometry()
            self.resize(int(avail.width() * 0.9), int(avail.height() * 0.9))
        except Exception:
            self.resize(1280, 720)

        # --- media area (stacked: image / audio / libVLC). The Qt video
        # surface (QVideoWidget) is created lazily: _ensure_qt_video.
        self.image_label = QLabel(alignment=Qt.AlignmentFlag.AlignCenter)
        # A thin 1px border (white, 8% opacity) so a dark photo is still
        # separable from the dark canvas (section C3). No background
        # here on purpose: _apply_photo_background paints the
        # checkerboard behind transparent images via the palette, and
        # a stylesheet background would cover it.
        self.image_label.setStyleSheet(
            "border: 1px solid rgba(255,255,255,0.12);")
        # Images live in a scroll area so a zoomed photo can be panned.
        self._image_scroll = QScrollArea()
        self._image_scroll.setWidget(self.image_label)
        self._image_scroll.setWidgetResizable(False)
        self._image_scroll.setAlignment(Qt.AlignmentFlag.AlignCenter)
        self._image_scroll.setFrameShape(QScrollArea.Shape.NoFrame)
        self._image_scroll.setStyleSheet("background:#0A0A0C;")
        self._image_scroll.setHorizontalScrollBarPolicy(
            Qt.ScrollBarPolicy.ScrollBarAlwaysOff)
        self._image_scroll.setVerticalScrollBarPolicy(
            Qt.ScrollBarPolicy.ScrollBarAlwaysOff)
        self._image_scroll.viewport().installEventFilter(self)
        self.image_label.installEventFilter(self)
        self.audio_label = QLabel(alignment=Qt.AlignmentFlag.AlignCenter)
        self.audio_label.setStyleSheet("background:#0F0F12; color:#F4F4F5; font-size:18px;")
        self.audio_label.setWordWrap(True)
        # libVLC host (page 3): a black container page; the native
        # vlc_frame floats INSIDE it and is oversized/centered for fill
        # (crop) mode — Win32 clips native children to the parent client
        # area, which IS the crop. QVideoWidget itself must not host
        # libvlc: it manages its own surface and black-screens.
        from PySide6.QtWidgets import QFrame
        self._vlc_host = QWidget()
        self._vlc_host.setStyleSheet("background:#000;")
        self.vlc_frame = QFrame(self._vlc_host)
        self.vlc_frame.setStyleSheet("background:#000;")
        self.vlc_frame.setAttribute(Qt.WidgetAttribute.WA_NativeWindow, True)
        self.vlc_frame.setAttribute(Qt.WidgetAttribute.WA_DontCreateNativeAncestors, True)
        self.vlc_frame.installEventFilter(self)

        self.stack = QStackedWidget()
        self.stack.addWidget(self._image_scroll)
        self.stack.addWidget(self.audio_label)
        self.stack.addWidget(self._vlc_host)      # libVLC engine
        # Shown when a file cannot be played, so a failed video never
        # leaves the black libVLC / Qt surface on screen.
        self.error_label = QLabel(alignment=Qt.AlignmentFlag.AlignCenter)
        self.error_label.setStyleSheet(
            "background:#0F0F12; color:#F4F4F5; font-size:16px;")
        self.error_label.setWordWrap(True)
        self.stack.addWidget(self.error_label)

        self.welcome_label = QLabel(alignment=Qt.AlignmentFlag.AlignCenter)
        self.welcome_label.setStyleSheet(
            "color:#A1A1AA; font-size:15px; font-weight:400;")
        self.welcome_label.setWordWrap(True)

        center = QWidget()
        self._center = center
        center.installEventFilter(self)
        layout = QVBoxLayout(center)
        layout.setContentsMargins(0, 0, 0, 0)
        layout.addWidget(self.stack, 1)
        layout.addWidget(self.welcome_label)
        self.stack.hide()

        # --- playlist sidebar: narrow, hideable, no horizontal scrollbar ---
        self.playlist_widget = QListWidget()
        self.playlist_widget.itemClicked.connect(self._on_playlist_clicked)
        # Enter on a focused row plays it (E4: Up/Down/Enter navigation).
        self.playlist_widget.itemActivated.connect(self._on_playlist_clicked)
        self.playlist_widget.setMinimumWidth(180)
        self.playlist_widget.setMaximumWidth(240)
        # Filenames elide at the END with "…" (E3), never in the middle.
        self.playlist_widget.setHorizontalScrollBarPolicy(
            Qt.ScrollBarPolicy.ScrollBarAlwaysOff)
        self.playlist_widget.setTextElideMode(Qt.TextElideMode.ElideRight)
        self.playlist_widget.setWordWrap(False)
        self.playlist_widget.setIconSize(QSize(THUMB_PX, THUMB_PX))
        self._list_delegate = _CurrentItemDelegate(self.playlist_widget)
        self.playlist_widget.setItemDelegate(self._list_delegate)
        # Thumbnails (E2): ThumbBook keeps the path -> row map, the LRU icon
        # cache and the queued / failed sets (see thumbindex.py).
        self._thumbs = ThumbBook(cache_max=600)
        # Scrolling fires valueChanged for every pixel: queue the visible
        # rows once the scroll settles (60 ms), not on every step.
        self._thumb_scroll_timer = QTimer(self)
        self._thumb_scroll_timer.setSingleShot(True)
        self._thumb_scroll_timer.setInterval(60)
        self._thumb_scroll_timer.timeout.connect(self._queue_visible_thumbs)
        self.playlist_widget.verticalScrollBar().valueChanged.connect(
            lambda _v: self._thumb_scroll_timer.start())
        # Finished icons are applied in batches (one pass per 40 ms), not
        # one list update per thumbnail.
        self._thumb_apply_timer = QTimer(self)
        self._thumb_apply_timer.setSingleShot(True)
        self._thumb_apply_timer.setInterval(40)
        self._thumb_apply_timer.timeout.connect(self._apply_pending_thumbs)
        self._thumb_signals = ThumbSignals()
        self._thumb_signals.loaded.connect(self._on_thumb_loaded)
        self._thumb_signals.failed.connect(self._on_thumb_failed)
        # Private pool: setMaxThreadCount(2) on the GLOBAL pool throttled every
        # other user of it, and it could not be waited for on exit.
        self._thumb_pool = QThreadPool(self)
        self._thumb_pool.setMaxThreadCount(2)
        self._sidebar_title = QLabel()
        self._sidebar_title.setStyleSheet("color: #A1A1AA; font-size: 12px;")
        # The title must never overlap the close button or stick out of
        # the panel (D3): it shrinks and elides instead of overflowing.
        self._sidebar_title.setWordWrap(False)
        self._sidebar_title.setSizePolicy(
            QSizePolicy.Policy.Ignored, QSizePolicy.Policy.Preferred)
        btn_hide_sidebar = QPushButton()
        btn_hide_sidebar.setObjectName("iconButton")
        btn_hide_sidebar.setFocusPolicy(Qt.FocusPolicy.NoFocus)
        btn_hide_sidebar.setIcon(_qicon("x"))
        btn_hide_sidebar.setIconSize(QSize(16, 16))
        btn_hide_sidebar.setFixedSize(28, 28)
        self._btn_hide_sidebar = btn_hide_sidebar
        btn_hide_sidebar.clicked.connect(lambda: self._set_playlist_visible(False))
        sidebar_head = QHBoxLayout()
        sidebar_head.setContentsMargins(10, 8, 8, 8)
        sidebar_head.setSpacing(8)
        sidebar_head.addWidget(self._sidebar_title, 1)
        sidebar_head.addWidget(btn_hide_sidebar)
        sidebar = QWidget()
        sidebar.installEventFilter(self)  # resize -> re-elide the title
        sidebar_layout = QVBoxLayout(sidebar)
        sidebar_layout.setContentsMargins(0, 0, 0, 0)
        sidebar_layout.setSpacing(0)
        sidebar_layout.addLayout(sidebar_head)
        sidebar_layout.addWidget(self.playlist_widget, 1)
        self._sidebar = sidebar

        splitter = QSplitter()
        splitter.addWidget(center)
        splitter.addWidget(sidebar)
        splitter.setSizes([700, 220])
        splitter.setChildrenCollapsible(True)
        splitter.setCollapsible(1, True)
        # The sidebar stays on the RIGHT in both languages (D1): the
        # splitter is kept LTR even when the window is RTL.
        splitter.setLayoutDirection(Qt.LayoutDirection.LeftToRight)
        self._splitter = splitter
        self.setCentralWidget(splitter)

        # --- player: libVLC (own object, lazy) or the lazily created Qt one ---
        self._wire_measurement()
        self._apply_video_fill()

        # --- bottom controls: a FLOATING glass pill over the media ---
        # It is a child of the centre widget (not in any layout), so the
        # media fills the whole window and the pill blends with the photo /
        # video instead of sitting in a separate dark strip below it.
        # _position_overlays() (via the centre's resize event) keeps it
        # centred and fully visible — the old MainWindow-based math clipped
        # it when maximized. No drop-shadow effect: that effect forced a
        # full repaint over the video every frame and made playback stutter.
        self.btn_prev = QPushButton()
        self.btn_prev.setObjectName("iconButton")
        self.btn_prev.setFocusPolicy(Qt.FocusPolicy.NoFocus)
        self.btn_prev.setIcon(_qicon("skip-back"))
        self.btn_prev.setIconSize(QSize(20, 20))
        self.btn_play = QPushButton()
        self.btn_play.setObjectName("playButton")
        self.btn_play.setFocusPolicy(Qt.FocusPolicy.NoFocus)
        self.btn_play.setIcon(_qicon("play-dark"))
        self.btn_play.setIconSize(QSize(24, 24))
        self.btn_next = QPushButton()
        self.btn_next.setObjectName("iconButton")
        self.btn_next.setFocusPolicy(Qt.FocusPolicy.NoFocus)
        self.btn_next.setIcon(_qicon("skip-forward"))
        self.btn_next.setIconSize(QSize(20, 20))
        self.btn_prev.clicked.connect(self.prev_file)
        self.btn_play.clicked.connect(self.toggle_play)
        self.btn_next.clicked.connect(self.next_file)

        self.seek_slider = QSlider(Qt.Orientation.Horizontal)
        self.seek_slider.setRange(0, 0)
        self.seek_slider.setMinimumWidth(80)
        # Page step: a groove click (or PgUp/PgDn) jumps 5s, not Qt's
        # 10-unit default (10ms on a millisecond range — invisible).
        self.seek_slider.setPageStep(5000)
        # The transport bar is always LTR (D4): in RTL the slider must
        # not flip, or seeking would run backwards.
        self.seek_slider.setLayoutDirection(Qt.LayoutDirection.LeftToRight)
        # Seek bar (F1): its own full-width row, 4px thick (8px on hover),
        # 20px click area. The KNOB (white circle) is always visible: it
        # comes from the app stylesheet, same as the volume slider's. It used
        # to be styled 0x0 px with its size only on :hover — a zero-size
        # handle can never be hovered, so the circle never appeared and the
        # bar could not be grabbed (every press was a groove "jump").
        self.seek_slider.setMinimumHeight(20)
        self.seek_slider.setStyleSheet(
            "QSlider::groove:horizontal { height: 4px; "
            "background: rgba(255,255,255,0.18); border-radius: 2px; }"
            "QSlider::groove:horizontal:hover { height: 8px; }"
            "QSlider::handle:horizontal:hover { background: #DCE8FD; }")
        self.seek_slider.sliderPressed.connect(lambda: setattr(self, "_seeking", True))
        self.seek_slider.sliderReleased.connect(self._on_seek_released)
        # While dragging, show WHERE the knob is (time label), not where
        # playback is.
        self.seek_slider.valueChanged.connect(self._on_seek_value_changed)
        self.seek_slider.setMouseTracking(True)
        self.seek_slider.setAttribute(Qt.WidgetAttribute.WA_Hover, True)
        self.seek_slider.installEventFilter(self)  # hover -> time bubble
        # Time: readable size, fixed-width (tabular) digits (F1).
        self.time_label = QLabel("--:-- / --:--")
        self.time_label.setStyleSheet(
            "color: #E4E4E7; font-size: 14px; "
            "font-family: Consolas, 'Courier New', monospace;")
        self.time_label.setLayoutDirection(Qt.LayoutDirection.LeftToRight)

        self.btn_mute = QPushButton()
        self.btn_mute.setObjectName("iconButton")
        self.btn_mute.setFocusPolicy(Qt.FocusPolicy.NoFocus)
        self.btn_mute.setIcon(_qicon("volume-2"))
        self.btn_mute.setIconSize(QSize(20, 20))
        self.btn_mute.clicked.connect(self.toggle_mute)
        self.vol_slider = QSlider(Qt.Orientation.Horizontal)
        self.vol_slider.setRange(0, 100)
        self.vol_slider.setMaximumWidth(90)
        self.vol_slider.setLayoutDirection(Qt.LayoutDirection.LeftToRight)
        self.vol_slider.valueChanged.connect(self._on_volume_changed)

        from PySide6.QtWidgets import QComboBox
        self.speed_combo = QComboBox()
        self.speed_combo.addItems([f"{s}×" for s in SPEED_STEPS])
        self.speed_combo.currentIndexChanged.connect(self._on_speed_changed)

        self.btn_loop = QPushButton()
        self.btn_loop.setObjectName("iconButton")
        self.btn_loop.setFocusPolicy(Qt.FocusPolicy.NoFocus)
        self.btn_loop.setIcon(_qicon("repeat"))
        self.btn_loop.setIconSize(QSize(20, 20))
        self.btn_loop.setCheckable(True)
        self.btn_loop.setChecked(self._loop)
        self.btn_loop.clicked.connect(self._on_loop_clicked)
        # Fill/fit toggle (user request 2026-11-17): the video covers the
        # whole media area (crop, no black bars) by default; clicking
        # switches back to the letterboxed fit.
        self.btn_fill = QPushButton()
        self.btn_fill.setObjectName("iconButton")
        self.btn_fill.setFocusPolicy(Qt.FocusPolicy.NoFocus)
        # "crop" (was "scan", which duplicated the toolbar fit icon).
        self.btn_fill.setIcon(_qicon("crop"))
        self.btn_fill.setIconSize(QSize(20, 20))
        self.btn_fill.setCheckable(True)
        self.btn_fill.setChecked(self._video_fill)
        self.btn_fill.clicked.connect(self._on_fill_toggled)
        self.btn_fs = QPushButton()
        self.btn_fs.setObjectName("iconButton")
        self.btn_fs.setFocusPolicy(Qt.FocusPolicy.NoFocus)
        self.btn_fs.setIcon(_qicon("maximize"))
        self.btn_fs.setIconSize(QSize(20, 20))
        self.btn_fs.clicked.connect(self.toggle_fullscreen)

        # (F1) The pill is two rows: a full-width seek row on top, then
        # three zones — time (left), transport (centre, play emphasized),
        # volume/speed/loop/fullscreen (right). The language button left
        # the pill (F3); it now lives in the toolbar.
        seek_row = QHBoxLayout()
        seek_row.setContentsMargins(0, 0, 0, 0)
        seek_row.addWidget(self.seek_slider, 1)
        btn_row = QHBoxLayout()
        btn_row.setContentsMargins(0, 0, 0, 0)
        btn_row.setSpacing(6)
        btn_row.addWidget(self.time_label)
        btn_row.addStretch(1)
        for w in (self.btn_prev, self.btn_play, self.btn_next):
            btn_row.addWidget(w)
        btn_row.addStretch(1)
        for w in (self.btn_mute, self.vol_slider, self.speed_combo,
                  self.btn_loop, self.btn_fill, self.btn_fs):
            btn_row.addWidget(w)
        pill_layout = QVBoxLayout()
        pill_layout.setContentsMargins(12, 8, 12, 8)
        pill_layout.setSpacing(4)
        pill_layout.addLayout(seek_row)
        pill_layout.addLayout(btn_row)
        self.pill = QWidget(center)
        self.pill.setObjectName("controlPill")
        self.pill.setLayout(pill_layout)
        # The transport bar is always LTR (D4): prev/play/next keep their
        # order even when the rest of the UI is mirrored for Persian.
        self.pill.setLayoutDirection(Qt.LayoutDirection.LeftToRight)
        self.pill.setAttribute(Qt.WidgetAttribute.WA_StyledBackground, True)
        self.pill.setMaximumWidth(920)
        self.pill.installEventFilter(self)  # mouse move -> show controls

        # Time bubble over the seek bar on hover (F1).
        self._seek_bubble = QLabel(self.pill)
        self._seek_bubble.setStyleSheet(
            "background: rgba(19,19,24,0.90); color: #F4F4F5; "
            "border: 1px solid rgba(255,255,255,0.16); border-radius: 8px; "
            "padding: 3px 8px; font-size: 12px; "
            "font-family: Consolas, 'Courier New', monospace;")
        self._seek_bubble.hide()

        # Info chip (F6): "6 / 6 · 1920×1080 · 2.4 MB", toggled with I.
        self._info_chip = QLabel(center)
        self._info_chip.setStyleSheet(
            "background: rgba(19,19,24,0.90); color: #F4F4F5; "
            "border: 1px solid rgba(255,255,255,0.16); border-radius: 10px; "
            "padding: 5px 10px; font-size: 12px;")
        self._info_chip.hide()

        # Toast overlay (replaces the status bar — one less strip).
        self._toast_label = QLabel(center)
        self._toast_label.setStyleSheet(
            "background: rgba(19,19,24,0.90); color: #F4F4F5; "
            "border: 1px solid rgba(255,255,255,0.16); border-radius: 12px; "
            "padding: 8px 14px; font-size: 13px;")
        self._toast_label.hide()
        self._toast_timer = QTimer(self)
        self._toast_timer.setSingleShot(True)
        self._toast_timer.timeout.connect(self._toast_label.hide)

        # The libVLC surface is a NATIVE child window (Win32). Windows
        # always paints native children above plain Qt widgets, which
        # buried the pill UNDER the video — only a sliver peeked out
        # where the letterbox was black (user report 2026-11-21,
        # image 4). Making the overlays native too puts them in the same
        # HWND z-order, where raise_() in _position_overlays really wins
        # over the video frame. Their QSS backgrounds are translucent
        # glass: over the photo page they tint the picture (backing-store
        # blend), and over the native video they blend with the black
        # host — the intended dark-glass look either way.
        for _ov in (self.pill, self._info_chip, self._toast_label):
            _ov.setAttribute(Qt.WidgetAttribute.WA_NativeWindow, True)

        # --- toolbar: TEXT buttons with proper font (user request
        # 2026-11-21: names instead of icons — icons in this narrow strip
        # kept looking like duplicates of each other and of the pill's
        # fullscreen button). The pill keeps its universal transport
        # icons (prev / play / next / mute).
        toolbar = QToolBar()
        toolbar.setMovable(False)    # no default Qt grip/handle (F5)
        toolbar.setFloatable(False)
        toolbar.setToolButtonStyle(Qt.ToolButtonStyle.ToolButtonTextOnly)
        toolbar.installEventFilter(self)  # mouse move -> show controls
        self.addToolBar(toolbar)
        self.act_open = QAction(_qicon("folder-open"), "", self)
        self.act_open.triggered.connect(self.open_files_dialog)
        self.act_folder = QAction(_qicon("folder"), "", self)
        self.act_folder.triggered.connect(self.open_folder_dialog)
        self.act_playlist = QAction(_qicon("list"), "", self)
        self.act_playlist.setCheckable(True)
        self.act_playlist.setChecked(True)
        self.act_playlist.triggered.connect(self._set_playlist_visible)
        self.act_zoom_out = QAction(_qicon("zoom-out"), "", self)
        self.act_zoom_out.triggered.connect(lambda: self._zoom_step(1 / 1.25))
        # Distinct icons (user report 2026-11-21, image 1): scan/expand
        # looked like each other AND like the fullscreen button, so the
        # toolbar read as duplicate buttons. Fit = inward arrows (shrink),
        # 1:1 = frame with a centre square, fill (pill) = crop.
        self.act_zoom_fit = QAction(_qicon("fit"), "", self)
        self.act_zoom_fit.triggered.connect(lambda: self._set_fit_mode("fit"))
        self.act_zoom_in = QAction(_qicon("zoom-in"), "", self)
        self.act_zoom_in.triggered.connect(lambda: self._zoom_step(1.25))
        self.act_fit_width = QAction(_qicon("move-horizontal"), "", self)
        self.act_fit_width.triggered.connect(lambda: self._set_fit_mode("width"))
        self.act_fit_100 = QAction(_qicon("ratio"), "", self)
        self.act_fit_100.triggered.connect(lambda: self._set_fit_mode("100"))
        self.act_rotate = QAction(_qicon("rotate-ccw"), "", self)
        self.act_rotate.triggered.connect(self._rotate_photo)
        # Auto-hide controls (user request 2026-11-16): a checkable
        # toolbar toggle, persisted in QSettings. When on (default),
        # the pill and toolbar hide 3s after the last input while
        # playing and come back on any mouse move; when off, they
        # never auto-hide.
        self.act_autohide = QAction(_qicon("eye-off"), "", self)
        self.act_autohide.setCheckable(True)
        self.act_autohide.setChecked(True)
        self.act_autohide.triggered.connect(self._on_autohide_toggled)
        # Bottom bar toggle (user request 2026-11-21, image 3): a
        # checkable toolbar button that fully hides/shows the floating
        # control bar, independent of the idle auto-hide.
        self.act_bottombar = QAction(_qicon("panel-bottom"), "", self)
        self.act_bottombar.setCheckable(True)
        self.act_bottombar.setChecked(True)
        self.act_bottombar.triggered.connect(self._on_bottombar_toggled)
        self._zoom_label = QLabel("100%")
        self._zoom_label.setStyleSheet("color: #A1A1AA; font-size: 12px;")
        # Language control (F3): both languages visible at once, the
        # active one highlighted — in the toolbar, not the transport bar.
        self._lang_button = QPushButton()
        self._lang_button.setObjectName("langButton")
        self._lang_button.setFocusPolicy(Qt.FocusPolicy.NoFocus)
        self._lang_button.setStyleSheet(
            "QPushButton#langButton { background: rgba(255,255,255,0.08); "
            "border: 1px solid rgba(255,255,255,0.14); border-radius: 14px; "
            "padding: 4px 10px; font-size: 12px; color: #E4E4E7; } "
            "QPushButton#langButton:hover { background: rgba(59,130,246,0.32); }")
        self._lang_button.clicked.connect(self.toggle_lang)
        self._toolbar = toolbar
        self._rebuild_toolbar()

        # Controls fade after 3s idle while playing (F2); any mouse
        # move or key press brings them back.
        self._idle_timer = QTimer(self)
        self._idle_timer.setSingleShot(True)
        self._idle_timer.setInterval(3000)
        self._idle_timer.timeout.connect(self._on_idle_timeout)

        # Mouse tracking: Qt only delivers MouseMove events without a
        # pressed button when tracking is on. Without this, moving the
        # mouse over the video never reaches the event filter, so the
        # auto-hidden controls would never come back (F2 fix).
        for _w in (center, self.stack,
                   self._image_scroll, self._image_scroll.viewport(),
                   self.image_label, self.audio_label, self.pill,
                   self._toolbar, self.vlc_frame):
            try:
                _w.setMouseTracking(True)
            except Exception:
                log_ignored()

        # --- shortcuts ---
        for seq, fn in (
            ("Space", self.toggle_play),
            ("Left", self._key_left), ("Right", self._key_right),
            ("Up", self._key_up), ("Down", self._key_down),
            ("P", self.prev_file), ("N", self.next_file),
            ("M", self.toggle_mute), ("L", self._toggle_loop),
            ("F", self.toggle_fullscreen), ("F11", self.toggle_fullscreen),
            ("Ctrl+O", self.open_files_dialog),
            ("Ctrl+B", lambda: self._set_playlist_visible(
                not self._sidebar.isVisible())),
            ("+", lambda: self._zoom_step(1.25)),
            ("=", lambda: self._zoom_step(1.25)),
            ("-", lambda: self._zoom_step(1 / 1.25)),
            ("0", self._zoom_fit),
            ("I", self._toggle_info_chip),
            ("A", self._show_video_menu),   # same as right-click on the video
        ):
            QShortcut(QKeySequence(seq), self).activated.connect(fn)
        QTimer.singleShot(0, self._position_overlays)
        self._update_controls_for_kind("video")  # welcome screen default

    # --- section (A): playback measurement (env-gated, off by default) ---
    def _wire_measurement(self):
        """QVideoSink frame-arrival log + 16ms UI heartbeat log.

        Both are OFF unless ONYXVIEW_FRAME_LOG / ONYXVIEW_HEARTBEAT_LOG
        are set, so normal playback pays nothing for them. See README
        'Measuring playback' for the runbook and the A/B table."""
        try:
            if self._hb_log is not None:
                self._hb_last = time.perf_counter()
                self._hb_window_start = self._hb_last
                self._hb_timer = QTimer(self)
                self._hb_timer.setInterval(16)
                self._hb_timer.timeout.connect(self._on_heartbeat)
                self._hb_timer.start()
        except Exception:
            log_ignored()

    def _wire_qt_sink(self):
        """Frame-arrival log on the Qt video sink (env-gated; Qt engine only)."""
        try:
            if self._frame_log is not None and self._player is not None:
                sink = self._player.videoSink()
                if sink is not None:
                    sink.videoFrameChanged.connect(self._on_video_frame)
        except Exception:
            log_ignored()

    def _on_video_frame(self, frame):
        if self._frame_log is not None:
            self._frame_log.add(time.perf_counter())

    def _on_heartbeat(self):
        if self._hb_log is None:
            return
        now = time.perf_counter()
        delay_ms = max(0.0, (now - self._hb_last) * 1000.0 - 16.0)
        self._hb_last = now
        self._hb_log.add(delay_ms)
        if now - self._hb_window_start >= HeartbeatLog.WINDOW_S:
            self._hb_log.close_window(self._hb_window_start)
            self._hb_window_start = now
            try:
                self._hb_log.write_csv(self._hb_log_path)
            except Exception:
                log_ignored()

    def _flush_frame_log(self):
        """Write the frame log + summary next to it (on file change/close)."""
        if self._frame_log is None or len(self._frame_log) < 2:
            return
        try:
            self._frame_log.write_csv(self._frame_log_path)
            summary = self._frame_log.summarize(self._nominal_fps)
            # Same operator-supplied diagnostic destination: normalise to a
            # resolved absolute path before writing the summary next to it.
            summary_path = Path(str(self._frame_log_path) + ".summary.json")
            if not summary_path.is_absolute():
                summary_path = Path.cwd() / summary_path
            summary_path.resolve().write_text(
                json.dumps(summary, indent=2), encoding="utf-8")
        except Exception:
            log_ignored()
        self._frame_log = FrameLog()


    # --- floating overlays (pill + toast) ----------------------------------
    def _position_overlays(self):
        """Keep the pill centred over the bottom of the media and the toast
        centred at the top. Coordinates are relative to the CENTRE widget
        (the media area itself), so toolbar/sidebar never shift them."""
        try:
            center = getattr(self, "_center", None)
            if center is None:
                return
            cw, ch = center.width(), center.height()
            if cw <= 0 or ch <= 0:
                return
            w = min(920, cw - 32)
            if w < 200:
                w = cw - 32
            h = self.pill.sizeHint().height()
            new_size = QSize(max(200, w), h)
            rest = QPoint((cw - w) // 2, ch - h - 14)
            self._pill_rest = rest
            # While a slide (hide/show) animation runs, the pill owns its
            # position — repositioning here would snap it mid-flight.
            anim = getattr(self, "_pill_anim", None)
            if anim is None or anim.state() != QPropertyAnimation.State.Running:
                # Only re-layout when the size actually changed: calling
                # setFixedSize on every mouse move invalidated the layout
                # and repainted the translucent pill over the video.
                if self.pill.size() != new_size:
                    self.pill.setFixedSize(new_size)
                self.pill.move(rest)
            self.pill.raise_()
            # Info chip (F6): top corner — left in LTR, right in RTL.
            if self._info_chip.isVisible():
                iw = self._info_chip.sizeHint().width()
                ih = self._info_chip.sizeHint().height()
                chip_size = QSize(iw, ih)
                if self._info_chip.size() != chip_size:
                    self._info_chip.setFixedSize(chip_size)
                if self.layoutDirection() == Qt.LayoutDirection.RightToLeft:
                    self._info_chip.move(cw - iw - 14, 14)
                else:
                    self._info_chip.move(14, 14)
                self._info_chip.raise_()
            if self._toast_label.isVisible():
                tw = self._toast_label.sizeHint().width()
                th = self._toast_label.sizeHint().height()
                self._toast_label.setFixedSize(tw, th)
                self._toast_label.move((cw - tw) // 2, 14)
                self._toast_label.raise_()
        except Exception:
            log_ignored()

    def eventFilter(self, obj, event):
        # NOTE: this filter is installed during _build_ui, so early events
        # can arrive before _center/_stack exist — every attribute here
        # is read via getattr, never directly. (An AttributeError inside
        # eventFilter kills the app on launch; that was the last crash.)
        center = getattr(self, "_center", None)
        scroll = getattr(self, "_image_scroll", None)
        stack = getattr(self, "stack", None)
        # Any mouse move over the filtered widgets -> controls are back (F2).
        if event.type() == QEvent.Type.MouseMove:
            self._on_user_activity()
        # Seek hover -> time bubble (F1).
        if obj is getattr(self, "seek_slider", None):
            # Click-to-seek (P2-1): a click on the groove jumps straight
            # there. A press on the handle itself keeps the normal drag.
            if event.type() == QEvent.Type.MouseButtonPress:
                try:
                    from PySide6.QtWidgets import QStyle, QStyleOptionSlider
                    slider = self.seek_slider
                    opt = QStyleOptionSlider()
                    opt.initFrom(slider)
                    opt.orientation = Qt.Orientation.Horizontal
                    opt.minimum = slider.minimum()
                    opt.maximum = slider.maximum()
                    opt.sliderPosition = slider.sliderPosition()
                    opt.sliderValue = slider.value()
                    handle = slider.style().subControlRect(
                        QStyle.ComplexControl.CC_Slider, opt,
                        QStyle.SubControl.SC_SliderHandle, slider)
                    if not handle.contains(event.position().toPoint()):
                        # position/span are C++ ints. PySide6 can reject a float
                        # there with TypeError, which the except below swallowed —
                        # silently disabling click-to-seek. Pass real ints.
                        val = QStyle.sliderValueFromPosition(
                            slider.minimum(), slider.maximum(),
                            int(event.position().x()), max(1, slider.width()))
                        self._seek_click = True
                        self._seeking = True
                        slider.setValue(val)
                        self._media_set_position(val)   # right engine (VLC or Qt)
                        return True
                except Exception:
                    log.debug("click-to-seek failed", exc_info=True)
                return False
            if event.type() == QEvent.Type.MouseMove \
                    and getattr(self, "_seek_click", False):
                # press on the bar (not on the knob) = jump there AND keep
                # dragging, like every video player
                try:
                    from PySide6.QtWidgets import QStyle
                    self.seek_slider.setValue(QStyle.sliderValueFromPosition(
                        self.seek_slider.minimum(), self.seek_slider.maximum(),
                        int(event.position().x()), max(1, self.seek_slider.width())))
                except Exception:
                    log.debug("seek drag failed", exc_info=True)
                return True
            if event.type() == QEvent.Type.MouseButtonRelease:
                if getattr(self, "_seek_click", False):
                    self._seek_click = False
                    self._on_seek_released()
                    return True
                return False
            if event.type() == QEvent.Type.HoverMove:
                try:
                    dur = self._media_duration()   # was self.player.duration(): always 0 under VLC
                    if dur > 0:
                        frac = max(0.0, min(1.0, event.position().x() / max(1, self.seek_slider.width())))
                        self._seek_bubble.setText(self._fmt_time(int(frac * dur)))
                        self._seek_bubble.adjustSize()
                        pos = self.seek_slider.mapTo(self.pill, QPoint(0, 0))
                        bx = pos.x() + int(frac * self.seek_slider.width()) - self._seek_bubble.width() // 2
                        self._seek_bubble.move(max(0, bx), pos.y() - self._seek_bubble.height() - 4)
                        self._seek_bubble.show()
                except Exception:
                    log_ignored()
                return False
            if event.type() == QEvent.Type.HoverLeave:
                try:
                    self._seek_bubble.hide()
                except Exception:
                    log_ignored()
                return False
        # Sidebar resized -> re-elide the panel title (D3).
        sidebar = getattr(self, "_sidebar", None)
        if sidebar is not None and obj is sidebar and event.type() == QEvent.Type.Resize:
            self._elide_sidebar_title()
            return False
        # Centre resized (window/splitter/fullscreen) -> reposition overlays.
        # The VLC fill geometry is debounced (120ms): resizing the native
        # video surface on every resize tick janks the drag on this GPU.
        if center is not None and obj is center and event.type() == QEvent.Type.Resize:
            self._position_overlays()
            self._fill_apply_timer.start()
            return False
        # Right-click on the Qt video widget -> the same "format" menu (the
        # libVLC surface gets it from _poll_video_mouse instead).
        if event.type() == QEvent.Type.ContextMenu \
                and obj is getattr(self, "video_widget", None):
            self._show_video_menu(event.globalPos())
            return True
        # Double-click on the video (either engine): toggle fullscreen —
        # the standard player interaction.
        if event.type() == QEvent.Type.MouseButtonDblClick \
                and event.button() == Qt.MouseButton.LeftButton \
                and obj in (getattr(self, "video_widget", None),
                            getattr(self, "vlc_frame", None)):
            self.toggle_fullscreen()
            return True
        # Image viewport resized -> refit the photo to the new area.
        if scroll is not None and obj is scroll.viewport() and event.type() == QEvent.Type.Resize:
            self._refit_image()
            return False
        # Mouse wheel over a photo -> zoom; over video -> volume.
        # In long-photo mode the wheel scrolls vertically instead
        # (Ctrl+wheel still zooms).
        if event.type() == QEvent.Type.Wheel:
            if scroll is not None and obj is scroll.viewport():
                if stack is not None and stack.currentWidget() is scroll:
                    delta = event.angleDelta().y()
                    ctrl = bool(event.modifiers() & Qt.KeyboardModifier.ControlModifier)
                    if getattr(self, "_tall_mode", False) and not ctrl and delta:
                        sb_v = scroll.verticalScrollBar()
                        sb_v.setValue(sb_v.value() - delta)
                        return True
                    if delta:
                        self._zoom_step(1.25 if delta > 0 else 1 / 1.25)
                    return True
            elif obj is getattr(self, "video_widget", None) \
                    or obj is getattr(self, "vlc_frame", None):
                delta = event.angleDelta().y()
                if delta:
                    self._bump_volume(5 if delta > 0 else -5)
                return True
        # Drag a zoomed photo to pan it.
        if obj is getattr(self, "image_label", None):
            if event.type() == QEvent.Type.MouseButtonPress and event.button() == Qt.MouseButton.LeftButton:
                if getattr(self, "_zoom", 1.0) > 1.0:
                    self._dragging = True
                    self._drag_pos = event.pos()
                    return True
            elif event.type() == QEvent.Type.MouseMove and getattr(self, "_dragging", False):
                if self._drag_pos is not None and scroll is not None:
                    d = event.pos() - self._drag_pos
                    sb_h = scroll.horizontalScrollBar()
                    sb_v = scroll.verticalScrollBar()
                    sb_h.setValue(sb_h.value() - d.x())
                    sb_v.setValue(sb_v.value() - d.y())
                    self._drag_pos = event.pos()
                return True
            elif event.type() == QEvent.Type.MouseButtonRelease:
                self._dragging = False
                self._drag_pos = None
                return True
        return super().eventFilter(obj, event)

    # --- photo zoom ---------------------------------------------------------
    def _zoom_step(self, factor: float):
        if self.stack.currentWidget() is not self._image_scroll:
            return
        # Zooming used to re-centre the view, throwing away the user's
        # pan (decision 2026-11-23): keep the point they were looking at
        # by capturing the viewport centre as a content fraction BEFORE
        # the zoom and restoring it after the relayout. A still-pending
        # restore is applied FIRST, so rapid successive zooms keep
        # tracking the same point instead of capturing the not-yet-
        # restored scrollbars.
        if self._pending_pan is not None:
            f, z = self._pending_pan
            self._pending_pan = None
            self._restore_viewport_fraction(f, z)
        f = self._viewport_fraction()
        self._zoom = max(0.25, min(8.0, self._zoom * factor))
        self._update_zoom_label()
        self._refit_image()
        # Scroll ranges are not final until the relayout has run, so the
        # restore must wait one event-loop turn.
        self._pending_pan = (f, self._zoom)
        QTimer.singleShot(0, self._apply_pending_pan)

    def _apply_pending_pan(self):
        if self._pending_pan is None:
            return
        f, z = self._pending_pan
        self._pending_pan = None
        self._restore_viewport_fraction(f, z)

    def _viewport_fraction(self):
        """Viewport centre as a fraction (0..1) of the scroll content."""
        try:
            sc = self._image_scroll
            def frac(sb):
                span = sb.maximum() - sb.minimum()
                if span <= 0:
                    return 0.5
                return (sb.value() - sb.minimum()) / span
            return frac(sc.horizontalScrollBar()), frac(sc.verticalScrollBar())
        except Exception:
            log.debug("viewport fraction failed", exc_info=True)
            return 0.5, 0.5

    def _restore_viewport_fraction(self, f, zoom_at):
        """Re-apply a fraction captured by _viewport_fraction(). Skipped
        when the zoom changed between capture and restore, so a quick
        file change never hijacks the fresh view."""
        try:
            if (self._zoom != zoom_at
                    or self.stack.currentWidget() is not self._image_scroll):
                return
            sc = self._image_scroll
            def set_frac(sb, x):
                sb.setValue(int(sb.minimum() + (sb.maximum() - sb.minimum()) * x))
            set_frac(sc.horizontalScrollBar(), f[0])
            set_frac(sc.verticalScrollBar(), f[1])
        except Exception:
            log.debug("viewport restore failed", exc_info=True)

    def _zoom_fit(self):
        self._zoom = 1.0
        self._update_zoom_label()
        self._refit_image()
        self._center_scroll()

    def _update_zoom_label(self):
        try:
            pct = int(round(self._zoom * 100))
            text = f"{pct}%"
            if self.lang == "fa":
                text = to_persian_digits(text)
            self._zoom_label.setText(text)
        except Exception:
            log_ignored()

    def _center_scroll(self):
        try:
            sb_h = self._image_scroll.horizontalScrollBar()
            sb_v = self._image_scroll.verticalScrollBar()
            sb_h.setValue((sb_h.maximum() + sb_h.minimum()) // 2)
            sb_v.setValue((sb_v.maximum() + sb_v.minimum()) // 2)
        except Exception:
            log_ignored()

    def _update_controls_for_kind(self, kind: str):
        """Show only the controls the current file kind gets (section B1).
        Photo tools (zoom/fit/rotate) are toolbar actions; transport
        controls are pill widgets. Hidden widgets take no layout space."""
        c = controls_for_kind(kind)
        self.seek_slider.setVisible(c["seek"])
        self.time_label.setVisible(c["time"])
        self.btn_mute.setVisible(c["volume"])
        self.vol_slider.setVisible(c["volume"])
        self.speed_combo.setVisible(c["speed"])
        self.btn_loop.setVisible(c["loop"])
        self.btn_fill.setVisible(c.get("fill", False))
        self.btn_play.setVisible(c["play"])
        for act, key in ((self.act_zoom_in, "zoom"), (self.act_zoom_out, "zoom"),
                         (self.act_zoom_fit, "fit"), (self.act_fit_width, "fit"),
                         (self.act_fit_100, "fit"), (self.act_rotate, "rotate")):
            act.setVisible(c[key])
        self._zoom_label.setVisible(c["zoom"])
        self._position_overlays()

    def _set_fit_mode(self, mode: str):
        if mode not in ("fit", "width", "100"):
            return
        self._fit_mode = mode
        self._refit_image()
        self._center_scroll()

    def _rotate_photo(self):
        """Rotate a still photo 90° (toolbar button, photos only)."""
        if self.stack.currentWidget() is not self._image_scroll:
            return
        if not self.playlist or not (0 <= self.index < len(self.playlist)):
            return
        if classify(self.playlist[self.index]) != KIND_IMAGE:
            return
        if self._current_pixmap is None or self._current_pixmap.isNull():
            return
        self._rotation = (self._rotation + 90) % 360
        self._current_pixmap = self._current_pixmap.transformed(
            QTransform().rotate(90), Qt.TransformationMode.SmoothTransformation)
        self._zoom = 1.0
        self._refit_image()
        self._center_scroll()

    def _set_playlist_visible(self, visible: bool):
        """Show/hide the playlist sidebar (toolbar, × button, Ctrl+B)."""
        visible = bool(visible)
        self._sidebar.setVisible(visible)
        try:
            self.act_playlist.setChecked(visible)
        except Exception:
            log_ignored()
        if visible:
            self._elide_sidebar_title()
            # Restore a sane narrow width instead of the splitter's memory.
            try:
                total = self._splitter.width()
                self._splitter.setSizes([max(300, total - 220), 220])
            except Exception:
                log_ignored()

    # --- window sizing (section C) -----------------------------------------
    def _screen_avail(self):
        """Available geometry of the screen the window is ON. primaryScreen()
        made _resize_window_to_media clamp/re-centre against the PRIMARY monitor,
        so on a second monitor the window jumped back to the primary one every
        time a file with a different size was opened."""
        try:
            scr = self.screen() or QGuiApplication.primaryScreen()
            return scr.availableGeometry() if scr else None
        except Exception:
            return None

    def _resize_window_to_media(self, media_w: int, media_h: int):
        """Size the window so the MEDIA AREA equals the media size
        (1:1 px, capped by _fit_size): no side black bars, no stretch.
        Only in the normal state — never fullscreen/maximized (resizing
        those kicks Qt out of fullscreen). Accounts for the toolbar height
        and the sidebar width when it is visible. The window keeps its
        CENTRE: resize() alone keeps the top-left corner, so a small
        photo dragged the whole window toward the screen corner (user
        report 2026-11-21, image 2)."""
        if self.isFullScreen() or self.isMaximized():
            return
        try:
            tb = self._toolbar.sizeHint().height() if hasattr(self, "_toolbar") else 44
            sw = self._sidebar.width() if getattr(self, "_sidebar", None) is not None \
                and self._sidebar.isVisible() else 0
            # Clamp to the screen: on a 1366px display a 1080p video plus
            # sidebar used to hang ~20px off the right edge.
            avail = self._screen_avail()
            if avail is not None:
                media_w = min(media_w, avail.width() - sw - 24)
                media_h = min(media_h, avail.height() - tb - 24)
                media_w, media_h = max(60, media_w), max(60, media_h)
            old_center = self.frameGeometry().center()
            self.resize(media_w + sw, media_h + tb)
            try:
                target = self.frameGeometry()
                target.moveCenter(old_center)
                if avail is not None:
                    # The re-centred window must stay on screen.
                    target.moveTop(max(avail.top(), min(
                        target.top(), avail.bottom() - target.height())))
                    target.moveLeft(max(avail.left(), min(
                        target.left(), avail.right() - target.width())))
                self.move(target.topLeft())
            except Exception:
                log_ignored()
        except Exception:
            log_ignored()

    def _checker_pixmap(self):
        """Very subtle checkerboard for transparent PNGs (section C3)."""
        if self._checker_cache is None:
            from PySide6.QtGui import QColor, QPainter
            px = QPixmap(16, 16)
            px.fill(QColor("#1e1e1e"))
            p = QPainter(px)
            p.fillRect(0, 0, 8, 8, QColor("#262626"))
            p.fillRect(8, 8, 8, 8, QColor("#262626"))
            p.end()
            self._checker_cache = px
        return self._checker_cache

    def _apply_photo_background(self):
        """Checkerboard behind transparent images, plain dark otherwise."""
        try:
            pix = self._current_pixmap
            has_alpha = pix is not None and not pix.isNull() and pix.hasAlphaChannel()
            if has_alpha and not self._checker_on:
                from PySide6.QtGui import QBrush
                pal = self.image_label.palette()
                pal.setBrush(QPalette.ColorRole.Window, QBrush(self._checker_pixmap()))
                self.image_label.setPalette(pal)
                self.image_label.setAutoFillBackground(True)
                self._checker_on = True
            elif not has_alpha and self._checker_on:
                self.image_label.setAutoFillBackground(False)
                self._checker_on = False
        except Exception:
            log_ignored()

    def _fit_source(self):
        """The pixmap _refit_image scales FROM. A photo larger than 4096px
        is downscaled once and cached: smooth-scaling a 50MP source on
        every wheel tick / resize was what made zooming feel dead (P2-4).
        _current_pixmap keeps the full-resolution original (info chip,
        rotation); "100%" mode on a >4096px photo shows the cached base —
        the only interactive option at that size anyway. The identity
        check makes a new file or a rotated pixmap recompute naturally."""
        pix = self._current_pixmap
        if pix is None or pix.isNull():
            return None
        if getattr(self, "_base_src", None) is not pix:
            base = pix
            longest = max(pix.width(), pix.height())
            if longest > 4096:
                s = 4096.0 / longest
                base = pix.scaled(
                    max(1, int(pix.width() * s)),
                    max(1, int(pix.height() * s)),
                    Qt.AspectRatioMode.KeepAspectRatio,
                    Qt.TransformationMode.SmoothTransformation)
            self._base_pixmap = base
            self._base_src = pix
        return self._base_pixmap

    def _refit_image(self):
        """Fit the still image / current animation frame into the media
        area, keeping its own aspect ratio, then apply the zoom multiplier.
        Fit modes (photos): "fit" (whole image in the window), "width"
        (fit to width, scroll vertically — the long-photo mode), "100"
        (1 media px = 1 screen px). The window never resizes to the media.
        When zoomed past the viewport, the scroll area lets the user pan
        by dragging (scrollbars are hidden)."""
        try:
            base = self._fit_source()          # <=4096px copy of the original
            if base is None:
                return
            scroll = getattr(self, "_image_scroll", None)
            if scroll is None:
                return
            vp = scroll.viewport().size()
            if vp.width() <= 0 or vp.height() <= 0:
                return
            pix = self._current_pixmap         # full-resolution original (geometry)
            if self._fit_mode == "width":
                tw = vp.width()
                th = max(1, int(pix.height() * vp.width() / pix.width()))
            elif self._fit_mode == "100":
                tw, th = pix.width(), pix.height()
            else:  # "fit"
                s = min(vp.width() / pix.width(), vp.height() / pix.height())
                tw = max(1, int(pix.width() * s))
                th = max(1, int(pix.height() * s))
            tw = max(1, int(tw * self._zoom))
            th = max(1, int(th * self._zoom))
            # Cache the scaled pixmap (P2-4): scaling a 50MP photo from
            # full resolution on every wheel tick / resize was the
            # expensive part. The key is the source pixmap + target
            # size, so a new file or rotation naturally misses.
            # Scale FROM THE BASE whenever the target needs no more pixels than
            # it has. _fit_source() built that base for exactly this (P2-4) but
            # its result was overwritten two lines above, so every wheel tick /
            # window-resize still smooth-scaled the full 50 MP original.
            src = base if max(tw, th) <= max(base.width(), base.height()) else pix
            key = (src.cacheKey(), tw, th)
            if getattr(self, "_scaled_key", None) == key \
                    and getattr(self, "_scaled_pixmap", None) is not None:
                disp = self._scaled_pixmap
            else:
                disp = src.scaled(QSize(tw, th), Qt.AspectRatioMode.KeepAspectRatio,
                                  Qt.TransformationMode.SmoothTransformation)
                self._scaled_pixmap = disp
                self._scaled_key = key
            self.image_label.setPixmap(disp)
            self.image_label.setFixedSize(disp.size())
        except Exception:
            log_ignored()

    def showEvent(self, event):
        super().showEvent(event)
        self._refit_image()
        self._position_overlays()
        self._apply_dark_titlebar()

    def resizeEvent(self, event):
        super().resizeEvent(event)
        self._refit_image()

    # ------------------------------------------------------------------ i18n
    def _apply_lang(self):
        s = self.strings
        # (D1) In Persian the whole window mirrors: toolbar, menus and
        # text run right-to-left. The splitter stays LTR so the sidebar
        # remains on the right, and the pill stays LTR (D4).
        self.setLayoutDirection(
            Qt.LayoutDirection.RightToLeft if self.lang == "fa"
            else Qt.LayoutDirection.LeftToRight)
        self._rebuild_toolbar()
        self._update_window_title()
        self.act_open.setToolTip(s["openFile"])
        self.act_folder.setToolTip(s["openFolder"])
        self.act_playlist.setToolTip(s["playlist"])
        self.act_zoom_in.setToolTip(s.get("zoomIn", "Zoom in"))
        self.act_zoom_out.setToolTip(s.get("zoomOut", "Zoom out"))
        self.act_zoom_fit.setToolTip(s.get("zoomFit", "Fit to window"))
        self.act_fit_width.setToolTip(s.get("fitWidth", "Fit to width"))
        self.act_fit_100.setToolTip(s.get("fit100", "Actual size (100%)"))
        self.act_rotate.setToolTip(s.get("rotate", "Rotate 90°"))
        self.act_autohide.setToolTip(s.get("autoHide", "Auto-hide controls"))
        self.act_bottombar.setToolTip(s.get("bottomBar", ""))
        # Toolbar buttons show NAMES, not icons (user request 2026-11-21);
        # short labels here, the full wording stays in the tooltips.
        for act, key in (
            (self.act_open, "tbOpen"), (self.act_folder, "tbFolder"),
            (self.act_playlist, "tbFiles"), (self.act_zoom_out, "tbZoomOut"),
            (self.act_zoom_fit, "tbFit"), (self.act_zoom_in, "tbZoomIn"),
            (self.act_fit_width, "tbFitWidth"), (self.act_fit_100, "tb1to1"),
            (self.act_rotate, "tbRotate"),
            (self.act_autohide, "tbAutoHide"),
            (self.act_bottombar, "tbBar"),
        ):
            act.setText(s.get(key, ""))
        self._btn_hide_sidebar.setToolTip(s.get("hidePlaylist", ""))
        self._sidebar_title.setText(s["playlist"])
        self.btn_prev.setToolTip(s["prev"])
        self.btn_next.setToolTip(s["next"])
        self.btn_play.setToolTip(s["play"])
        self.btn_mute.setToolTip(s["mute"])
        self.btn_loop.setToolTip(s["loop"])
        self.btn_fs.setToolTip(s["fullscreen"])
        self._update_fill_tooltip()
        # QPushButton renders PLAIN text: the old "<b>EN</b> | فارسی" showed the
        # tags literally. Label the button with the OTHER language instead
        # (that is what the "language" strings in i18n.py are for).
        self._lang_button.setText(s["language"])
        # Speed steps in Persian digits in fa mode (E5: UI numbers in
        # Persian digits); the current selection is preserved.
        try:
            cur = self.speed_combo.currentIndex()
            self.speed_combo.blockSignals(True)
            try:
                self.speed_combo.clear()
                for sp in SPEED_STEPS:
                    label = f"{sp}×"
                    if self.lang == "fa":
                        label = to_persian_digits(label)
                    self.speed_combo.addItem(label)
                self.speed_combo.setCurrentIndex(
                    cur if 0 <= cur < len(SPEED_STEPS) else 0)
            finally:
                self.speed_combo.blockSignals(False)
        except Exception:
            log_ignored()
        self.welcome_label.setText(s["welcome"])
        self._refresh_time_label()
        self._elide_sidebar_title()

    def _update_window_title(self):
        """Window title (F4): the current file's name, not just the app."""
        try:
            if self.playlist and 0 <= self.index < len(self.playlist):
                name = self.playlist[self.index].name
                self.setWindowTitle(f"{name} — {self.strings['appName']}")
                return
        except Exception:
            log_ignored()
        self.setWindowTitle(self.strings["appName"])

    def _apply_dark_titlebar(self):
        """Windows DWM immersive dark mode for the native title bar (F4).
        The window stays native (not frameless). Windows only, guarded."""
        if sys.platform != "win32":
            return
        try:
            import ctypes
            from ctypes import c_int, byref, sizeof
            hwnd = int(self.winId())
            value = c_int(1)
            ctypes.windll.dwmapi.DwmSetWindowAttribute(
                hwnd, 20, byref(value), sizeof(value))  # DWMWA_USE_IMMERSIVE_DARK_MODE
        except Exception:
            log_ignored()

    def _rebuild_toolbar(self):
        """Re-order the toolbar for the current language (D2).

        The list toggle must sit next to the panel it opens — the panel
        is on the right, so in Persian (RTL, first action = rightmost)
        the toggle goes first, and in English it goes last. Zoom tools
        sit between the two groups."""
        tb = getattr(self, "_toolbar", None)
        if tb is None:
            return
        tb.clear()
        zoom = [self.act_zoom_out, self.act_zoom_fit, self.act_zoom_in]
        if self.lang == "fa":
            tb.addAction(self.act_playlist)
            tb.addSeparator()
            for act in zoom:
                tb.addAction(act)
            tb.addWidget(self._zoom_label)
            tb.addAction(self.act_fit_width)
            tb.addAction(self.act_fit_100)
            tb.addAction(self.act_rotate)
            tb.addSeparator()
            tb.addAction(self.act_open)
            tb.addAction(self.act_folder)
        else:
            tb.addAction(self.act_open)
            tb.addAction(self.act_folder)
            tb.addSeparator()
            for act in zoom:
                tb.addAction(act)
            tb.addWidget(self._zoom_label)
            tb.addAction(self.act_fit_width)
            tb.addAction(self.act_fit_100)
            tb.addAction(self.act_rotate)
            tb.addSeparator()
            tb.addAction(self.act_playlist)
        tb.addSeparator()
        tb.addAction(self.act_bottombar)
        tb.addAction(self.act_autohide)
        tb.addWidget(self._lang_button)

    def _elide_sidebar_title(self):
        """Keep the panel title inside the panel (D3): elide it to the
        space left of the close button instead of letting it overlap."""
        try:
            from PySide6.QtGui import QFontMetrics
            title = self.strings.get("playlist", "")
            avail = max(40, self._sidebar.width() - 28 - 10 - 8 - 8)
            fm = QFontMetrics(self._sidebar_title.font())
            self._sidebar_title.setText(
                fm.elidedText(title, Qt.TextElideMode.ElideRight, avail))
        except Exception:
            log_ignored()

    def toggle_lang(self):
        self.lang = "en" if self.lang == "fa" else "fa"
        self.strings = get_strings(self.lang)
        self.settings.setValue("lang", self.lang)   # persist (2026-11-23)
        self._apply_lang()
        self._rebuild_playlist_view()

    # ------------------------------------------------------------------ prefs
    def _restore_prefs(self):
        try:
            vol = float(self.settings.value("volume", 0.85, type=float))
        except (TypeError, ValueError):
            vol = 0.85
        vol = max(0.0, min(1.0, vol)) if vol == vol else 0.85
        # (the engines pick the volume / mute up when they start)
        self.vol_slider.setValue(int(vol * 100))
        muted = bool(self.settings.value("muted", False, type=bool))
        self._muted = muted
        self._update_mute_button()
        # Decision 2026-11-23: the saved playback speed is restored at
        # startup (the combo/user change persists it; the per-file reset
        # in _play_index uses blocked signals so it cannot clobber it).
        try:
            speed = float(self.settings.value("speed", 1.0, type=float))
        except (TypeError, ValueError):
            speed = 1.0
        if speed in SPEED_STEPS:
            self.speed_combo.setCurrentIndex(SPEED_STEPS.index(speed))
            try:
                self._media_set_rate(speed)
            except Exception:
                log_ignored()
        # Auto-hide controls (user request 2026-11-16): on by default.
        # Forced back ON on launch (user request 2026-11-21, images 3/4):
        # a stored "off" from the old INSTANT-hide behaviour must not
        # defeat the new quiet slide-down idle UX. The eye-off toolbar
        # toggle still turns it off for the current session.
        self._auto_hide = True
        self.settings.setValue("autoHideControls", True)
        self.act_autohide.setChecked(True)
        # Bottom bar (user request 2026-11-21, image 3): visible by
        # default; a manual off keeps it hidden across restarts.
        self._bottom_bar_on = bool(
            self.settings.value("showBottomBar", True, type=bool))
        self.act_bottombar.setChecked(self._bottom_bar_on)
        if not self._bottom_bar_on:
            self.pill.hide()

    # ------------------------------------------------------------------ playlist
    def open_paths(self, paths):
        """Open many files/folders at once. Never raises, never blocks."""
        try:
            skipped = count_unsupported(paths)
            new_list = build_playlist(paths)
        except Exception:
            self.toast(self.strings["noMedia"])
            return
        if not new_list:
            self.toast(self.strings["noMedia"])
            return
        # Replace the playlist (a fresh "Open With" selection is a fresh list).
        self.playlist = new_list
        self.index = -1
        self._failed = set()
        self._rebuild_playlist_view()
        if skipped:
            self.toast(self.strings["skipped"].format(n=skipped))
        # One file opened -> playlist = its folder: start AT that file, not at
        # the first file of the folder (was _play_index(0)).
        self._play_index(start_index(paths, new_list))

    def append_paths(self, paths):
        """Drag & drop: append to the current playlist, deduped."""
        try:
            skipped = count_unsupported(paths)
            added = build_playlist(paths)
        except Exception:
            return
        existing = {str(p.resolve()) for p in self.playlist}
        fresh = []
        for p in added:
            try:
                key = str(p.resolve())
            except OSError:
                key = str(p)
            if key not in existing:
                existing.add(key)
                fresh.append(p)
        if not fresh:
            return
        was_empty = not self.playlist
        self.playlist.extend(fresh)
        self._rebuild_playlist_view()
        if skipped:
            self.toast(self.strings["skipped"].format(n=skipped))
        if was_empty:
            self._play_index(0)

    def _rebuild_playlist_view(self):
        """Rebuild the list in chunks (P2-3): a folder with thousands
        of files used to freeze the UI for seconds while every row was
        built synchronously. A newer rebuild cancels an in-flight one
        via the generation counter."""
        self._pl_gen = getattr(self, "_pl_gen", 0) + 1
        gen = self._pl_gen
        self.playlist_widget.clear()
        # Rows are rebuilt: forget the old row map and drop thumbnail work
        # that has not started yet (it was for rows that may be gone).
        self._thumbs.reset_rows()
        try:
            self._thumb_pool.clear()
        except Exception:
            log.debug("thumbnail pool clear failed", exc_info=True)
        self._thumbs.forget_queued()
        self._pl_items = list(enumerate(self.playlist))
        self._pl_pos = 0
        self._pl_kind_label = {
            KIND_IMAGE: self.strings.get("kindImage", "Image"),
            KIND_VIDEO: self.strings.get("kindVideo", "Video"),
            KIND_AUDIO: self.strings.get("kindAudio", "Audio"),
            KIND_ANIMATED: self.strings.get("kindAnimated", "GIF"),
        }
        self._build_playlist_chunk(gen)

    def _build_playlist_chunk(self, gen: int):
        """One chunk (150 rows) of the playlist build, then yield to
        the event loop so playback and input stay responsive."""
        if gen != getattr(self, "_pl_gen", 0):
            return  # superseded by a newer rebuild
        try:
            kind_label = self._pl_kind_label
            end = min(len(self._pl_items), self._pl_pos + 150)
            for i, p in self._pl_items[self._pl_pos:end]:
                kind = classify(p)
                # Line 1: the filename exactly as on disk (E5 — never
                # digit-converted). Line 2: kind + file size.
                try:
                    size = format_bytes(p.stat().st_size)
                except Exception:
                    size = "—"
                name = display_name(p)
                item = QListWidgetItem(f"{name}\n{kind_label.get(kind, '')} · {size}")
                key = str(p)
                item.setIcon(self._thumbs.get(key) or _qicon(KIND_ICON.get(kind, "image")))
                item.setData(Qt.ItemDataRole.UserRole, i)
                item.setData(Qt.ItemDataRole.UserRole + 1, str(p))
                item.setToolTip(str(p))  # full path on hover; list shows elided name
                item.setSizeHint(QSize(0, 56))
                self.playlist_widget.addItem(item)
                self._thumbs.add_row(key, self.playlist_widget.count() - 1)
            first_chunk = self._pl_pos == 0
            self._pl_pos = end
            if end < len(self._pl_items):
                if first_chunk:
                    # The first rows are on screen already: start their
                    # thumbnails without waiting for the whole list.
                    self._queue_visible_thumbs()
                QTimer.singleShot(0, lambda: self._build_playlist_chunk(gen))
            else:
                self._highlight_current()
                self._queue_visible_thumbs()
        except Exception:
            log.warning("playlist view build failed", exc_info=True)

    def _queue_visible_thumbs(self):
        """Queue thumbnails only for visible rows (+5 neighbours, E2).
        Work still waiting for a worker from an earlier scroll position is
        dropped first, so a fast scroll through thousands of photos does not
        decode every row it passed. The UI thread only sets icons."""
        try:
            if not self.playlist:
                return
            pl = self.playlist_widget
            count = pl.count()
            if count == 0:
                return
            vp = pl.viewport()
            first = pl.indexAt(vp.rect().topLeft()).row()
            last = pl.indexAt(vp.rect().bottomLeft()).row()
            if first < 0:
                first = 0
            if last < 0:
                last = min(first + 15, count - 1)
            self._thumb_pool.clear()        # stale, not-yet-started tasks
            self._thumbs.forget_queued()
            wanted = []
            for row in range(max(0, first - 5), min(count, len(self.playlist), last + 6)):
                p = self.playlist[row]
                if classify(p) in (KIND_IMAGE, KIND_ANIMATED):
                    wanted.append(str(p))
            for key in self._thumbs.to_queue(wanted):
                self._thumb_pool.start(ThumbTask(key, self._thumb_signals))
        except Exception:
            log.debug("thumbnail queueing failed", exc_info=True)

    def _on_thumb_loaded(self, path: str, image: QImage):
        # The worker emits a QImage; the QPixmap/QIcon conversion happens
        # HERE on the GUI thread (QPixmap is not thread-safe to create).
        try:
            self._thumbs.loaded(path, QIcon(QPixmap.fromImage(image)))
            if not self._thumb_apply_timer.isActive():
                self._thumb_apply_timer.start()
        except Exception:
            log.debug("thumbnail %s could not be stored", path, exc_info=True)

    def _on_thumb_failed(self, path: str):
        self._thumbs.load_failed(path)   # keeps its kind icon, never retried

    def _apply_pending_thumbs(self):
        """Set every icon finished since the last pass: O(1) row lookup
        through the path -> row map, instead of scanning the whole list
        once per thumbnail."""
        pl = self.playlist_widget
        for row, path, icon in self._thumbs.take_pending():
            try:
                item = pl.item(row)
                if item is not None and item.data(Qt.ItemDataRole.UserRole + 1) == path:
                    item.setIcon(icon)
            except Exception:
                log.debug("thumbnail row %s could not be updated", row, exc_info=True)

    def _highlight_current(self):
        # SingleSelection: setCurrentRow() selects that row and deselects the
        # rest. The old loop called item.setSelected() on EVERY row (O(n) per
        # Next/Prev — noticeable with thousands of files).
        pl = self.playlist_widget
        if 0 <= self.index < pl.count():
            pl.setCurrentRow(self.index)
        else:
            pl.clearSelection()
        try:
            self._list_delegate.current_row = self.index
            self.playlist_widget.viewport().update()
        except Exception:
            log_ignored()

    def _on_playlist_clicked(self, item):
        idx = item.data(Qt.ItemDataRole.UserRole)
        if isinstance(idx, int) and idx != self.index:
            # Clicking the row that is already playing does nothing:
            # otherwise a double-click replayed the file from the start.
            self._play_index(idx)

    # ------------------------------------------------------------------ playback
    def _play_index(self, idx: int):
        if not self.playlist or idx < 0 or idx >= len(self.playlist):
            return
        self._flush_frame_log()
        self.index = idx
        self._attempts.begin()
        path = self.playlist[idx]
        kind = classify(path)
        # --- (B2) reset ALL state from the previous file, before showing
        # the new one: duration, position, zoom, fit, rotation, speed,
        # error. A photo must never show the previous video's "0:00 / 1:45".
        self._zoom = 1.0
        self._fit_mode = "fit"
        self._rotation = 0
        self._tall_mode = False
        self._video_sized_index = -1
        self._nominal_fps = 0.0  # never report the previous file's fps
        self._auto_fs = False    # each file starts in the windowed state
        # A pending single-click from the PREVIOUS file must not pause
        # (or fullscreen) the new one after it plays.
        self._clicks.reset()
        if not self._aspect_remember:
            self._aspect = AUTO   # the right-click ratio is per file by default
        self._update_zoom_label()
        try:
            if self._player is not None:
                self._player.setPlaybackRate(1.0)
            if 1.0 in SPEED_STEPS:
                # Block the combo's signals while resetting it: the
                # reset is not a user change, and _on_speed_changed
                # would otherwise silently overwrite the saved speed
                # in QSettings with 1.0 on every file change (P1-2).
                self.speed_combo.blockSignals(True)
                try:
                    self.speed_combo.setCurrentIndex(SPEED_STEPS.index(1.0))
                finally:
                    self.speed_combo.blockSignals(False)
        except Exception:
            log_ignored()
        try:
            self.seek_slider.setRange(0, 0)
            self.seek_slider.setValue(0)
        except Exception:
            log_ignored()
        self._last_time_sec = -1
        self._last_slider_ms = 0.0
        self._refresh_time_label()
        self._update_controls_for_kind(kind)
        self._highlight_current()
        self._update_window_title()
        self._update_info_chip()
        self._on_user_activity()
        try:
            if kind in (KIND_VIDEO, KIND_AUDIO):
                self._play_media_file(path, kind)
            elif kind == KIND_ANIMATED:
                self._show_animated(path)
            elif kind == KIND_IMAGE:
                self._show_image(path)
            else:
                raise ValueError(f"unsupported: {path}")
        except Exception:
            self._on_file_failed(path)
        # The info chip needs the just-loaded media (photo resolution is
        # only known after _show_image/_show_animated ran).
        self._update_info_chip()

    def _on_file_failed(self, path: Path):
        """A file could not be played: show an error page (never a black
        screen), a toast, then skip to the next file that has not failed.

        Handled once per play ATTEMPT (AttemptGate), not once per file: a
        file that fails again later (the user went back to it, or loop
        replayed it) is handled again instead of being ignored. Skipping
        never revisits failed files, so this cannot loop."""
        if not self._attempts.claim_failure():
            return  # the engine reported the same failure again
        log.warning("Could not play %s", path)
        if 0 <= self.index < len(self.playlist):
            self._failed.add(self.index)
        self._show_error_page(path)
        if len(self._failed) >= len(self.playlist):
            self.toast(self.strings["allFailed"])
            self._show_welcome()
            return
        self.toast(self.strings["corrupt"].format(name=path.name))
        # Advance after a short beat so the user can read the toast. If the
        # user picks another file (or the same one again) inside that
        # window, the pending advance must not override their choice.
        self._failed_index = self.index
        self._failed_seq = self._attempts.seq
        QTimer.singleShot(700, self._advance_after_failure)

    def _show_error_page(self, path: Path):
        """Stop every engine and show "can't play" instead of their
        (black) surfaces."""
        self._stop_vlc()
        self._qt_stop(detach=True)
        self._stop_movie()
        try:
            self.error_label.setText(
                "\u26a0\n" + self.strings["cantPlay"].format(name=path.name))
            self.stack.setCurrentWidget(self.error_label)
            self.stack.show()
            self.welcome_label.hide()
            self._update_play_button()
        except Exception:
            log.debug("error page could not be shown", exc_info=True)

    def _advance_after_failure(self):
        if not self._attempts.is_current(self._failed_seq):
            return  # user already moved on — do not override them
        nxt = next_unfailed(self.index, len(self.playlist), self._failed)
        if nxt is None:
            return
        self._play_index(nxt)

    def _play_media_file(self, path: Path, kind: str):
        self._stop_movie()
        self._release_image_memory()   # leaving the photo view: free its pixmaps
        self._stop_vlc()
        self._qt_stop(detach=True)     # no-op until the Qt stack exists
        if kind == KIND_AUDIO:
            # Audio has no video surface to stall the GUI thread: the Qt
            # player handles it (and keeps its QAudioOutput volume path).
            self.stack.setCurrentWidget(self.audio_label)
            self.audio_label.setText(f"🎵\n{path.name}")
            self.stack.show()
            self.welcome_label.hide()
            self.player.setSource(QUrl.fromLocalFile(str(path)))  # creates the Qt stack on first use
            self.player.play()
        elif self._vlc_play(path):
            self.stack.setCurrentWidget(self._vlc_host)
            self.stack.show()
            self.welcome_label.hide()
            self._vlc_fill_apply()
        else:
            # VLC missing or failed for this file: Qt engine fallback.
            self._ensure_qt_video()
            self.stack.setCurrentWidget(self.video_widget)
            self.stack.show()
            self.welcome_label.hide()
            self.player.setSource(QUrl.fromLocalFile(str(path)))
            self.player.play()
        self._update_play_button()

    def _show_image(self, path: Path):
        self._qt_stop()
        self._stop_vlc()
        self._stop_movie()
        pix = self._load_pixmap(path)
        if pix is None or pix.isNull():
            raise ValueError(f"unreadable image: {path}")
        self._current_pixmap = pix
        self._apply_photo_background()
        # Long-photo exception (C2): taller than 1:2 or wider than 3:1.
        # Window width = min(photo width, 720), height = 90% of the
        # screen, default fit-to-width with vertical scroll; the window
        # is NOT aspect-locked in this mode.
        if is_tall_or_wide(pix.width(), pix.height()):
            self._tall_mode = True
            self._fit_mode = "width"
            try:
                avail = self._screen_avail()
                media_w = min(pix.width(), 720)
                media_h = int(avail.height() * 0.90) if avail is not None else 900
                self._resize_window_to_media(media_w, media_h)
            except Exception:
                log_ignored()
        else:
            self._tall_mode = False
            w, h = _fit_size(pix.width(), pix.height(), self._screen_avail())
            self._resize_window_to_media(w, h)
        self._refit_image()
        self.stack.setCurrentWidget(self._image_scroll)
        self.stack.show()
        self.welcome_label.hide()
        self._update_play_button()

    def _show_animated(self, path: Path):
        """GIF/APNG: decode frames lazily with Pillow, one frame at a time
        on a timer. Only one frame is ever in memory, and every frame goes
        through the same KeepAspectRatio fit as a still image — so a GIF
        can no longer fill/crop the window or hang the app."""
        self._qt_stop()
        self._stop_vlc()
        self._stop_movie()
        frames = 0
        first_size = None
        try:
            from PIL import Image
            im = Image.open(path)
            frames = int(getattr(im, "n_frames", 1) or 1)
            first_size = im.size
        except Exception:
            im = None
        if im is None or frames <= 1:
            # Not really animated (or Pillow can't read it): first frame still.
            if im is not None:
                try:
                    im.close()
                except Exception:
                    log_ignored()
            pix = self._load_pixmap(path)
            if pix is None or pix.isNull():
                raise ValueError(f"unreadable animation: {path}")
            self._current_pixmap = pix
            self._apply_photo_background()
            if first_size is None:
                first_size = (pix.width(), pix.height())
            if is_tall_or_wide(first_size[0], first_size[1]):
                self._tall_mode = True
                self._fit_mode = "width"
            else:
                w, h = _fit_size(first_size[0], first_size[1], self._screen_avail())
                self._resize_window_to_media(w, h)
            self._refit_image()
            self.stack.setCurrentWidget(self._image_scroll)
        else:
            self._anim_im = im
            self._anim_n = frames
            self._anim_index = 0
            self._current_pixmap = None
            self._show_anim_frame(0)
            self.stack.setCurrentWidget(self._image_scroll)
            if first_size:
                w, h = _fit_size(first_size[0], first_size[1], self._screen_avail())
                self._resize_window_to_media(w, h)
        self.stack.show()
        self.welcome_label.hide()
        self._update_play_button()

    def _show_anim_frame(self, idx: int):
        """Show frame `idx` of the open animation, then arm the timer for
        the next frame using this frame's own duration."""
        im = self._anim_im
        if im is None:
            return
        try:
            im.seek(idx)
        except Exception:
            try:
                im.seek(0)
                idx = 0
            except Exception:
                return
        self._anim_index = idx
        try:
            dur = int(im.info.get("duration", 100) or 100)
        except Exception:
            dur = 100
        dur = max(20, min(10000, dur))   # was capped at 1 s: slow GIFs played too fast
        try:
            frame = im.convert("RGBA")
            if max(frame.width, frame.height) > 1280:
                from PIL import Image as _Image
                s = 1280 / max(frame.width, frame.height)
                # BILINEAR, not LANCZOS: this downscale runs on every
                # frame on the UI thread, and the quality difference
                # at this size is invisible (P2-5).
                frame = frame.resize(
                    (max(1, int(frame.width * s)), max(1, int(frame.height * s))),
                    _Image.BILINEAR)
            self._current_pixmap = self._pil_rgba_to_pixmap(frame)
            self._apply_photo_background()
            self._refit_image()
            self._anim_fails = 0
            self._anim_timer.start(dur)
        except Exception:
            # Broken frame: never decode-crash and never spin on the same
            # frame — advance once; after two consecutive failures stop
            # the animation and leave the last good frame on screen.
            log.warning("animation frame %s failed to decode", idx,
                        exc_info=True)
            self._anim_fails += 1
            if self._anim_fails >= 2:
                try:
                    self._anim_timer.stop()
                except Exception:
                    log_ignored()

    def _advance_anim_frame(self):
        if self._anim_im is None or self._anim_n <= 1:
            return
        nxt = self._anim_index + 1
        if nxt >= self._anim_n:
            nxt = 0
        self._show_anim_frame(nxt)

    @staticmethod
    def _pil_rgba_to_pixmap(rgba) -> QPixmap | None:
        try:
            data = rgba.tobytes("raw", "RGBA")
            qimg = QImage(data, rgba.width, rgba.height,
                          rgba.width * 4, QImage.Format.Format_RGBA8888).copy()
            if qimg.isNull():
                return None
            return QPixmap.fromImage(qimg)
        except Exception:
            return None

    def _load_pixmap(self, path: Path) -> QPixmap | None:
        # 1) Qt first (fast, handles EXIF orientation via AutoTransform).
        try:
            reader = QImageReader(str(path))
            reader.setAutoTransform(True)
            if reader.canRead():
                img = reader.read()
                if img is not None and not img.isNull():
                    return QPixmap.fromImage(img)
        except Exception:
            log_ignored()
        # 2) Pillow fallback (heic/heif/avif/webp and anything Qt misses).
        try:
            _ensure_pil_plugins()
            from PIL import Image, ImageOps
            with Image.open(path) as im:
                im.load()
                disp = ImageOps.exif_transpose(im)
                rgba = disp.convert("RGBA")
                data = rgba.tobytes("raw", "RGBA")
                qimg = QImage(data, rgba.width, rgba.height,
                              rgba.width * 4, QImage.Format.Format_RGBA8888).copy()
                if not qimg.isNull():
                    return QPixmap.fromImage(qimg)
        except Exception:
            log.warning("could not decode %s", path, exc_info=True)
            return None
        return None

    def _stop_movie(self):
        """Stop any running animation and release its file handle."""
        try:
            self._anim_timer.stop()
        except Exception:
            log_ignored()
        if self._anim_im is not None:
            try:
                self._anim_im.close()
            except Exception:
                log_ignored()
            self._anim_im = None
        self._anim_n = 0
        self._anim_index = 0

    def _show_welcome(self):
        self._qt_stop()
        self._stop_vlc()
        self._stop_movie()
        self._release_image_memory()
        self.stack.hide()
        self.welcome_label.setText(self.strings["welcome"])
        self.welcome_label.show()
        try:
            self._idle_timer.stop()
            if self._bottom_bar_on:
                self.pill.show()
            if not self._is_fullscreen:
                self._toolbar.show()
        except Exception:
            log_ignored()

    # --- Qt Multimedia, created on first use -----------------------------------
    @property
    def player(self):
        """The QMediaPlayer (created on first use: _ensure_qt_media)."""
        self._ensure_qt_media()
        return self._player

    @property
    def audio_out(self):
        self._ensure_qt_media()
        return self._audio_out

    def _ensure_qt_media(self):
        """Create the Qt multimedia stack the first time it is needed: audio
        files, or video when libVLC is missing / fails on a file. Photo and
        libVLC-video sessions never load it, which saves start-up time and
        tens of MB of RAM (backend plugin, FFmpeg DLLs, audio-device scan)."""
        if self._player is not None:
            return
        from PySide6.QtMultimedia import QAudioOutput, QMediaPlayer
        player = QMediaPlayer(self)
        audio = QAudioOutput(self)
        player.setAudioOutput(audio)
        player.positionChanged.connect(self._on_position)
        player.durationChanged.connect(self._on_duration)
        player.mediaStatusChanged.connect(self._on_media_status)
        player.errorOccurred.connect(self._on_player_error)
        self._player = player
        self._audio_out = audio
        try:   # carry the user's current volume / mute over
            audio.setVolume(self.vol_slider.value() / 100.0)
            audio.setMuted(bool(self._muted))
        except Exception:
            log_ignored()
        self._wire_qt_sink()

    def _ensure_qt_video(self):
        """Create the Qt video surface (fallback engine only)."""
        if self.video_widget is not None:
            return
        from PySide6.QtMultimediaWidgets import QVideoWidget
        self._ensure_qt_media()
        vw = QVideoWidget()
        vw.setAspectRatioMode(Qt.AspectRatioMode.KeepAspectRatioByExpanding
                              if self._video_fill
                              else Qt.AspectRatioMode.KeepAspectRatio)
        vw.setSizePolicy(QSizePolicy.Policy.Expanding, QSizePolicy.Policy.Expanding)
        vw.installEventFilter(self)
        try:
            vw.setMouseTracking(True)
        except Exception:
            log_ignored()
        self.video_widget = vw
        self.stack.addWidget(vw)
        self._player.setVideoOutput(vw)

    def _qt_stop(self, detach: bool = False):
        """Stop the Qt player if it exists (never creates it)."""
        p = self._player
        if p is None:
            return
        try:
            p.stop()
            if detach:
                p.setSource(QUrl())  # detach any previous media
        except Exception:
            log_ignored()

    def _release_image_memory(self):
        """Drop the decoded photo when leaving the image view: a 50 MP photo
        is ~200 MB as a pixmap plus its downscaled / zoomed copies, and all
        of that stayed alive while a video played."""
        self._current_pixmap = None
        self._base_pixmap = None
        self._base_src = None
        self._scaled_pixmap = None
        self._scaled_key = None
        try:
            self.image_label.clear()
        except Exception:
            log_ignored()

    @staticmethod
    def _new_vlc_instance():
        """A lean libVLC instance (no statistics / snapshot preview / console
        chatter). The old single option is the fallback, so an option this
        libVLC build does not know can never disable the engine."""
        for opts in (("--no-video-title-show", "--no-stats",
                      "--no-snapshot-preview", "--quiet"),
                     ("--no-video-title-show",)):
            try:
                inst = _vlc.Instance(*opts)
                if inst is not None:
                    return inst
            except Exception:
                log.debug("libVLC rejected options %s", opts, exc_info=True)
        raise RuntimeError("libVLC instance could not be created")

    # --- libVLC video engine -------------------------------------------------
    def _vlc_active(self) -> bool:
        """True while libVLC owns the current media (video only)."""
        return bool(self._vlc_media_active and self._vlc_player is not None
                    and _vlc is not None)

    def _media_duration(self) -> int:
        if self._vlc_active():
            try:
                return int(self._vlc_player.get_length())
            except Exception:
                return 0
        p = self._player
        return p.duration() if p is not None else 0

    def _media_position(self) -> int:
        if self._vlc_active():
            try:
                return int(self._vlc_player.get_time())
            except Exception:
                return 0
        p = self._player
        return p.position() if p is not None else 0

    def _media_is_playing(self) -> bool:
        if self._vlc_active():
            try:
                return self._vlc_player.get_state() == _vlc.State.Playing
            except Exception:
                return False
        try:
            p = self._player
            return p is not None and \
                p.playbackState() == _qmp().PlaybackState.PlayingState
        except Exception:
            return False

    def _media_set_position(self, ms: int) -> None:
        if self._vlc_active():
            try:
                self._vlc_player.set_time(int(ms))
            except Exception:
                log_ignored()
        else:
            try:
                if self._player is not None:
                    self._player.setPosition(int(ms))
            except Exception:
                log_ignored()

    def _media_set_rate(self, rate: float) -> None:
        if self._vlc_active():
            try:
                self._vlc_player.set_rate(float(rate))
            except Exception:
                log_ignored()
        else:
            try:
                if self._player is not None:
                    self._player.setPlaybackRate(float(rate))
            except Exception:
                log_ignored()

    def _vlc_play(self, path: Path) -> bool:
        """Play `path` through libVLC (set_hwnd into video_widget).

        libvlc renders on its OWN thread: the GUI thread is never blocked
        by video painting, which is the whole reason this engine exists
        (see choose_video_engine). Returns False so the caller falls back
        to the Qt engine when python-vlc/libvlc is missing or errors."""
        # (also honours ONYXVIEW_VIDEO_ENGINE=qt, which was never consulted)
        if self._video_engine != "vlc" or _load_vlc() is None:
            return False
        try:
            if self._vlc_inst is None:
                self._vlc_inst = self._new_vlc_instance()
            if self._vlc_player is None:
                self._vlc_player = _vlc.MediaPlayer(self._vlc_inst)
                # Host in the dedicated native QFrame (see _build_ui):
                # embedding into QVideoWidget itself black-screens because
                # QVideoWidget manages its own native surface.
                self._vlc_player.set_hwnd(int(self.vlc_frame.winId()))
                # Without this, libvlc's own child window swallows every
                # mouse event over the video and Qt never sees them — the
                # hidden controls could never wake up. With it, mouse (and
                # key) events are forwarded to the embedding window.
                try:
                    self._vlc_player.video_set_mouse_input(False)
                    self._vlc_player.video_set_key_input(False)
                except Exception:
                    log_ignored()
            media = self._vlc_inst.media_new(str(path))
            self._vlc_player.set_media(media)
            self._last_vlc_dur = 0
            self._vlc_video_sized = False
            self._vlc_media_active = True
            self._vlc_player.play()
            # Apply the persisted per-session volume / mute / speed.
            try:
                self._vlc_player.audio_set_volume(int(self.vol_slider.value()))
                self._vlc_player.audio_set_mute(bool(self._muted))
                idx = self.speed_combo.currentIndex()
                if 0 <= idx < len(SPEED_STEPS):
                    self._vlc_player.set_rate(SPEED_STEPS[idx])
            except Exception:
                log_ignored()
            self._cursor_prev = None
            self._apply_aspect_vlc()           # right-click ratio (None resets)
            self._vlc_timer.start()            # duration / position / state (250 ms)
            self._mouse_timer.start()          # click / wake-on-move polling (50 ms)
            return True
        except Exception:
            log.warning("libVLC could not play %s", path, exc_info=True)
            self._stop_vlc()
            return False

    def _stop_vlc(self):
        """Stop any VLC playback and keep the player object for reuse."""
        self._vlc_media_active = False
        self._last_vlc_dur = 0
        self._clicks.reset()
        for name in ("_mouse_timer", "_vlc_timer"):
            timer = getattr(self, name, None)
            if timer is not None:
                timer.stop()
        try:
            if self._vlc_player is not None:
                self._vlc_player.stop()
                self._vlc_player.set_media(None)
        except Exception:
            log_ignored()

    def _vlc_tick(self):
        """250ms poll for duration/position/state of the VLC engine."""
        if not self._vlc_active():
            return
        try:
            dur = int(self._vlc_player.get_length())
            if dur > 0 and dur != self._last_vlc_dur:
                self._last_vlc_dur = dur
                self._on_duration(dur)
            pos = int(self._vlc_player.get_time())
            self._on_position(pos if pos >= 0 else 0)
            state = self._vlc_player.get_state()
            if state != getattr(self, "_last_vlc_state", None):
                self._last_vlc_state = state
                self._update_play_button()
            if state == _vlc.State.Error:
                # Every failure, including a REPEAT failure of a file that
                # failed before, goes to the error page + skip (the old
                # "index not in _failed" guard left a black screen).
                self._stop_vlc()
                if self.playlist and 0 <= self.index < len(self.playlist):
                    self._on_file_failed(self.playlist[self.index])
                return
            if state == _vlc.State.Ended:
                self._vlc_media_ended()
                return
            if not self._vlc_video_sized and dur > 0:
                w, h = self._vlc_player.video_get_size(0)
                if w > 0 and h > 0:
                    self._vlc_video_sized = True
                    self._video_sized_index = self.index
                    ww, wh = _fit_size(w, h, self._screen_avail())
                    self._resize_window_to_media(ww, wh)
                    self._apply_aspect_vlc()   # the vout exists now
                    self._vlc_fill_apply()
                    self._update_info_chip()
        except Exception:
            log_ignored()

    def _vlc_media_ended(self):
        """VLC reached EndOfMedia: route through the same loop/next logic
        as the Qt engine. _stop_vlc clears the active flag first, so the
        next tick cannot re-fire this."""
        self._stop_vlc()
        if not self.playlist or not (0 <= self.index < len(self.playlist)):
            return
        if self._loop:
            self._play_index(self.index)
        elif self.index + 1 < len(self.playlist):
            self.next_file()
        else:
            # Loop OFF at the end of the list (decision 2026-11-23): stay
            # on the last file instead of wrapping to file 0. Manual
            # Next/Prev still wrap; only AUTO-advance stops here.
            self._update_play_button()

    # --- mouse polling for the libvlc surface (Windows only) ---------------
    @staticmethod
    def _cursor_in_widget(w, gpos) -> bool:
        """True if the GLOBAL point `gpos` is inside widget `w`.

        Pure Qt coordinates (QCursor.pos / mapFromGlobal): DPI-correct and
        relative to the widget itself. The old helpers mixed Win32
        GetWindowRect (OUTER frame incl. title bar, physical px) with Qt
        client-area logical px, clipped the oversized fill-mode frame to the
        WINDOW instead of the video host (so the toolbar counted as "video"),
        and computed the pill rectangle with a wrong mapTo() call that was
        never converted to screen coordinates — so `over_pill` was always
        False and a click on a pill button was ALSO treated as a click on
        the video (pause/play ~0.5 s later).
        """
        try:
            return bool(w is not None and w.isVisible()
                        and w.rect().contains(w.mapFromGlobal(gpos)))
        except Exception:
            return False

    @staticmethod
    def _primary_button_down() -> bool:
        """Physical PRIMARY mouse button is down (honours swapped buttons).

        GetAsyncKeyState reports physical buttons; SM_SWAPBUTTON (23) says
        whether the primary one is the right button.
        """
        if _user32 is None:
            return False
        try:
            vk = 0x02 if _user32.GetSystemMetrics(23) else 0x01
            return bool(_user32.GetAsyncKeyState(vk) & 0x8000)
        except Exception:
            return False

    @staticmethod
    def _secondary_button_down() -> bool:
        """Physical SECONDARY mouse button is down (honours swapped buttons)."""
        if _user32 is None:
            return False
        try:
            vk = 0x01 if _user32.GetSystemMetrics(23) else 0x02
            return bool(_user32.GetAsyncKeyState(vk) & 0x8000)
        except Exception:
            return False

    def _poll_video_mouse(self):
        """libvlc's child window swallows Qt mouse events over the video, so
        wake-on-move, click = play/pause and double-click = fullscreen are
        polled here every 50 ms (QTimer, running only while libVLC owns the
        media). No global hook: the old WH_MOUSE_LL hook ran a Python
        callback on every system-wide mouse move. Clicks are button EDGES
        (see clicks.ClickDetector), not the unreliable "pressed since last
        call" bit sampled at 250 ms — a fast double-click used to be one click.
        """
        if not self._vlc_active() or not self.isVisible():
            return
        try:
            now = time.monotonic()
            gpos = QCursor.pos()
            inside_win = self.rect().contains(self.mapFromGlobal(gpos))
            moved = self._cursor_prev is not None and gpos != self._cursor_prev
            self._cursor_prev = gpos if inside_win else None
            if inside_win and moved and now - self._last_wake >= 0.08:
                self._last_wake = now
                self._on_user_activity()

            # The click that merely ACTIVATES the window must not toggle, and a
            # press while another window is active is never ours.
            active = self.isActiveWindow()
            just_activated = active and not self._active_prev
            self._active_prev = active
            # Poll fast only while the user can actually be clicking here
            # (fewer wake-ups while the window is in the background).
            want = 50 if active else 200
            if self._mouse_timer.interval() != want:
                self._mouse_timer.setInterval(want)

            over_pill = self._cursor_in_widget(self.pill, gpos)
            hovering = (not over_pill) and self._cursor_in_widget(self._vlc_host, gpos)
            usable = active and not just_activated
            event = self._clicks.feed(now, self._primary_button_down(),
                                      hovering, usable)
            if event == "double":
                self.toggle_fullscreen()
            elif event == "single":
                self._video_single_click()
            # Right button -> the "format" menu (libvlc swallows Qt's own
            # context-menu event over the video).
            if self._menu_click.feed(self._secondary_button_down(), hovering, usable):
                self._show_video_menu(gpos)
        except Exception:
            log.debug("video mouse poll failed", exc_info=True)

    # --- right-click video menu: playback "format" (frame ratio) ------------
    def _digits(self, text: str) -> str:
        return to_persian_digits(text) if self.lang == "fa" else text

    def _aspect_text(self) -> str:
        """'16:9 · Crop' for the info chip / toast; '' while Auto."""
        a = self._aspect
        if not a.active:
            return ""
        key = {MODE_STRETCH: "modeStretch", MODE_CROP: "modeCrop",
               MODE_CANVAS: "modeCanvas"}.get(a.mode, "")
        return self._digits(f"{a.label} · {self.strings.get(key, '')}")

    def _apply_aspect_vlc(self):
        """Hand the current ratio to libVLC (None resets it): stretch ->
        aspect ratio, crop -> crop geometry, frame -> crop while Fill is on."""
        if not self._vlc_active():
            return
        aspect_ratio, crop = vlc_settings(self._aspect, self._video_fill)
        p = self._vlc_player
        try:
            p.video_set_aspect_ratio(aspect_ratio)
        except Exception:
            log.debug("video_set_aspect_ratio failed", exc_info=True)
        try:
            p.video_set_crop_geometry(crop)
        except Exception:
            log.debug("video_set_crop_geometry failed", exc_info=True)

    def _set_aspect(self, asp, notify: bool = True):
        self._aspect = asp if asp.active else AUTO
        if self._aspect_remember:
            self.settings.setValue("aspect", self._aspect.to_setting())
        self._apply_aspect_vlc()
        self._vlc_fill_apply()
        self._update_info_chip()
        if notify:
            self.toast(self._aspect_text() or self.strings["ratioReset"])

    def _on_aspect_remember(self, on: bool):
        self._aspect_remember = bool(on)
        self.settings.setValue("aspectRemember", self._aspect_remember)
        if self._aspect_remember:
            self.settings.setValue("aspect", self._aspect.to_setting())
        else:
            self.settings.remove("aspect")

    def _show_video_menu(self, gpos=None):
        """Right-click menu of the video (also the A key)."""
        try:
            if not (0 <= self.index < len(self.playlist)) \
                    or classify(self.playlist[self.index]) != KIND_VIDEO:
                return
            if self._video_menu is not None:
                self._video_menu.close()
            menu = self._build_video_menu()
            self._video_menu = menu
            menu.popup(gpos if gpos is not None else QCursor.pos())
        except Exception:
            log.warning("video menu failed", exc_info=True)

    def _build_video_menu(self):
        s = self.strings
        a = self._aspect
        on_vlc = self._vlc_active()
        rtl = self.layoutDirection() == Qt.LayoutDirection.RightToLeft
        arrow = "◂" if rtl else "▸"        # the style's own arrow is hidden (QSS)
        menu = QMenu(self)
        menu.setLayoutDirection(self.layoutDirection())

        def item(parent, text, checked, slot):
            act = parent.addAction(("✓  " if checked else "     ") + text)
            act.triggered.connect(lambda _checked=False, f=slot: f())
            return act

        if not on_vlc:
            hint = menu.addAction(s["ratioNeedsVlc"])
            hint.setEnabled(False)
            menu.addSeparator()
        item(menu, s["ratioAuto"], not a.active, lambda: self._set_aspect(AUTO))
        menu.addSeparator()
        for mode, key in ((MODE_STRETCH, "ratioStretch"), (MODE_CROP, "ratioCrop"),
                          (MODE_CANVAS, "ratioCanvas")):
            sub = menu.addMenu(f"{s[key]}   {arrow}")
            sub.setLayoutDirection(self.layoutDirection())
            sub.setEnabled(on_vlc)
            is_preset = False
            for gi, group in enumerate(PRESET_GROUPS):
                if gi:
                    sub.addSeparator()
                for label, w, h in group:
                    checked = a.mode == mode and a.same_ratio(w, h)
                    is_preset = is_preset or checked
                    item(sub, self._digits(label), checked,
                         lambda m=mode, w=w, h=h: self._set_aspect(Aspect(m, w, h)))
            sub.addSeparator()
            custom_on = a.active and a.mode == mode and not is_preset
            text = s["ratioCustom"] + (f"  ({self._digits(a.label)})" if custom_on else "")
            item(sub, text, custom_on, lambda m=mode: self._ask_custom_aspect(m))
        menu.addSeparator()
        item(menu, s["ratioRemember"], self._aspect_remember,
             lambda: self._on_aspect_remember(not self._aspect_remember))
        return menu

    def _ask_custom_aspect(self, mode: str):
        """Manual ratio: a small dialog that validates while you type."""
        s = self.strings
        dlg = QDialog(self)
        dlg.setWindowTitle(s["ratioDlgTitle"])
        dlg.setLayoutDirection(self.layoutDirection())
        dlg.setMinimumWidth(360)
        # self-contained dark style (the app stylesheet has no dialog rules)
        dlg.setStyleSheet(
            "QDialog { background: #0A0A0C; }"
            "QLabel { color: #E4E4E7; font-size: 13px; }"
            "QLineEdit { background: rgba(255,255,255,0.07); color: #F4F4F5; "
            "border: 1px solid rgba(255,255,255,0.14); border-radius: 8px; "
            "padding: 6px 10px; font-size: 15px; selection-background-color: #3B82F6; }"
            "QLineEdit:focus { border: 1px solid #5E9AF4; }"
            "QPushButton { background: #1C1C21; color: #FFFFFF; "
            "border: 1px solid rgba(255,255,255,0.12); border-radius: 8px; "
            "padding: 6px 16px; min-width: 70px; }"
            "QPushButton:hover { background: #26262D; }"
            "QPushButton#okButton { background: #3B82F6; border: none; }"
            "QPushButton#okButton:hover { background: #4D87E8; }"
            "QPushButton#okButton:disabled { background: #1E3A6E; color: #8FA3C7; }")
        lay = QVBoxLayout(dlg)
        hint = QLabel(s["ratioDlgHint"])
        hint.setWordWrap(True)
        edit = QLineEdit()
        edit.setLayoutDirection(Qt.LayoutDirection.LeftToRight)   # ratios read LTR
        edit.setText(self._last_custom_ratio or "16:9")
        edit.selectAll()
        status = QLabel("")
        row = QHBoxLayout()
        ok = QPushButton(s["ratioApply"])
        ok.setObjectName("okButton")
        ok.setDefault(True)
        cancel = QPushButton(s["ratioCancel"])
        row.addStretch(1)
        row.addWidget(cancel)
        row.addWidget(ok)
        lay.addWidget(hint)
        lay.addWidget(edit)
        lay.addWidget(status)
        lay.addLayout(row)

        def check(_text=""):
            r = parse_ratio(edit.text())
            ok.setEnabled(r is not None)
            if r is not None:
                status.setText(self._digits("=  " + format_ratio(*r)))
            else:
                status.setText(s["ratioDlgInvalid"] if edit.text().strip() else "")

        edit.textChanged.connect(check)
        edit.returnPressed.connect(ok.click)
        ok.clicked.connect(dlg.accept)
        cancel.clicked.connect(dlg.reject)
        check()
        edit.setFocus()
        if dlg.exec():
            r = parse_ratio(edit.text())
            if r is not None:
                self._last_custom_ratio = edit.text().strip()
                self.settings.setValue("aspectCustom", self._last_custom_ratio)
                self._set_aspect(Aspect(mode, r[0], r[1]))

    def _video_single_click(self):
        """A single click on the video: play/pause (like the button)."""
        if not self._vlc_active():
            return
        try:
            if self._vlc_player.get_state() == _vlc.State.Playing:
                self._vlc_player.pause()
            else:
                self._vlc_player.play()
            self._update_play_button()
        except Exception:
            log_ignored()

    # --- fill (crop) vs fit (letterbox) + auto-fullscreen -------------------
    def _on_fill_toggled(self, checked: bool):
        self._video_fill = bool(checked)
        self.settings.setValue("videoFill", self._video_fill)
        self._update_fill_tooltip()
        self._apply_video_fill()
        self._apply_aspect_vlc()   # "frame" mode follows Fit / Fill

    def _update_fill_tooltip(self):
        try:
            key = "fitMode" if self._video_fill else "fillMode"
            self.btn_fill.setToolTip(self.strings.get(key, ""))
        except Exception:
            log_ignored()

    def _apply_video_fill(self):
        """Apply the fill/fit preference to whichever engine is live.
        Qt: KeepAspectRatioByExpanding crops to cover. libVLC: the frame
        is oversized to COVER the container and centered; Win32 clips the
        native child, which is the crop."""
        expanding = Qt.AspectRatioMode.KeepAspectRatioByExpanding \
            if self._video_fill else Qt.AspectRatioMode.KeepAspectRatio
        vw = self.video_widget
        if vw is not None:
            try:
                vw.setAspectRatioMode(expanding)
            except Exception:
                log_ignored()
        self._vlc_fill_apply()

    def _vlc_fill_apply(self):
        """Size/position the native vlc_frame inside its container for the
        current fill/fit preference and the video's own aspect ratio."""
        try:
            host = getattr(self, "_vlc_host", None)
            if host is None or not self.vlc_frame.isVisible():
                return
            cw, ch = host.width(), host.height()
            if cw <= 0 or ch <= 0:
                return
            if self._aspect.active:
                # Right-click "format": the frame IS the chosen ratio (the
                # largest one that fits); libVLC stretches / crops inside it.
                x, y, tw, th = fit_rect(cw, ch, self._aspect.w, self._aspect.h)
                self.vlc_frame.setGeometry(x, y, tw, th)
                return
            vw, vh = 16, 9
            if self._vlc_active():
                try:
                    w, h = self._vlc_player.video_get_size(0)
                    if w > 0 and h > 0:
                        vw, vh = w, h
                except Exception:
                    log_ignored()
            if self._video_fill:
                s = max(cw / vw, ch / vh)
            else:
                s = min(cw / vw, ch / vh)
            tw = max(1, int(vw * s + 0.5))
            th = max(1, int(vh * s + 0.5))
            self.vlc_frame.setGeometry((cw - tw) // 2, (ch - th) // 2, tw, th)
        except Exception:
            log_ignored()

    def _auto_enter_fullscreen(self):
        """The requested behaviour: while a video plays and the mouse has
        been idle, the film takes the WHOLE screen (not just hiding the
        pill). Mouse move brings the controls back over the fullscreen
        video; Esc / F / the fullscreen button exit for good until the
        next file. ONLY while the user is actually watching: the window
        must be the active one AND the cursor inside it — an idle video
        in the background must never yank the desktop to fullscreen."""
        if self._is_fullscreen or self._auto_fs:
            return
        if not self._is_playing():
            return  # only a RUNNING film takes the screen (not a paused one)
        if not self.playlist or not (0 <= self.index < len(self.playlist)):
            return
        if classify(self.playlist[self.index]) != KIND_VIDEO:
            return
        try:
            if not self.isActiveWindow():
                return
            if _user32 is not None:
                pt = _POINT()
                wr = _WRECT()
                if _user32.GetCursorPos(ctypes.byref(pt)) \
                        and _user32.GetWindowRect(int(self.winId()), ctypes.byref(wr)) \
                        and not (wr.l <= pt.x < wr.r and wr.t <= pt.y < wr.b):
                    return  # cursor is outside the window — user is elsewhere
        except Exception:
            log_ignored()
        self._auto_fs = True
        self._enter_fullscreen()

    def _enter_fullscreen(self):
        if not self._is_fullscreen:
            self._was_maximized = self.isMaximized()
        self._is_fullscreen = True
        self.showFullScreen()
        try:
            for tb in self.findChildren(QToolBar):
                tb.setVisible(False)
        except Exception:
            log_ignored()
        self.btn_fs.setIcon(_qicon("minimize"))
        self.btn_fs.setToolTip(self.strings["exitFullscreen"])
        self._position_overlays()

    def _exit_fullscreen(self):
        self._is_fullscreen = False
        self._auto_fs = False  # a manual exit cancels auto until the next file
        # showNormal() alone dropped a maximized window back to its small size
        if getattr(self, "_was_maximized", False):
            self.showMaximized()
        else:
            self.showNormal()
        try:
            for tb in self.findChildren(QToolBar):
                tb.setVisible(True)
        except Exception:
            log_ignored()
        self.btn_fs.setIcon(_qicon("maximize"))
        self.btn_fs.setToolTip(self.strings["fullscreen"])
        self._position_overlays()

    # --- transport ---
    def toggle_play(self):
        if self.index < 0 or not self.playlist:
            return
        kind = classify(self.playlist[self.index])
        if kind in (KIND_VIDEO, KIND_AUDIO):
            if self._vlc_active():
                try:
                    if self._vlc_player.get_state() == _vlc.State.Playing:
                        self._vlc_player.pause()
                    else:
                        self._vlc_player.play()
                except Exception:
                    log_ignored()
            elif self._player is not None:
                if self._player.playbackState() == _qmp().PlaybackState.PlayingState:
                    self._player.pause()
                else:
                    self._player.play()
            self._update_play_button()
        elif kind == KIND_ANIMATED:
            # GIFs: play/pause pauses and resumes the animation timer
            # (the button used to jump to the next file, which is what
            # the next button is for).
            try:
                if self._anim_timer.isActive():
                    self._anim_timer.stop()
                else:
                    self._show_anim_frame(self._anim_index)
            except Exception:
                log_ignored()
            self._update_play_button()
        elif kind == KIND_IMAGE:
            # Images: Space/Play moves to the next file (like a slideshow step).
            self.next_file()

    def _update_play_button(self):
        try:
            playing = self._media_is_playing()
            # Auto-fullscreen lives only while playback actually runs:
            # pause / stop / ended returns the window to normal so the
            # user is never stuck in fullscreen on a frozen frame.
            if getattr(self, "_auto_fs", False) and not self._media_is_playing():
                self._exit_fullscreen()
            if not playing and self.playlist and 0 <= self.index < len(self.playlist) \
                    and classify(self.playlist[self.index]) == KIND_ANIMATED:
                playing = self._anim_timer.isActive()
        except Exception:
            playing = False
        self.btn_play.setIcon(_qicon("pause-dark" if playing else "play-dark"))
        self.btn_play.setToolTip(self.strings["pause"] if playing else self.strings["play"])

    def next_file(self):
        if not self.playlist:
            return
        self._play_index((self.index + 1) % len(self.playlist))

    def prev_file(self):
        if not self.playlist:
            return
        self._play_index((self.index - 1) % len(self.playlist))

    def _playlist_nav(self, delta: int):
        """Move the playlist selection with the arrow keys. The QShortcuts
        consume the key before the list widget sees it, so the movement
        has to be done here (E4: Up/Down/Enter navigation)."""
        n = self.playlist_widget.count()
        if n == 0:
            return
        row = self.playlist_widget.currentRow() + delta
        self.playlist_widget.setCurrentRow(max(0, min(n - 1, row)))

    def _playlist_has_focus(self) -> bool:
        try:
            return self.playlist_widget.hasFocus()
        except Exception:
            return False

    def _key_left(self):
        # When the playlist has focus, Left/Right belong to the list
        # (move the selection); they must not also seek ±5s (P2-7).
        if self._playlist_has_focus():
            self._playlist_nav(-1)
            return
        if self.index >= 0 and classify(self.playlist[self.index]) in (KIND_IMAGE, KIND_ANIMATED):
            self.prev_file()
        else:
            self._media_set_position(max(0, self._media_position() - 5000))

    def _key_right(self):
        if self._playlist_has_focus():
            self._playlist_nav(1)
            return
        if self.index >= 0 and classify(self.playlist[self.index]) in (KIND_IMAGE, KIND_ANIMATED):
            self.next_file()
        else:
            self._media_set_position(min(self._media_duration(),
                                         self._media_position() + 5000))

    def _key_up(self):
        if self._playlist_has_focus():
            self._playlist_nav(-1)
        else:
            self._bump_volume(5)

    def _key_down(self):
        if self._playlist_has_focus():
            self._playlist_nav(1)
        else:
            self._bump_volume(-5)

    # --- player signals ---
    def _on_seek_released(self):
        """User released the seek bar: jump the player there."""
        try:
            self._seeking = False
            self._media_set_position(self.seek_slider.value())
        except Exception:
            log_ignored()

    def _on_autohide_toggled(self, checked: bool):
        """Toolbar toggle: remember the choice; turning it off brings
        the controls back right away."""
        self._auto_hide = bool(checked)
        self.settings.setValue("autoHideControls", self._auto_hide)
        if not self._auto_hide:
            self._idle_timer.stop()
            self._on_user_activity()

    def _on_position(self, ms: int):
        # Seek slider: max 4 updates/sec (section A — position must not
        # be per-frame work on the UI thread during playback).
        if not self._seeking:
            now = time.monotonic()
            if now - self._last_slider_ms >= 0.25:
                self._last_slider_ms = now
                # Only touch the slider when the value actually moves,
                # and block its signals while doing so. A positionChanged
                # -> setValue -> valueChanged -> setPosition feedback loop
                # is the classic self-inflicted stutter; Qt 6 has no
                # setNotifyInterval to tune, so the guard is the fix.
                if abs(self.seek_slider.value() - ms) > 250:
                    self.seek_slider.blockSignals(True)
                    self.seek_slider.setValue(ms)
                    self.seek_slider.blockSignals(False)
        # The time label only needs one update per second; re-formatting it
        # (and Persian digits) on every position notification was needless
        # per-frame work on top of the video.
        sec = ms // 1000
        if sec != self._last_time_sec and not self._seeking:
            self._last_time_sec = sec
            # The label lives inside the pill: when the pill is hidden
            # (auto-hide during playback) the text is invisible, so
            # skip the setText — it is the one 1Hz repaint over the
            # video surface the review flagged as a stutter suspect.
            try:
                if self.pill.isVisible():
                    self._refresh_time_label()
            except Exception:
                log_ignored()

    def _on_duration(self, ms: int):
        self.seek_slider.setRange(0, max(0, ms))
        self._last_time_sec = -1
        self._refresh_time_label()

    def _on_media_status(self, status):
        QMediaPlayer = _qmp()
        if status == QMediaPlayer.MediaStatus.LoadedMedia:
            try:
                from PySide6.QtMultimedia import QMediaMetaData
                fps = self.player.metaData().value(
                    QMediaMetaData.Key.VideoFrameRate)
                if fps:
                    self._nominal_fps = float(fps)
                # Size the window to the video (C1), once per file.
                if self.index >= 0 and self.playlist \
                        and classify(self.playlist[self.index]) == KIND_VIDEO \
                        and getattr(self, "_video_sized_index", -1) != self.index:
                    res = self.player.metaData().value(
                        QMediaMetaData.Key.Resolution)
                    if res is not None and res.width() > 0 and res.height() > 0:
                        self._video_sized_index = self.index
                        w, h = _fit_size(res.width(), res.height(), self._screen_avail())
                        self._resize_window_to_media(w, h)
                        self._update_info_chip()
            except Exception:
                log_ignored()
        if status == QMediaPlayer.MediaStatus.EndOfMedia:
            if self._loop:
                self.player.setPosition(0)
                self.player.play()
            elif self.index + 1 < len(self.playlist):
                self.next_file()
            else:
                # Loop OFF at the end of the list (decision 2026-11-23):
                # stay on the last file instead of wrapping to file 0.
                self._update_play_button()

    def _on_player_error(self, error, error_string):
        if not self.playlist or not (0 <= self.index < len(self.playlist)):
            return
        # A decode error mid-playback is treated like a corrupt file.
        # _on_file_failed ignores repeats of the same attempt itself.
        log.info("Qt player error %s: %s", error, error_string)
        self._on_file_failed(self.playlist[self.index])

    def _on_seek_value_changed(self, value: int):
        """Knob dragged / bar clicked: the time label follows the knob."""
        if not self._seeking:
            return
        try:
            self._refresh_time_label(int(value))
        except Exception:
            log_ignored()

    def _refresh_time_label(self, pos_ms=None):
        # One format for both values (F1): if the duration has hours,
        # the position shows hours too. Works for both engines: the
        # _media_* helpers route to libVLC or the Qt player.
        def fmt(ms: int, hours: bool) -> str:
            if ms is None or ms < 0:
                return self.strings["unknownTime"]
            s = ms // 1000
            m, sec = divmod(s, 60)
            h, m = divmod(m, 60)
            text = f"{h}:{m:02d}:{sec:02d}" if hours else f"{m}:{sec:02d}"
            return to_persian_digits(text) if self.lang == "fa" else text
        dur_ms = self._media_duration()
        hours = (dur_ms or 0) >= 3_600_000
        pos = fmt(self._media_position() if pos_ms is None else pos_ms, hours)
        dur = fmt(dur_ms, hours)
        self.time_label.setText(f"{pos} / {dur}")

    def _fmt_time(self, ms: int) -> str:
        """Same formatting as the time label, for the seek bubble."""
        if ms is None or ms < 0:
            return self.strings["unknownTime"]
        s = ms // 1000
        m, sec = divmod(s, 60)
        h, m = divmod(m, 60)
        text = f"{h}:{m:02d}:{sec:02d}" if h else f"{m}:{sec:02d}"
        return to_persian_digits(text) if self.lang == "fa" else text

    # --- controls fade + seek bubble + info chip (F) ----------------------
    def _is_playing(self) -> bool:
        if self._media_is_playing():
            return True
        try:
            return self._anim_timer is not None and self._anim_timer.isActive()
        except Exception:
            return False

    # --- bottom bar: slide away / slide back (user request 2026-11-21) ---
    def _stop_pill_anim(self):
        """Stop (and drop) any running pill slide; the pill keeps its
        last animated position until the next _position_overlays. Only a
        hide slide carries the finished hookup — disconnecting a slot
        that was never connected makes PySide6 emit a RuntimeWarning."""
        anim = getattr(self, "_pill_anim", None)
        if anim is not None:
            self._pill_anim = None
            if getattr(self, "_pill_anim_is_hide", False):
                self._pill_anim_is_hide = False
                try:
                    anim.finished.disconnect(self._finish_pill_hide)
                except Exception:
                    log_ignored()
            try:
                if anim.state() == QPropertyAnimation.State.Running:
                    anim.stop()
            except Exception:
                log_ignored()
            anim.deleteLater()

    def _show_pill_animated(self):
        """Slide the pill back UP into its rest position (the quiet
        reverse of the idle slide-down). Falls back to a plain show
        before the first _position_overlays has computed a rest spot."""
        rest = getattr(self, "_pill_rest", None)
        if rest is None:
            self._position_overlays()
            self.pill.show()
            return
        self._stop_pill_anim()
        self._pill_anim_is_hide = False
        start = QPoint(rest.x(), rest.y() + 26)
        if self.pill.size().isEmpty():
            self._position_overlays()
        self.pill.move(start)
        self.pill.show()
        self.pill.raise_()
        anim = QPropertyAnimation(self.pill, b"pos", self)
        anim.setDuration(180)
        anim.setStartValue(start)
        anim.setEndValue(rest)
        anim.setEasingCurve(QEasingCurve.Type.OutCubic)
        self._pill_anim = anim
        anim.start()

    def _hide_pill_animated(self, after_idle: bool = False):
        """Slide the pill DOWN out of view, then hide it — the bar quietly
        sinks away instead of vanishing (user request 2026-11-21, images
        3/4). after_idle: run _auto_enter_fullscreen once it is gone."""
        if not self.pill.isVisible():
            if after_idle:
                self._auto_enter_fullscreen()
            return
        rest = getattr(self, "_pill_rest", None)
        if rest is None:
            self.pill.hide()
            if after_idle:
                self._auto_enter_fullscreen()
            return
        self._stop_pill_anim()
        self._pill_anim_is_hide = True
        self._pill_anim_after = bool(after_idle)
        anim = QPropertyAnimation(self.pill, b"pos", self)
        anim.setDuration(220)
        anim.setStartValue(self.pill.pos())
        anim.setEndValue(QPoint(rest.x(), rest.y() + self.pill.height() + 16))
        anim.setEasingCurve(QEasingCurve.Type.InCubic)
        anim.finished.connect(self._finish_pill_hide)
        self._pill_anim = anim
        anim.start()

    def _finish_pill_hide(self):
        anim = getattr(self, "_pill_anim", None)
        if anim is not None:
            self._pill_anim = None
            anim.deleteLater()
        self.pill.hide()
        # Park it back at its rest spot (hidden) so the next show starts
        # from the right place, then release the deferred auto-fullscreen.
        self._position_overlays()
        if getattr(self, "_pill_anim_after", False):
            self._pill_anim_after = False
            self._auto_enter_fullscreen()

    def _on_bottombar_toggled(self, checked: bool):
        """Manual show/hide of the bottom control bar (toolbar button):
        off keeps the bar out of the way no matter where the mouse goes;
        on restores the normal auto-hide behaviour. Persisted."""
        self._bottom_bar_on = bool(checked)
        self.settings.setValue("showBottomBar", self._bottom_bar_on)
        if self._bottom_bar_on:
            self._on_user_activity()
        else:
            self._idle_timer.stop()
            self._stop_pill_anim()
            self._pill_anim_after = False
            self.pill.hide()

    def _on_user_activity(self):
        """Any mouse move / key press: show the controls, restart the
        3s idle timer (auto-hide is armed for any loaded media — photo,
        GIF, audio or video — not only while playing). A manually hidden
        bottom bar stays hidden."""
        try:
            self._stop_pill_anim()
            if getattr(self, "_bottom_bar_on", True):
                if self.pill.isVisible():
                    self._position_overlays()
                else:
                    self._show_pill_animated()
            if not self.isFullScreen() and not self._toolbar.isVisible():
                self._toolbar.show()
        except Exception:
            log_ignored()
        try:
            if getattr(self, "_auto_hide", True) \
                    and (self._is_playing() or self.index >= 0):
                self._idle_timer.start()
            else:
                self._idle_timer.stop()
        except Exception:
            log_ignored()

    def _on_idle_timeout(self):
        """3s without input while media is open: the bottom bar slides
        quietly away and — only for a RUNNING video — the film takes the
        WHOLE screen (user request: playing + idle = fullscreen; any
        mouse move brings the controls back on top of it). The cursor
        resting ON the controls counts as input: they never hide
        underneath it."""
        if not getattr(self, "_auto_hide", True):
            return
        if not (self._is_playing() or self.index >= 0):
            return
        try:
            gpos = QCursor.pos()
            if self._cursor_in_widget(self.pill, gpos) \
                    or self._cursor_in_widget(self._toolbar, gpos):
                self._idle_timer.start()  # cursor parked on the controls
                return
            self._toolbar.hide()
            self._hide_pill_animated(after_idle=True)
        except Exception:
            log_ignored()

    def _toggle_info_chip(self):
        try:
            if self._info_chip.isVisible():
                self._info_chip.hide()
            else:
                self._update_info_chip()
                self._info_chip.show()
                self._position_overlays()
        except Exception:
            log_ignored()

    def _update_info_chip(self):
        """Info chip text: 6 / 6 · 1920x1080 · 2.4 MB (F6)."""
        try:
            if not self.playlist or not (0 <= self.index < len(self.playlist)):
                return
            p = self.playlist[self.index]
            kind = classify(p)
            parts = [f"{self.index + 1} / {len(self.playlist)}"]
            if kind in (KIND_IMAGE, KIND_ANIMATED) and self._current_pixmap is not None \
                    and not self._current_pixmap.isNull():
                parts.append(f"{self._current_pixmap.width()}×{self._current_pixmap.height()}")
            elif kind == KIND_VIDEO:
                try:
                    if self._vlc_active():
                        w, h = self._vlc_player.video_get_size(0)
                        if w > 0 and h > 0:
                            parts.append(f"{w}×{h}")
                    elif self._player is not None:
                        from PySide6.QtMultimedia import QMediaMetaData
                        res = self._player.metaData().value(QMediaMetaData.Key.Resolution)
                        if res is not None and res.width() > 0:
                            parts.append(f"{res.width()}×{res.height()}")
                    if self._aspect.active and self._vlc_active():
                        parts.append(self._aspect_text())
                except Exception:
                    log_ignored()
            try:
                parts.append(format_bytes(p.stat().st_size))
            except Exception:
                log_ignored()
            self._info_chip.setText(" · ".join(parts))
        except Exception:
            log_ignored()

    # --- volume / speed / loop ---
    def _on_volume_changed(self, v: int):
        vol = v / 100.0
        try:
            if self._audio_out is not None:
                self._audio_out.setVolume(vol)
            self.settings.setValue("volume", vol)
            if self._vlc_active():
                self._vlc_player.audio_set_volume(int(v))
        except Exception:
            log_ignored()
        self._update_mute_button()

    def _bump_volume(self, delta: int):
        self.vol_slider.setValue(max(0, min(100, self.vol_slider.value() + delta)))

    def toggle_mute(self):
        try:
            self._muted = not self._muted
            if self._audio_out is not None:
                self._audio_out.setMuted(self._muted)
            if self._vlc_active():
                self._vlc_player.audio_set_mute(self._muted)
            self.settings.setValue("muted", self._muted)
        except Exception:
            log_ignored()
        self._update_mute_button()

    def _update_mute_button(self):
        try:
            muted = self._muted or self.vol_slider.value() == 0
        except Exception:
            muted = False
        self.btn_mute.setIcon(_qicon("volume-x" if muted else "volume-2"))
        self.btn_mute.setToolTip(self.strings["unmute"] if muted else self.strings["mute"])

    def _on_speed_changed(self, idx: int):
        if 0 <= idx < len(SPEED_STEPS):
            rate = SPEED_STEPS[idx]
            try:
                self._media_set_rate(rate)
                self.settings.setValue("speed", rate)   # persist (2026-11-23)
            except Exception:
                log_ignored()

    def _on_loop_clicked(self, checked: bool):
        self._loop = bool(checked)
        self.settings.setValue("loop", self._loop)

    def _toggle_loop(self):
        self.btn_loop.setChecked(not self.btn_loop.isChecked())
        self._on_loop_clicked(self.btn_loop.isChecked())

    # --- fullscreen ---
    def toggle_fullscreen(self):
        if self._is_fullscreen:
            self._exit_fullscreen()
        else:
            self._auto_fs = False  # a manual entry is not "auto"
            self._enter_fullscreen()

    def keyPressEvent(self, event):
        self._on_user_activity()
        if event.key() == Qt.Key.Key_Escape and self._is_fullscreen:
            self.toggle_fullscreen()
            return
        super().keyPressEvent(event)

    # --- open dialogs ---
    def open_files_dialog(self):
        try:
            files, _ = QFileDialog.getOpenFileNames(
                self, self.strings["openFile"], "", _all_media_filter())
        except Exception:
            return
        if files:
            self.open_paths(files)

    def open_folder_dialog(self):
        try:
            folder = QFileDialog.getExistingDirectory(self, self.strings["openFolder"], "")
        except Exception:
            return
        if folder:
            self.open_paths([folder])

    # --- drag & drop ---
    def dragEnterEvent(self, event):
        if event.mimeData().hasUrls():
            event.acceptProposedAction()

    def dropEvent(self, event):
        urls = event.mimeData().urls()
        paths = []
        for u in urls:
            try:
                local = u.toLocalFile()
                if local:
                    paths.append(local)
            except Exception:
                continue
        if paths:
            self.append_paths(paths)

    def bring_to_front(self):
        """Raise the window for a forwarded launch; restore it if minimized
        (raise_() alone neither un-minimizes nor reliably takes the foreground)."""
        try:
            if self.isMinimized():
                try:
                    self.setWindowState(
                        (self.windowState() & ~Qt.WindowState.WindowMinimized)
                        | Qt.WindowState.WindowActive)
                except Exception:
                    self.showNormal()
            self.show()
            self.raise_()
            self.activateWindow()
        except Exception:
            log_ignored()

    # --- toast (floating overlay on the media) ---
    def toast(self, msg: str):
        try:
            self._toast_label.setText(str(msg))
            self._toast_label.adjustSize()
            self._position_overlays()
            self._toast_label.show()
            self._toast_timer.start(3500)
        except Exception:
            log_ignored()

    def closeEvent(self, event):
        try:
            self._flush_frame_log()
        except Exception:
            log_ignored()
        self._stop_movie()   # release the open GIF file handle promptly
        try:
            self._stop_vlc()
            if self._vlc_inst is not None:
                self._vlc_inst.release()
                self._vlc_inst = None
                self._vlc_player = None
        except Exception:
            log_ignored()
        self._qt_stop()
        try:   # don't leave thumbnail workers running while Qt tears down
            self._thumb_pool.clear()
            self._thumb_pool.waitForDone(500)
        except Exception:
            log_ignored()
        super().closeEvent(event)


# ---------------------------------------------------------------------------
# Single instance + entry point
# ---------------------------------------------------------------------------
MAX_IPC_BYTES = 1 << 20   # 1 MB holds thousands of paths; more is not a launch request


def _forward_to_running(paths) -> bool:
    """True if another instance exists and accepted the paths."""
    try:
        sock = QLocalSocket()
        sock.connectToServer(SINGLE_INSTANCE_NAME)
        if not sock.waitForConnected(500):
            return False
        payload = "\n".join(str(p) for p in paths).encode("utf-8")
        sock.write(payload)
        sock.flush()
        sock.waitForBytesWritten(500)
        sock.disconnectFromServer()
        # Windows lets only the process that owns the foreground raise a window.
        # That is us (the user just launched us), so hand the right over —
        # otherwise raise_()/activateWindow() in the running instance only
        # flash its taskbar button.
        if sys.platform == "win32":
            try:
                ctypes.windll.user32.AllowSetForegroundWindow(-1)  # ASFW_ANY
            except Exception:
                log_ignored()
        return True
    except Exception:
        return False


def _start_instance_server(holder: dict):
    """Listen for later launches. Returns the QLocalServer, or None if the
    name is already taken. `holder["window"]` is filled in once the main
    window exists (connections are only served after app.exec() starts)."""
    try:
        QLocalServer.removeServer(SINGLE_INSTANCE_NAME)
        server = QLocalServer()
        try:   # only the same Windows user may talk to us
            server.setSocketOptions(QLocalServer.SocketOption.UserAccessOption)
        except Exception:
            log_ignored()
        if not server.listen(SINGLE_INSTANCE_NAME):
            return None
    except Exception:
        log.warning("single-instance server failed", exc_info=True)
        return None

    pending_conns: list = []
    batcher: LaunchBatcher = holder.setdefault("batcher", LaunchBatcher())
    open_timer = QTimer(server)
    open_timer.setSingleShot(True)
    open_timer.setInterval(200)

    def _open_pending():
        window = holder.get("window")
        paths = holder.pop("pending", None)
        if window is not None and paths:
            try:
                window.open_paths(paths)
            except Exception:
                log.warning("opening forwarded files failed", exc_info=True)

    open_timer.timeout.connect(_open_pending)

    def _finish(conn, buf):
        try:
            buf.extend(bytes(conn.readAll()))
        except Exception:
            log_ignored()
        try:
            pending_conns.remove(conn)
        except ValueError:
            pass
        try:
            conn.deleteLater()
        except Exception:
            log_ignored()
        window = holder.get("window")
        if window is None:
            return
        try:
            # split("\n"), not splitlines(): splitlines() also breaks on U+2028 /
            # U+0085, which are legal in Windows file names.
            data = bytes(buf).decode("utf-8", "replace")
            paths = [p for p in data.split("\n") if p.strip()]
            # Multi-select "Open with" = one process per file: merge the
            # siblings into one playlist (see launchbatch.py) and open it
            # once after the burst instead of replacing it per sibling.
            merged = batcher.add(paths, time.monotonic())
            if merged:
                holder["pending"] = merged
                open_timer.start()
            window.bring_to_front()
        except Exception:
            log.warning("handling a forwarded launch failed", exc_info=True)

    def _on_new_connection():
        while server.hasPendingConnections():
            conn = server.nextPendingConnection()
            if conn is None:
                return
            pending_conns.append(conn)
            buf = bytearray()

            def _on_ready(conn=conn, buf=buf):
                try:
                    buf.extend(bytes(conn.readAll()))
                except Exception:
                    return
                if len(buf) > MAX_IPC_BYTES:     # not a launch request: drop the peer
                    buf.clear()
                    conn.abort()

            conn.readyRead.connect(_on_ready)
            conn.disconnected.connect(lambda conn=conn, buf=buf: _finish(conn, buf))

    server.newConnection.connect(_on_new_connection)
    return server


def main(argv=None) -> int:
    argv = list(sys.argv[1:] if argv is None else argv)
    init_logging()
    app = QApplication(["OnyxView"])
    try:
        # Qt 6 refuses to decode images larger than 256 MB by default (> ~64 MP
        # photos, very long screenshots): they showed "could not open".
        QImageReader.setAllocationLimit(1024)
    except Exception:
        log_ignored()

    # If an instance is already running, forward the files and exit.
    # With no files either: forward an empty payload so the running
    # instance raises its window instead of opening a second one.
    if _forward_to_running(argv):
        return 0

    # Start listening BEFORE the (slow) window is built. Explorer's "Open with"
    # on several files starts one process per file at the same moment; the
    # server used to start only after the window was constructed and the first
    # file loaded, so every sibling missed it and opened its own window.
    holder: dict = {}
    server = _start_instance_server(holder)
    if server is None and _forward_to_running(argv):
        return 0        # lost the race to a sibling that started listening a moment earlier

    window = MainWindow(initial_paths=argv if argv else None)
    holder["window"] = window
    window.show()
    # Siblings of a multi-select launch are served once the loop starts:
    # they merge with THIS launch's files (see launchbatch.py).
    if "batcher" in holder:
        holder["batcher"].start(argv, time.monotonic())
    # CI smoke test of the BUILT app (see selftest.py); never set normally.
    report = os.environ.get("ONYXVIEW_SELFTEST")
    if report:
        from . import selftest
        selftest.run(app, window, report)
    return app.exec()
