# OnyxView in Rust (`rust/`)

The Rust port is a second implementation of the same app, built next to the
Python one. The Python tree (`onyxview/`, `tests/`, `OnyxView.spec`) is
unchanged; `release.yml` now builds the Rust app.

## Stack

| Part | Python app | Rust port | Why |
|---|---|---|---|
| UI | PySide6 (Qt Widgets) | `eframe`/`egui` 0.37, OpenGL (glow) first, wgpu (DirectX 12 / WARP) as fallback | One small static exe, no Qt DLLs; glow runs on old GPUs, wgpu covers machines without usable OpenGL |
| Video / audio | libVLC via python-vlc (**not bundled**, user installs VLC), Qt Multimedia fallback | libVLC 3.0.24 loaded at run time with `libloading`, **bundled** and trimmed | See below |
| Images | Qt image plugins + Pillow + pillow-heif | `image` (jpg/png/bmp/tiff/ico/webp/gif/apng), pure-Rust `heic` (HEIC/HEIF + AVIF via rav1d), `resvg` (SVG) | No native image DLLs; HEIC no longer pulls in libx265 |
| Persian text | Qt's bidi | `unicode-bidi` + `src/bidi.rs` (visual-order runs, each shaped on its own) | egui lays lines out left to right only |
| Single instance | `QLocalServer` | `interprocess` named pipe (per user) | Same merge of Explorer's multi-select "Open with" burst (`LaunchBatcher`) |
| Settings | `QSettings` | eframe storage (`prefs` key) | Built in, no registry writes |
| Font | Qt system fonts | Vazirmatn embedded in the exe | Persian looks the same on every machine |

### Why libVLC and not libmpv

- **Proven in this app.** The Python app already used libVLC; its failure
  handling (repeat-failure gate, `failover.py`) and the aspect modes were
  written against libVLC's behaviour and are ported one to one.
- **Frames through memory callbacks.** libVLC's `vmem` callbacks hand us RV32
  frames that egui draws itself. That removes the Python app's embedded child
  window, which swallowed mouse input and needed cursor polling. libmpv's
  equivalent (render API) needs an OpenGL context shared with the UI, which
  ties video to the glow renderer and breaks the wgpu fallback.
- **Official, checksum-verifiable binaries.** VideoLAN publishes the win64
  build and its sha256; `rust/scripts/libvlc.env` pins version, URL and hash,
  and `package.ps1` refuses a mismatch. libmpv for Windows only comes from
  third-party builds (shinchiro, etc.) without an upstream checksum.
- **Trimmable per plugin.** VLC's codecs are separate plugin DLLs, so the zip
  carries only what a local-file viewer needs (no encoders, streaming,
  chiptune/MIDI synths or display outputs). libmpv is one large DLL with
  FFmpeg linked in.
- **Loaded at run time.** A missing or broken libVLC disables video/audio
  with a message instead of stopping the app (images keep working).

Cost: libVLC's plugin folder is bigger than a minimal libmpv, and decoding
goes CPU -> RAM -> GPU texture (frames are capped at 1920 px on the long side
by libVLC, the GPU scales the rest).

## Parity with the Python app

The pure logic was ported module by module and is held to the Python app's
recorded behaviour: `rust/tools/record_cases.py` ran the Python functions and
wrote their inputs/outputs to `rust/tests/cases/`, and `rust/tests/parity.rs`
replays every case against the Rust code (`cargo test`).

| Python module | Rust | Recorded cases | Test |
|---|---|---|---|
| `playlist.py` (classify, natural sort, folder expansion, display names) | `playlist.rs` | 77 + fixture tree | `playlist_matches_python` |
| `failover.py` (skip broken files, repeat-failure gate) | `logic.rs` | 227 | `failover_matches_python` |
| `launchbatch.py` (merge multi-select "Open with") | `logic.rs` | 15 | `launch_batcher_matches_python` |
| `clicks.py` (single vs double click) | `logic.rs` | 46 | `clicks_match_python` |
| `thumbindex.py` (thumbnail bookkeeping, LRU) | `thumbbook.rs` | 18 | `thumb_book_matches_python` |
| `aspect.py` (aspect/crop/fill modes) | `aspect.rs` | 66 | `aspect_matches_python` |
| small helpers (`format_bytes`, `controls_for_kind`, `fit_size`, Persian digits, ...) | `logic.rs`, `i18n.rs` | 37 | `small_helpers_match_python` |
| `i18n.py` strings | `i18n.rs` (generated, same keys/text) | — | — |
| `selftest.py` | `selftest.rs` | — | CI self-test of the built exe |
| `app.py` UI | `app.rs` | — | GUI smoke run in CI + manual test below |

## Behaviour changes

- **Video/audio work out of the box**: libVLC ships inside the zip; installing
  VLC is no longer needed. There is no Qt Multimedia fallback engine any more
  (`ONYXVIEW_VIDEO_ENGINE` / `ONYXVIEW_MEDIA_BACKEND` are gone).
- **Video is drawn by the app**, not by an embedded VLC window: mouse wheel,
  clicks and the cursor behave the same over video as over photos. Aspect,
  crop and fill are computed by `aspect.rs` instead of libVLC.
- **HEIC/AVIF** decode in pure Rust (`heic` crate); very unusual HEIF
  variants may differ from libheif.
- **Settings start fresh**: the Rust app does not read the Python app's
  `QSettings`.
- **Persian text** inside one line is reordered by `bidi.rs`; long RTL text
  is not wrapped (UI strings are short).
- New diagnostic variables: `ONYXVIEW_VLC_ARGS` (extra libVLC options, CI
  uses `--aout=adummy`), `ONYXVIEW_RENDERER=wgpu` (skip OpenGL),
  `ONYXVIEW_SMOKE=<report.json>` + `ONYXVIEW_SMOKE_SECONDS` (GUI smoke run:
  open, wait, write a report, close). `ONYXVIEW_SELFTEST` and `ONYXVIEW_LOG`
  work as before; the log is still `%LOCALAPPDATA%\OnyxView\onyxview.log`.

## Build

```powershell
cd rust
cargo test                      # incl. the Python parity cases
cargo build --release
cd ..
pwsh rust/scripts/package.ps1 -Exe rust/target/release/onyxview.exe -Out dist/OnyxView
```

`package.ps1` downloads VideoLAN's win64 VLC 3.0.24 (needs `7z` on PATH),
verifies the pinned sha256, copies `libvlc.dll`, `libvlccore.dll` and the
trimmed `plugins\`, regenerates the plugin cache and writes
`THIRD-PARTY.txt`. CI (`.github/workflows/rust.yml`) does all of this, then
runs the headless self-test and the GUI smoke run, prints the unpacked and
zip size, and uploads `OnyxView-rust-win64` (the zip). A `v*` tag runs the
same workflow from `release.yml` and attaches `OnyxView-<version>-win64.zip`
to the release.

## Manual test on Windows

1. Download the `OnyxView-rust-win64` artifact from the latest Rust CI run,
   unzip it twice (artifact zip, then the app zip) and run `OnyxView\OnyxView.exe`
   (SmartScreen: More info -> Run anyway; the exe is unsigned).
2. Drop a folder with photos (jpg, png, webp, gif, heic, avif, svg) and videos
   (mp4, mkv, webm, avi) plus audio (mp3, flac, ogg, opus, m4a). Every file
   opens; GIFs animate; on photos Left/Right (or P/N) move through the list.
3. Video: play/pause (Space), seek (Left/Right), volume (Up/Down), mute (M),
   loop (L), fullscreen (F/F11, Esc), aspect/crop window (A). Mouse wheel and clicks still work over the video.
4. Rename a copy of a video to `broken.mp4` after filling it with junk: it is
   skipped with a message, no black screen, no retry loop.
5. Select several files in Explorer -> Open with -> OnyxView (after
   `scripts\register_open_with.ps1`): ONE window opens with all of them.
6. Switch the language to Persian: text reads right to left, "Ctrl+O" inside
   it stays intact, file names with Persian digits are untouched.
7. Open a folder with 2,000+ photos: the thumbnail sidebar scrolls smoothly.
8. On a PC without working OpenGL (or with `ONYXVIEW_RENDERER=wgpu`) the app
   still starts.
9. Check the size: compare the unzipped folder and zip with the numbers the
   CI job summary prints.

## Licences

OnyxView's own code is MIT. The bundled libVLC (`libvlc.dll`,
`libvlccore.dll`) is LGPL-2.1+, but **several VLC plugins are GPL-2.0+**, so
the distributed zip as a whole must be treated as GPL-2.0+ for those parts:
the binaries are VideoLAN's unmodified ones, `libvlc-COPYING.txt` and
`THIRD-PARTY.txt` ship in the zip, and `THIRD-PARTY.txt` points to the exact
source (VideoLAN's download server for the pinned version). Keep that file
when redistributing, and do not drop the written offer/source pointer if the
plugin set changes. Vazirmatn is under the SIL OFL 1.1
(`Vazirmatn-OFL.txt`), the Lucide icons under ISC.
