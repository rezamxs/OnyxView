"""Tests for the 2026-11-22 fixes (univiewer_fixed.zip).

Covers everything verifiable without a live GUI: natural sort on fancy
digits (bug 3), open-from-file start index (bug 1), the click detector
(bug 2), byte formatting, diagnostic logging, fit-size math and the
big-image decode limit (bug 8). Qt parts run under
QT_QPA_PLATFORM=offscreen automatically. stdlib unittest only, no pytest.
"""
import os
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent.parent))
os.environ.setdefault("QT_QPA_PLATFORM", "offscreen")

from univiewer import playlist
from univiewer.clicks import ClickDetector
from univiewer.logsetup import init_logging, log_path
from univiewer.measure import format_bytes


class TestNaturalKeyFancyDigits(unittest.TestCase):
    """Bug 3: str.isdigit() is True for '²'/'①' but int() rejects them —
    one such filename used to raise ValueError and the whole folder
    failed to open. The fix decides by POSITION, not isdigit()."""

    def test_superscript_and_circled_digits_do_not_crash(self):
        names = ["file2.jpg", "file10.jpg", "file².jpg", "file①.jpg"]
        try:
            ordered = sorted(names, key=playlist.natural_key)
        except ValueError as e:  # pragma: no cover
            self.fail(f"natural_key raised on fancy digits: {e}")
        # 'file2'/'file10' still sort naturally; fancy-digit names keep
        # their text position (no int conversion happened for them).
        self.assertIn("file2.jpg", ordered)
        self.assertLess(ordered.index("file2.jpg"), ordered.index("file10.jpg"))

    def test_digits_still_sort_naturally(self):
        names = ["a10.png", "a2.png", "a1.png"]
        self.assertEqual(sorted(names, key=playlist.natural_key),
                         ["a1.png", "a2.png", "a10.png"])

    def test_arabic_indic_digits_sort_as_numbers(self):
        # '٣' is a Unicode DECIMAL digit: re \d matches it and int()
        # accepts it, so it must be compared numerically (2 < 3 < 10),
        # not crash.
        names = ["a٣.png", "a2.png", "a10.png"]
        ordered = sorted(names, key=playlist.natural_key)
        self.assertEqual(ordered, ["a2.png", "a٣.png", "a10.png"])


class TestStartIndex(unittest.TestCase):
    """Bug 1: opening ONE file (Explorer double-click) expands the
    playlist to its folder, so playback must START at that file."""

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.root = Path(self.tmp.name)
        for n in ("01.jpg", "02.jpg", "03.jpg", "04.jpg"):
            (self.root / n).write_bytes(b"x")

    def tearDown(self):
        self.tmp.cleanup()

    def test_single_file_starts_at_that_file(self):
        pl = playlist.build_playlist([str(self.root / "03.jpg")])
        self.assertEqual(playlist.start_index([str(self.root / "03.jpg")], pl), 2)

    def test_multiple_files_start_at_first(self):
        pl = playlist.build_playlist(
            [str(self.root / "02.jpg"), str(self.root / "04.jpg")])
        self.assertEqual(
            playlist.start_index([str(self.root / "02.jpg"),
                                  str(self.root / "04.jpg")], pl), 0)

    def test_directory_starts_at_first(self):
        pl = playlist.build_playlist([str(self.root)])
        self.assertEqual(playlist.start_index([str(self.root)], pl), 0)

    def test_missing_file_starts_at_first(self):
        pl = playlist.build_playlist([str(self.root / "02.jpg")])
        self.assertEqual(
            playlist.start_index([str(self.root / "nope.jpg")], pl), 0)

    @unittest.skipUnless(sys.platform == "win32", "normcase is case-folding only on Windows")
    def test_case_insensitive_match(self):
        pl = playlist.build_playlist([str(self.root / "02.jpg")])
        self.assertEqual(
            playlist.start_index([str(self.root / "02.JPG")], pl), 1)


class TestClickDetector(unittest.TestCase):
    """Bug 2: clicks ON the libVLC video surface. A click is a press EDGE
    while hovering the video and the window is active; single is delayed
    past the double interval; held buttons never repeat."""

    def setUp(self):
        self.d = ClickDetector(0.5)

    def _press(self, t, hovering=True, active=True):
        return self.d.feed(t, True, hovering, active)

    def _release(self, t):
        return self.d.feed(t, False, True, True)

    def test_single_click_after_interval(self):
        self.assertIsNone(self._press(0.0))
        self.assertIsNone(self._release(0.05))
        self.assertEqual(self._release(0.6), "single")

    def test_fast_second_press_is_double(self):
        self.assertIsNone(self._press(0.0))
        self.assertIsNone(self._release(0.05))
        self.assertEqual(self._press(0.15), "double")
        # the cancelled single must not arrive later
        self.assertIsNone(self._release(1.5))

    def test_held_button_never_repeats(self):
        self.assertIsNone(self._press(0.0))
        self.assertIsNone(self.d.feed(0.05, True, True, True))   # still held
        self.assertIsNone(self.d.feed(0.10, True, True, True))
        self.assertEqual(self.d.feed(0.70, True, True, True), "single")
        self.assertIsNone(self.d.feed(1.00, True, True, True))   # no repeat

    def test_press_outside_video_ignored(self):
        self.assertIsNone(self._press(0.0, hovering=False))
        self.assertIsNone(self._release(0.1))
        self.assertIsNone(self._release(0.9))  # no delayed single either

    def test_press_on_inactive_window_ignored(self):
        self.assertIsNone(self._press(0.0, active=False))
        self.assertIsNone(self._release(0.1))
        self.assertIsNone(self._release(0.9))

    def test_reset_cancels_pending_single(self):
        self._press(0.0)
        self.d.reset()
        self.assertIsNone(self._release(1.0))

    def test_interval_has_floor(self):
        d = ClickDetector(0.001)
        self.assertGreaterEqual(d.interval, 0.1)


class TestFormatBytes(unittest.TestCase):
    def test_bytes(self):
        self.assertEqual(format_bytes(0), "0 B")
        self.assertEqual(format_bytes(999), "999 B")

    def test_kb(self):
        self.assertEqual(format_bytes(1024), "1.0 KB")
        self.assertEqual(format_bytes(1023), "1023 B")

    def test_boundary_rounds_up_to_mb(self):
        # 1048575 B must NOT show "1024.0 KB"
        self.assertEqual(format_bytes(1048575), "1.0 MB")

    def test_mb_and_gb(self):
        self.assertEqual(format_bytes(1048576), "1.0 MB")
        self.assertEqual(format_bytes(999999999), "953.7 MB")
        self.assertEqual(format_bytes(1073741824), "1.0 GB")

    def test_garbage_and_negative(self):
        self.assertEqual(format_bytes("abc"), "—")
        self.assertEqual(format_bytes(-5), "—")


class TestLogSetup(unittest.TestCase):
    def setUp(self):
        import logging
        self.tmp = tempfile.TemporaryDirectory()
        os.environ["LOCALAPPDATA"] = self.tmp.name
        self._old_hook = sys.excepthook
        # a fresh handler set per test (the singleton logger keeps the
        # file open, which blocks TemporaryDirectory cleanup on Windows)
        self.log = logging.getLogger("univiewer")
        for h in list(self.log.handlers):
            self.log.removeHandler(h)
            h.close()

    def tearDown(self):
        sys.excepthook = self._old_hook
        for h in list(self.log.handlers):
            self.log.removeHandler(h)
            h.close()
        os.environ.pop("LOCALAPPDATA", None)
        self.tmp.cleanup()

    def test_creates_file_and_sets_hook(self):
        log = init_logging()
        self.assertTrue(log_path().exists())
        self.assertTrue(any("RotatingFileHandler" in type(h).__name__
                            for h in log.handlers))
        self.assertIsNot(sys.excepthook, self._old_hook)
        log.info("test message")
        with open(log_path(), encoding="utf-8") as f:
            self.assertIn("test message", f.read())

    def test_second_call_returns_same_logger(self):
        self.assertIs(init_logging(), init_logging())


class TestFitSize(unittest.TestCase):
    """_fit_size: 1 media px = 1 physical px, capped at 90% of the
    screen, tiny media upscaled to at least 360 px wide."""

    @classmethod
    def setUpClass(cls):
        from PySide6.QtWidgets import QApplication
        cls.app = QApplication.instance() or QApplication([])

    def test_small_image_keeps_native_size(self):
        from univiewer.app import _fit_size
        from PySide6.QtCore import QRect
        self.assertEqual(_fit_size(500, 400, QRect(0, 0, 1920, 1080)),
                         (500, 400))

    def test_large_image_capped_at_90_percent(self):
        from univiewer.app import _fit_size
        from PySide6.QtCore import QRect
        aw, ah = 1366, 728   # work area of the dev machine's screen
        w, h = _fit_size(4000, 3000, QRect(0, 0, aw, ah))
        self.assertLessEqual(w, int(0.90 * aw))
        self.assertLessEqual(h, int(0.90 * ah))
        # uniform downscale, never stretched
        self.assertAlmostEqual(w / h, 4000 / 3000, delta=0.02)

    def test_tiny_image_upscaled_to_360(self):
        from univiewer.app import _fit_size
        from PySide6.QtCore import QRect
        w, h = _fit_size(100, 50, QRect(0, 0, 1920, 1080))
        self.assertEqual((w, h), (360, 180))

    def test_degenerate_size_gets_default(self):
        from univiewer.app import _fit_size
        self.assertEqual(_fit_size(0, 0), (800, 600))


class TestBigImageDecodeLimit(unittest.TestCase):
    """Bug 8: Qt 6 refuses to decode images over the allocation limit
    (256 MB default ≈ 64 MP) — huge screenshots showed "could not
    open". The app raises the limit to 1024 MB; 291 MB of decoded data
    must now go through."""

    IMG_W, IMG_H = 9600, 7600   # 73 MP ≈ 291 MB decoded

    @classmethod
    def setUpClass(cls):
        from PIL import Image
        cls.tmp = tempfile.TemporaryDirectory()
        cls.png = Path(cls.tmp.name) / "big.png"
        im = Image.new("RGB", (cls.IMG_W, cls.IMG_H), (66, 135, 245))
        im.save(cls.png, format="PNG", compress_level=1)
        im.close()

    @classmethod
    def tearDownClass(cls):
        cls.tmp.cleanup()

    def test_decode_over_old_limit_succeeds_under_1024(self):
        from PySide6.QtGui import QImageReader
        old = QImageReader.allocationLimit()
        try:
            r = QImageReader(str(self.png))
            QImageReader.setAllocationLimit(8)   # 8 MB: must refuse
            self.assertTrue(r.read().isNull(), "8 MB limit did not refuse a 291 MB image")
            r2 = QImageReader(str(self.png))
            QImageReader.setAllocationLimit(1024)
            img = r2.read()
            self.assertFalse(img.isNull(), "1024 MB limit failed to decode 73 MP image")
            self.assertEqual(img.width(), self.IMG_W)
            self.assertEqual(img.height(), self.IMG_H)
        finally:
            QImageReader.setAllocationLimit(old)


class _WindowCase(unittest.TestCase):
    """Base for offscreen MainWindow tests. QSettings are redirected to a
    temp INI so the tests never touch the real registry prefs."""

    @classmethod
    def setUpClass(cls):
        from PySide6.QtWidgets import QApplication
        cls.app = QApplication.instance() or QApplication([])

    def setUp(self):
        from PySide6.QtCore import QSettings
        self.tmp = tempfile.TemporaryDirectory()
        # PySide6 6.12's QSettings(org, app) ignores setDefaultFormat/
        # setPath — the app's UNIVIEWER_SETTINGS_INI hook is the reliable
        # isolation (real registry stays untouched).
        self.ini = str(Path(self.tmp.name) / "prefs.ini")
        os.environ["UNIVIEWER_SETTINGS_INI"] = self.ini

    def tearDown(self):
        os.environ.pop("UNIVIEWER_SETTINGS_INI", None)
        self.tmp.cleanup()

    def _make_images(self, names):
        from PySide6.QtGui import QImage
        root = Path(self.tmp.name) / "media"
        root.mkdir(exist_ok=True)
        for n in names:
            img = QImage(320, 200, QImage.Format.Format_RGB32)
            img.fill(0x4488CC)
            img.save(str(root / n))
        return root


class TestEndOfPlaylistStay(_WindowCase):
    """Bug 11 (decision 2026-11-23): with loop OFF, playback that reaches
    the END of the playlist stays on the last file — it must NOT wrap to
    file 0. Manual Next/Prev still wrap; loop ON replays the same file."""

    def _window(self, root):
        from univiewer.app import MainWindow
        w = MainWindow(initial_paths=[str(root / "01.jpg")])
        w.show()
        return w

    def test_end_of_list_stays_on_last_file(self):
        from PySide6.QtCore import QEventLoop, QTimer
        root = self._make_images(["01.jpg", "02.jpg", "03.jpg", "04.jpg"])
        w = self._window(root)
        loop = QEventLoop(); QTimer.singleShot(200, loop.quit); loop.exec()
        self.assertEqual(w.playlist_widget.count(), 4)
        w._loop = False
        w.index = 3                      # last file just ENDED
        w._vlc_media_ended()
        self.assertEqual(w.index, 3, "loop OFF wrapped to file 0 at list end")

    def test_mid_list_still_advances(self):
        from PySide6.QtCore import QEventLoop, QTimer
        root = self._make_images(["01.jpg", "02.jpg", "03.jpg", "04.jpg"])
        w = self._window(root)
        loop = QEventLoop(); QTimer.singleShot(200, loop.quit); loop.exec()
        w._loop = False
        w.index = 1
        w._vlc_media_ended()
        self.assertEqual(w.index, 2)

    def test_loop_on_replays_same_file(self):
        from PySide6.QtCore import QEventLoop, QTimer
        root = self._make_images(["01.jpg", "02.jpg", "03.jpg"])
        w = self._window(root)
        loop = QEventLoop(); QTimer.singleShot(200, loop.quit); loop.exec()
        w._loop = True
        w.index = 2
        w._vlc_media_ended()
        self.assertEqual(w.index, 2)
        w.close()


class TestLangAndSpeedPersistence(_WindowCase):
    """Decision 2026-11-23: saved lang/speed take effect at startup."""

    def _settings(self):
        from PySide6.QtCore import QSettings
        # the SAME INI the window reads via the UNIVIEWER_SETTINGS_INI hook
        return QSettings(self.ini, QSettings.Format.IniFormat)

    def test_saved_lang_is_honoured(self):
        from univiewer.app import MainWindow
        self._settings().setValue("lang", "fa")
        self._settings().sync()
        w = MainWindow()
        self.assertEqual(w.lang, "fa")

    def test_first_launch_defaults_to_english(self):
        from univiewer.app import MainWindow
        self._settings().clear()
        w = MainWindow()
        self.assertEqual(w.lang, "en")

    def test_garbage_lang_falls_back_to_english(self):
        from univiewer.app import MainWindow
        self._settings().setValue("lang", "de")
        self._settings().sync()
        w = MainWindow()
        self.assertEqual(w.lang, "en")

    def test_toggle_lang_persists(self):
        from univiewer.app import MainWindow
        self._settings().clear()
        w = MainWindow()
        w.toggle_lang()
        w.settings.sync()
        self.assertEqual(self._settings().value("lang"), "fa")

    def test_saved_speed_restored_to_combo(self):
        from univiewer.app import MainWindow, SPEED_STEPS
        self._settings().clear()
        self._settings().setValue("speed", 1.5)
        self._settings().sync()
        w = MainWindow()
        self.assertEqual(w.speed_combo.currentIndex(), SPEED_STEPS.index(1.5))


class TestZoomPreservesPan(_WindowCase):
    """Decision 2026-11-23: zooming must keep the point the user was
    looking at (the old code re-centred and threw the pan away)."""

    def test_zoom_keeps_viewport_fraction(self):
        from PySide6.QtCore import QEventLoop, Qt, QTimer
        from univiewer.app import MainWindow
        root = self.tmp.name
        from PySide6.QtGui import QImage
        img = QImage(2200, 1400, QImage.Format.Format_RGB32)
        img.fill(0x3366AA)
        img.save(str(Path(root) / "pan_test.png"))
        w = MainWindow(initial_paths=[str(Path(root) / "pan_test.png")])
        w.show()
        loop = QEventLoop(); QTimer.singleShot(250, loop.quit); loop.exec()
        sc = w._image_scroll
        def frac(sb):
            span = sb.maximum() - sb.minimum()
            return 0.5 if span <= 0 else (sb.value() - sb.minimum()) / span
        w._zoom_step(2.0)
        w._zoom_step(1.25)
        loop = QEventLoop(); QTimer.singleShot(120, loop.quit); loop.exec()
        self.app.processEvents()
        h, v = frac(sc.horizontalScrollBar()), frac(sc.verticalScrollBar())
        self.assertGreater(sc.horizontalScrollBar().maximum(), 0,
                           "content not scrollable — test setup broken")
        self.assertAlmostEqual(h, 0.5, delta=0.08)
        self.assertAlmostEqual(v, 0.5, delta=0.08)
        # pan away from centre, zoom again: the SAME point must stay put
        sc.horizontalScrollBar().setValue(int(
            sc.horizontalScrollBar().minimum() + 0.15 *
            (sc.horizontalScrollBar().maximum() - sc.horizontalScrollBar().minimum())))
        self.app.processEvents()
        before = frac(sc.horizontalScrollBar())
        w._zoom_step(1.25)
        loop = QEventLoop(); QTimer.singleShot(120, loop.quit); loop.exec()
        self.app.processEvents()
        self.assertAlmostEqual(frac(sc.horizontalScrollBar()), before, delta=0.06)
        w.close()


class TestGifLazyAndBroken(_WindowCase):
    """Decision 2026-11-23: GIFs play WITHOUT an upfront full-file
    n_frames scan, and a broken frame must never crash or spin — it
    skips, and after two consecutive failures the animation stops."""

    def _make_gif(self, frames, name="anim.gif"):
        from PIL import Image
        root = Path(self.tmp.name) / "media"
        root.mkdir(exist_ok=True)
        p = root / name
        ims = [Image.new("RGB", (240, 160), (i * 17 % 255, 90, 140))
               for i in range(frames)]
        ims[0].save(p, save_all=True, append_images=ims[1:], duration=60)
        return p

    def test_animated_gif_plays_lazily(self):
        from PySide6.QtCore import QEventLoop, QTimer
        from univiewer.app import MainWindow
        w = MainWindow(initial_paths=[str(self._make_gif(12))])
        w.show()
        loop = QEventLoop(); QTimer.singleShot(300, loop.quit); loop.exec()
        self.assertTrue(w._anim_timer.isActive())
        self.assertEqual(w._anim_fails, 0)
        self.assertTrue(w._anim_im is not None)
        w.close()

    def test_truncated_gif_does_not_crash(self):
        from PySide6.QtCore import QEventLoop, QTimer
        from univiewer.app import MainWindow
        src = self._make_gif(12, "to_trunc.gif")
        raw = src.read_bytes()
        p = Path(self.tmp.name) / "media" / "trunc.gif"
        p.write_bytes(raw[: len(raw) // 3])
        w = MainWindow(initial_paths=[str(p)])
        w.show()
        loop = QEventLoop(); QTimer.singleShot(400, loop.quit); loop.exec()
        # no crash, and the window is still alive; either a still frame or
        # a bounded animation — but never a spinning broken timer
        self.assertTrue(w._anim_fails <= 2)
        # The old per-file FileState model was replaced by the aspect/fill
        # rework (2026-11-25): errors surface as toasts and the failed-file
        # set now, so assert that equivalent instead of w._state.
        self.assertEqual(getattr(w, "_failed", set()), set())
        w.close()

    def test_garbage_animation_file_falls_back_to_still_or_error(self):
        from PySide6.QtCore import QEventLoop, QTimer
        from univiewer.app import MainWindow
        p = Path(self.tmp.name) / "media" / "junk.gif"
        p.parent.mkdir(exist_ok=True)
        p.write_bytes(b"GIF89a" + b"\x00" * 64)
        w = MainWindow(initial_paths=[str(p)])
        w.show()
        loop = QEventLoop(); QTimer.singleShot(300, loop.quit); loop.exec()
        # survived: either the animation handle is closed/cleaned or the
        # bounded failure counter caught it — the app must not die
        self.assertTrue(w._anim_im is None or w._anim_fails <= 2)
        w.close()


if __name__ == "__main__":
    unittest.main()
