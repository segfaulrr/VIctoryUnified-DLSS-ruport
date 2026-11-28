@echo off
rem Translates all shaders once (about 2 minutes); run again after the first game to build every pipeline ahead.
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0scripts\Prepare-Shaders.ps1" %*
set "run_result=%errorlevel%"
if not "%run_result%"=="0" pause
exit /b %run_result%
