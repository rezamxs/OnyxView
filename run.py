#!/usr/bin/env python3
"""Launcher: `python run.py [files...]` — same as `python -m univiewer`."""
from __future__ import annotations

import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))

# Media-backend override (see univiewer/_env.py): must run before any
# Qt import, so Qt picks the requested multimedia backend.
from univiewer._env import apply_media_backend_override
apply_media_backend_override()

from univiewer.app import main

if __name__ == "__main__":
    sys.exit(main())
