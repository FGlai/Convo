@echo off
setlocal
python "%~dp0examples\agent.py" %*
if errorlevel 1 (
  echo The Agent example requires Python 3.10 or newer.
  pause
  exit /b 1
)
