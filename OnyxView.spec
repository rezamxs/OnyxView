# -*- mode: python ; coding: utf-8 -*-
"""PyInstaller one-folder build for OnyxView (Windows).

Run from the PROJECT ROOT (where build.bat lives):
    python -m PyInstaller --noconfirm --clean OnyxView.spec
Output: dist/OnyxView/OnyxView.exe  (in the project root)

NOTE: this spec MUST live in the project root, next to run.py.
An earlier version lived inside the package folder — PyInstaller then
resolved "run.py" relative to that folder (where it does not exist) and
created an empty dist/ folder there instead of building anything.
No bundled fonts are needed — the app uses system fonts.
"""
# --- size: what the app does NOT need -------------------------------------
# Measured on CI (PySide6 6.12, Python 3.11): the untrimmed build was
# ~198 MB unpacked / ~80 MB zipped. Everything below was checked with the
# PE import tables of the built DLLs and is verified on every CI run by the
# frozen-app self-test (onyxview/selftest.py).
#
# Python modules never imported by the app.
EXCLUDES = [
    # Qt modules the app does not import (only QtCore/Gui/Widgets/Network/
    # Svg/Multimedia/MultimediaWidgets are used).
    "PySide6.QtQml", "PySide6.QtQuick", "PySide6.QtQuickWidgets",
    "PySide6.QtQuickControls2", "PySide6.QtOpenGL", "PySide6.QtOpenGLWidgets",
    "PySide6.QtPdf", "PySide6.QtPdfWidgets", "PySide6.QtWebEngineCore",
    "PySide6.QtWebEngineWidgets", "PySide6.QtWebEngineQuick",
    "PySide6.QtWebChannel", "PySide6.QtWebSockets", "PySide6.Qt3DCore",
    "PySide6.Qt3DRender", "PySide6.Qt3DExtras", "PySide6.QtCharts",
    "PySide6.QtDataVisualization", "PySide6.QtGraphs", "PySide6.QtBluetooth",
    "PySide6.QtPositioning", "PySide6.QtLocation", "PySide6.QtSql",
    "PySide6.QtTest", "PySide6.QtDesigner", "PySide6.QtHelp",
    "PySide6.QtVirtualKeyboard", "PySide6.QtSerialPort",
    "PySide6.QtRemoteObjects", "PySide6.QtScxml", "PySide6.QtSensors",
    "PySide6.QtTextToSpeech", "PySide6.QtSpatialAudio", "PySide6.QtXml",
    "PySide6.QtUiTools", "PySide6.QtConcurrent", "PySide6.QtPrintSupport",
    # AVIF is read by Pillow itself (>= 11.2); the separate plugin
    # duplicated it (15 MB).
    "pillow_avif",
    # No TLS / HTTPS anywhere (QtNetwork is only the local single-instance
    # socket): drops _ssl, _hashlib and Python's OpenSSL DLLs (~6 MB).
    # hashlib keeps working through its built-in md5/sha fallbacks.
    "ssl", "_ssl", "_hashlib",
    # Tools that are never used at run time.
    "tkinter", "unittest", "pydoc", "doctest",
]

# Files the PySide6 hooks collect anyway (plugins + the DLLs only those
# plugins need). Paths are relative to _internal, lower-case, "/".
DROP_FILES = {
    # Software OpenGL fallback (Mesa): nothing here renders with OpenGL.
    "pyside6/opengl32sw.dll",
    # Qt Quick / QML / OpenGL / virtual keyboard: pulled in only by the
    # virtual-keyboard input-context plugin dropped below.
    "pyside6/qt6quick.dll", "pyside6/qt6qml.dll", "pyside6/qt6qmlmodels.dll",
    "pyside6/qt6qmlmeta.dll", "pyside6/qt6qmlworkerscript.dll",
    "pyside6/qt6virtualkeyboard.dll", "pyside6/qt6opengl.dll",
    # PDF rendering: only used by the qpdf image plugin (PDF is not a
    # supported format).
    "pyside6/qt6pdf.dll",
    # Image plugins for formats OnyxView does not open (icns, tga, wbmp,
    # pdf). Kept: gif ico jpeg svg tiff webp (png/bmp are built in).
    "pyside6/plugins/imageformats/qpdf.dll",
    "pyside6/plugins/imageformats/qicns.dll",
    "pyside6/plugins/imageformats/qtga.dll",
    "pyside6/plugins/imageformats/qwbmp.dll",
    # Platform plugins: qwindows is the real one; qoffscreen (0.1 MB) is
    # kept for headless runs. direct2d / minimal are never used.
    "pyside6/plugins/platforms/qdirect2d.dll",
    "pyside6/plugins/platforms/qminimal.dll",
    # Qt's own OpenSSL, only loaded by the TLS plugins dropped below.
    "libcrypto-3-x64.dll", "libssl-3-x64.dll",
}
DROP_DIRS = (
    "pyside6/translations/",                  # the app has its own EN/FA strings
    "pyside6/plugins/platforminputcontexts/", # virtual keyboard (-> Qt Quick)
    "pyside6/plugins/generic/",               # TUIO network touch input
    "pyside6/plugins/networkinformation/",    # QNetworkInformation: unused
    "pyside6/plugins/tls/",                   # no TLS
    "pillow_avif/",
)


def _keep(entry):
    dest = entry[0].replace("\\", "/").lower()
    return dest not in DROP_FILES and not dest.startswith(DROP_DIRS)


a = Analysis(
    ["run.py"],
    pathex=["."],
    binaries=[],
    datas=[
        ("onyxview/icons", "onyxview/icons"),
        ("onyxview/icon.png", "onyxview"),
    ],
    hiddenimports=[
        "PySide6.QtCore",
        "PySide6.QtGui",
        "PySide6.QtWidgets",
        "PySide6.QtMultimedia",
        "PySide6.QtMultimediaWidgets",
        "PySide6.QtNetwork",
        "PySide6.QtSvg",
        "PIL",
        "pillow_heif",
    ],
    hookspath=[],
    hooksconfig={},
    runtime_hooks=[],
    excludes=EXCLUDES,
    noarchive=False,
)
_before = len(a.binaries) + len(a.datas)
a.binaries = [e for e in a.binaries if _keep(e)]
a.datas = [e for e in a.datas if _keep(e)]
print(f"OnyxView.spec: dropped {_before - len(a.binaries) - len(a.datas)} unneeded files")
pyz = PYZ(a.pure, a.zipped_data)

exe = EXE(
    pyz,
    a.scripts,
    [],
    exclude_binaries=True,
    name="OnyxView",
    debug=False,
    bootloader_ignore_signals=False,
    strip=False,
    # UPX off: it trips some antivirus heuristics and slows loading
    # of the big Qt DLLs; the size saving is not worth it.
    upx=False,
    console=False,
    disable_windowed_traceback=False,
    argv_emulation=False,
    target_arch=None,
    codesign_identity=None,
    entitlements_file=None,
    icon="onyxview/icon.ico",
)
coll = COLLECT(
    exe,
    a.binaries,
    a.datas,
    strip=False,
    upx=False,
    upx_exclude=[],
    name="OnyxView",
)
