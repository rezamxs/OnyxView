# Building OnyxView

`build.bat` (one click): creates `.venv`, installs `requirements.txt`,
runs PyInstaller with `OnyxView.spec` and leaves the app at
`dist\OnyxView\OnyxView.exe`. `build-fast.bat` skips the pip step and the
`--clean` so PyInstaller reuses its cache. `run.bat` runs from source with
no build at all.

## Build size

PySide6 modules OnyxView really imports: QtCore, QtGui, QtWidgets,
QtNetwork (local single-instance socket only), QtSvg, and QtMultimedia +
QtMultimediaWidgets (audio files and the fallback video engine).

`OnyxView.spec` trims what the PyInstaller hooks collect but the app never
uses (measured on CI, PySide6 6.12 / Python 3.11):

| | Unpacked | Zip |
|---|---|---|
| Before trimming | 198.3 MB (300 files) | 79.5 MB |
| After trimming | 120.8 MB (144 files) | 48.2 MB |

Dropped: Qt Quick / QML / OpenGL / virtual keyboard (only pulled in by the
virtual-keyboard input plugin), `opengl32sw.dll`, Qt translations, Qt PDF
and the icns/tga/wbmp/pdf image plugins, the direct2d/minimal platform
plugins, TUIO/network-information/TLS plugins, Qt's own OpenSSL DLLs,
Python's `ssl`/`_hashlib`, and `pillow-avif-plugin` (Pillow >= 11.2 reads
AVIF itself). Each removal was checked against the PE import tables of
the built DLLs. Every CI run (and the release workflow) starts the built
exe with `ONYXVIEW_SELFTEST` (see `onyxview/selftest.py`), which fails the
build if any supported image format, the SVG icons, HEIF/AVIF or the Qt
Multimedia backend stopped working. The CI log and job summary print the
unpacked and zip size plus the largest files.

Notes:

1. Ship the **one-folder** build (zip the `dist\OnyxView` folder). A
   one-file exe unpacks everything to a temp folder on EVERY launch.
2. UPX stays off: it trips antivirus heuristics and slows loading of the
   big Qt DLLs.
3. The biggest remaining files are `libx265` (needed by libheif, which
   pillow-heif uses for HEIC) and Qt Multimedia's FFmpeg DLLs (audio
   formats such as opus/ogg/amr that Windows Media Foundation can't play).
   Building in a venv without pillow-heif saves ~27 MB unpacked but loses HEIC.
4. libVLC is NOT bundled. Either require VLC on the user's PC, or ship
   `libvlc.dll`, `libvlccore.dll` and a trimmed `plugins` folder (LGPL)
   next to the exe. Without libVLC the app falls back to Qt Multimedia
   (no ratio menu).

## Release (one file, built by CI)

> Since the Rust port, `release.yml` builds the **Rust** app (it reuses
> `rust.yml`), see [RUST-PORT.md](RUST-PORT.md). The steps below still hold
> for the tag; the Python build is checked by `ci.yml` only.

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
(the CI build is ~121 MB unpacked, ~48 MB zipped).
Never commit build output (`dist/`, `build/`, archives) to the repo —
`.gitignore` blocks it.

To rebuild an existing tag after the workflow is on `main`: Actions →
Release → Run workflow → enter the tag.
