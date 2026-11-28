"""Thumbnail bookkeeping for big folders (thumbindex.ThumbBook) and the
sidebar wiring. Pure-Python parts always run; the window test needs
PySide6 (CI runs it offscreen on Windows)."""
import os
import sys
import time
import unittest
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent))
sys.path.insert(0, str(HERE))
os.environ.setdefault("QT_QPA_PLATFORM", "offscreen")

from onyxview.thumbindex import ThumbBook  # noqa: E402


class ThumbBookTests(unittest.TestCase):
    def test_row_lookup_and_batched_pending(self):
        b = ThumbBook()
        for i in range(5):
            b.add_row(f"/p/{i}.jpg", i)
        b.to_queue(["/p/1.jpg", "/p/3.jpg"])
        b.loaded("/p/3.jpg", "icon3")
        b.loaded("/p/1.jpg", "icon1")
        self.assertEqual(b.take_pending(), [(3, "/p/3.jpg", "icon3"), (1, "/p/1.jpg", "icon1")])
        self.assertEqual(b.take_pending(), [])          # handed out once

    def test_decoded_at_most_once(self):
        b = ThumbBook()
        self.assertEqual(b.to_queue(["a", "b"]), ["a", "b"])
        self.assertEqual(b.to_queue(["a", "b", "c"]), ["c"])   # a, b in flight
        b.loaded("a", "A")
        self.assertEqual(b.to_queue(["a"]), [])                 # cached

    def test_failed_files_are_not_retried(self):
        b = ThumbBook()
        b.to_queue(["bad.heic"])
        b.load_failed("bad.heic")
        b.forget_queued()
        self.assertEqual(b.to_queue(["bad.heic"]), [])

    def test_forget_queued_allows_requeue_after_pool_clear(self):
        b = ThumbBook()
        b.to_queue(["x"])
        b.forget_queued()
        self.assertEqual(b.to_queue(["x"]), ["x"])

    def test_lru_cache_is_bounded_and_touch_keeps_recent(self):
        b = ThumbBook(cache_max=3)
        for k in "abc":
            b.loaded(k, k.upper())
        b.get("a")                     # touch: a is now most recent
        b.loaded("d", "D")             # evicts b (least recent)
        self.assertEqual(list(b.cache), ["c", "a", "d"])
        self.assertIsNone(b.get("b"))

    def test_rebuild_drops_old_rows_but_keeps_cache(self):
        b = ThumbBook()
        b.add_row("a", 0)
        b.to_queue(["a"])
        b.reset_rows()
        b.loaded("a", "A")             # result of a task from the old list
        self.assertEqual(b.take_pending(), [])   # no stale row update
        self.assertEqual(b.get("a"), "A")        # but reused on the new list

    def test_big_folder_is_linear(self):
        # 20 000 rows, every thumbnail arriving: the old code scanned the
        # whole list per thumbnail (400 M row checks). This must be quick.
        n = 20_000
        b = ThumbBook(cache_max=n)
        paths = [f"/big/{i:05d}.jpg" for i in range(n)]
        t0 = time.perf_counter()
        for i, p in enumerate(paths):
            b.add_row(p, i)
        b.to_queue(paths)
        for p in paths:
            b.loaded(p, p)
        out = b.take_pending()
        elapsed = time.perf_counter() - t0
        self.assertEqual(len(out), n)
        self.assertEqual(out[-1], (n - 1, paths[-1], paths[-1]))
        self.assertLess(elapsed, 2.0)


try:
    from test_fixes_extended import _WindowCase  # needs PySide6
except Exception:  # pragma: no cover - PySide6 missing
    _WindowCase = None


@unittest.skipIf(_WindowCase is None, "PySide6 not available")
class SidebarThumbnailTests(_WindowCase if _WindowCase else unittest.TestCase):
    def _wait(self, ms):
        from PySide6.QtCore import QEventLoop, QTimer
        loop = QEventLoop(); QTimer.singleShot(ms, loop.quit); loop.exec()

    def test_big_folder_only_visible_rows_get_thumbnails(self):
        from onyxview.app import MainWindow
        names = [f"{i:04d}.png" for i in range(400)]
        root = self._make_images(names)
        w = MainWindow(initial_paths=[str(root / names[0])])
        w.resize(900, 600)
        w.show()
        self._wait(1500)
        self.assertEqual(w.playlist_widget.count(), 400)
        self.assertEqual(len(w._thumbs.row_of), 400)        # every row indexed
        cached = set(w._thumbs.cache)
        self.assertIn(str(root / names[0]), cached)         # visible row done
        self.assertLess(len(cached), 100)                   # not the whole folder
        self.assertNotIn(str(root / names[399]), cached)
        # The icon reached the row through the row map.
        first = w.playlist_widget.item(0)
        self.assertEqual(first.icon().cacheKey(), w._thumbs.cache[str(root / names[0])].cacheKey())

        # Scrolling to the end loads the rows that came into view.
        w.playlist_widget.scrollToBottom()
        self._wait(1500)
        self.assertIn(str(root / names[399]), w._thumbs.cache)
        w.close()

    def test_undecodable_image_keeps_kind_icon_and_is_not_retried(self):
        from onyxview.app import MainWindow
        root = self._make_images(["01.png"])
        (root / "02.png").write_bytes(b"broken")
        w = MainWindow(initial_paths=[str(root / "01.png")])
        w.show()
        self._wait(1200)
        self.assertIn(str(root / "02.png"), w._thumbs.failed)
        w._queue_visible_thumbs()
        self.assertNotIn(str(root / "02.png"), w._thumbs.queued)
        w.close()


if __name__ == "__main__":
    unittest.main()
