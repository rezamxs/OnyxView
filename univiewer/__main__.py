"""`python -m univiewer` entry point."""
from __future__ import annotations

import sys

# Media-backend override (see univiewer/_env.py): must run before any
# Qt import, so Qt picks the requested multimedia backend.
from ._env import apply_media_backend_override
apply_media_backend_override()

from .app import main

if __name__ == "__main__":
    sys.exit(main())
