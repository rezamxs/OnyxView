# OnyxView

**English** | [فارسی](README.fa.md)

[![CI](https://github.com/rezamxs/OnyxView/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/rezamxs/OnyxView/actions/workflows/ci.yml?query=branch%3Amain)
[![Release](https://img.shields.io/github/v/release/rezamxs/OnyxView?sort=semver)](https://github.com/rezamxs/OnyxView/releases/latest)
[![Platform: Windows 10/11](https://img.shields.io/badge/platform-Windows%2010%20%7C%2011%20x64-0078D6)](#requirements)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

> One playlist for everything in a folder: photos, GIFs, voice notes and videos, with Next and Previous instead of opening files one by one.

OnyxView is a minimal media viewer for Windows with a dark, glass-style interface. Select a handful of files in Explorer (or open a whole folder), open them with OnyxView, and walk through all of them in one window. It is written in Python with PySide6 (Qt 6) and plays video through libVLC when VLC is installed. The project was called UniViewer before it was renamed to OnyxView.

## Features

- **One mixed playlist.** Images, GIFs, video and audio share one list. Opening a single file loads its whole folder and starts at that file. Files are sorted naturally (`file2` before `file10`).
- **Open with from Explorer.** Select several files, right-click, **Open with → OnyxView**. While OnyxView is running, newly opened files go to the same window instead of a second one.
- **Drag and drop** adds files to the current list without duplicates.
- **Broken files don't stop you.** Unsupported files are skipped (a toast shows how many). A file that can't be played shows a "can't play" page and OnyxView moves on to the next file that works.
- **Playback controls:** play/pause, seek bar, volume and mute, speed from 0.25× to 4×, loop, fullscreen. Volume, speed and loop are remembered. The control bar hides after 3 seconds without mouse movement.
- **Photos:** the mouse wheel zooms around the cursor and dragging pans. Very tall images, like long screenshots, open fitted to width so you can scroll through them.
- **Video aspect ratio** (libVLC engine): right-click the video for Auto, fit, fill, 16:9, 4:3, 21:9 or a custom ratio, per file or kept for the next videos.
- **Playlist sidebar** with lazy thumbnails for images, built in the background so big folders stay responsive.
- **English and Persian (فارسی)** interface; your choice is remembered.

## Download and install

1. Go to the [latest release](https://github.com/rezamxs/OnyxView/releases/latest) and download **`OnyxView-<version>-win64.zip`** (one file).
2. Extract it anywhere and run `OnyxView.exe` inside the `OnyxView` folder. It is portable: there is no installer and nothing is written to Program Files.
3. **Windows SmartScreen:** the exe is not code-signed, so Windows may show *"Windows protected your PC"* the first time. Click **More info → Run anyway**. Only do this for a zip you downloaded from this repository's Releases page.
4. Optional: add OnyxView to Explorer's **Open with** menu for your user account (no admin rights needed). In the extracted `OnyxView` folder run:

   ```bat
   powershell -ExecutionPolicy Bypass -File scripts\register_open_with.ps1
   ```

   Run the same command with `-Unregister` to remove it.

### Requirements

- Windows 10 or 11, 64-bit.
- For the smoothest video playback, install [VLC](https://www.videolan.org/vlc/) (64-bit). OnyxView uses its libVLC engine when it finds it; libVLC is not bundled. Without VLC, video and audio play through Qt Multimedia, and the right-click aspect-ratio menu is not available.

## Usage

| Action | How |
|---|---|
| Next / previous file | <kbd>N</kbd> / <kbd>P</kbd>, or the arrow buttons |
| Photo: next / previous | <kbd>→</kbd> / <kbd>←</kbd> |
| Video or audio: seek ±5 s | <kbd>→</kbd> / <kbd>←</kbd> |
| Volume ±5 | <kbd>↑</kbd> / <kbd>↓</kbd> |
| Play / pause | <kbd>Space</kbd>, or click the video |
| Fullscreen | <kbd>F</kbd>, <kbd>F11</kbd> or double-click; <kbd>Esc</kbd> to leave |
| Mute / loop | <kbd>M</kbd> / <kbd>L</kbd> |
| Zoom in / out / fit (photos) | <kbd>+</kbd> / <kbd>-</kbd> / <kbd>0</kbd>, or the mouse wheel |
| Show or hide the playlist | <kbd>Ctrl</kbd>+<kbd>B</kbd> |
| Open files | <kbd>Ctrl</kbd>+<kbd>O</kbd> |
| File info | <kbd>I</kbd> |
| Aspect-ratio menu (video) | Right-click the video, or <kbd>A</kbd> |

When the playlist has focus, the arrow keys and <kbd>Enter</kbd> move through the list and play the selected file. With loop off, automatic playback stops at the last file; manual Next and Previous wrap around.

## Supported formats

| Kind | Extensions |
|---|---|
| Video | mp4, mkv, avi, mov, webm, wmv, flv, m4v, mpg, mpeg, ts, m2ts, 3gp, ogv |
| Audio | mp3, wav, flac, aac, m4a, ogg, oga, opus, wma, amr, aiff |
| Images | jpg, jpeg, png, bmp, tif, tiff, ico, svg, webp, avif, heic, heif |
| Animated | gif, apng |

Animated WebP files are shown as a still image (first frame). Whether a particular video or audio codec plays depends on the engine (libVLC or Qt Multimedia).

## Build from source

You need Python 3.11+ on Windows.

```bat
build.bat
```

This creates `.venv`, installs `requirements.txt` and runs PyInstaller with `OnyxView.spec` (one-folder build). The app lands in `dist\OnyxView\OnyxView.exe`. `build-fast.bat` rebuilds faster after small changes, and `run.bat` runs from source without building.

Run the tests:

```bat
.venv\Scripts\python.exe -m unittest discover -s tests
.venv\Scripts\python.exe tests\smoke_with_qt_stub.py
```

CI runs the tests, builds the app on Windows, then starts the built exe in a self-test mode that checks it can open every supported image format, and reports the build size. Releases are built by CI from a version tag. See [docs/BUILD.md](docs/BUILD.md) for release steps and notes on the build size.

<details>
<summary>Developer environment variables</summary>

| Variable | Effect |
|---|---|
| `ONYXVIEW_VIDEO_ENGINE=qt` | Force the Qt Multimedia engine (default: libVLC when available) |
| `ONYXVIEW_MEDIA_BACKEND` | Override `QT_MEDIA_BACKEND` before Qt loads (`windows` or `ffmpeg`) |
| `ONYXVIEW_LOG=debug` | Verbose logging to `%LOCALAPPDATA%\OnyxView\onyxview.log` |
| `ONYXVIEW_FRAME_LOG` / `ONYXVIEW_HEARTBEAT_LOG` | Diagnostic CSV logs |
| `ONYXVIEW_SETTINGS_INI` | Store settings in an INI file instead (used by the tests) |
| `ONYXVIEW_SELFTEST=<report.json>` | CI self-test of the built app: open a folder, check, write a report, exit |

</details>

## Rust version (in progress)

A Rust port lives in [`rust/`](rust) (egui UI, bundled libVLC 3.0.24, pure-Rust image/HEIC/AVIF/SVG decoding). It ships video and audio support in the zip, so VLC no longer needs to be installed, and its logic is tested against recorded cases from the Python app. CI builds it on Windows (`.github/workflows/rust.yml`) and uploads `OnyxView-rust-win64`; tagged releases are built from it. Stack choices, parity, behaviour changes, manual test steps and the VLC licence note: [docs/RUST-PORT.md](docs/RUST-PORT.md).

```powershell
cd rust; cargo test; cargo build --release
```

**Licensing of the Rust build:** OnyxView's own code is MIT. The zip also carries VideoLAN's unmodified libVLC 3.0.24; `libvlc.dll`/`libvlccore.dll` are LGPL-2.1+, and several bundled VLC plugins are GPL-2.0+, so treat the distributed zip as GPL-2.0+ for those parts. Keep `THIRD-PARTY.txt` (with the pinned source link) and `libvlc-COPYING.txt` when you redistribute it.

## Privacy

OnyxView works entirely offline. It does not connect to the internet, collect usage data or send your files anywhere. It only keeps:

- your preferences (language, volume, mute, speed, loop, control-bar and aspect-ratio choices) in the Windows registry under `HKEY_CURRENT_USER\Software\OnyxView`;
- a small rotating log file at `%LOCALAPPDATA%\OnyxView\onyxview.log` to help diagnose crashes. It can contain the names and paths of files that failed to open.

The optional **Open with** script only adds per-user registry entries, which `-Unregister` removes.

## License

[MIT](LICENSE). Icons: [Lucide](https://lucide.dev) (ISC). VLC and libVLC are separate software from VideoLAN and are not included.
