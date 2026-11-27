@echo off
REM Build UniViewer.exe on Windows (double-click this file).
REM Needs Python 3.11+ on PATH.
REM Run from the PROJECT ROOT (this file's folder). The exe lands in
REM dist\UniViewer\UniViewer.exe in this same folder.
setlocal
cd /d %~dp0
if not exist .venv (
    echo Creating virtual environment...
    py -3.11 -m venv .venv
    if errorlevel 1 python -m venv .venv
)
call .venv\Scripts\activate.bat
python -m pip install --upgrade pip
python -m pip install -r requirements.txt
python -m PyInstaller --noconfirm --clean --distpath dist --workpath build UniViewer.spec
if errorlevel 1 (
    echo.
    echo BUILD FAILED - see the error above. Do NOT look for the exe yet.
    echo If dist is empty, the build did not finish. Copy the red error
    echo text and send it to the maintainer to fix.
    pause
    exit /b 1
)
echo.
if exist dist\UniViewer\UniViewer.exe (
    echo Done. The app is at: dist\UniViewer\UniViewer.exe
) else (
    echo BUILD FINISHED BUT NO EXE FOUND at dist\UniViewer\UniViewer.exe
    echo Check the log above for the real error.
)
echo (Optional) run scripts\register_open_with.ps1 to add Open With entries.
pause
