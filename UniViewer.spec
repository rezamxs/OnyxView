# -*- mode: python ; coding: utf-8 -*-
"""PyInstaller one-folder build for UniViewer (Windows).

Run from the PROJECT ROOT (where build.bat lives):
    python -m PyInstaller --noconfirm --clean UniViewer.spec
Output: dist/UniViewer/UniViewer.exe  (in the project root)

NOTE: this spec MUST live in the project root, next to run.py.
An earlier version lived in univiewer/Univiewer.spec — PyInstaller then
resolved "run.py" relative to that folder (where it does not exist) and
created an empty dist/ folder there instead of building anything.
No bundled fonts are needed — the app uses system fonts.
"""
a = Analysis(
    ["run.py"],
    pathex=["."],
    binaries=[],
    datas=[
        ("univiewer/icons", "univiewer/icons"),
        ("univiewer/icon.png", "univiewer"),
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
        "pillow_avif",
    ],
    hookspath=[],
    hooksconfig={},
    runtime_hooks=[],
    excludes=[],
    noarchive=False,
)
pyz = PYZ(a.pure, a.zipped_data)

exe = EXE(
    pyz,
    a.scripts,
    [],
    exclude_binaries=True,
    name="UniViewer",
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
    icon="univiewer/icon.ico",
)
coll = COLLECT(
    exe,
    a.binaries,
    a.datas,
    strip=False,
    upx=False,
    upx_exclude=[],
    name="UniViewer",
)
