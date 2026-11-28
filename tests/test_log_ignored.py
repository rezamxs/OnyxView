"""logsetup.log_ignored: ignored errors are logged (with where they came
from), but at most a few times per call site so hot paths can't flood."""
import logging
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))

from onyxview import logsetup  # noqa: E402


class _Capture(logging.Handler):
    def __init__(self):
        super().__init__()
        self.records = []

    def emit(self, record):
        self.records.append(record)


class LogIgnoredTests(unittest.TestCase):
    def setUp(self):
        self.log = logging.getLogger(logsetup.LOG_NAME)
        self.old_level = self.log.level
        self.log.setLevel(logging.INFO)
        self.cap = _Capture()
        self.log.addHandler(self.cap)

    def tearDown(self):
        self.log.removeHandler(self.cap)
        self.log.setLevel(self.old_level)

    def _fail_and_ignore(self):
        try:
            raise RuntimeError("boom")
        except Exception:
            logsetup.log_ignored(limit=2)

    def test_logged_with_traceback_and_location(self):
        self._fail_and_ignore()
        rec = self.cap.records[-1]
        self.assertIn("_fail_and_ignore", rec.getMessage())
        self.assertIsNotNone(rec.exc_info)
        self.assertIs(rec.exc_info[0], RuntimeError)

    def test_rate_limited_per_call_site(self):
        before = len(self.cap.records)
        for _ in range(10):
            self._fail_and_ignore()
        logged = len(self.cap.records) - before
        self.assertLessEqual(logged, 2)

    def test_silent_when_level_is_above_info(self):
        self.log.setLevel(logging.WARNING)
        before = len(self.cap.records)
        try:
            raise ValueError("x")
        except Exception:
            logsetup.log_ignored()
        self.assertEqual(len(self.cap.records), before)


if __name__ == "__main__":
    unittest.main()
