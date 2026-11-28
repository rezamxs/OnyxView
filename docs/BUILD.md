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

## Release (one file, built by CI)

Releases are built by `.github/workflows/release.yml`, not by hand:

1. Make sure CI (`.github/workflows/ci.yml`) is green on `main` — it runs
   the unit tests, the Qt-stub smoke run and a PyInstaller build on
   Windows.
2. Tag and push: `git tag v1.0.1 && git push origin v1.0.1`.
3. The workflow builds the app and attaches **one** file,
   `OnyxView-<version>-win64.zip`, to the GitHub Release for that tag
   (it creates the release if it does not exist yet). The zip holds the
   portable `OnyxView` folder plus `scripts\register_open_with.ps1`.

Do **not** split the build into `.partNN.rar` / `.001` volumes: a GitHub
release asset may be up to 2 GB, and the zipped app is under 100 MB
(the CI build is ~200 MB unpacked, ~83 MB zipped).
Never commit build output (`dist/`, `build/`, archives) to the repo —
`.gitignore` blocks it.

To rebuild an existing tag after the workflow is on `main`: Actions →
Release → Run workflow → enter the tag.
