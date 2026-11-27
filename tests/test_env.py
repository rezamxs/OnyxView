"""Tests for univiewer._env — pure python, no Qt."""
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))

from univiewer._env import choose_video_engine


class TestVideoEngineChoice(unittest.TestCase):
    def test_vlc_is_default_when_importable(self):
        self.assertEqual(choose_video_engine(True, None), "vlc")
        self.assertEqual(choose_video_engine(True, ""), "vlc")
        self.assertEqual(choose_video_engine(True, "junk"), "vlc")

    def test_qt_when_vlc_missing(self):
        self.assertEqual(choose_video_engine(False, None), "qt")
        self.assertEqual(choose_video_engine(False, ""), "qt")

    def test_env_overrides_default(self):
        self.assertEqual(choose_video_engine(True, "qt"), "qt")
        self.assertEqual(choose_video_engine(False, "vlc"), "vlc")

    def test_env_is_case_insensitive(self):
        self.assertEqual(choose_video_engine(True, "  QT "), "qt")
        self.assertEqual(choose_video_engine(True, "VLC"), "vlc")


if __name__ == "__main__":
    unittest.main()
