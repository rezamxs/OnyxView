# OnyxView

**English** | [فارسی](README.fa.md)

[![CI](https://github.com/rezamxs/OnyxView/actions/workflows/rust.yml/badge.svg?branch=main)](https://github.com/rezamxs/OnyxView/actions/workflows/rust.yml)
[![Release](https://img.shields.io/github/v/release/rezamxs/OnyxView?sort=semver&style=flat-square&color=087F8C)](https://github.com/rezamxs/OnyxView/releases/latest)
[![Release asset downloads](https://img.shields.io/github/downloads/rezamxs/OnyxView/total?style=flat-square&label=asset%20downloads&color=4267AC)](https://github.com/rezamxs/OnyxView/releases)
[![MIT license](https://img.shields.io/badge/license-MIT-42526A?style=flat-square)](LICENSE)

**One playlist for a whole folder.** Open a mix of photos, GIFs, voice notes and videos from Explorer. Move between them with Previous and Next. OnyxView bundles libVLC and runs on 64-bit Windows 10 and 11.

[Download the Windows installer](https://github.com/rezamxs/OnyxView/releases/latest) · [Installation](#install) · [Changelog](CHANGELOG.md)

![OnyxView showing a photo with the mixed-media playlist open and a video with glass playback controls](docs/images/photo-and-video.gif)

## New in [2.1.2](https://github.com/rezamxs/OnyxView/releases/tag/v2.1.2)

Open JPEG files with `.jfif` and `.jpe` extensions. OnyxView also recognizes HEIF and AVIF images saved with misleading `.jpg` or `.jfif` names.

<details>
<summary>Earlier releases</summary>

## What's new in 2.1.1

- **Redesigned app icon:** New modern obsidian lens mark across all Windows icon sizes (16–256 px).
- **Subtitles stay visible when cropping:** Native Fill/Crop now uses `libvlc_video_set_crop_geometry` inside libVLC so subtitles are no longer clipped off the bottom of the frame.
- **Snappier control bar:** Hides `0.45 s` after moving the cursor away from the bar (or out of the window) and `1.5 s` on idle, hides immediately when resuming video or pressing `Esc`, and toggles on click for photos/GIFs.
- **UI/UX polish:** Sidebar filenames wrap onto 2 lines with `…`, right padding, full-name tooltips, item count, and an active-row accent indicator; control bar adds seek-bar hover time preview, accented Play/Pause button, smoother sliders, and a crisper dark-glass surface over native video.

## What's new in 2.1

- **Per-user Windows installer.** `OnyxView-2.1.0-Setup.exe` installs into `%LOCALAPPDATA%\Programs\OnyxView` without admin rights, adds Start menu (and optional desktop) shortcuts, registers **Open with** for all 41 supported formats, upgrades in place, and cleanly removes registrations on uninstall.
- **No freeze when adding files.** Playlist scanning and path resolution run on the background worker so the UI stays responsive even on large folders.
- **License-clean HEIC/AVIF.** Replaced the AGPL `heic` crate with runtime-loaded LGPL/BSD `libheif` 1.23.7 + `libde265` 1.1.3 + `dav1d` 1.5.5 DLLs (built from sha256-pinned sources without `x265`). Missing DLLs degrade cleanly with a clear message.
- **Security and reliability.** Upgraded `lru`, `serde_json`, `serde*`, and `pin-project-lite`; added `cargo audit` and `cargo deny` to CI; hardened single-instance IPC (real user SID, user-only ACL, `PeekNamedPipe` timeout reads, exact-PID foreground hand-off); split Native/Memory libVLC players; fixed window region rebuild on resize, resume preservation on failed reopen, media allocation caps, cached file size, and `seek_by()` on unknown duration.
- **Automatic data migration.** Existing settings, resume data, and logs move automatically to `%APPDATA%\OnyxView`.

## What's new in 2.0

Version 2.0 is a complete rewrite in Rust that replaces the Python/PySide6 app.

- **Smooth native video.** libVLC draws the video itself with Direct3D into the OnyxView window, the same way VLC plays, with D3D11VA/DXVA2 hardware decoding. 1080p and 4K play in real time without the app copying frames.
- **Glass control bar** over the video that hides when the mouse is still.
- **Subtitles** (external and embedded, including Persian files in Windows-1256) and **audio track** selection.
- **Resume** where you left off, **media keys**, an automatic **light mode** for slow PCs.
- **Compatibility setting** *Draw video inside the app* for PCs where the native video output misbehaves.
- Smaller and faster to start than 1.0.1, with a trimmed libVLC.

The earlier Python/PySide6 version is still available as [release v1.0.1](https://github.com/rezamxs/OnyxView/releases/tag/v1.0.1) and in the git history.

</details>

## Features

- **One mixed playlist.** Images, GIFs, video and audio share one list. Opening a single file loads its whole folder and starts at that file. Files are sorted naturally (`file2` before `file10`).
- **Open with from Explorer.** Select several files, right-click, **Open with → OnyxView**: one window opens with all of them. While OnyxView is running, newly opened files go to the same window instead of a second one.
- **Drag and drop** adds files to the current list without duplicates.
- **Broken files don't stop you.** Unsupported files are skipped (a toast shows how many). A file that can't be played shows a "can't play" page and OnyxView moves on to the next file that works.
- **Playback controls:** play/pause, seek bar, volume and mute, speed from 0.25× to 4×, loop, fullscreen, media keys (Play/Pause, Stop, Next, Previous while the window has focus). The controls hide `0.45 s` after leaving the bar and `1.5 s` on idle.
- **Resume:** a video or audio file reopens where you left it, also after closing the app.
- **Subtitles:** `name.srt` / `.ass` / `.ssa` / `.vtt` and `name.fa.*` next to a video load automatically; Persian subtitles in Windows-1256 ("ANSI") or UTF-8 both display correctly. Pick embedded or loaded tracks from the captions button or the right-click menu; <kbd>V</kbd> cycles them, <kbd>G</kbd> / <kbd>H</kbd> shift them by 100 ms.
- **Audio tracks:** choose from the same menus, or <kbd>B</kbd>.
- **Native video output:** libVLC renders the video with Direct3D straight into the window, so playback is as smooth as in VLC; the glass control bar is drawn on top.
- **Hardware decoding** (D3D11VA / DXVA2) with an automatic retry in software, and an automatic **light mode** for slow PCs (cheaper decoding, plus frames capped at 1280 px when video is drawn inside the app) when too many frames are dropped. Both are in **⋯ → Settings**.
- **Compatibility setting:** **⋯ → Settings → Draw video inside the app (compatibility)** decodes frames into OnyxView and draws them itself, for PCs where the native output shows a black picture or flickers.
- **Photos:** the mouse wheel zooms and dragging pans. Very tall images, like long screenshots, open fitted to width so you can scroll through them.
- **Video aspect ratio:** right-click the video (or <kbd>A</kbd>) for Auto, stretch, crop or canvas with 16:9, 4:3, 21:9 or a custom ratio, per file or kept for the next videos.
- **Playlist sidebar** with thumbnails built in the background, so big folders stay responsive.
- **English and Persian (فارسی)** interface with right-to-left layout; your choice is remembered.

<a id="install"></a>
## Download, install and uninstall

1. Go to the [latest release](https://github.com/rezamxs/OnyxView/releases/latest) and download **`OnyxView-<version>-Setup.exe`** (and optional `.sha256` checksum).
2. Run the installer. By default it installs **per user** (no admin rights needed) into `%LOCALAPPDATA%\Programs\OnyxView`, adds a Start Menu shortcut (optional Desktop shortcut), and registers OnyxView in Explorer's **Open with** menu for all supported media types (with `FriendlyAppName`). Running a newer installer upgrades in place.
3. **Windows SmartScreen:** the exe and installer are not code-signed yet, so Windows may show *"Windows protected your PC"* the first time. Click **More info → Run anyway**. Only do this for a file downloaded from this repository's Releases page (and verify its `.sha256`).
4. **Uninstall:** remove OnyxView from **Settings → Apps → Installed apps**. The uninstaller removes the shortcuts and all Explorer **Open with** / registry entries cleanly.

### If video doesn't show correctly

If a video stays black, flickers, or the picture sits in the wrong place, open **⋯ → Settings** and turn on **Draw video inside the app (compatibility)**. You can also try turning **Hardware video decoding** off there. The log at `%APPDATA%\OnyxView\onyxview.log` helps when you report a problem.

### Requirements

- Windows 10 or 11, 64-bit. Nothing else: libVLC, libheif, libde265 and dav1d are bundled. If the HEIC/AVIF DLLs are removed or missing, OnyxView stays running and shows a clear "HEIC/AVIF not supported" message.
- Graphics: video is drawn by libVLC with Direct3D (11, or 9 on old drivers). The interface uses OpenGL when it works, otherwise DirectX 12 (or Windows' software renderer).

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
| Images | jpg, jpeg, jfif, jpe, png, bmp, tif, tiff, ico, svg, webp, avif, heic, heif |
| Animated | gif, apng |
| Subtitles (next to a video) | srt, ass, ssa, vtt |

Animated WebP files are shown as a still image (first frame). CI plays H.264, HEVC 10-bit, AV1, VP9, MPEG-2/-4, WMV, RealVideo and a 4K clip on every build.

## From Python to Rust

```mermaid
flowchart TD
  A["Files and folders"] --> B["Background scan"]
  B --> C["Playlist in egui"]
  C --> D["Image decoder"]
  C --> E["libVLC"]
  D --> F["Photo view"]
  E --> G["Audio and video playback"]
```

The Python edition used PySide6 and relied on media components installed on the user's machine. The Rust edition pairs egui with a bundled copy of libVLC. By default, libVLC renders video directly into a native Windows child window.

[Background workers](rust/src/app/workers.rs) scan folders and discover subtitles off the UI thread. The [porting notes](docs/RUST-PORT.md) compare the two designs and explain the fallback renderer.

## Build from source

You need [Rust](https://rustup.rs) (stable, MSVC toolchain) on Windows, plus `7z` on PATH for packaging.

```powershell
cd rust
cargo test --locked             # unit tests + the recorded parity cases
cargo build --release --locked
cd ..
pwsh rust/scripts/package.ps1 -Exe rust/target/release/onyxview.exe -Out dist/OnyxView [-HeifDir build/heif] [-BuildInstaller -InstallerOut dist]
```

`package.ps1` downloads VideoLAN's win64 VLC 3.0.24, checks its pinned sha256, and assembles `dist\OnyxView` with the trimmed libVLC (plus optional `build/heif` DLLs from `rust/scripts/build_heif.ps1` and the Inno Setup 6 installer `OnyxView-<ver>-Setup.exe` + `.sha256`). CI (`.github/workflows/rust.yml`) also runs `cargo audit`, `cargo deny`, format and clippy checks, starts the built exe in a headless self-test that decodes every supported image format and plays a spread of video/audio formats, runs GUI smoke and 1080p24 playback checks, and builds the installer. Releases are built by CI from a version tag. See [docs/BUILD.md](docs/BUILD.md), [docs/RUST-PORT.md](docs/RUST-PORT.md) and the [changelog](CHANGELOG.md).

<details>
<summary>Developer environment variables</summary>

| Variable | Effect |
|---|---|
| `ONYXVIEW_LOG=debug` | Verbose logging to `%APPDATA%\OnyxView\onyxview.log` |
| `ONYXVIEW_RENDERER=wgpu` | Skip OpenGL and use the wgpu (DirectX 12) renderer |
| `ONYXVIEW_VLC_ARGS` | Extra libVLC options (CI uses `--aout=adummy`) |
| `ONYXVIEW_HW=<dxva2\|d3d11va\|any\|none>` | Override the hardware decoder (diagnostics) |
| `ONYXVIEW_VIDEO_OUT=vmem` | Draw video inside the app, like the compatibility setting |
| `ONYXVIEW_SELFTEST=<report.json>` | CI self-test of the built app: open a folder, check, write a report, exit |
| `ONYXVIEW_SMOKE=<report.json>` + `ONYXVIEW_SMOKE_SECONDS` | GUI smoke run: open, wait, write a report, close |

</details>

## Privacy

OnyxView works entirely offline. It does not connect to the internet, collect usage data or send your files anywhere. It only keeps:

- your preferences (language, volume, mute, loop, control-bar, aspect-ratio, decoding and video-output choices) and the resume positions of up to 500 video/audio files (with their paths) in `%APPDATA%\OnyxView\data\app.ron`;
- a small rotating log file at `%APPDATA%\OnyxView\onyxview.log` to help diagnose crashes. It can contain the names and paths of files that failed to open.

On first launch after upgrading from v2.0.0 or a portable copy, any existing `app.ron` / `onyxview.log` found next to `OnyxView.exe` or in `%LOCALAPPDATA%\OnyxView\` is copied into `%APPDATA%\OnyxView\` (without overwriting newer data).

## Contributing

Bug reports and pull requests are welcome. See [CONTRIBUTING.md](CONTRIBUTING.md) for local build, formatting, clippy, and test commands before submitting changes.

## License and third-party notices

[MIT](LICENSE). Full attribution and license texts for bundled assets and libraries are listed in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md). Icons: [Lucide](https://lucide.dev) (ISC). Font: [Vazirmatn](https://github.com/rastikerdar/vazirmatn) (SIL OFL 1.1, [`rust/assets/Vazirmatn-OFL.txt`](rust/assets/Vazirmatn-OFL.txt)).

The installer also carries:

- VideoLAN's unmodified **libVLC 3.0.24**: `libvlc.dll`/`libvlccore.dll` are LGPL-2.1+, and several bundled VLC plugins are GPL-2.0+, so treat the distributed package as GPL-2.0+ for those parts. Keep `THIRD-PARTY.txt` and `libvlc-COPYING.txt` when redistributing.
- **libheif 1.23.7** (LGPL-3.0+), **libde265 1.1.3** (LGPL-3.0+) and **dav1d 1.5.5** (BSD-2-Clause), built from sha256-pinned official upstream sources without `x265` / GPL encoders, loaded dynamically at runtime via `libloading` (`heif.dll`, `libde265.dll`, `dav1d.dll`). Their license files (`libheif-COPYING.txt`, `libde265-COPYING.txt`, `dav1d-COPYING.txt`) and DLL sha256 checksums are included in `THIRD-PARTY.txt`.
