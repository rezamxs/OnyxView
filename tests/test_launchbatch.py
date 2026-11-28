"""Unit tests for onyxview.launchbatch (pure Python, runs on Linux)."""
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent.parent))

from onyxview.launchbatch import LaunchBatcher


class TestLaunchBatcher(unittest.TestCase):
    def test_siblings_merge_with_initial_launch(self):
        b = LaunchBatcher(1.5)
        b.start(["C:/m/a.jpg"], now=10.0)
        self.assertEqual(b.add(["C:/m/b.mp4"], now=10.2), ["C:/m/a.jpg", "C:/m/b.mp4"])
        self.assertEqual(b.add(["C:/m/c.mp3"], now=10.4),
                         ["C:/m/a.jpg", "C:/m/b.mp4", "C:/m/c.mp3"])

    def test_late_launch_starts_fresh(self):
        b = LaunchBatcher(1.5)
        b.start(["a.jpg"], now=0.0)
        self.assertEqual(b.add(["z.jpg"], now=60.0), ["z.jpg"])

    def test_empty_payload_only_raises(self):
        b = LaunchBatcher()
        b.start(["a.jpg"], now=0.0)
        self.assertIsNone(b.add([], now=0.1))
        self.assertIsNone(b.add(["  "], now=0.1))

    def test_duplicates_kept_once(self):
        b = LaunchBatcher()
        b.start(["a.jpg"], now=0.0)
        self.assertEqual(b.add(["a.jpg", "b.jpg"], now=0.1), ["a.jpg", "b.jpg"])

    def test_no_initial_launch(self):
        b = LaunchBatcher()
        b.start([], now=0.0)
        self.assertEqual(b.add(["a.jpg"], now=0.2), ["a.jpg"])


if __name__ == "__main__":
    unittest.main()
