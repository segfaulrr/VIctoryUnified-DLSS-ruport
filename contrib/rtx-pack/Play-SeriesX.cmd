@echo off
rem Series X, 2560x1440, DLSS Quality (sharper, a bit slower). See docs/merge-rtx5070-ru.md.
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0scripts\Play.ps1" -SeriesX %*
set "run_result=%errorlevel%"
if not "%run_result%"=="0" pause
exit /b %run_result%
