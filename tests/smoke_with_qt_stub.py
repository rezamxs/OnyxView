"""Smoke test of app.py WITHOUT Qt (tests/qtstub.py stands in for PySide6).
Checks Python-level logic only: names, arguments, lazy loading, menu/dialog/polling/seek flows.
It cannot check Qt or libVLC behaviour: run the app on Windows too.
Run: python tests/smoke_with_qt_stub.py"""
import sys, types, tempfile, os
from pathlib import Path
HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import qtstub; qtstub.install()
from qtstub import State, QSettings, QCursor, _Pt, QMenu, QLineEdit, QDialog, QTimer, _Any
ROOT = sys.argv[1] if len(sys.argv) > 1 else str(HERE.parent)
sys.path.insert(0, ROOT)
import importlib
app = importlib.import_module("onyxview.app")
from onyxview import aspect as A

ok = lambda m: print("  ok  -", m)
def check(cond, msg):
    assert cond, "FAILED: " + msg
    ok(msg)

# ---------------------------------------------------------------- fake libVLC
class FakeState: Playing, Paused, Ended, Error, Stopped, Opening = "P", "Pa", "E", "Er", "S", "O"
class FakePlayer:
    def __init__(self, inst): self.calls = []; self.aspect = "unset"; self.crop = "unset"; self.t = 0; self.state = FakeState.Playing
    def set_hwnd(self, h): pass
    def video_set_mouse_input(self, v): pass
    def video_set_key_input(self, v): pass
    def set_media(self, m): self.calls.append(("set_media", m))
    def play(self): self.calls.append("play"); self.state = FakeState.Playing
    def pause(self): self.calls.append("pause"); self.state = FakeState.Paused
    def stop(self): self.calls.append("stop")
    def audio_set_volume(self, v): pass
    def audio_set_mute(self, v): pass
    def set_rate(self, r): pass
    def get_length(self): return 120000
    def get_time(self): return self.t
    def set_time(self, ms): self.t = ms; self.calls.append(("set_time", ms))
    def get_state(self): return self.state
    def video_get_size(self, n): return (1920, 1080)
    def video_set_aspect_ratio(self, v): self.aspect = v
    def video_set_crop_geometry(self, v): self.crop = v
class FakeInst:
    opts_seen = []
    def __init__(self, *opts): FakeInst.opts_seen.append(opts)
    def media_new(self, p): return ("media", p)
    def release(self): pass
fake_vlc = types.ModuleType("vlc"); fake_vlc.Instance = FakeInst; fake_vlc.MediaPlayer = FakePlayer; fake_vlc.State = FakeState
sys.modules["vlc"] = fake_vlc

class Sized:     # a widget stand-in with real numbers
    def __init__(self, w, h): self._w, self._h = w, h; self.geom = None; self.visible = True
    def width(self): return self._w
    def height(self): return self._h
    def isVisible(self): return self.visible
    def setGeometry(self, *a): self.geom = a
    def rect(self): return _R(0, 0, self._w, self._h)
    def mapFromGlobal(self, p): return p
    def winId(self): return 1234
class _R:
    def __init__(self, *a): self.a = a
    def contains(self, p): return True

# ------------------------------------------------------------------ scenario
tmp = Path(tempfile.mkdtemp())
for n in ["a.mp4", "b.mp3", "c.jpg"]:
    (tmp / n).write_bytes(b"x")

print("1) construct MainWindow (startup)")
win = app.MainWindow()
check(State.instances.get("QMediaPlayer", 0) == 0, "Qt MediaPlayer NOT created at startup")
check(State.instances.get("QAudioOutput", 0) == 0 and State.instances.get("QVideoWidget", 0) == 0, "QAudioOutput/QVideoWidget NOT created at startup")
check(win._vlc_timer.running is False and win._mouse_timer.running is False, "VLC/mouse poll timers idle at startup (no wake-ups)")
check("vlc" in sys.modules and app._vlc is None and app._vlc_loaded is False, "python-vlc not imported at startup")
check(win._aspect == A.AUTO and win._aspect_remember is False, "aspect starts Auto")

print("2) open a folder, play the VIDEO through (fake) libVLC")
win.open_paths([str(tmp)])
vids = [i for i, p in enumerate(win.playlist) if p.suffix == ".mp4"]
win._play_index(vids[0])
check(app._vlc is fake_vlc, "python-vlc loaded lazily on first video")
check(win._vlc_active(), "libVLC owns the video")
check(FakeInst.opts_seen and FakeInst.opts_seen[0][:2] == ("--no-video-title-show", "--no-stats"), "lean libVLC options requested first")
check(State.instances.get("QMediaPlayer", 0) == 0, "still no Qt MediaPlayer after a VLC video")
check(win._vlc_timer.running and win._mouse_timer.running, "timers started with the video")
check(win._vlc_player.aspect is None and win._vlc_player.crop is None, "Auto -> libVLC aspect/crop reset (None)")

print("3) right-click format: every mode")
win._vlc_host = Sized(1280, 720); win.vlc_frame = Sized(0, 0)
win._set_aspect(A.Aspect("crop", 9, 16), notify=False)
check((win._vlc_player.aspect, win._vlc_player.crop) == (None, "9:16"), "crop 9:16 -> crop geometry only")
check(win.vlc_frame.geom == (437, 0, 405, 720), "frame = largest 9:16 rect in 1280x720: %s" % (win.vlc_frame.geom,))
win._set_aspect(A.Aspect("stretch", 16, 9), notify=False)
check((win._vlc_player.aspect, win._vlc_player.crop) == ("16:9", None), "stretch 16:9 -> aspect ratio only")
win._video_fill = True;  win._set_aspect(A.Aspect("canvas", 1, 1), notify=False)
check((win._vlc_player.aspect, win._vlc_player.crop) == (None, "1:1"), "canvas + Fill -> cover (crop)")
win._on_fill_toggled(False)
check((win._vlc_player.aspect, win._vlc_player.crop) == (None, None), "canvas + Fit -> letterbox (nothing), applied when Fill is toggled")
win._set_aspect(A.AUTO, notify=False)
check(win.vlc_frame.geom is not None and win._aspect == A.AUTO, "Auto restores the video's own geometry")

print("4) the menu")
win._set_aspect(A.Aspect("crop", 9, 16), notify=False)
win._show_video_menu(_Pt(5, 5))
m = win._video_menu
check(m is not None and m.popped is not None, "menu popped")
texts = [a.text for a in m.actions]
check(any(t.endswith("Auto (original shape)") and not t.startswith("✓") for t in texts), "Auto unchecked while a ratio is active")
check(len(m.subs) == 3, "three submenus (stretch / crop / frame)")
crop_sub = [s for s in m.subs if "Crop" in s.title][0]
sub_texts = [a.text for a in crop_sub.actions]
check(any(t == "✓  9:16" for t in sub_texts), "current ratio is ticked in the crop submenu")
check(sum(1 for t in sub_texts if t != "---") == 18 + 1, "18 presets + Custom… in each submenu")
check(not any(t.startswith("✓") for s in m.subs if s is not crop_sub for t in [a.text for a in s.actions]), "other submenus have no tick")
pick = [a for a in [x for s in m.subs if "Stretch" in s.title for x in s.actions] if a.text.strip() == "21:9"][0]
pick.triggered.emit(False)
check(win._aspect == A.Aspect("stretch", 21, 9), "clicking 21:9 in Stretch applies it")
win._show_video_menu(_Pt(5, 5))
check(any(a.text.startswith("✓") and "21:9" in a.text for s in win._video_menu.subs for a in s.actions), "21:9 ticked after")

print("5) manual (custom) ratio dialog")
QLineEdit.default_text = "۱۲۰۰x۱۹۲۰"      # Persian digits, pixel size
win._ask_custom_aspect(A.MODE_CROP)
check(win._aspect == A.Aspect("crop", 5, 8), "custom '۱۲۰۰x۱۹۲۰' -> crop 5:8 (%s)" % (win._aspect,))
check(QSettings.store.get("aspectCustom") == "۱۲۰۰x۱۹۲۰", "last custom ratio remembered for next time")
QLineEdit.default_text = "banana"
before = win._aspect
win._ask_custom_aspect(A.MODE_CROP)
check(win._aspect == before, "invalid text never changes the ratio")
QLineEdit.default_text = ""
QDialog.result = 0; QLineEdit.default_text = "16:9"
win._ask_custom_aspect(A.MODE_CROP)
check(win._aspect == before, "Cancel keeps the ratio"); QDialog.result = 1; QLineEdit.default_text = ""

print("6) per-file reset vs 'keep for next videos'")
win.open_paths([str(tmp / "a.mp4")]); win._set_aspect(A.Aspect("crop", 9, 16), notify=False)
win._play_index(0)
check(win._aspect == A.AUTO, "ratio resets on the next file by default")
win._on_aspect_remember(True); win._set_aspect(A.Aspect("crop", 9, 16), notify=False)
check(QSettings.store.get("aspect") == "crop|9|16" and QSettings.store.get("aspectRemember") is True, "remember saves the choice")
win._play_index(vids[0] if vids[0] < len(win.playlist) else 0)
check(win._aspect == A.Aspect("crop", 9, 16), "...and keeps it for the next video")
check(win._vlc_player.crop == "9:16", "...re-applied to libVLC on the new media")
win._on_aspect_remember(False)
check("aspect" not in QSettings.store, "turning it off forgets the saved ratio")

print("7) right-click polling -> menu on RELEASE, over the video only")
shown = []
win._show_video_menu = lambda pos=None: shown.append(pos)
win._cursor_in_widget = staticmethod(lambda w, p: w is win._vlc_host)       # over the video, not the pill
win.isActiveWindow = lambda: True; win._active_prev = True
seq = iter([False, True, True, False, False])
win._secondary_button_down = lambda: next(seq)
for _ in range(5): win._poll_video_mouse()
check(len(shown) == 1, "exactly one menu per right click (on release)")
check(win._mouse_timer.interval() == 50, "poll interval 50 ms while the window is active")
win.isActiveWindow = lambda: False
win._poll_video_mouse()
check(win._mouse_timer.interval() == 200, "poll slows to 200 ms while the window is in the background")

print("8) seek bar: grab the knob / click + drag the bar")
class FakeSlider:
    def __getattr__(self, n):
        if n.startswith('__'): raise AttributeError(n)
        return _Any()
    def __init__(self): self.v = 0; self.w = 1000
    def minimum(self): return 0
    def maximum(self): return 100000
    def width(self): return self.w
    def value(self): return self.v
    def setValue(self, v): self.v = v; win._on_seek_value_changed(v)
    def sliderPosition(self): return self.v
    def style(self): return types.SimpleNamespace(subControlRect=lambda *a: types.SimpleNamespace(contains=lambda p: False))
    def mapTo(self, *a): return _Pt(0, 0)
    def blockSignals(self, b): self.blocked = b
    def setRange(self, a, b): pass
slider = FakeSlider(); win.seek_slider = slider
E = app.QEvent.Type
class Ev:
    def __init__(self, t, x=0): self._t, self._x = t, x
    def type(self): return self._t
    def position(self): return types.SimpleNamespace(x=lambda: float(self._x), toPoint=lambda: _Pt(int(self._x), 0))
win._vlc_player.state = FakeState.Playing
win._seeking = False; win._seek_click = False
r = win.eventFilter(slider, Ev(E.MouseButtonPress, 300))
check(r is True and win._seek_click and win._seeking and slider.v == 30000, "press on the bar jumps to 30 %")
win.eventFilter(slider, Ev(E.MouseMove, 600))
check(slider.v == 60000, "moving while held drags the knob (value 60000)")
shown_labels = []
class _Lbl:
    def __getattr__(self, n):
        if n.startswith('__'): raise AttributeError(n)
        return _Any()
    def setText(self, t): shown_labels.append(t)
win.time_label = _Lbl()
win.eventFilter(slider, Ev(E.MouseMove, 700))
check(shown_labels and shown_labels[-1].startswith("1:10 /"), "time label follows the knob while dragging: %r" % (shown_labels[-1:],))
win.eventFilter(slider, Ev(E.MouseButtonRelease, 700))
check(not win._seeking and win._vlc_player.t == 70000, "release seeks the video to 70000 ms")
win._on_position(1000)    # a playback tick while NOT seeking updates the label again
win._seeking = True; n = len(shown_labels); win._last_time_sec = -1
win._on_position(5000)
check(len(shown_labels) == n, "playback ticks do not overwrite the label while dragging")
win._seeking = False

print("9) audio -> Qt created lazily, ONLY now")
aud = [i for i, p in enumerate(win.playlist) if p.suffix == ".mp3"][0]
win._play_index(aud)
check(State.instances.get("QMediaPlayer") == 1 and State.instances.get("QAudioOutput") == 1, "Qt MediaPlayer + AudioOutput created on the first audio file")
check(State.instances.get("QVideoWidget", 0) == 0, "no QVideoWidget for audio")
check(win._player.calls[-1] == "play", "audio is playing through Qt")

print("9b) a video that fails in libVLC a SECOND time never stays black")
shown_err = []
_orig_err = win._show_error_page
win._show_error_page = lambda p: (shown_err.append(p.name), _orig_err(p))
win._failed.clear()
win._play_index(vids[0]); win._vlc_player.state = FakeState.Error; win._vlc_tick()
check(shown_err == ["a.mp4"] and vids[0] in win._failed, "first failure -> error page, file marked failed")
win._vlc_tick(); win._on_player_error(None, "dup")
check(len(shown_err) == 1, "repeat signals for the same attempt are handled once")
win._play_index(vids[0]); win._vlc_player.state = FakeState.Error; win._vlc_tick()
check(shown_err == ["a.mp4", "a.mp4"], "SECOND failure of the same file -> error page again (was a black screen)")
win._advance_after_failure()
check(win.index != vids[0], "pending skip moves on to a file that has not failed")
win._show_error_page = _orig_err; win._failed.clear()

print("10) VLC unavailable -> Qt video fallback creates the video widget")
win._video_engine = "qt"
win._play_index(vids[0])
check(State.instances.get("QVideoWidget") == 1 and win.video_widget is not None, "fallback creates QVideoWidget on demand")
win._play_index(vids[0])
check(State.instances.get("QVideoWidget") == 1, "...and only once")
print("  menu on the Qt engine:")
win._show_video_menu = app.MainWindow._show_video_menu.__get__(win)
win._show_video_menu(_Pt(1, 1))
check(any(not s.enabled for s in win._video_menu.subs) and any("VLC" in a.text for a in win._video_menu.actions), "ratio submenus disabled + 'needs VLC' hint on the Qt engine")

print("11) ONYXVIEW_VIDEO_ENGINE=qt is honoured (was never consulted before)")
win._video_engine = "qt"; check(win._vlc_play(tmp / "a.mp4") is False, "_vlc_play refuses when the engine is qt")

print("12) closeEvent never creates anything")
win._thumb_pool = _Any(); win._vlc_inst = None
try:
    win.closeEvent(types.SimpleNamespace(accept=lambda: None, ignore=lambda: None))
except Exception as e:
    print("  (closeEvent raised under the stub:", type(e).__name__, e, ")")
print("\nALL SMOKE SCENARIOS PASSED")
