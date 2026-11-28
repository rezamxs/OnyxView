"""Failed-file handling: error page instead of a black screen, one skip per
failure, no retry loops. Pure-Python parts always run; the window tests
need PySide6 (CI runs them offscreen on Windows)."""
import os
import sys
import unittest
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent))
sys.path.insert(0, str(HERE))
os.environ.setdefault("QT_QPA_PLATFORM", "offscreen")

from onyxview.failover import AttemptGate, next_unfailed  # noqa: E402


class NextUnfailedTests(unittest.TestCase):
    def test_next_file(self):
        self.assertEqual(next_unfailed(0, 4, set()), 1)

    def test_wraps(self):
        self.assertEqual(next_unfailed(3, 4, set()), 0)

    def test_skips_failed_files(self):
        self.assertEqual(next_unfailed(0, 5, {0, 1, 2}), 3)
        self.assertEqual(next_unfailed(3, 5, {4, 0}), 1)

    def test_all_failed_is_none_never_a_loop(self):
        self.assertIsNone(next_unfailed(1, 3, {0, 1, 2}))
        self.assertIsNone(next_unfailed(0, 0, set()))

    def test_current_only_when_it_is_the_last_good_one(self):
        self.assertEqual(next_unfailed(2, 3, {0, 1}), 2)
        self.assertIsNone(next_unfailed(2, 3, {0, 1, 2}))

    def test_out_of_range_index_starts_at_zero(self):
        self.assertEqual(next_unfailed(-1, 3, set()), 0)
        self.assertEqual(next_unfailed(9, 3, {0}), 1)


class AttemptGateTests(unittest.TestCase):
    def test_one_failure_per_attempt(self):
        g = AttemptGate()
        g.begin()
        self.assertTrue(g.claim_failure())
        self.assertFalse(g.claim_failure())      # duplicate engine signal

    def test_same_file_failing_again_is_handled_again(self):
        # The old guard was "index already failed" -> second failure of the
        # same file was ignored and libVLC stayed black.
        g = AttemptGate()
        g.begin(); self.assertTrue(g.claim_failure())
        g.begin(); self.assertTrue(g.claim_failure())

    def test_pending_skip_is_cancelled_by_a_new_attempt(self):
        g = AttemptGate()
        seq = g.begin()
        self.assertTrue(g.is_current(seq))
        g.begin()
        self.assertFalse(g.is_current(seq))


try:
    from test_fixes_extended import _WindowCase  # needs PySide6
except Exception:  # pragma: no cover - PySide6 missing
    _WindowCase = None


@unittest.skipIf(_WindowCase is None, "PySide6 not available")
class FailedFileWindowTests(_WindowCase if _WindowCase else unittest.TestCase):
    def _wait(self, ms):
        from PySide6.QtCore import QEventLoop, QTimer
        loop = QEventLoop(); QTimer.singleShot(ms, loop.quit); loop.exec()

    def _folder(self):
        root = self._make_images(["01.jpg", "03.jpg"])
        (root / "02.jpg").write_bytes(b"not a jpeg at all" * 10)
        return root

    def test_broken_file_shows_error_page_then_skips(self):
        from onyxview.app import MainWindow
        root = self._folder()
        w = MainWindow(initial_paths=[str(root / "02.jpg")])
        w.show()
        self._wait(150)
        self.assertEqual(w.index, 1)
        self.assertIs(w.stack.currentWidget(), w.error_label)
        self.assertIn("02.jpg", w.error_label.text())
        self.assertEqual(w._failed, {1})
        self._wait(900)
        self.assertEqual(w.index, 2)               # skipped to 03.jpg
        self.assertIsNot(w.stack.currentWidget(), w.error_label)
        w.close()

    def test_second_failure_of_same_file_is_not_black(self):
        from onyxview.app import MainWindow
        root = self._folder()
        w = MainWindow(initial_paths=[str(root / "02.jpg")])
        w.show()
        self._wait(900)
        self.assertEqual(w.index, 2)
        w._play_index(1)                            # user goes back to it
        self.assertIs(w.stack.currentWidget(), w.error_label)
        self._wait(900)
        self.assertEqual(w.index, 2)               # skipped again, once
        w.close()

    def test_engine_error_signal_on_repeat_failure_is_handled(self):
        # Simulates the engine (libVLC / Qt) reporting an error for a file
        # whose index is ALREADY in _failed: it must show the error page.
        from onyxview.app import MainWindow
        root = self._folder()
        w = MainWindow(initial_paths=[str(root / "01.jpg")])
        w.show()
        self._wait(50)
        w._failed.add(0)
        w._play_index(0)
        w._on_player_error(None, "decode error")
        self.assertIs(w.stack.currentWidget(), w.error_label)
        w._on_player_error(None, "decode error")   # duplicate: ignored
        # skip -> 02.jpg (broken, fails too) -> skip -> 03.jpg
        self._wait(1800)
        self.assertEqual(w.index, 2)
        w.close()

    def test_all_files_broken_stops_on_welcome(self):
        from onyxview.app import MainWindow
        from pathlib import Path as P
        root = P(self.tmp.name) / "bad"
        root.mkdir()
        for n in ("a.jpg", "b.jpg"):
            (root / n).write_bytes(b"garbage")
        w = MainWindow(initial_paths=[str(root / "a.jpg")])
        w.show()
        self._wait(2000)
        self.assertEqual(w._failed, {0, 1})
        self.assertTrue(w.welcome_label.isVisible())
        w.close()


if __name__ == "__main__":
    unittest.main()
