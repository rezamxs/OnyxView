# OnyxView

**English** | [فارسی](README.fa.md)

[![Rust CI](https://github.com/rezamxs/OnyxView/actions/workflows/rust.yml/badge.svg?branch=main)](https://github.com/rezamxs/OnyxView/actions/workflows/rust.yml?query=branch%3Amain)
[![Release](https://img.shields.io/github/v/release/rezamxs/OnyxView?sort=semver)](https://github.com/rezamxs/OnyxView/releases/latest)
[![Platform: Windows 10/11](https://img.shields.io/badge/platform-Windows%2010%20%7C%2011%20x64-0078D6)](#requirements)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

> One playlist for everything in a folder: photos, GIFs, voice notes and videos, with Next and Previous instead of opening files one by one.

OnyxView is a minimal media viewer for Windows with a dark, glass-style interface. Select a handful of files in Explorer (or open a whole folder), open them with OnyxView, and walk through all of them in one window. It is written in Rust (egui) and plays video and audio through libVLC 3.0.24, which ships inside the zip, so VLC does not need to be installed. The project was called UniViewer before it was renamed to OnyxView.

The earlier Python/PySide6 version is still available as [release v1.0.1](https://github.com/rezamxs/OnyxView/releases/tag/v1.0.1) and in the git history.

## Features

- **One mixed playlist.** Images, GIFs, video and audio share one list. Opening a single file loads its whole folder and starts at that file. Files are sorted naturally (`file2` before `file10`).
- **Open with from Explorer.** Select several files, right-click, **Open with → OnyxView**: one window opens with all of them. While OnyxView is running, newly opened files go to the same window instead of a second one.
- **Drag and drop** adds files to the current list without duplicates.
- **Broken files don't stop you.** Unsupported files are skipped (a toast shows how many). A file that can't be played shows a "can't play" page and OnyxView moves on to the next file that works.
- **Playback controls:** play/pause, seek bar, volume and mute, speed from 0.25× to 4×, loop, fullscreen, media keys (Play/Pause, Stop, Next, Previous while the window has focus). The controls hide after 3 seconds without mouse movement.
- **Resume:** a video or audio file reopens where you left it, also after closing the app.
- **Subtitles:** `name.srt` / `.ass` / `.ssa` / `.vtt` and `name.fa.*` next to a video load automatically; Persian subtitles in Windows-1256 ("ANSI") or UTF-8 both display correctly. Pick embedded or loaded tracks from the captions button or the right-click menu; <kbd>V</kbd> cycles them, <kbd>G</kbd> / <kbd>H</kbd> shift them by 100 ms.
- **Audio tracks:** choose from the same menus, or <kbd>B</kbd>.
- **Hardware decoding** (DXVA2) with an automatic retry in software, and an automatic **light mode** for slow PCs (cheaper decoding, frames capped at 1280 px) when too many frames are dropped. Both are in Settings.
- **Photos:** the mouse wheel zooms and dragging pans. Very tall images, like long screenshots, open fitted to width so you can scroll through them.
- **Video aspect ratio:** right-click the video (or <kbd>A</kbd>) for Auto, stretch, crop or canvas with 16:9, 4:3, 21:9 or a custom ratio, per file or kept for the next videos.
- **Playlist sidebar** with thumbnails built in the background, so big folders stay responsive.
- **English and Persian (فارسی)** interface with right-to-left layout; your choice is remembered.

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

- Windows 10 or 11, 64-bit. Nothing else: libVLC is bundled.
- Graphics: OpenGL when it works, otherwise DirectX 12 (or Windows' software renderer).

## Usage

| Action | How |
|---|---|
| Next / previous file | <kbd>N</kbd> / <kbd>P</kbd>, or the arrow buttons |
| Photo: next / previous | <kbd>→</kbd> / <kbd>←</kbd> |
| Video or audio: seek ±5 s | <kbd>→</kbd> / <kbd>←</kbd> |
| Volume ±5 | <kbd>↑</kbd> / <kbd>↓</kbd>, or the mouse wheel over a video |
| Play / pause | <kbd>Space</kbd>, click the video, or the Play/Pause media key |
| Fullscreen | <kbd>F</kbd>, <kbd>F11</kbd> or double-click; <kbd>Esc</kbd> to leave |
| Mute / loop | <kbd>M</kbd> / <kbd>L</kbd> |
| Zoom in / out / fit (photos) | <kbd>+</kbd> / <kbd>-</kbd> / <kbd>0</kbd>, or the mouse wheel |
| Subtitle track / delay | <kbd>V</kbd> / <kbd>G</kbd> <kbd>H</kbd> |
| Audio track | <kbd>B</kbd> |
| Show or hide the playlist | <kbd>Ctrl</kbd>+<kbd>B</kbd> |
| Open files | <kbd>Ctrl</kbd>+<kbd>O</kbd> |
| File info | <kbd>I</kbd> |
| Aspect-ratio menu (video) | Right-click the video, or <kbd>A</kbd> |

When the playlist has focus, the arrow keys and <kbd>Enter</kbd> move through the list and play the selected file. With loop off, automatic playback stops at the last file; manual Next and Previous wrap around.

## Supported formats

| Kind | Extensions |
|---|---|
| Video | mp4, mkv, avi, mov, webm, wmv, flv, m4v, mpg, mpeg, ts, m2ts, 3gp, ogv, rm, rmvb |
| Audio | mp3, wav, flac, aac, m4a, ogg, oga, opus, wma, amr, aiff |
| Images | jpg, jpeg, png, bmp, tif, tiff, ico, svg, webp, avif, heic, heif |
| Animated | gif, apng |
| Subtitles (next to a video) | srt, ass, ssa, vtt |

Animated WebP files are shown as a still image (first frame). CI plays H.264, HEVC 10-bit, AV1, VP9, MPEG-2/-4, WMV, RealVideo and a 4K clip on every build.

## Build from source

You need [Rust](https://rustup.rs) (stable, MSVC toolchain) on Windows, plus `7z` on PATH for packaging.

```powershell
cd rust
cargo test                      # unit tests + the recorded parity cases
cargo build --release
cd ..
pwsh rust/scripts/package.ps1 -Exe rust/target/release/onyxview.exe -Out dist/OnyxView
```

`package.ps1` downloads VideoLAN's win64 VLC 3.0.24, checks its pinned sha256, and assembles the portable `dist\OnyxView` folder with the trimmed libVLC. CI (`.github/workflows/rust.yml`) also runs format and clippy checks, starts the built exe in a headless self-test that decodes every supported image format and plays a spread of video/audio formats, runs a short GUI smoke test, and reports the build size. Releases are built by CI from a version tag. See [docs/BUILD.md](docs/BUILD.md) and [docs/RUST-PORT.md](docs/RUST-PORT.md).

<details>
<summary>Developer environment variables</summary>

| Variable | Effect |
|---|---|
| `ONYXVIEW_LOG=debug` | Verbose logging to `%LOCALAPPDATA%\OnyxView\onyxview.log` |
| `ONYXVIEW_RENDERER=wgpu` | Skip OpenGL and use the wgpu (DirectX 12) renderer |
| `ONYXVIEW_VLC_ARGS` | Extra libVLC options (CI uses `--aout=adummy`) |
| `ONYXVIEW_HW=<dxva2\|d3d11va\|any\|none>` | Override the hardware decoder (diagnostics) |
| `ONYXVIEW_SELFTEST=<report.json>` | CI self-test of the built app: open a folder, check, write a report, exit |
| `ONYXVIEW_SMOKE=<report.json>` + `ONYXVIEW_SMOKE_SECONDS` | GUI smoke run: open, wait, write a report, close |

</details>

## Privacy

OnyxView works entirely offline. It does not connect to the internet, collect usage data or send your files anywhere. It only keeps:

- your preferences (language, volume, mute, loop, control-bar, aspect-ratio and decoding choices) and the resume positions of up to 500 video/audio files (with their paths) in `%APPDATA%\OnyxView\data\app.ron`;
- a small rotating log file at `%LOCALAPPDATA%\OnyxView\onyxview.log` to help diagnose crashes. It can contain the names and paths of files that failed to open.

The optional **Open with** script only adds per-user registry entries, which `-Unregister` removes.

## License

[MIT](LICENSE). Icons: [Lucide](https://lucide.dev) (ISC). Font: Vazirmatn (SIL OFL 1.1).

The release zip also carries VideoLAN's unmodified libVLC 3.0.24: `libvlc.dll`/`libvlccore.dll` are LGPL-2.1+, and several bundled VLC plugins are GPL-2.0+, so treat the distributed zip as GPL-2.0+ for those parts. Keep `THIRD-PARTY.txt` (with the pinned source link) and `libvlc-COPYING.txt` when you redistribute it.
