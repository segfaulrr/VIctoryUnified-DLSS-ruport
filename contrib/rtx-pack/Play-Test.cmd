@echo off
rem For testers: Series S, DLSS Quality, with the memory log. Play 5+ minutes in the world, then run Send-Logs.cmd.
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0scripts\Play.ps1" -MemoryLog %*
set "run_result=%errorlevel%"
if not "%run_result%"=="0" pause
exit /b %run_result%
