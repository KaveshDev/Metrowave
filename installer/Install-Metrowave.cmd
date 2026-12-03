@echo off
setlocal
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0install.ps1" -DesktopShortcut
if errorlevel 1 (
    echo.
    echo Installation failed.
    pause
)
