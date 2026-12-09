@echo off
setlocal enabledelayedexpansion
cd /d "%~dp0"
title scribble studio

echo.
echo   scribble studio
echo   ---------------
echo.

if not exist "models" mkdir "models"

set "WHISPER="
for /f "delims=" %%f in ('dir /b /a-d "models\*.bin" 2^>nul ^| findstr /i /v "silero"') do if not defined WHISPER set "WHISPER=%%f"

if not defined WHISPER (
  echo   First run: downloading the Whisper model ^(about 1.6 GB, one time only^).
  echo   You can leave this window open and wait; it only happens once.
  echo.
  "model-downloader.exe" --name large-v3-turbo --dir models
  if errorlevel 1 goto :failed
  echo.
)

set "VAD="
for /f "delims=" %%f in ('dir /b /a-d "models\*.bin" 2^>nul ^| findstr /i "silero"') do if not defined VAD set "VAD=%%f"

if not defined VAD (
  echo   Downloading the speech detector ^(about 1 MB^)...
  "model-downloader.exe" --name silero-v6.2.0 --dir models
  if errorlevel 1 goto :failed
  echo.
)

echo   Starting. Your browser will open in a moment.
echo   Keep this window open while you work; close it to stop the server.
echo.

"scribble-server.exe" %*
if errorlevel 1 goto :failed
exit /b 0

:failed
echo.
echo   Something went wrong. Check your internet connection and try again.
echo   If it keeps failing, the details are in the messages above.
echo.
pause
exit /b 1
