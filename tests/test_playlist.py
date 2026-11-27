"""Unit tests for univiewer.playlist and univiewer.i18n.

Pure Python — stdlib unittest only, no Qt, no pytest. Runs on Linux too:
    python3 -m unittest discover -s tests -v
"""
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent.parent))

from univiewer import i18n, playlist


class TestNaturalKey(unittest.TestCase):
    def test_file2_before_file10(self):
        names = ["file10.jpg", "file2.jpg", "file1.jpg"]
        self.assertEqual(sorted(names, key=playlist.natural_key),
                         ["file1.jpg", "file2.jpg", "file10.jpg"])


class TestClassify(unittest.TestCase):
    def test_kinds(self):
        cases = {
            "a.mp4": "video", "a.mkv": "video", "a.webm": "video",
            "a.mp3": "audio", "a.opus": "audio", "a.amr": "audio",
            "a.wav": "audio", "a.ogg": "audio",
            "a.jpg": "image", "a.png": "image", "a.heic": "image",
            "a.avif": "image", "a.webp": "image",
            "a.gif": "animated", "a.apng": "animated",
            "a.ts": "video", "a.m2ts": "video",   # MPEG transport stream (decision 2026-11-23)
            "a.txt": "unsupported", "a.pdf": "unsupported",
            "a": "unsupported", "a.MP4": "video", "a.JPG": "image",
        }
        for name, want in cases.items():
            with self.subTest(name=name):
                self.assertEqual(playlist.classify(name), want)


class TestBuildPlaylist(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.root = Path(self.tmp.name)

    def tearDown(self):
        self.tmp.cleanup()

    def _touch(self, *names):
        for n in names:
            p = self.root / n
            p.parent.mkdir(parents=True, exist_ok=True)
            p.write_bytes(b"x")

    def test_multi_file_same_folder(self):
        self._touch("b.mp4", "a.jpg", "c.opus", "d.txt", "e.gif")
        got = playlist.build_playlist(
            [str(self.root / "b.mp4"), str(self.root / "a.jpg"),
             str(self.root / "c.opus"), str(self.root / "d.txt"),
             str(self.root / "e.gif")])
        self.assertEqual([p.name for p in got],
                         ["a.jpg", "b.mp4", "c.opus", "e.gif"])

    def test_single_file_expands_to_folder(self):
        self._touch("a.jpg", "b.mp4", "c.mp3", "note.txt")
        got = playlist.build_playlist([str(self.root / "b.mp4")])
        self.assertEqual([p.name for p in got], ["a.jpg", "b.mp4", "c.mp3"])

    def test_folder_input(self):
        self._touch("z.mp4", "a.jpg", "m.opus", "skip.pdf")
        got = playlist.build_playlist([str(self.root)])
        self.assertEqual([p.name for p in got], ["a.jpg", "m.opus", "z.mp4"])

    def test_dedupe(self):
        self._touch("a.jpg", "b.mp4")
        a = str(self.root / "a.jpg")
        got = playlist.build_playlist([a, a, str(self.root / "b.mp4"), a])
        self.assertEqual([p.name for p in got], ["a.jpg", "b.mp4"])

    def test_unsupported_skipped_and_counted(self):
        self._touch("a.jpg", "b.txt")
        self.assertEqual(playlist.count_unsupported(
            [str(self.root / "a.jpg"), str(self.root / "b.txt")]), 1)
        self.assertEqual(playlist.count_unsupported(
            [str(self.root / "b.txt"), str(self.root / "a.jpg")]), 1)

    def test_empty_and_missing(self):
        self.assertEqual(playlist.build_playlist([]), [])
        self.assertEqual(playlist.build_playlist([str(self.root / "nope.mp4")]), [])
        self.assertEqual(playlist.build_playlist([str(self.root / "nope.txt")]), [])

    def test_natural_order_inside_folder(self):
        self._touch("file10.jpg", "file2.jpg", "file1.jpg")
        got = playlist.build_playlist([str(self.root)])
        self.assertEqual([p.name for p in got],
                         ["file1.jpg", "file2.jpg", "file10.jpg"])


class TestDisplayName(unittest.TestCase):
    """E5: filenames are shown EXACTLY as on disk. Latin digits in a
    name must never become Persian digits — only UI numbers (time, %,
    counters, speed) use Persian digits in fa mode."""

    def test_latin_digits_unchanged(self):
        for name in ("photo_2025.jpg", "IMG_1234.png", "clip_007.mp4"):
            shown = playlist.display_name(Path("/x") / name)
            self.assertEqual(shown, name)
            self.assertNotIn("۲۰۲۵", shown)
            self.assertNotIn("۱۲۳۴", shown)
            self.assertNotIn("۰۰۷", shown)

    def test_persian_digits_in_name_are_kept_as_is(self):
        # A file that really is named with Persian digits keeps them —
        # the list never rewrites a name in either direction.
        self.assertEqual(playlist.display_name(Path("/x/photo_۲۰۲۵.jpg")),
                         "photo_۲۰۲۵.jpg")


class TestI18n(unittest.TestCase):
    def test_same_keys_both_languages(self):
        self.assertEqual(set(i18n.STRINGS["en"]), set(i18n.STRINGS["fa"]))

    def test_persian_digits(self):
        self.assertEqual(i18n.to_persian_digits("12:34"), "۱۲:۳۴")


if __name__ == "__main__":
    unittest.main()
