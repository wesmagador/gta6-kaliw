@echo off
setlocal EnableExtensions DisableDelayedExpansion
cd /d "%~dp0"
title Vodka Continued, native renderer test: prepare
echo VODKA CONTINUED - NATIVE RENDERER TEST
echo.
echo This is an experiment. It can crash, freeze or show a wrong picture.
echo It has its own saves, settings and shaders. Your normal Vodka stays as it is.
set "GAME="
if exist "game-folder.txt" set /p GAME=<"game-folder.txt"
if not "%~1"=="" set "GAME=%~1"
if defined GAME goto check
:ask
echo.
echo Drag your game folder into this window and press Enter.
echo It is the folder with game_scarlett_master.exe in it.
set "GAME="
set /p GAME=Game folder: 
if not defined GAME goto stop
set "GAME=%GAME:"=%"
:check
if "%GAME:~-1%"=="\" set "GAME=%GAME:~0,-1%"
if exist "%GAME%\game_scarlett_master.exe" goto found
echo.
echo There is no game_scarlett_master.exe in "%GAME%".
goto ask
:found
setlocal EnableDelayedExpansion
>"game-folder.txt" echo(!GAME!
endlocal
echo.
choice /c YN /m "Do you have an NVIDIA RTX card and want DLSS"
set "DLSS="
if errorlevel 2 goto download
set "DLSS=--nvidia"
:download
>"dlss.txt" echo(%DLSS%
echo.
echo These files are downloaded now, unless they are there already:
echo   - Direct3D 12 runtime by Microsoft, 34 MB, from www.nuget.org
if defined DLSS echo   - DLSS and Streamline by NVIDIA, 263 MB, from github.com/NVIDIA-RTX
echo They have their own license terms.
echo.
choice /c YN /m "Go on"
if errorlevel 2 goto stop
echo.
echo Building the shaders from your game files. This can take long and uses the whole processor.
echo Do not close this window.
echo.
"%~dp0vodka-native.exe" prepare "%GAME%" %DLSS% --fetch
if errorlevel 1 goto failed
echo.
echo Done. Start "2 Play.cmd" now.
goto end
:failed
echo.
echo It did not work. Please send a picture of this window.
goto end
:stop
echo Nothing was done.
:end
echo.
pause
