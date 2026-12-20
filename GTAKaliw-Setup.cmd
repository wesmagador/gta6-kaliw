@echo off
setlocal
set "SCRIPT_DIR=%~dp0"
if exist "%SCRIPT_DIR%scripts\gtakaliw-setup.ps1" (
    powershell.exe -NoProfile -ExecutionPolicy Bypass -STA -File "%SCRIPT_DIR%scripts\gtakaliw-setup.ps1"
) else if exist "%SCRIPT_DIR%gtakaliw-setup.ps1" (
    powershell.exe -NoProfile -ExecutionPolicy Bypass -STA -File "%SCRIPT_DIR%gtakaliw-setup.ps1"
) else (
    echo gtakaliw-setup.ps1 not found beside %~nx0.
    pause
    exit /b 1
)
