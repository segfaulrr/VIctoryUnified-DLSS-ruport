@echo off
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0scripts\Play.ps1" -MemoryStack %*
set "run_result=%errorlevel%"
if not "%run_result%"=="0" pause
exit /b %run_result%
