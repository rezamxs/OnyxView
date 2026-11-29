"""Record the Python app's behaviour as JSON cases for the Rust port.

rust-anything's method: characterise the original first, then hold the port
to the recording. Each line of tests/cases/<module>.jsonl is one call into
the ORIGINAL pure-Python module and the result it gave:

    python rust/tools/record_cases.py            (from the repo root)

Never edit the .jsonl files by hand: a mismatch is a bug in the port.
Filesystem cases (build_playlist, start_index, count_unsupported) run in a
temp tree described by FIXTURE; the Rust test builds the same tree.
"""
from __future__ import annotations

import ast
import json
import random
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT))

from onyxview import aspect, clicks, failover, i18n, launchbatch, measure, playlist, state, thumbindex  # noqa: E402

OUT = ROOT / "rust" / "tests" / "cases"


def write(name, rows):
    OUT.mkdir(parents=True, exist_ok=True)
    with (OUT / f"{name}.jsonl").open("w", encoding="utf-8", newline="\n") as f:
        for r in rows:
            f.write(json.dumps(r, ensure_ascii=False) + "\n")
    print(f"{name}: {len(rows)} cases")


# --- playlist ---------------------------------------------------------------
NAMES = ["a.jpg", "A2.PNG", "a10.png", "file2.mp4", "file10.mp4", "file1.mp4",
         "song.MP3", "voice.opus", "anim.gif", "x.apng", "doc.txt", "noext",
         "photo_2025.webp", "پرونده۲.jpg", "img²0.jpg", "img3.avif", "b.heic",
         "z.svg", ".hidden.png", "archive.tar.gz", "clip.TS", "a 1.jpeg"]
FIXTURE = {
    "dirs": ["f1", "f2", "f1/sub", "empty"],
    "files": ["f1/" + n for n in NAMES] + ["f2/b2.jpg", "f2/b1.jpg", "f2/b10.mp4",
              "f2/readme.md", "f1/sub/deep.jpg", "top.png", "top.txt"],
}


def rel(root: Path, p) -> str:
    return Path(p).relative_to(root).as_posix()


def playlist_cases():
    rows = []
    for n in NAMES + ["", "x.JPG", "y.Jpeg", "dir.d/file", "a.b.c.mkv", "trailing."]:
        rows.append({"fn": "classify", "args": [n], "out": playlist.classify(n)})
    keys = NAMES + ["file2", "file10", "File1", "a01", "a1", "a001b", "x9y10z",
                    "١٢", "۳۴", "img²0", "", "10", "2", "abc123def45",
                    "file", "file2.", "a", "a1b", "a1", "x01", "x1", "x001y", "x1y"]
    rows.append({"fn": "natural_sort", "args": [keys],
                 "out": sorted(keys, key=playlist.natural_key)})
    with tempfile.TemporaryDirectory() as td:
        root = Path(td)
        for d in FIXTURE["dirs"]:
            (root / d).mkdir(parents=True, exist_ok=True)
        for f in FIXTURE["files"]:
            (root / f).write_bytes(b"x")
        inputs = [
            [], ["f1/a10.png"], ["f1/doc.txt"], ["f1"], ["f2"], ["empty"],
            ["f2/b2.jpg", "f1/a.jpg", "f2/b1.jpg", "f1/file10.mp4"],
            ["f1/a.jpg", "f1/a.jpg"], ["f1", "f1/a.jpg"], ["missing.jpg"],
            ["missing.jpg", "f1/a.jpg"], ["f1/sub/deep.jpg"], ["top.png"],
            ["f2", "f1/doc.txt", "top.txt"], ["f1/doc.txt", "f2/b1.jpg"],
            ["f1/anim.gif", "f1/song.MP3", "f1/clip.TS"],
        ]
        for inp in inputs:
            full = [str(root / p) for p in inp]
            pl = playlist.build_playlist(full)
            rows.append({"fn": "build_playlist", "args": [inp],
                         "out": [rel(root, p) for p in pl]})
            rows.append({"fn": "start_index", "args": [inp],
                         "out": playlist.start_index(full, pl)})
            rows.append({"fn": "count_unsupported", "args": [inp],
                         "out": playlist.count_unsupported(full)})
    return rows


# --- failover / launchbatch / clicks / thumbindex ---------------------------
def failover_cases():
    rows = []
    for n in range(0, 5):
        for index in range(-2, n + 2):
            for mask in range(0, 1 << max(n, 1)):
                failed = [i for i in range(n) if mask >> i & 1]
                rows.append({"fn": "next_unfailed", "args": [index, n, failed],
                             "out": failover.next_unfailed(index, n, failed)})
    g = failover.AttemptGate()
    ops = ["begin", "claim", "claim", "begin", "claim", "is1", "is2", "claim", "begin", "is3", "claim"]
    out = []
    for op in ops:
        if op == "begin":
            out.append(g.begin())
        elif op == "claim":
            out.append(g.claim_failure())
        else:
            out.append(g.is_current(int(op[2:])))
    rows.append({"fn": "attempt_gate", "args": [ops], "out": out})
    return rows


def launch_cases():
    rows = []
    seqs = [
        [["start", ["a"], 0.0], ["add", ["b"], 0.5], ["add", ["c"], 1.0]],
        [["start", ["a"], 0.0], ["add", ["b"], 2.0]],
        [["start", [], 0.0], ["add", [], 0.1], ["add", ["  "], 0.2], ["add", ["x", "x", "y"], 0.3]],
        [["start", ["a", ""], 0.0], ["add", ["a", "b"], 1.5], ["add", ["c"], 3.1], ["add", ["d"], 4.6]],
        [["add", ["solo"], 10.0], ["add", ["two"], 10.1]],
    ]
    for window in (1.5, 0.0, 3.0):
        for seq in seqs:
            b = launchbatch.LaunchBatcher(window)
            out = []
            for op, paths, now in seq:
                if op == "start":
                    b.start(paths, now)
                    out.append(None)
                else:
                    out.append(b.add(paths, now))
            rows.append({"fn": "launch_batcher", "args": [window, seq], "out": out})
    return rows


def click_cases():
    rows = []
    rnd = random.Random(7)
    for interval in (0.5, 0.05, 1.0):
        for _ in range(12):
            d = clicks.ClickDetector(interval)
            t = 0.0
            samples, out = [], []
            for _ in range(60):
                t = round(t + rnd.choice([0.05, 0.05, 0.1, 0.3, 0.6]), 2)
                s = [t, rnd.random() < 0.4, rnd.random() < 0.85, rnd.random() < 0.9]
                if rnd.random() < 0.05:
                    d.reset()
                    samples.append("reset")
                    out.append(None)
                    continue
                samples.append(s)
                out.append(d.feed(*s))
            rows.append({"fn": "click_detector", "args": [interval, samples], "out": out})
    for _ in range(10):
        b = clicks.ButtonClick()
        samples = [[rnd.random() < 0.5, rnd.random() < 0.8, rnd.random() < 0.9] for _ in range(40)]
        rows.append({"fn": "button_click", "args": [samples], "out": [b.feed(*s) for s in samples]})
    return rows


def thumb_cases():
    rows = []
    rnd = random.Random(3)
    paths = [f"p{i}" for i in range(8)]
    for cache_max in (1, 3, 600):
        for _ in range(6):
            book = thumbindex.ThumbBook(cache_max)
            ops, out = [], []
            for _ in range(50):
                op = rnd.choice(["reset_rows", "add_row", "get", "to_queue", "forget_queued",
                                 "loaded", "load_failed", "take_pending"])
                p = rnd.choice(paths)
                if op == "reset_rows":
                    book.reset_rows(); res = None; args = []
                elif op == "add_row":
                    r = rnd.randrange(10); book.add_row(p, r); res = None; args = [p, r]
                elif op == "get":
                    res = book.get(p); args = [p]
                elif op == "to_queue":
                    ps = rnd.sample(paths, 3); res = book.to_queue(ps); args = [ps]
                elif op == "forget_queued":
                    book.forget_queued(); res = None; args = []
                elif op == "loaded":
                    icon = f"icon:{p}:{rnd.randrange(99)}"; book.loaded(p, icon); res = None; args = [p, icon]
                elif op == "load_failed":
                    book.load_failed(p); res = None; args = [p]
                else:
                    res = [list(t) for t in book.take_pending()]; args = []
                ops.append([op, args])
                out.append(res)
            rows.append({"fn": "thumb_book", "args": [cache_max, ops], "out": out})
    return rows


# --- aspect -----------------------------------------------------------------
def aspect_cases():
    rows = []
    texts = ["16:9", "16/9", "16x9", "16×9", "16÷9", "1.85", "2.35:1", "۱۶:۹", "١٦:٩",
             "1080x1920", "21:9", "32:18", "33:18", "0:9", "16:0", "abc", "", " 4 : 3 ",
             "1,85", "1٫85", "100:1", "10:1", "1:10", "1:11", "0.1", "10", "10.01",
             "4:3:2", "-4:3", "47:20", "1920X1080", "2.39", "3:2", "0.5:1"]
    for t in texts:
        r = aspect.parse_ratio(t)
        rows.append({"fn": "parse_ratio", "args": [t], "out": list(r) if r else None})
    for w, h in [(16, 9), (9, 16), (21, 9), (32, 18), (1080, 1920), (1920, 1080), (235, 100),
                 (47, 20), (185, 100), (0, 9), (3, 0), (33, 1), (1, 33), (100, 33), (239, 100), (33, 100)]:
        rows.append({"fn": "format_ratio", "args": [w, h], "out": aspect.format_ratio(w, h)})
    for a in [(1280, 720, 16, 9), (1280, 720, 9, 16), (800, 800, 21, 9), (0, 720, 16, 9),
              (100, 100, 0, 1), (1, 1, 16, 9), (1919, 1081, 4, 3), (333, 777, 235, 100)]:
        rows.append({"fn": "fit_rect", "args": list(a), "out": list(aspect.fit_rect(*a))})
    for s in ["crop|16|9", "stretch|4|3", "canvas|21|9", "bogus|16|9", "crop|0|9", "", "crop|16", "crop|a|b"]:
        a = aspect.Aspect.from_setting(s)
        rows.append({"fn": "aspect_roundtrip", "args": [s],
                     "out": [a.mode, a.w, a.h, a.active, a.label, a.to_setting()]})
    return rows


# --- small pure helpers -------------------------------------------------------
def misc_cases():
    rows = []
    for n in [0, 1, 512, 1023, 1024, 1536, 1048575, 1048576, 5 * 1024 ** 3, 10 ** 13, -1, "x", None]:
        rows.append({"fn": "format_bytes", "args": [n], "out": measure.format_bytes(n)})
    for w, h in [(100, 201), (100, 200), (301, 100), (300, 100), (0, 5), (5, -1), (1080, 1920)]:
        rows.append({"fn": "is_tall_or_wide", "args": [w, h], "out": measure.is_tall_or_wide(w, h)})
    for k in ["image", "animated", "video", "audio", "weird"]:
        rows.append({"fn": "controls_for_kind", "args": [k], "out": state.controls_for_kind(k)})
    for s in ["0:05 / 1:45", "12×", "abc", "100%"]:
        rows.append({"fn": "to_persian_digits", "args": [s], "out": i18n.to_persian_digits(s)})
    # _fit_size lives in app.py next to Qt code: run its own source without Qt.
    src = (ROOT / "onyxview" / "app.py").read_text(encoding="utf-8")
    fn = next(n for n in ast.parse(src).body if isinstance(n, ast.FunctionDef) and n.name == "_fit_size")
    ns = {"QGuiApplication": None}
    exec(compile(ast.Module([fn], []), "app.py", "exec"), ns)

    class Avail:
        def __init__(self, w, h): self._w, self._h = w, h
        def width(self): return self._w
        def height(self): return self._h
    for w, h, aw, ah in [(1920, 1080, 1920, 1040), (100, 80, 1920, 1040), (4000, 3000, 1366, 728),
                         (300, 4000, 1920, 1040), (0, 10, 800, 600), (50, 50, 300, 300), (2000, 100, 1920, 1040)]:
        rows.append({"fn": "fit_size", "args": [w, h, aw, ah], "out": list(ns["_fit_size"](w, h, Avail(aw, ah)))})
    rows.append({"fn": "strings", "args": [], "out": i18n.STRINGS})
    return rows


if __name__ == "__main__":
    write("playlist", playlist_cases())
    write("failover", failover_cases())
    write("launchbatch", launch_cases())
    write("clicks", click_cases())
    write("thumbindex", thumb_cases())
    write("aspect", aspect_cases())
    write("misc", misc_cases())
    (OUT / "fixture.json").write_text(json.dumps(FIXTURE, ensure_ascii=False, indent=1), encoding="utf-8")
