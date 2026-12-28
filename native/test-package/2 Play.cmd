@echo off
setlocal EnableExtensions DisableDelayedExpansion
cd /d "%~dp0"
title Vodka Continued, native renderer test: play
if exist "game-folder.txt" if exist "dlss.txt" goto ready
echo Start "1 Prepare.cmd" first.
goto end
:ready
set "GAME="
set "DLSS="
set /p GAME=<"game-folder.txt"
set /p DLSS=<"dlss.txt"
echo Starting the game. Keep this window open.
echo The first start can restart the game once. That is normal.
"%~dp0vodka-native.exe" play "%GAME%" %DLSS% --resolution auto
if errorlevel 1 echo The game stopped with an error.
echo.
echo The log is the newest play-....log in this folder:
echo   %LOCALAPPDATA%\VodkaContinued\Native
echo Please send it with your report. It can contain folder names of your PC.
:end
echo.
pause
