"""Tests for the v2 features (frame-ratio model, right-click detection). Pure Python."""
import sys
import unittest
from fractions import Fraction
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))

from univiewer import aspect as A  # noqa: E402
from univiewer import clicks, i18n  # noqa: E402


class ParseRatioTests(unittest.TestCase):
    def test_common_spellings(self):
        for text, want in [("16:9", (16, 9)), ("16/9", (16, 9)), ("16x9", (16, 9)),
                           ("16×9", (16, 9)), (" 21 : 9 ", (21, 9)), ("9:16", (9, 16))]:
            self.assertEqual(A.parse_ratio(text), want, text)

    def test_decimals_are_exact_fractions(self):
        self.assertEqual(A.parse_ratio("1.85"), (37, 20))
        self.assertEqual(A.parse_ratio("2.35:1"), (47, 20))
        self.assertEqual(A.parse_ratio("1,85"), (37, 20))      # comma
        self.assertEqual(A.parse_ratio("۱٫۸۵"), (37, 20))      # Persian digits + decimal sep

    def test_persian_and_arabic_digits(self):
        self.assertEqual(A.parse_ratio("۱۶:۹"), (16, 9))
        self.assertEqual(A.parse_ratio("١٦:٩"), (16, 9))

    def test_pixel_sizes_reduce_to_a_ratio(self):
        self.assertEqual(A.parse_ratio("1080x1920"), (9, 16))
        self.assertEqual(A.parse_ratio("3840x2160"), (16, 9))

    def test_rejects_garbage_zero_and_extremes(self):
        for bad in ["", "abc", "0:5", "5:0", "16:9:1", "-4:3", "16:", ":9", "100:1", "1:100",
                    None, "1.2.3"]:
            self.assertIsNone(A.parse_ratio(bad), bad)

    def test_never_raises(self):
        for weird in [object(), 5, 3.5, b"16:9", "٣٫٥٫٦"]:
            A.parse_ratio(weird)


class FormatAndGeometryTests(unittest.TestCase):
    def test_labels(self):
        self.assertEqual(A.format_ratio(16, 9), "16:9")
        self.assertEqual(A.format_ratio(21, 9), "21:9")            # as typed, not 7:3
        self.assertEqual(A.format_ratio(185, 100), "1.85:1")
        self.assertEqual(A.format_ratio(47, 20), "2.35:1")
        self.assertEqual(A.format_ratio(1080, 1920), "9:16")
        self.assertEqual(A.format_ratio(0, 5), "")

    def test_fit_rect_portrait_in_landscape(self):
        self.assertEqual(A.fit_rect(1280, 720, 9, 16), (437, 0, 405, 720))

    def test_fit_rect_same_shape_fills_the_area(self):
        self.assertEqual(A.fit_rect(1280, 720, 16, 9), (0, 0, 1280, 720))

    def test_fit_rect_is_centred_and_never_exceeds_the_area(self):
        for cw, ch in [(1280, 720), (720, 1280), (333, 777), (1, 1), (5000, 10)]:
            for w, h in [(16, 9), (9, 16), (1, 1), (21, 9), (185, 100), (1, 2)]:
                x, y, tw, th = A.fit_rect(cw, ch, w, h)
                self.assertTrue(0 <= x and 0 <= y and tw >= 1 and th >= 1)
                self.assertLessEqual(x + tw, cw)
                self.assertLessEqual(y + th, ch)
                self.assertLessEqual(abs((cw - tw) - 2 * x), 1)
                self.assertLessEqual(abs((ch - th) - 2 * y), 1)

    def test_fit_rect_keeps_the_ratio(self):
        _, _, tw, th = A.fit_rect(1920, 1080, 4, 3)
        self.assertAlmostEqual(tw / th, 4 / 3, places=2)

    def test_degenerate_input_gives_the_whole_area(self):
        self.assertEqual(A.fit_rect(0, 0, 16, 9), (0, 0, 0, 0))
        self.assertEqual(A.fit_rect(100, 50, 0, 9), (0, 0, 100, 50))


class AspectModelTests(unittest.TestCase):
    def test_auto_is_inactive(self):
        self.assertFalse(A.AUTO.active)
        self.assertEqual(A.AUTO.label, "")
        self.assertEqual(A.AUTO.to_setting(), "")

    def test_setting_round_trip(self):
        a = A.Aspect(A.MODE_CROP, 9, 16)
        self.assertEqual(A.Aspect.from_setting(a.to_setting()), a)

    def test_bad_settings_fall_back_to_auto(self):
        for bad in ["", None, "crop|9", "weird|9|16", "crop|0|16", "crop|a|b", 5]:
            self.assertEqual(A.Aspect.from_setting(bad), A.AUTO, bad)

    def test_same_ratio_compares_fractions(self):
        a = A.Aspect(A.MODE_STRETCH, 21, 9)
        self.assertTrue(a.same_ratio(7, 3))
        self.assertTrue(a.same_ratio(21, 9))
        self.assertFalse(a.same_ratio(16, 9))
        self.assertFalse(A.AUTO.same_ratio(16, 9))

    def test_presets_are_consistent(self):
        labels = []
        for group in A.PRESET_GROUPS:
            for label, w, h in group:
                labels.append(label)
                self.assertEqual(A.format_ratio(w, h), label)
                parsed = A.parse_ratio(label)
                self.assertEqual(Fraction(parsed[0], parsed[1]), Fraction(w, h), label)
        self.assertEqual(len(labels), len(set(labels)))
        self.assertIn("16:9", labels)
        self.assertIn("9:16", labels)

    def test_vlc_ratio_is_integer_pair(self):
        self.assertEqual(A.vlc_ratio(185, 100), "37:20")
        self.assertEqual(A.vlc_ratio(21, 9), "7:3")
        self.assertEqual(A.vlc_ratio(9, 16), "9:16")

    def test_vlc_settings_per_mode(self):
        self.assertEqual(A.vlc_settings(A.AUTO, True), (None, None))
        self.assertEqual(A.vlc_settings(A.Aspect(A.MODE_STRETCH, 9, 16), True), ("9:16", None))
        self.assertEqual(A.vlc_settings(A.Aspect(A.MODE_CROP, 16, 9), False), (None, "16:9"))
        # canvas: fitted -> libVLC letterboxes; fill -> the video covers the frame
        self.assertEqual(A.vlc_settings(A.Aspect(A.MODE_CANVAS, 1, 1), False), (None, None))
        self.assertEqual(A.vlc_settings(A.Aspect(A.MODE_CANVAS, 1, 1), True), (None, "1:1"))


class ButtonClickTests(unittest.TestCase):
    def run_seq(self, seq):
        b = clicks.ButtonClick()
        return [b.feed(*s) for s in seq]

    def test_fires_once_on_release_over_the_video(self):
        out = self.run_seq([(False, True, True), (True, True, True),
                            (True, True, True), (False, True, True), (False, True, True)])
        self.assertEqual(out, [False, False, False, True, False])

    def test_press_elsewhere_then_release_over_video_is_ignored(self):
        out = self.run_seq([(True, False, True), (True, True, True), (False, True, True)])
        self.assertNotIn(True, out)

    def test_press_on_video_dragged_off_does_not_fire(self):
        out = self.run_seq([(True, True, True), (True, False, True), (False, False, True)])
        self.assertNotIn(True, out)

    def test_inactive_window_never_fires(self):
        out = self.run_seq([(True, True, False), (False, True, False)])
        self.assertNotIn(True, out)

    def test_two_clicks_fire_twice(self):
        seq = [(True, True, True), (False, True, True)] * 2
        self.assertEqual(self.run_seq(seq).count(True), 2)


class NewStringsTests(unittest.TestCase):
    KEYS = ["ratioAuto", "ratioStretch", "ratioCrop", "ratioCanvas", "ratioCustom",
            "ratioRemember", "ratioNeedsVlc", "ratioDlgTitle", "ratioDlgHint",
            "ratioDlgInvalid", "ratioApply", "ratioCancel", "ratioReset",
            "modeStretch", "modeCrop", "modeCanvas"]

    def test_present_in_both_languages_and_non_empty(self):
        for lang in ("en", "fa"):
            for k in self.KEYS:
                self.assertTrue(i18n.STRINGS[lang].get(k), f"{lang}:{k}")
        self.assertEqual(set(i18n.STRINGS["en"]), set(i18n.STRINGS["fa"]))


if __name__ == "__main__":
    unittest.main()
