"""Regression tests for the review fixes. Pure Python — no Qt / PySide6 needed.

Run from the folder that contains `univiewer/` and `tests/`:
    python -m unittest discover -s tests -v
"""
import logging
import os
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))

from univiewer import clicks, i18n, logsetup, measure, playlist  # noqa: E402


class NaturalKeyTests(unittest.TestCase):
    def test_numeric_order(self):
        names = ["img10.jpg", "img2.jpg", "img1.jpg"]
        self.assertEqual(sorted(names, key=playlist.natural_key),
                         ["img1.jpg", "img2.jpg", "img10.jpg"])

    def test_isdigit_but_not_decimal_characters_do_not_crash(self):
        # '²' and '①' are str.isdigit() but int() rejects them: used to raise ValueError
        for name in ["1²3.jpg", "a1②3.jpg", "9²9²9.png"]:
            playlist.natural_key(name)          # must not raise

    def test_persian_and_arabic_digits_sort_numerically(self):
        names = ["عکس ۱۰.jpg", "عکس ۲.jpg", "عکس ١.jpg"]
        self.assertEqual(sorted(names, key=playlist.natural_key),
                         ["عکس ١.jpg", "عکس ۲.jpg", "عکس ۱۰.jpg"])

    def test_keys_are_mutually_comparable(self):
        keys = [playlist.natural_key(n) for n in
                ["a1²3.jpg", "a1.jpg", "1.jpg", "b.jpg", "", "²"]]
        sorted(keys)                             # no TypeError between int/str slots

    def test_one_odd_filename_does_not_break_the_folder(self):
        with tempfile.TemporaryDirectory() as d:
            for n in ["a.jpg", "b.jpg", "1²3.jpg", "c.jpg"]:
                Path(d, n).write_bytes(b"x")
            got = [p.name for p in playlist.build_playlist([d])]
            self.assertEqual(sorted(got), ["1²3.jpg", "a.jpg", "b.jpg", "c.jpg"])


class StartIndexTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.d = Path(self.tmp.name)
        for n in ["IMG_0001.jpg", "IMG_0002.jpg", "IMG_0057.jpg", "IMG_0100.jpg", "notes.txt"]:
            (self.d / n).write_bytes(b"x")

    def tearDown(self):
        self.tmp.cleanup()

    def test_single_file_starts_at_that_file(self):
        clicked = self.d / "IMG_0057.jpg"
        pl = playlist.build_playlist([str(clicked)])
        self.assertEqual(pl[playlist.start_index([str(clicked)], pl)].name, "IMG_0057.jpg")

    def test_single_file_in_the_middle_of_the_folder(self):
        clicked = self.d / "IMG_0002.jpg"
        pl = playlist.build_playlist([str(clicked)])
        self.assertEqual(pl[playlist.start_index([str(clicked)], pl)].name, "IMG_0002.jpg")

    def test_folder_starts_at_first(self):
        pl = playlist.build_playlist([str(self.d)])
        self.assertEqual(playlist.start_index([str(self.d)], pl), 0)

    def test_multi_selection_starts_at_first(self):
        sel = [str(self.d / "IMG_0100.jpg"), str(self.d / "IMG_0002.jpg")]
        pl = playlist.build_playlist(sel)
        self.assertEqual(playlist.start_index(sel, pl), 0)

    def test_missing_or_empty_inputs_are_safe(self):
        self.assertEqual(playlist.start_index([], []), 0)
        self.assertEqual(playlist.start_index([str(self.d / "nope.jpg")], []), 0)


class FormatBytesTests(unittest.TestCase):
    def test_boundaries(self):
        f = measure.format_bytes
        self.assertEqual(f(0), "0 B")
        self.assertEqual(f(1023), "1023 B")
        self.assertEqual(f(1024), "1.0 KB")
        self.assertEqual(f(1048575), "1.0 MB")        # was "1024.0 KB"
        self.assertEqual(f(1048576), "1.0 MB")
        self.assertEqual(f(1073741823), "1.0 GB")     # was "1024.0 MB"
        self.assertEqual(f(5 * 1024 ** 3), "5.0 GB")
        self.assertEqual(f(-1), "—")
        self.assertEqual(f("x"), "—")


class I18nTests(unittest.TestCase):
    def test_both_languages_have_identical_keys(self):
        self.assertEqual(set(i18n.STRINGS["en"]), set(i18n.STRINGS["fa"]))

    def test_language_button_label_exists_in_both(self):
        # the language button now shows the OTHER language (no HTML in QPushButton)
        self.assertTrue(i18n.STRINGS["en"]["language"])
        self.assertTrue(i18n.STRINGS["fa"]["language"])


class ClickDetectorTests(unittest.TestCase):
    def run_samples(self, samples, interval=0.5):
        """samples: (t, down, hovering, active) -> list of (t, event)."""
        d = clicks.ClickDetector(interval)
        out = []
        for t, down, hov, act in samples:
            ev = d.feed(t, down, hov, act)
            if ev:
                out.append((t, ev))
        return out

    def test_single_click_fires_after_the_double_click_window(self):
        s = [(0.00, True, True, True), (0.05, False, True, True)]
        s += [(0.10 + i * 0.05, False, True, True) for i in range(15)]
        self.assertEqual([e for _, e in self.run_samples(s)], ["single"])

    def test_fast_double_click_is_a_double_not_a_single(self):
        # 150 ms between presses: the old 250 ms "pressed since last call" poll saw ONE click
        s = [(0.00, True, True, True), (0.05, False, True, True),
             (0.15, True, True, True), (0.20, False, True, True)]
        s += [(0.25 + i * 0.05, False, True, True) for i in range(20)]
        self.assertEqual([e for _, e in self.run_samples(s)], ["double"])

    def test_holding_the_button_is_one_click(self):
        s = [(i * 0.05, True, True, True) for i in range(40)]      # held for 2 s
        s += [(2.0 + i * 0.05, False, True, True) for i in range(15)]
        self.assertEqual([e for _, e in self.run_samples(s)], ["single"])

    def test_two_slow_clicks_are_two_singles(self):
        s = [(0.0, True, True, True), (0.05, False, True, True)]
        s += [(0.1 + i * 0.05, False, True, True) for i in range(15)]
        s += [(1.0, True, True, True), (1.05, False, True, True)]
        s += [(1.1 + i * 0.05, False, True, True) for i in range(15)]
        self.assertEqual([e for _, e in self.run_samples(s)], ["single", "single"])

    def test_press_over_the_pill_or_toolbar_is_ignored(self):
        # THE old bug: clicks on pill buttons were attributed to the video
        s = [(0.0, True, False, True), (0.05, False, False, True)]
        s += [(0.1 + i * 0.05, False, False, True) for i in range(20)]
        self.assertEqual(self.run_samples(s), [])

    def test_press_while_window_inactive_or_just_activated_is_ignored(self):
        s = [(0.0, True, True, False), (0.05, False, True, False)]
        s += [(0.1 + i * 0.05, False, True, False) for i in range(20)]
        self.assertEqual(self.run_samples(s), [])

    def test_drag_from_outside_onto_the_video_is_not_a_click(self):
        s = [(0.0, True, False, True), (0.05, True, True, True), (0.10, True, True, True),
             (0.15, False, True, True)]
        s += [(0.2 + i * 0.05, False, True, True) for i in range(20)]
        self.assertEqual(self.run_samples(s), [])

    def test_reset_drops_a_pending_single_click(self):
        d = clicks.ClickDetector(0.5)
        d.feed(0.0, True, True, True)
        d.reset()                                   # file changed
        self.assertIsNone(d.feed(1.0, False, True, True))

    def test_pending_single_still_fires_if_cursor_leaves_the_video(self):
        d = clicks.ClickDetector(0.5)
        d.feed(0.0, True, True, True)
        d.feed(0.05, False, True, True)
        self.assertEqual(d.feed(0.7, False, False, True), "single")


class LoggingTests(unittest.TestCase):
    def test_log_file_is_written_and_hooks_installed(self):
        with tempfile.TemporaryDirectory() as d:
            old_env = os.environ.get("LOCALAPPDATA")
            old_hook, old_thook = sys.excepthook, __import__("threading").excepthook
            os.environ["LOCALAPPDATA"] = d
            log = logging.getLogger(logsetup.LOG_NAME)
            for h in list(log.handlers):
                log.removeHandler(h); h.close()
            try:
                lg = logsetup.init_logging()
                lg.warning("hello-from-test")
                for h in lg.handlers:
                    h.flush()
                text = (Path(d) / "UniViewer" / "univiewer.log").read_text(encoding="utf-8")
                self.assertIn("hello-from-test", text)
                self.assertIsNot(sys.excepthook, old_hook)
            finally:
                for h in list(log.handlers):
                    log.removeHandler(h); h.close()
                sys.excepthook = old_hook
                __import__("threading").excepthook = old_thook
                if old_env is None:
                    os.environ.pop("LOCALAPPDATA", None)
                else:
                    os.environ["LOCALAPPDATA"] = old_env


if __name__ == "__main__":
    unittest.main()
