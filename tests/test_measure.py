"""Tests for univiewer.measure (pure python, no Qt)."""
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))

from univiewer.measure import FrameLog, HeartbeatLog, format_bytes, is_tall_or_wide


class TestFrameLog(unittest.TestCase):
    def test_perfect_30fps_has_no_gaps(self):
        log = FrameLog()
        for i in range(61):
            log.add(i / 30.0)
        s = log.summarize(30.0)
        self.assertEqual(s["frames"], 61)
        self.assertAlmostEqual(s["fps_real"], 30.0, places=1)
        self.assertEqual(s["gaps_over_1_5x"], 0)
        self.assertEqual(s["gap_rate"], 0.0)

    def test_one_big_gap_is_counted(self):
        log = FrameLog()
        t = 0.0
        for _ in range(30):
            log.add(t)
            t += 1 / 30.0
        t += 0.5  # a 500ms stall = 15 frames at 30fps
        for _ in range(30):
            log.add(t)
            t += 1 / 30.0
        s = log.summarize(30.0)
        self.assertEqual(s["gaps_over_1_5x"], 1)
        self.assertGreaterEqual(s["worst_gap_ms"], 500.0)
        self.assertGreaterEqual(s["worst_gap_frames"], 15.0)

    def test_too_few_frames_returns_empty(self):
        self.assertEqual(FrameLog().summarize(30.0), {})
        log = FrameLog()
        log.add(0.0)
        self.assertEqual(log.summarize(30.0), {})


class TestHeartbeatLog(unittest.TestCase):
    def test_blocked_window_flagged(self):
        hb = HeartbeatLog()
        hb.add(12.0)
        hb.add(87.0)  # UI thread blocked 87ms
        hb.close_window(0.0)
        self.assertTrue(hb.windows[0]["blocked_over_50ms"])
        self.assertEqual(hb.windows[0]["worst_delay_ms"], 87.0)

    def test_clean_window_not_flagged(self):
        hb = HeartbeatLog()
        hb.add(16.0)
        hb.close_window(5.0)
        self.assertFalse(hb.windows[0]["blocked_over_50ms"])


class TestFormatBytes(unittest.TestCase):
    def test_sizes(self):
        self.assertEqual(format_bytes(512), "512 B")
        self.assertEqual(format_bytes(2048), "2.0 KB")
        self.assertEqual(format_bytes(2_400_000), "2.3 MB")
        self.assertEqual(format_bytes(-1), "—")


class TestTallOrWide(unittest.TestCase):
    def test_normal_is_not_tall(self):
        self.assertFalse(is_tall_or_wide(1920, 1080))
        self.assertFalse(is_tall_or_wide(1080, 1920))

    def test_long_web_screenshot_is_tall(self):
        self.assertTrue(is_tall_or_wide(800, 2400))   # 1:3 tall
        self.assertTrue(is_tall_or_wide(4000, 1000))  # 4:1 wide

    def test_boundary(self):
        self.assertFalse(is_tall_or_wide(1000, 2000))  # exactly 1:2, not over
        self.assertTrue(is_tall_or_wide(1000, 2001))


if __name__ == "__main__":
    unittest.main()
