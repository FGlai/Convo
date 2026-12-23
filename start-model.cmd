@echo off
setlocal
python "%~dp0examples\mock_model.py" %*
if errorlevel 1 (
  echo The local model example requires Python 3.10 or newer.
  pause
  exit /b 1
)
