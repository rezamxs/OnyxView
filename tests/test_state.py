"""Tests for univiewer.state (pure python, no Qt).

Covers the section (B) state-transition test: video -> photo -> audio
-> video, printing the state after every transition.
"""
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))

from univiewer.state import FileState, controls_for_kind, transition_states


class TestFileState(unittest.TestCase):
    def test_reset_clears_everything(self):
        s = FileState(duration_ms=105_000, position_ms=42_000, zoom=2.5,
                      fit_mode="width", rotation=90, speed=1.5,
                      error="boom")
        s.reset()
        self.assertEqual(s, FileState())

    def test_image_controls_have_no_seek_time_volume_speed_loop_play(self):
        c = controls_for_kind("image")
        for k in ("seek", "time", "volume", "speed", "loop", "play"):
            self.assertFalse(c[k], k)
        for k in ("zoom", "fit", "rotate"):
            self.assertTrue(c[k], k)

    def test_gif_has_play_pause_only_no_seek_time_sound(self):
        # A GIF has no seekable timeline or duration: only play/pause
        # (pauses the animation) plus the photo tools. Seek, time,
        # volume, speed and loop are all hidden for it.
        c = controls_for_kind("animated")
        self.assertTrue(c["play"])
        for k in ("seek", "time", "volume", "speed", "loop"):
            self.assertFalse(c[k], k)

    def test_video_has_full_controls_no_photo_tools(self):
        c = controls_for_kind("video")
        for k in ("seek", "time", "volume", "speed", "loop", "play"):
            self.assertTrue(c[k], k)
        for k in ("zoom", "fit", "rotate"):
            self.assertFalse(c[k], k)

    def test_audio_has_playback_controls_no_photo_tools(self):
        c = controls_for_kind("audio")
        for k in ("seek", "time", "volume", "speed", "loop", "play"):
            self.assertTrue(c[k], k)
        for k in ("zoom", "fit", "rotate"):
            self.assertFalse(c[k], k)

    def test_transition_sequence_resets_each_time(self):
        # video -> photo -> audio -> video (the brief's test)
        snaps = transition_states(["video", "image", "audio", "video"])
        self.assertEqual([s["kind"] for s in snaps],
                         ["video", "image", "audio", "video"])
        for snap in snaps:
            # After every transition: no leftover duration/position/zoom/
            # rotation/speed/error from the previous file.
            self.assertEqual(snap["state"], {
                "duration_ms": 0, "position_ms": 0, "zoom": 1.0,
                "fit_mode": "fit", "rotation": 0, "speed": 1.0, "error": "",
            })
        # And the photo step shows no video duration ("0:00 / 1:45" bug).
        self.assertEqual(snaps[1]["state"]["duration_ms"], 0)


if __name__ == "__main__":
    unittest.main()
