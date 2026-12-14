@echo off
setlocal
cd /d "%~dp0"
if not exist "target\vespero-local.exe" (
    powershell.exe -NoProfile -File "localproxy\build.ps1"
    if errorlevel 1 exit /b 1
)
"target\vespero-local.exe" %*
