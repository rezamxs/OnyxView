@echo off
REM Run UniViewer straight from source — NO build, NO waiting.
REM Use this while testing changes: edit a .py file, close the app,
REM double-click run.bat again and the change is live immediately.
REM
REM First time only: run build.bat once (it creates .venv). After that,
REM run.bat is all you need for testing. You only need build.bat again
REM when you want a fresh exe (for Open With in Explorer, or to share it).
setlocal
cd /d %~dp0
if not exist .venv\Scripts\python.exe (
    echo No .venv yet — run build.bat once first, then use run.bat.
    pause
    exit /b 1
)
.venv\Scripts\python.exe run.py %*
