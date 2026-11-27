# OnyxView / اونیکس‌ویو

A minimal, dark **liquid-glass** media viewer for Windows — one playlist for
everything in a folder. Select many files at once in Explorer (photos + voice
notes + GIF + video), open them with OnyxView, and walk through them all with
Next / Previous. No "can't open this file, open them one by one" error, ever.

یک ویوئر مدیای مینیمال با تم تیرهٔ شیشه‌ای برای ویندوز — یک لیست پخش برای
همه‌چیز داخل یک پوشه. چند فایل را با هم در اکسپلورر انتخاب کنید (عکس + ویس +
گیف + ویدیو)، با OnyxView بازشان کنید و با بعدی / قبلی بین همه‌شان جابه‌جا
شوید. دیگر ارور «نمی‌توانم بازش کنم، تک‌تک باز کن» نیست.

## What it does / چه کار می‌کند

- **Multi-select / folder open:** Explorer → select many files → right-click
  → Open With → OnyxView. Or open a whole folder from inside the app. One
  playlist is built from all of them, natural-sorted (file2 before file10).
- **Mixed playlist:** images, GIFs, video and audio live in the same list;
  Next/Prev walks through all of them. With loop OFF, auto-playback that
  reaches the end of the list STAYS on the last file (manual Next/Prev still
  wrap; loop ON replays the same file).
- **Never a blocking error:** unsupported files in the selection are skipped
  (the count appears in a toast); a corrupt file shows a friendly toast and
  auto-advances — the app never crashes on a bad file.
- **Single instance:** opening more files while OnyxView runs forwards them
  to the running window instead of opening a second one.
- **Controls:** prev / play-pause / next, seek slider + time, volume + mute,
  speed 0.25×–4× (persisted and restored at launch), loop, fullscreen,
  playlist sidebar (click to jump), drag & drop (appends, deduped). The
  language choice (فارسی/English) persists across launches — first launch is
  English. The control pill slides away after 3 s of mouse idle over any
  loaded media and slides back on any input. All icons are Lucide
  (lucide-static v1.73.0, ISC licence) from `onyxview/icons/`.
- **Layout:** the media fills the window (capped at 90% of the screen), the
  pill floats over the bottom of the media, messages appear as a floating
  glass toast — no separate strips.
- **Photo zoom:** wheel over a photo zooms, drag pans it; zooming KEEPS the
  point you were looking at instead of re-centering. Wheel over a video
  changes the volume instead. Zoom resets on the next file.
- **Aspect-ratio control (2026-11-25):** right-click ratio menu for videos —
  Auto / fit / fill / 16:9 / 4:3 / 21:9, remembered per file or globally.
- **Dark liquid-glass theme:** translucent surfaces, hairline borders, one
  accent. The pill/toast/chips tint the media through them; video surfaces
  stay pure black.

## Video engine / موتور ویدیو

**libVLC is the default video engine** (python-vlc, `set_hwnd`): libVLC
renders on its own thread, so Qt's GUI thread is never blocked by video
painting. Measured on the target machine (Intel HD 3000, 2015 driver): both
Qt Multimedia backends block the GUI thread 400–600 ms at a time on 1080p
H.264, and frames arrive in bursts every ~450 ms. libVLC bypasses Qt's video
paint entirely. If python-vlc is missing (or a file errors in libVLC),
playback falls back to Qt Multimedia. `ONYXVIEW_VIDEO_ENGINE=qt` forces the
old engine for A/B testing.

## Build / ساخت

```bat
build.bat
```

creates `.venv`, installs `requirements.txt` and runs PyInstaller
(`OnyxView.spec`, one-folder build). The app lands at
`dist\OnyxView\OnyxView.exe`. For a fast rebuild after small code changes,
use `build-fast.bat`. `run.bat` runs from source without building.
See `docs/BUILD.md` for size-slimming notes.

To register OnyxView in Explorer's "Open With" menu:

```bat
powershell -ExecutionPolicy Bypass -File scripts\register_open_with.ps1
```

## Tests / تست‌ها

```bat
.venv\Scripts\python.exe -m unittest discover -s tests
python tests\smoke_with_qt_stub.py
```

119 unit/regression tests plus a Qt-stub smoke run cover the playlist
logic, i18n parity, click detection, logging, fit-size math, the big-image
decode limit, GIF lazy playback, zoom-pan preservation, language/speed
persistence and end-of-list behavior. Tests never touch real user prefs
(the `ONYXVIEW_SETTINGS_INI` hook redirects QSettings to a temp INI).

## Environment hooks / متغیرهای محیطی (developer)

| Variable | Effect |
|---|---|
| `ONYXVIEW_VIDEO_ENGINE=qt` | force the Qt Multimedia engine (default libVLC) |
| `ONYXVIEW_MEDIA_BACKEND` | override `QT_MEDIA_BACKEND` before Qt loads |
| `ONYXVIEW_LOG=debug` | verbose file logging |
| `ONYXVIEW_FRAME_LOG` / `ONYXVIEW_HEARTBEAT_LOG` | diagnostic CSV logs |
| `ONYXVIEW_SETTINGS_INI` | redirect QSettings to a temp INI (test isolation) |

## Licence / لیسانس

MIT — see `LICENSE`. Icons: Lucide (ISC). libVLC is not bundled; without
it the app falls back to Qt Multimedia.
