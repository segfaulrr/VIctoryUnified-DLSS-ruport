@echo off
call "%~dp0..\..\Get-NVIDIA-DLSS.cmd" %*
exit /b %errorlevel%
