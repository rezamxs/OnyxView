# OnyxView in Rust (`rust/`)

OnyxView is now a Rust-only repository. The Rust port reimplemented the
Python/PySide6 app; the Python tree (`onyxview/`, `tests/`, `OnyxView.spec`,
the PyInstaller scripts and `ci.yml`) was removed in the Rust-only commit on
`rust/port`. The Python version remains in release v1.0.1 and in the git
history. `release.yml` builds the Rust app.

## Stack

| Part | Python app | Rust port | Why |
|---|---|---|---|
| UI | PySide6 (Qt Widgets) | `eframe`/`egui` 0.37, OpenGL (glow) first, wgpu (DirectX 12 / WARP) as fallback, started in a fresh process | One small static exe, no Qt DLLs; glow runs on old GPUs, wgpu covers machines without usable OpenGL |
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
- **Frames through memory callbacks.** libVLC's `vmem` callbacks hand us RGBA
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

Cost: libVLC's plugin folder is bigger than a minimal libmpv, and frames go
decoder -> RAM -> GPU texture. To keep that path cheap enough for real-time
playback on a weak laptop:

- **Frames fit the screen, not the video.** libVLC scales while it converts
  YUV to RGBA (one swscale pass), to the monitor's size in physical pixels
  (`frame_cap`; within the GPU's texture limit; 1280 px in light mode).
  Fullscreen shows them 1:1. A 1080p film on a 1366x768 screen moves half
  the pixels per frame, a 4K one an eighth.
- **One memcpy per frame.** Rows are unpadded (frame width a multiple of 8),
  the copy out of libVLC's buffer is a single `copy_from_slice` into a
  zero-page allocation, and the alpha pass only runs when the converter did
  not already write opaque alpha.
- **The GPU texture is updated, not recreated.** Same-size frames go through
  `set_partial` (glTexSubImage2D / wgpu `write_texture`); a full `set`
  made egui-wgpu create a new texture and bind group every frame and glow
  reallocate the texture storage.
- **The frost behind the bar** is refreshed once a second while a video
  plays, and not at all while the bar is hidden.
- **The wgpu fallback runs in a fresh process.** When OpenGL cannot start,
  the app relaunches itself with `ONYXVIEW_RENDERER=wgpu` (same files and
  arguments) instead of opening a second renderer in the same process.
  **Open:** on the CI runner (no GPU, wgpu on WARP) this path is
  intermittent: some runs draw the 1080p24 film at ~24 fps, others at
  4-5 fps, both with the in-process fallback (a09f651: 23.4 fps on the
  push run, 4.0 on the PR run) and with the fresh process (bd44f80: 23.9
  vs 4.9). In the slow runs libVLC delivers every frame (0 lost, clock
  ~0.99x) but the UI runs only every ~250 ms (longest gap 254-328 ms);
  no vsync and an 8 ms self-paced repaint did not change it. Likely
  cause (not confirmed): Windows does not deliver `RedrawRequested` to
  the wgpu window and eframe 0.37 falls back to its 250 ms
  missed-redraw timeout. OpenGL (the renderer real PCs use, measured
  with Mesa) is steady at ~24 fps.
- **Measured in CI:** `perf-1080p24.mp4` (at 1366x768) and
  `perf-2160p30.mp4` (at 1920x1080) play for 10 / 6 s in the headless
  self-test, which fails when the media clock runs below 0.95x real time,
  fewer than 90 % / 80 % of the frames arrive, or more than 5 % are lost;
  a GUI run plays the 1080p film through the whole UI path and fails below
  0.95x or 80 % of the frames reaching the texture. The numbers are in the
  job summary.

Hardware decoding (DXVA2) copies its surfaces back to RAM through VLC's
`d3d9` / `d3d11` surface converters, which `package.ps1` ships.

## Parity with the Python app

The pure logic was ported module by module and is held to the Python app's
recorded behaviour: `rust/tools/record_cases.py` ran the Python functions and
wrote their inputs/outputs to `rust/tests/cases/`, and `rust/tests/parity.rs`
replays every case against the Rust code (`cargo test`). The module names
below refer to the Python app as of v1.0.1 / the git history;
`record_cases.py` needs such a checkout to re-record.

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
| `app.py` UI | `app/` (`mod`, `playback`, `toolbar`, `sidebar`, `controls`, `media_view`, `overlays`, `workers`) | — | GUI smoke run in CI + manual test below |

Rust-only modules with their own unit tests: `subtitles.rs` (sidecar
ranking, encoding detection, slave URIs), `resume.rs`, `lightmode.rs` (the
frame-drop rule), `theme.rs` (dark theme under a light Windows theme, the
frost blur), `app/playback.rs` (track cycling).

## Features beyond the Python app

- **Look ("liquid glass")**: ONE floating glass bar at the bottom of the
  picture: a seek row (video/audio), then file actions (Open, Folder, Files)
  as icon buttons with tooltips, playback, view controls and a **⋯** menu
  (auto-hide, settings, language, and whatever does not fit). Nothing
  scrolls: on a narrow window the least important controls move into ⋯
  (volume slider and Folder first; play and fullscreen stay). Persian
  mirrors the row (file actions on the right; the playback buttons and the
  seek bar stay left to right, as in media players). Also a glass sidebar
  card, toast and info chip, with thin light rims and soft shadows.
  Details: icon buttons are frameless on the glass (a soft light fill on
  hover/press, accent fill + accent icon when on, e.g. loop/fill; no
  outline ring), 32 px with 18 px Lucide icons rasterised at 3x, play/pause
  filled; corners are concentric (buttons 10 px, bar 20 px = 10 + its
  10 px margin); the frosted picture is clipped to the panel's rounded
  corners; seek and volume are thin 4 px rails with an accent fill and a
  white thumb that grows under the pointer; the time is in Vazirmatn with
  every digit in a fixed-width cell (tabular figures, no jitter; elapsed
  bright, length dim) instead of a monospace font; menus and tooltips are
  dark glass with one width for a menu and its submenus. The playlist
  card's header is mirrored in Persian (title right, close left), and the
  list scrolls the current file back into view when a resize cut it off.
  Over a video or photo each panel shows a blurred, downscaled copy of the
  picture behind it, refreshed once a second while a video plays and at
  most every 0.15 s otherwise (not in light mode, not while the bar is
  hidden).
  The app always uses its dark theme, also when Windows is set to light
  (that used to draw white buttons under light icons). **No Mica/Acrylic**:
  real window blur needs a transparent window, which the wgpu DirectX 12
  fallback cannot be relied on to give; the frost is drawn by the app.
- **Subtitles**: `name.srt` / `.ass` / `.ssa` / `.vtt` next to the video load
  automatically, then `name.fa.*`; libVLC's own fuzzy autodetect is off.
  They are attached once playback runs and the video track exists
  (`libvlc_media_player_add_slave`, retried until libVLC accepts each file),
  not as media slaves before start: CI showed libVLC 3.0.24 ending an MPEG-TS
  file at once when a subtitle slave was loaded with it.
  When any sidecar is neither UTF-8 nor has a BOM, libVLC is told
  Windows-1256 (Persian subtitles made on Windows); files that are valid
  UTF-8 still read as UTF-8 (libVLC's `subsdec-autodetect-utf8`). Embedded tracks,
  "Load subtitle file…" (the video reopens at the same spot), **G / H**
  delay -/+100 ms, **V** cycles tracks (incl. off). Menus: the captions
  button in the control bar and the right-click menu.
- **Audio tracks**: same menus, **B** cycles.
- **Resume**: video/audio reopens where you left it (`:start-time`, "Resumed
  at" toast). Up to 500 files; not for files under 60 s, positions under
  10 s, or the last 20 s / 5 %; forgotten when a file plays to the end.
- **Media keys** Play/Pause, Stop, Next, Previous while the window has focus
  (no Windows media overlay/SMTC).
- **Hardware decoding** (Settings toggle, on by default): `:avcodec-hw=dxva2`;
  when a file fails with it, the app retries once in software. Not `any`:
  CI showed libVLC 3.0.24's D3D11VA path crashing the process (access
  violation on a 4K H.264 clip) with our vmem output, while DXVA2 decoded
  and copied frames back correctly. `ONYXVIEW_HW=<d3d11va|any|none>`
  overrides the decoder for diagnostics.
- **Light mode** (Settings: Auto / Always / Off): libVLC statistics are on;
  in Auto, after a 2 s warm-up, if 12+ frames **and** 20 %+ of frames were
  dropped within 5 s, the video reopens at the same position with cheaper
  decoding (skip loop filter, hurry-up, fast, drop late frames) and frames
  capped at 1280 px, for the rest of the session, with a one-time notice.
- `.rm` / `.rmvb` are opened as video.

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
- New settings (⋯ -> Settings in the bar): hardware decoding and
  light mode; resume positions are kept in eframe storage (`resume` key).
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
zip size, and uploads `OnyxView-rust-win64` (the zip). `package.ps1` fails
when a plugin a feature needs is missing (subsdec, libass, freetype, webvtt,
the subtitle/mkv/ts/asf/real demuxers, avcodec + d3d11va/dxva2 with the
d3d9/d3d11 surface converters, swscale, blend, vmem).

`rust/tools/make_samples.py` makes the CI media: every image format, mp4,
webm, mkv, avi, three TS files (H.264 + MP2 alone and with a sidecar
`.srt`, MPEG-2), wmv, rmvb (RealVideo 2), HEVC 10-bit, AV1, a 1 s 4K
clip, `tracks.mkv` (2 audio tracks + embedded SRT and ASS) and a
Windows-1256 `clip.srt` sidecar. Formats the runner's ffmpeg cannot encode
are written to `SKIPPED.txt`, which CI prints; CI fails when one of the
formats above is missing. The self-test checks that
video frames arrive as RGBA of the right size and are not one flat colour,
that `tracks*` files show 2+ audio and 2+ subtitle tracks, that sidecar
subtitles become a track, and replays `*4k*` files in light mode (≤1280 px).
The GUI smoke report also has `dark_theme` / `button_fill`; CI fails when
the dark theme is not active. A `v*` tag runs the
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
10. Set Windows to **light** app mode (Settings -> Personalization ->
    Colors): the bar's buttons still show their icons on dark glass.
11. Glass: play a bright video and open a photo; the bar, toast (e.g.
    press V) and info chip (I) show a soft blurred copy of the picture
    behind them. Narrow the window: no scrollbar ever; controls move into
    the ⋯ menu and still work from there. Switch to Persian (⋯ -> فارسی):
    the row is mirrored.
12. Subtitles: put `film.srt` (UTF-8) and `film.fa.srt` (Windows-1256,
    e.g. saved by Notepad as "ANSI" on a Persian system) next to
    `film.mkv`; Persian text renders correctly. V cycles tracks, G/H shift
    the delay (toast shows ms), "Load subtitle file…" from the captions
    button reopens at the same spot. An `.ass` file keeps its styling.
13. Audio tracks: a file with two audio tracks; B and the menu switch them.
14. Resume: play a long video to the middle, close the app, reopen the
    file: "Resumed at" toast and the same position. Play a file to the end:
    next time it starts at 0.
15. Media keys on the keyboard (Play/Pause, Stop, Next, Previous) with the
    window focused.
16. Hardware decoding: a 4K HEVC / H.264 file plays with low CPU (Task
    Manager -> GPU "Video Decode"). Turn the Settings toggle off: next file
    decodes in software.
17. Light mode: on a slow PC (or Settings -> Light mode -> Always) a 4K
    file plays smoothly; in Auto a one-time notice appears when it switches.
18. Formats: ts, wmv, rmvb, HEVC 10-bit and AV1 files play.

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

## Status (2026-12-01 review, branch `rust/port`, draft PR #4)

| # | Item | Status |
|---|------|--------|
| 1 | Toolbar buttons not blank on a dark/light Windows theme | done: dark theme pinned (unit test + smoke `dark_theme`), every icon renders light (unit test) |
| 2 | Liquid-glass look, no per-frame allocations | done: frost redone into one reused texture (1/s while a video plays, 0.15 s otherwise); video frames go into the existing GPU texture with `set_partial` (one memcpy per frame) |
| 11 | Video stutter / low fps | done for OpenGL (see root cause below; CI fails below 0.95x clock or 80 % of a 1080p24 film's frames reaching the texture); **open** for the wgpu fallback on CI's WARP, which is intermittently at 4-5 fps and fails that gate in some runs |
| 12 | One glass bottom bar, UI polish | done: top toolbar removed, no scrollbar (controls move into ⋯), Persian mirrored, frameless glass buttons, tabular-digit timecode; CI uploads GUI screenshots (`OnyxView-ci-screenshots`) |
| 3 | Subtitles: sidecars, track choice, Windows-1256 + UTF-8, RTL | done: attached once playing with a video track, retried until libVLC accepts them (CI `clip-sub.ts` green); 1256 when ANY sidecar needs it; UNC paths |
| 4 | Audio track selection | done (menu + B) |
| 5 | Resume across restarts | done: saved by eframe on close (`save` runs before `on_exit`) and every 30 s |
| 6 | Media keys | done while the window has focus |
| 7 | DXVA2 + software retry | done (app and self-test) |
| 8 | Auto light mode | done: one switch per session, never toggles back |
| 9 | CI formats | done; CI now FAILS when a promised sample format could not be made |
| 10 | `app/` split + docs | done |

**Stutter root cause.** Four costs added up per video frame: frames were
delivered at the film's full resolution (a 4K film moved 33 MB per frame
even on a 1366x768 screen); each frame was allocated and copied again
(padded rows, a second copy for alpha); the texture was replaced with a
full `set` every frame, which made egui-wgpu create a new texture and bind
group (and glow reallocate storage); and the frost blur behind the bar was
recomputed every 0.15 s from the full frame. On machines without OpenGL a
fifth problem hid the fixes: the wgpu renderer opened after a failed
OpenGL start in the same process repainted at about 4 fps. Fixes: libVLC
scales frames to the screen (`frame_cap`), one `copy_from_slice` per
frame, `set_partial` texture updates, frost once a second during playback,
and the wgpu fallback restarts the app in a fresh process. The wgpu
fallback on CI's WARP is still intermittently at 4-5 fps (see above).

Other fixes from the review: launch paths as `OsString`/`PathBuf`
(non-Unicode names), `VLC_PLUGIN_PATH` set before any thread, per-user
pipe name from a hash of the full user name, icons in `rust/assets`, vmem
buffer/dims under one lock, narrow-window toolbar, `.rm/.rmvb` in Open with.
