@echo off
setlocal
set "exe=%~dp0Convo.exe"
if not exist "%exe%" set "exe=%~dp0target\release\convo.exe"
if not exist "%exe%" set "exe=%~dp0dist\Convo.exe"
if not exist "%exe%" (
  echo Convo.exe is missing. Extract the full package or run scripts\build.ps1.
  pause
  exit /b 2
)
start "" "%exe%" %*
