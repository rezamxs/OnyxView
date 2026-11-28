# OnyxView / اونیکس‌ویو

[![CI](https://github.com/rezamxs/OnyxView/actions/workflows/ci.yml/badge.svg)](https://github.com/rezamxs/OnyxView/actions/workflows/ci.yml)

A minimal, dark **liquid-glass** media viewer for Windows — one playlist for
everything in a folder. Select many files at once in Explorer (photos, voice
notes, GIFs, videos), open them with OnyxView, and walk through all of them
with Next / Previous instead of opening them one by one.

<div dir="rtl">

یک نمایشگر مدیای مینیمال با تم تیرهٔ شیشه‌ای برای ویندوز — یک لیست پخش برای
همه‌چیزِ داخل یک پوشه. چند فایل را با هم در اکسپلورر انتخاب کنید (عکس، ویس،
گیف، ویدیو)، با OnyxView بازشان کنید و با «بعدی / قبلی» بین همه‌شان جابه‌جا
شوید؛ دیگر لازم نیست تک‌تک بازشان کنید.

</div>

## Download & install / دانلود و نصب

1. Open the [Releases page](https://github.com/rezamxs/OnyxView/releases)
   and download **`OnyxView-<version>-win64.zip`** (one file).
2. Extract it anywhere, open the `OnyxView` folder and run `OnyxView.exe`.
   It is portable — there is no installer.
3. Optional — add OnyxView to Explorer's **Open with** menu (per user, no
   admin rights). In the extracted `OnyxView` folder run:

   ```bat
   powershell -ExecutionPolicy Bypass -File scripts\register_open_with.ps1
   ```

   Undo it with the same command plus `-Unregister`.

Requirements: Windows 10 or 11, 64-bit. For the best video playback install
[VLC](https://www.videolan.org/vlc/) (64-bit); without it OnyxView falls back
to Qt Multimedia.

> The `v1.0.0` release was uploaded by hand as five `.partNN.rar` volumes.
> New releases are built by CI as a single zip (see `docs/BUILD.md`).

<div dir="rtl">

۱. از [صفحهٔ Releases](https://github.com/rezamxs/OnyxView/releases) فقط
فایل **`OnyxView-<version>-win64.zip`** را دانلود کنید.
۲. آن را از حالت فشرده خارج کنید و `OnyxView.exe` را داخل پوشهٔ `OnyxView`
اجرا کنید؛ نسخهٔ پرتابل است و نصب لازم ندارد.
۳. (اختیاری) برای اضافه شدن به منوی **Open with** اکسپلورر، دستور بالا را
داخل همان پوشه اجرا کنید.

نیازمندی‌ها: ویندوز ۱۰ یا ۱۱، ۶۴بیتی. برای پخش روان‌تر ویدیو، VLC (۶۴بیتی)
را نصب کنید؛ بدون آن، پخش ویدیو با موتور جایگزین Qt انجام می‌شود.

</div>

## What it does / چه کار می‌کند

- **Multi-select / folder open:** Explorer → select files → right-click →
  Open with → OnyxView, or open a whole folder from inside the app. One
  playlist is built from all of them, natural-sorted (`file2` before
  `file10`). Opening a single file loads its whole folder and starts at that
  file.
- **Mixed playlist:** images, GIFs, video and audio share one list. With
  loop off, auto-play stops on the last file; manual Next/Prev wraps around;
  loop on replays the current file.
- **No blocking errors:** unsupported files are skipped (the count appears in
  a toast); a corrupt file shows a toast and the viewer moves on.
- **Single instance:** opening more files while OnyxView runs sends them to
  the running window instead of opening a second one.
- **Controls:** previous / play-pause / next, seek bar and time, volume and
  mute, speed 0.25×–4× (remembered), loop, fullscreen, playlist sidebar,
  drag & drop (appends, no duplicates), English / فارسی (remembered). The
  control bar hides after 3 s without mouse movement and returns on any
  input.
- **Photo zoom:** mouse wheel zooms around the cursor, drag pans; zoom resets
  on the next file. Over a video the wheel changes the volume.
- **Aspect ratio (videos):** right-click menu — Auto, fit, fill, 16:9, 4:3,
  21:9 or a custom ratio, per file or kept for the next videos.
- **Formats:** video `mp4 mkv avi mov webm wmv flv m4v mpg mpeg ts m2ts 3gp
  ogv`; audio `mp3 wav flac aac m4a ogg oga opus wma amr aiff`; images `jpg
  jpeg png bmp tif tiff ico svg webp avif heic heif`; animated `gif apng`.

<div dir="rtl">

- **انتخاب چندتایی یا باز کردن پوشه:** همهٔ فایل‌ها در یک لیست پخش با ترتیب طبیعی.
- **لیست پخش ترکیبی:** عکس، گیف، ویدیو و صدا در یک لیست.
- **بدون پیغام خطای مزاحم:** فایل‌های پشتیبانی‌نشده رد می‌شوند و فایل خراب فقط یک پیام کوتاه نشان می‌دهد.
- **فقط یک پنجره:** فایل‌های جدید به همان پنجرهٔ باز فرستاده می‌شوند.
- **زوم عکس، تنظیم نسبت تصویر ویدیو، سرعت پخش، تکرار، تمام‌صفحه و رابط دوزبانه.**

</div>

## Video engine / موتور ویدیو

libVLC (via `python-vlc`) is the default video engine: it renders on its own
thread, so the window stays responsive on old GPUs where Qt Multimedia
stuttered. If libVLC is missing, or fails on a file, playback falls back to
Qt Multimedia. `ONYXVIEW_VIDEO_ENGINE=qt` forces the Qt engine.

## Build from source / ساخت از سورس

Needs Python 3.11+ on Windows.

```bat
build.bat
```

creates `.venv`, installs `requirements.txt` and runs PyInstaller
(`OnyxView.spec`, one-folder build). The app lands in
`dist\OnyxView\OnyxView.exe`. `build-fast.bat` rebuilds faster after small
changes; `run.bat` runs from source without building. See
[`docs/BUILD.md`](docs/BUILD.md) for release steps and size notes.

## Tests / تست‌ها

```bat
.venv\Scripts\python.exe -m unittest discover -s tests
.venv\Scripts\python.exe tests\smoke_with_qt_stub.py
```

Unit/regression tests plus a Qt-stub smoke run cover playlist logic, i18n
parity, click detection, logging, fit-size math, GIF playback, zoom/pan,
settings persistence and end-of-list behaviour. Tests never touch your real
settings (`ONYXVIEW_SETTINGS_INI` redirects them to a temp INI). CI runs them
on Windows for every pull request.

## Environment variables (developer) / متغیرهای محیطی

| Variable | Effect |
|---|---|
| `ONYXVIEW_VIDEO_ENGINE=qt` | force the Qt Multimedia engine (default libVLC) |
| `ONYXVIEW_MEDIA_BACKEND` | override `QT_MEDIA_BACKEND` before Qt loads (`windows` or `ffmpeg`) |
| `ONYXVIEW_LOG=debug` | verbose logging to `%LOCALAPPDATA%\OnyxView\onyxview.log` |
| `ONYXVIEW_FRAME_LOG` / `ONYXVIEW_HEARTBEAT_LOG` | diagnostic CSV logs |
| `ONYXVIEW_SETTINGS_INI` | redirect settings to an INI file (test isolation) |

## Licence / مجوز

MIT — see [`LICENSE`](LICENSE). Icons: [Lucide](https://lucide.dev) (ISC).
libVLC is not bundled.
