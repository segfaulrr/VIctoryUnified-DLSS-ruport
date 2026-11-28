@echo off
rem Victory Launcher - double-click entry point.
rem Put this folder inside the pack, e.g. ...\VIctoryUnified-DLSS\launcher\
setlocal
set "HERE=%~dp0"
title Victory Launcher
powershell -NoProfile -ExecutionPolicy Bypass -File "%HERE%Victory-Launcher.ps1"
set "RC=%ERRORLEVEL%"
echo.
echo Launcher finished with code %RC%.
echo This window stays open so errors above stay readable. Press any key to close.
pause >nul
endlocal
