# Changelog

All notable changes to OnyxView. Versions follow [semantic versioning](https://semver.org).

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

[2.0.0]: https://github.com/rezamxs/OnyxView/releases/tag/v2.0.0
[1.0.1]: https://github.com/rezamxs/OnyxView/releases/tag/v1.0.1
