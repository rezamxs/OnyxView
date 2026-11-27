"""Playlist logic for UniViewer — PURE PYTHON, no Qt imports.

This is the heart of the app: the user selects many mixed files at once
(photos + voice notes + GIF + video) and they all become ONE playlist.
Rules:
  * Unsupported files are skipped, never an error.
  * Duplicates (same resolved path) are kept only once.
  * If exactly ONE file is given, the playlist expands to ALL supported
    files in that file's folder (so "Open With" on one file still lets the
    user walk through the whole folder with Next/Prev).
  * If MORE THAN ONE file is given, the playlist is exactly those files,
    grouped by parent folder in argv order, natural-sorted inside each folder.
  * If a FOLDER is given, the playlist is all supported files inside it
    (non-recursive), natural-sorted.
"""
from __future__ import annotations

import os
import re
from pathlib import Path

# ---------------------------------------------------------------------------
# Formats
# ---------------------------------------------------------------------------
VIDEO_EXTS = {
    "mp4", "mkv", "avi", "mov", "webm", "wmv", "flv", "m4v",
    "mpg", "mpeg", "ts", "m2ts", "3gp", "ogv",
}
AUDIO_EXTS = {
    "mp3", "wav", "flac", "aac", "m4a", "ogg", "oga", "opus",
    "wma", "amr", "aiff",
}
# Still images. Animated WebP is NOT animated here: it is classified
# as "image" and shown as a still (first frame only) — no code upgrades
# it to an animation.
IMAGE_EXTS = {
    "jpg", "jpeg", "png", "bmp", "tiff", "tif", "ico", "svg",
    "webp", "avif", "heic", "heif",
}
ANIMATED_EXTS = {"gif", "apng"}

SUPPORTED_EXTS = VIDEO_EXTS | AUDIO_EXTS | IMAGE_EXTS | ANIMATED_EXTS

# Kind labels used by the GUI (and by tests).
KIND_VIDEO = "video"
KIND_AUDIO = "audio"
KIND_IMAGE = "image"
KIND_ANIMATED = "animated"
KIND_UNSUPPORTED = "unsupported"


def natural_key(name: str):
    """Natural sort key: file2 < file10 (plain string sort would flip them).

    re.split() with ONE capture group always alternates
    [text, digits, text, digits, ...], so the digit runs sit at the odd
    positions. Decide by POSITION, not by str.isdigit(): isdigit() is also
    True for '²' or '①', which int() rejects — one such filename used to
    raise ValueError and make the whole folder fail to open.
    """
    parts = re.split(r"(\d+)", str(name).lower())
    return [int(p) if i % 2 else p for i, p in enumerate(parts)]


def _ext(path) -> str:
    return Path(path).suffix.lower().lstrip(".")


def classify(path) -> str:
    """Return the kind of a file path: video/audio/image/animated/unsupported."""
    ext = _ext(path)
    if ext in VIDEO_EXTS:
        return KIND_VIDEO
    if ext in AUDIO_EXTS:
        return KIND_AUDIO
    if ext in ANIMATED_EXTS:
        return KIND_ANIMATED
    if ext in IMAGE_EXTS:
        return KIND_IMAGE
    return KIND_UNSUPPORTED


def is_supported(path) -> bool:
    return classify(path) != KIND_UNSUPPORTED


def _files_in_folder(folder: Path) -> list[Path]:
    """Supported files directly inside `folder` (non-recursive), natural-sorted."""
    try:
        entries = list(folder.iterdir())
    except OSError:
        return []
    files = [p for p in entries if p.is_file() and is_supported(p)]
    files.sort(key=lambda p: natural_key(p.name))
    return files


def _dedupe(paths) -> list[Path]:
    seen: set[str] = set()
    out: list[Path] = []
    for p in paths:
        try:
            key = str(Path(p).resolve())
        except OSError:
            key = str(p)
        if key not in seen:
            seen.add(key)
            out.append(Path(p))
    return out


def count_unsupported(paths) -> int:
    """How many *given file* inputs are unsupported (for the toast).

    Folder inputs are not counted: an unsupported file inside a folder is
    simply not part of the playlist, it is not an input the user picked.
    """
    n = 0
    for raw in paths or []:
        p = Path(raw)
        try:
            if p.is_file() and not is_supported(p):
                n += 1
        except OSError:
            continue
    return n


def display_name(path) -> str:
    """The name shown in the file list — EXACTLY as on disk (section E5).

    Filenames are never passed through the Persian-digit converter or
    any other normalisation: `photo_2025.jpg` stays `photo_2025.jpg`.
    Persian digits are only for UI numbers (time, %, counters, speed)."""
    return Path(path).name


def build_playlist(paths) -> list[Path]:
    """Build ONE playlist from mixed argv inputs (files and/or folders).

    See the module docstring for the exact rules.
    """
    inputs = [Path(p) for p in (paths or [])]
    if not inputs:
        return []

    file_inputs = [p for p in inputs if p.is_file()]
    folder_inputs = [p for p in inputs if p.is_dir()]

    # Exactly one file and nothing else -> expand to its whole folder.
    if len(file_inputs) == 1 and not folder_inputs:
        only = file_inputs[0]
        if is_supported(only):
            return _files_in_folder(only.parent)
        return []

    # General case: collect files, grouped by parent folder in argv order,
    # natural-sorted inside each folder.
    grouped: dict[str, list[Path]] = {}
    order: list[str] = []

    def add_file(p: Path):
        if not is_supported(p):
            return
        parent = str(p.parent)
        if parent not in grouped:
            grouped[parent] = []
            order.append(parent)
        grouped[parent].append(p)

    for p in inputs:
        if p.is_dir():
            for f in _files_in_folder(p):
                add_file(f)
        elif p.is_file():
            add_file(p)
        # Anything else (missing path, etc.) is ignored, never an error.

    result: list[Path] = []
    for parent in order:
        files = grouped[parent]
        files.sort(key=lambda f: natural_key(f.name))
        result.extend(files)
    return _dedupe(result)


def _norm(p) -> str:
    try:
        return os.path.normcase(str(Path(p).resolve()))
    except OSError:
        return os.path.normcase(str(p))


def start_index(paths, playlist) -> int:
    """Index in `playlist` where playback should START.

    Opening exactly ONE file (Explorer double-click / "Open with")
    expands the playlist to its whole folder (see build_playlist), so the
    viewer must start at THAT file. Starting at index 0 showed the first
    file of the folder instead of the one that was opened. Any other input
    (several files, a folder) starts at the first entry.
    """
    inputs = [Path(p) for p in (paths or [])]
    try:
        files = [p for p in inputs if p.is_file()]
        has_dir = any(p.is_dir() for p in inputs)
    except OSError:
        return 0
    if len(files) != 1 or has_dir:
        return 0
    target_name = os.path.normcase(files[0].name)
    target = _norm(files[0])
    for i, p in enumerate(playlist):
        # cheap name check first: resolve() is a syscall, folders can be big
        if os.path.normcase(Path(p).name) == target_name and _norm(p) == target:
            return i
    return 0


def parse_argv(argv) -> list[Path]:
    """Playlist from command-line arguments (argv without the program name)."""
    return build_playlist(list(argv or []))
