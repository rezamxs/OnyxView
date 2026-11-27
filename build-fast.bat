@echo off
REM Fast rebuild after a small code fix: skips the pip install step
REM (deps are already in .venv) and skips --clean, so PyInstaller reuses
REM its cache. If the result behaves oddly, run build.bat once instead.
setlocal
cd /d %~dp0
if not exist .venv\Scripts\python.exe (
    echo No .venv yet — run build.bat once first.
    pause
    exit /b 1
)
call .venv\Scripts\activate.bat
python -m PyInstaller --noconfirm --distpath dist --workpath build UniViewer.spec
if errorlevel 1 (
    echo.
    echo BUILD FAILED - see the error above. Run build.bat for a clean build.
    pause
    exit /b 1
)
echo.
if exist dist\UniViewer\UniViewer.exe (
    echo Done. The app is at: dist\UniViewer\UniViewer.exe
) else (
    echo BUILD FINISHED BUT NO EXE FOUND at dist\UniViewer\UniViewer.exe
)
pause
