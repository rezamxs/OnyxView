# Changelog

All notable changes to OnyxView. Versions follow [semantic versioning](https://semver.org).

## [2.1.2] - 2026-12-25

### Fixed
- Added `.jfif` and `.jpe` image extensions to the playlist classifier, Windows installer `Open with` / `SupportedTypes` registrations, and `register_open_with.ps1`.
- Added automatic HEIF/HEIC/AVIF fallback when a `.jpg`/`.jfif` file contains an ISO BMFF `ftyp` header.

## [2.1.1] - 2026-12-24

### Changed
- Redesigned the app icon (`icon.svg`, `icon-small.svg`, `icon.png`, and 7-size `icon.ico`) with a modern obsidian lens mark.
- Cropped native video directly via `libvlc_video_set_crop_geometry` so subtitles stay inside the visible frame instead of being clipped off when Fill/Crop is active.
- Sped up bottom control-bar auto-hide: hides in `0.45 s` after moving the mouse off the bar (or leaving the window) and `1.5 s` on general idle (keeping auto-fullscreen at `3.0 s`), hides immediately on video resume or `Esc`, and toggles on click for photos/GIFs.
- Polished UI/UX: wrapped sidebar filenames onto up to 2 lines with `…`, right padding, full-name hover tooltips, item count in the header, active-item accent bar, and wider resizable default (`264 px`); upgraded control bar surface in native video mode, accented Play/Pause button, seek-bar hover timestamp preview, and smoother sliders.

## [2.1.0] - 2026-12-23

### Added
- Per-user Windows installer (`OnyxView-2.1.0-Setup.exe` + `.sha256`) built with Inno Setup: installs into `%LOCALAPPDATA%\Programs\OnyxView` without admin rights, adds Start menu (and optional desktop) shortcut, registers `Open with` for all 41 supported extensions with `FriendlyAppName`, supports in-place upgrades, and cleanly removes registrations on uninstall.
- Automatic migration of existing settings/resume data and legacy `%LOCALAPPDATA%\OnyxView\onyxview.log` to `%APPDATA%\OnyxView`.
- `cargo audit` and `cargo deny` (advisories, licenses, sources) checks in CI, plus `sha256` pinning for Mesa and commit-SHA pinning for GitHub Actions.

### Changed
- Replaced the AGPL-3.0 `heic` crate with runtime-loaded LGPL/BSD `libheif` 1.23.7 + `libde265` 1.1.3 + `dav1d` 1.5.5 DLLs (built from `sha256`-pinned official sources without `x265`). Missing DLLs now show a clear message instead of crashing.
- Upgraded `lru` to `0.18.5`, `serde_json` to `1.0.157`, `pin-project-lite` to `0.2.19`, and `serde*` to `1.0.230`.
- Hardened single-instance IPC: pipe name derived from the real Windows user SID with a user-only SDDL DACL, bounded `PeekNamedPipe` timeout reads on Windows (avoiding `PIPE_NOWAIT` + `ReadFileEx` errors), payload size cap, and `AllowSetForegroundWindow` restricted to the running instance PID.
- Split Native and Memory libVLC media players and ensured `self.media` is detached/released when `mp_play` fails.

### Fixed
- Eliminated the UI freeze (~3 s on large folders) when adding files via Open with, drag-and-drop, or the add button by moving playlist scanning and `canonicalize` work to the background worker and showing items immediately with a loading state.
- Rebuilt `SetWindowRgn` on native window resize even when relative holes do not change.
- Preserved resume position on failed `reopen()` or immediate `Ended` without progress.
- Capped file size and dimensions before decoding HEIC/AVIF, SVG, GIF, and APNG; avoided double-decoding plain PNG files named `.apng`.
- Cached file size once in `play_index()` instead of calling `fs::metadata` every frame.
- Prevented `seek_by()` from jumping to `0` when media duration is unknown (`0`).

## [2.0.0] - 2026-12-02

A complete rewrite in Rust (egui + libVLC 3.0.24) that replaces the Python/PySide6 app.

### Added
- Native video output: libVLC draws the video with Direct3D straight into the OnyxView window (as VLC does), with D3D11VA / DXVA2 hardware decoding and an automatic software retry.
- Glass control bar over the video, hidden after 3 seconds without mouse movement.
- Subtitles: `name.srt` / `.ass` / `.ssa` / `.vtt` and `name.fa.*` load automatically; embedded tracks; Persian subtitles in Windows-1256 or UTF-8; track menu, <kbd>V</kbd>, delay with <kbd>G</kbd> / <kbd>H</kbd>.
- Audio track selection (menus or <kbd>B</kbd>).
- Resume: video and audio reopen where you left them, also after restarting the app (up to 500 files).
- Media keys (Play/Pause, Stop, Next, Previous) while the window has focus.
- Automatic light mode for PCs that drop frames (Auto / Always / Off in Settings).
- Settings: hardware decoding, light mode, and the compatibility option **Draw video inside the app** for PCs where the native output misbehaves.
- CI: headless self-test of the built app across image, video and audio formats, GUI smoke tests, and a real-time 1080p playback gate.

### Changed
- One portable zip (`OnyxView-2.0.0-win64.zip`) with the exe and a trimmed, checksum-pinned libVLC; no Python runtime.
- Releases are built by CI from a version tag that must match `rust/Cargo.toml`.

### Removed
- The Python/PySide6 source tree. It remains in [v1.0.1](https://github.com/rezamxs/OnyxView/releases/tag/v1.0.1) and the git history.

## [1.0.1]

Last Python/PySide6 release. See the [v1.0.1 release](https://github.com/rezamxs/OnyxView/releases/tag/v1.0.1).

[2.1.2]: https://github.com/rezamxs/OnyxView/releases/tag/v2.1.2
[2.1.1]: https://github.com/rezamxs/OnyxView/releases/tag/v2.1.1
[2.1.0]: https://github.com/rezamxs/OnyxView/releases/tag/v2.1.0
[2.0.0]: https://github.com/rezamxs/OnyxView/releases/tag/v2.0.0
[1.0.1]: https://github.com/rezamxs/OnyxView/releases/tag/v1.0.1
