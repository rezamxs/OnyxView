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
| Video / audio | libVLC via python-vlc (**not bundled**, user installs VLC), Qt Multimedia fallback; video in a child window (`set_hwnd`) | libVLC 3.0.24 loaded at run time with `libloading`, **bundled** and trimmed; video through libVLC's **native Direct3D output** into a child window of the main window (`libvlc_media_player_set_hwnd`, as the Python app), D3D11VA zero-copy; in-app drawing through `vmem` kept as a compatibility setting | See below |
| Images | Qt image plugins + Pillow + pillow-heif | `image` (jpg/png/bmp/tiff/ico/webp/gif/apng), pure-Rust `heic` (HEIC/HEIF + AVIF via rav1d), `resvg` (SVG) | No native image DLLs; HEIC no longer pulls in libx265 |
| Persian text | Qt's bidi | `unicode-bidi` + `src/bidi.rs` (visual-order runs, each shaped on its own) | egui lays lines out left to right only |
| Single instance | `QLocalServer` | `interprocess` named pipe (per user) | Same merge of Explorer's multi-select "Open with" burst (`LaunchBatcher`) |
| Settings | `QSettings` | eframe storage (`prefs` key) | Built in, no registry writes |
| Font | Qt system fonts | Vazirmatn embedded in the exe | Persian looks the same on every machine |

### Why libVLC and not libmpv

- **Proven in this app.** The Python app already used libVLC; its failure
  handling (repeat-failure gate, `failover.py`) and the aspect modes were
  written against libVLC's behaviour and are ported one to one.
- **Native output, as the Python app.** libVLC draws the picture itself
  (Direct3D 11, else Direct3D 9, else GDI) on its own thread into a child
  window of ours (`libvlc_media_player_set_hwnd`, `src/native.rs`), with
  hardware decoding straight into that output (D3D11VA, zero-copy). No
  frame passes through the app. The Python app's problems with an embedded
  window (it swallowed mouse input and needed cursor polling) are solved
  differently: our windows and libVLC's are disabled and transparent to hit
  tests, so all input reaches the main window, and egui's floating layers
  (bar, toast, menus, tooltips, dialogs) are cut out of the video window
  with a window region. The earlier design (frames through libVLC's `vmem`
  callbacks, drawn by egui) stays as **Settings -> "Draw video inside the
  app (compatibility)"** / `ONYXVIEW_VIDEO_OUT=vmem`: it copied every frame
  decoder -> RAM -> GPU texture on the CPU and stuttered on a weak
  1366x768 laptop. libmpv's equivalent of `vmem` (render API) needs an
  OpenGL context shared with the UI, which ties video to the glow renderer
  and breaks the wgpu fallback.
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

Cost: libVLC's plugin folder is bigger than a minimal libmpv. The native
output also brings the usual "airspace" limits of a child window: egui
cannot blend over the picture, so panels over a video are holes with
egui's dark glass in them (no blur of the film behind them), and their
fade-in is off over video (the hole would show black first).

**Measured in CI** (no GPU: WARP / Mesa llvmpipe, so real PCs have more
headroom):

- Headless self-test, native output into a window: `perf-1080p24.mp4`
  23.4/24 fps displayed, 0 lost (clock 0.975x); `perf-2160p30.mp4`
  29.9/30 fps, 0 lost (clock 0.995x). It fails when the media clock runs
  below 0.95x, fewer than 90 % / 80 % of the nominal frame rate is
  displayed (libVLC's `libvlc_media_get_stats`), or more than 5 % of the
  pictures are lost.
- GUI, the whole app playing the 1080p24 film: on OpenGL (Mesa) clock
  0.981x, 23.5 fps displayed, 0 lost; on the wgpu/WARP fallback clock
  0.992x, 23.4 fps, 0 lost; the screen capture shows 87 % of the picture
  area lit with the glass bar on top through its hole. The gate is libVLC's
  clock and statistics inside the running app (>= 0.95x, >= 80 %, <= 5 %
  lost). egui's own fps (4-6 on CI's software renderers) no longer carries
  the video and is reported only, so the old intermittent 4-5 fps on WARP
  does not slow the film any more.
- The compatibility path (`vmem`) is measured report-only: OpenGL clock
  0.985x, 23.7 fps displayed, 23.9 fps into the texture.

The numbers are in the job summary. The `vmem` path keeps its own
optimisations: frames scaled by libVLC to the screen (`frame_cap`; 1280 px
in light mode), one memcpy per frame, the GPU texture updated with
`set_partial` instead of recreated, the frost behind the bar refreshed
once a second while a video plays.

**The wgpu fallback runs in a fresh process.** When OpenGL cannot start,
the app relaunches itself with `ONYXVIEW_RENDERER=wgpu` (same files and
arguments) instead of opening a second renderer in the same process.

Hardware decoding: with the native output `:avcodec-hw=any` (D3D11VA
decodes straight into the Direct3D 11 output, zero-copy; DXVA2 with
Direct3D 9). With the compatibility path `dxva2`, whose surfaces VLC's
`d3d9` / `d3d11` converters copy back to RAM (`package.ps1` ships them).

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
  **Over a playing video** (native output) the panels are plain dark glass
  without blur: the picture is in libVLC's window, which the app cannot
  read or blend over, so each panel is a hole in that window with egui's
  glass in it. Photos and the compatibility path keep the frosted copy.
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
- **Hardware decoding** (Settings toggle, on by default): with the native
  output `:avcodec-hw=any` (D3D11VA zero-copy into the Direct3D 11 output,
  as VLC itself and the Python app); with the compatibility path
  `:avcodec-hw=dxva2`, because CI showed libVLC 3.0.24's D3D11VA copy-back
  crashing the process (access violation on a 4K H.264 clip) with `vmem`.
  When a file fails with hardware decoding the app retries once in
  software. `ONYXVIEW_HW=<d3d11va|dxva2|any|none>` overrides the decoder
  for diagnostics.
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
- **Video is drawn by libVLC into a child window, input goes to the app.**
  As in the Python app, libVLC renders the picture itself (Direct3D) into
  a window of ours; unlike it, that window and libVLC's own are disabled
  and transparent to hit tests, so clicks, double clicks, the wheel,
  right-click, drag and drop and keys behave the same over video as over
  photos. The window is placed every frame from `aspect.rs` geometry
  (Fill/Crop: a larger video window clipped by its host; Stretch:
  `libvlc_video_set_aspect_ratio`) and hidden for photos, audio and the
  welcome page; egui's bar, toast, info chip, menus, tooltips and dialogs
  are cut out of it with a window region. Settings -> "Draw video inside
  the app (compatibility)" (or `ONYXVIEW_VIDEO_OUT=vmem`) draws frames in
  egui instead (the path the port started with).
- **HEIC/AVIF** decode in pure Rust (`heic` crate); very unusual HEIF
  variants may differ from libheif.
- **Settings start fresh**: the Rust app does not read the Python app's
  `QSettings`.
- **Persian text** inside one line is reordered by `bidi.rs`; long RTL text
  is not wrapped (UI strings are short).
- New settings (⋯ -> Settings in the bar): hardware decoding, "Draw
  video inside the app (compatibility)" and light mode; resume positions are kept in eframe storage (`resume` key).
- New diagnostic variables: `ONYXVIEW_VLC_ARGS` (extra libVLC options, CI
  uses `--aout=adummy`), `ONYXVIEW_RENDERER=wgpu` (skip OpenGL),
  `ONYXVIEW_VIDEO_OUT=vmem` (in-app drawing), `ONYXVIEW_HW` (decoder),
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
d3d9/d3d11 surface converters, swscale, blend, vmem, and the native
outputs direct3d11 / direct3d9 / drawable; wingdi ships as the last
resort).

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
The GUI smoke report also has `dark_theme` / `button_fill` (CI fails when
the dark theme is not active), the output (`native` / `memory`), libVLC's
picture statistics, a capture of the SCREEN where the window is (Windows
composes libVLC's Direct3D picture and egui there; egui's own screenshot
has only egui's part) with the share of the picture area that is lit, and
the app's windows (libVLC's video window must sit inside ours). The smoke
run opens `clip.mp4`, whose 2 s siblings make the app switch files several
times in 8 s; it captures only once the current file's first picture is on
the screen (never between two files), and CI fails when the native picture
is not visible after those switches (window hidden, no picture displayed,
or under 50 % of the picture area lit). CI uploads the screenshots as
`OnyxView-ci-screenshots`. A `v*` tag runs the
same workflow from `release.yml` and attaches `OnyxView-<version>-win64.zip`
to the release.

## Manual test on Windows

Get the app: download the `OnyxView-rust-win64` artifact from the latest
Rust CI run, unzip it twice (artifact zip, then the app zip) and run
`OnyxView\OnyxView.exe` (SmartScreen: More info -> Run anyway; the exe is
unsigned). Best on the weak 1366x768 laptop where the in-app drawing
stuttered, and on one normal PC.

**Video through the native output (the default)**

- [ ] Smoothness: a 1080p and a 4K film play without stutter, windowed and
      fullscreen. Task Manager -> Performance -> GPU shows load on
      **Video Decode** (hardware decoding) and CPU stays low.
- [ ] Over the video: single click (play/pause), double click (fullscreen),
      mouse wheel (volume), right-click menu (tracks, format), drag and
      drop of a file or folder onto the picture, and every key (Space,
      Left/Right, Up/Down, M, L, F/F11, Esc, A, V, B, G/H, I, P/N, Ctrl+O) work
      exactly as over a photo; the cursor hides with the bar.
- [ ] The glass bar, its ⋯ menu and submenus, the captions/audio menus,
      tooltips, toasts (e.g. V), the info chip (I) and the Settings dialog
      show **over** the video, windowed and fullscreen, with rounded
      corners and no black box around them (dark glass, no blur over
      video is expected).
- [ ] Pause, then let the bar hide (or move the mouse away): no stale bar
      rectangle or black hole remains on the picture; it comes back
      cleanly on mouse move.
- [ ] Resize the window, open/close the playlist sidebar, go fullscreen and
      back, move the window to a monitor with another DPI (100 % <->
      150 %) and another monitor: the picture follows at once, no gap, no
      overlap with the sidebar, no offset.
- [ ] Aspect window (A): Fill, Fit, Stretch, Crop and 4:3 on a 16:9 film
      and on a 4:3 one; Fill/Crop cut the picture, Stretch distorts it,
      Fit letterboxes in black.
- [ ] Next/previous file and a playlist of short clips: every video shows
      its picture (no black window after a file switch).
- [ ] Photos, GIFs and audio files: no black video window left over them;
      the welcome page after closing everything is clean.

**Features**

- [ ] Subtitles: `film.srt` (UTF-8) and `film.fa.srt` (Windows-1256, e.g.
      saved by Notepad as "ANSI" on a Persian system) next to `film.mkv`;
      Persian renders correctly; an `.ass` file keeps its styling. V
      cycles tracks; "Load subtitle file…" reopens at the same spot.
- [ ] Audio tracks: a file with two audio tracks; B and the menu switch
      them.
- [ ] Subtitle delay G/H (toast shows ms).
- [ ] Resume: play a long video to the middle, close, reopen: "Resumed at"
      toast and the same position; a file played to the end starts at 0.
- [ ] Media keys (Play/Pause, Stop, Next, Previous) with the window focused.
- [ ] Light mode: Settings -> Light mode -> Always plays a 4K file
      smoothly; in Auto a one-time notice appears when it switches.
- [ ] Hardware decoding toggle off: the next file decodes in software
      (Video Decode idle, CPU up) and still plays.
- [ ] Compatibility: Settings -> "Draw video inside the app
      (compatibility)": the current video reopens at the same spot drawn by
      the app (frosted glass over video again); turn it off: back to the
      native output at the same spot.

**General**

- [ ] Drop a folder with photos (jpg, png, webp, gif, heic, avif, svg),
      videos (mp4, mkv, webm, avi, ts, wmv, rmvb, HEVC 10-bit, AV1) and
      audio (mp3, flac, ogg, opus, m4a): every file opens; GIFs animate.
- [ ] A junk file renamed `broken.mp4` is skipped with a message, no black
      screen, no retry loop.
- [ ] Explorer multi-select -> Open with -> OnyxView (after
      `scripts\register_open_with.ps1`): ONE window with all files.
- [ ] Persian (⋯ -> فارسی): right to left, the bar's row mirrored,
      "Ctrl+O" intact, Persian digits in file names untouched.
- [ ] A folder with 2,000+ photos: the sidebar scrolls smoothly.
- [ ] Windows in **light** app mode: the bar's icons still show on dark
      glass.
- [ ] Narrow window: no scrollbar; controls move into ⋯ and work from there.
- [ ] `ONYXVIEW_RENDERER=wgpu` (or a PC without OpenGL): the app starts and
      video plays.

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

## Status (2026-12-02, branch `rust/port`, draft PR #4)

| # | Item | Status |
|---|------|--------|
| 1 | Toolbar buttons not blank on a dark/light Windows theme | done: dark theme pinned (unit test + smoke `dark_theme`), every icon renders light (unit test) |
| 2 | Liquid-glass look, no per-frame allocations | done: frost redone into one reused texture (1/s while a video plays, 0.15 s otherwise); video frames go into the existing GPU texture with `set_partial` (one memcpy per frame) |
| 11 | Video stutter / low fps | done: video moved to libVLC's native output (item 13); CI gates libVLC's clock and displayed/lost pictures inside the running app on OpenGL and on the wgpu fallback (1080p24: 23.4-23.5/24 fps, 0 lost, clock 0.98-0.99x); egui's own fps is report-only, so WARP's intermittent 4-5 UI fps no longer affects the film |
| 13 | Native video output (as the Python app's `set_hwnd`) | done: libVLC's Direct3D output in a child window placed from `aspect.rs`, input-transparent, egui layers cut out with a window region, D3D11VA zero-copy, hidden for photos/audio/welcome; `vmem` kept as "Draw video inside the app (compatibility)" / `ONYXVIEW_VIDEO_OUT=vmem`; CI: self-test 1080p24 23.4/24 fps and 2160p30 29.9/30 fps, 0 lost; GUI screen capture 87 % lit with the bar over the video. **Needs the manual Windows test** (checklist above) on real GPUs and DPI setups |
| 12 | One glass bottom bar, UI polish | done: top toolbar removed, no scrollbar (controls move into ⋯), Persian mirrored, frameless glass buttons, tabular-digit timecode; CI uploads GUI screenshots (`OnyxView-ci-screenshots`) |
| 3 | Subtitles: sidecars, track choice, Windows-1256 + UTF-8, RTL | done: attached once playing with a video track, retried until libVLC accepts them (CI `clip-sub.ts` green); 1256 when ANY sidecar needs it; UNC paths |
| 4 | Audio track selection | done (menu + B) |
| 5 | Resume across restarts | done: saved by eframe on close (`save` runs before `on_exit`) and every 30 s |
| 6 | Media keys | done while the window has focus |
| 7 | Hardware decoding + software retry | done: `any` (D3D11VA) with the native output, DXVA2 with the compatibility path; one software retry (app and self-test) |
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
and the wgpu fallback restarts the app in a fresh process. That made
OpenGL smooth on CI, but the CPU copy per frame remained and still
stuttered on a weak 1366x768 laptop, and the wgpu fallback on CI's WARP
stayed intermittently at 4-5 UI fps. The final fix is the Python app's
approach: libVLC draws the video itself into a child window (native
output, D3D11VA zero-copy), and the app only draws the controls.

Other fixes from the review: launch paths as `OsString`/`PathBuf`
(non-Unicode names), `VLC_PLUGIN_PATH` set before any thread, per-user
pipe name from a hash of the full user name, icons in `rust/assets`, vmem
buffer/dims under one lock, narrow-window toolbar, `.rm/.rmvb` in Open with.
