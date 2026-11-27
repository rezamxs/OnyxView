# Building OnyxView

`build.bat` (one click): creates `.venv`, installs `requirements.txt`,
runs PyInstaller with `OnyxView.spec` and leaves the app at
`dist\OnyxView\OnyxView.exe`. `build-fast.bat` skips the pip step and the
`--clean` so PyInstaller reuses its cache. `run.bat` runs from source with
no build at all.

## Making the build smaller / smaller exe notes

PySide6 modules OnyxView really imports: QtCore, QtGui, QtWidgets,
QtNetwork, QtSvg, and QtMultimedia + QtMultimediaWidgets (audio files and
the fallback video engine).

1. Ship the **one-folder** build (zip the `dist\OnyxView` folder). A
   one-file exe unpacks ~100+ MB to a temp folder on EVERY launch —
   seconds of start-up time for no benefit.
2. Icons are read from `<bundle>/onyxview/icons`; the spec already adds
   them as data (`onyxview/icons;onyxview/icons`).
3. Qt modules the app never imports can be excluded, e.g.
   `--exclude-module PySide6.QtQml --exclude-module PySide6.QtQuick`
   `--exclude-module PySide6.QtWebEngineCore --exclude-module PySide6.QtPdf`
   (add them to `excludes` in `OnyxView.spec` and re-test).
4. After a build you can delete (then re-test) `opengl32sw.dll` (~20 MB
   software OpenGL), `Qt6Pdf.dll` and the `translations` folder.
5. HEIC/AVIF support (pillow-heif / pillow-avif-plugin) pulls in libheif
   and codec DLLs — the app degrades gracefully without them: build in a
   venv without those two packages for a smaller installer.
6. libVLC is NOT bundled by PyInstaller. Either require VLC on the user's
   PC, or ship `libvlc.dll`, `libvlccore.dll` and a trimmed `plugins`
   folder (LGPL) next to the exe. Without libVLC the app falls back to
   Qt Multimedia (no ratio menu).

## Release checklist

1. `python -m unittest discover -s tests` — must be green.
2. `python tests\smoke_with_qt_stub.py` — must be green.
3. `build.bat` → launch `dist\OnyxView\OnyxView.exe` once by hand.
4. Zip `dist\OnyxView` as `OnyxView-<version>-win64.zip`.
