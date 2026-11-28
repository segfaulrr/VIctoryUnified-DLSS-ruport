@echo off
rem Packs the last run's logs and a PC summary into a zip on the Desktop, to send. See docs/merge-rtx5070-ru.md.
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0scripts\Send-Logs.ps1" %*
set "run_result=%errorlevel%"
if not "%run_result%"=="0" pause
exit /b %run_result%
