@echo off
rem Series S, DLSS Quality (fastest). See docs/merge-rtx5070-ru.md.
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0scripts\Play.ps1" %*
set "run_result=%errorlevel%"
if not "%run_result%"=="0" pause
exit /b %run_result%
