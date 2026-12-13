@echo off
setlocal
set "profile=%APPDATA%\Aegisub"
if not "%~1"=="" set "profile=%~f1"
if not exist "%profile%\" (
  echo Aegisub profile not found. Pass your profile folder as argument.
  pause
  exit /b 1
)
set "dest=%profile%\automation\autoload"
if not exist "%dest%\" mkdir "%dest%" || exit /b 1
if exist "%dest%\kadr.lua" (
  copy /-y "%dest%\kadr.lua" "%dest%\kadr.lua.%RANDOM%.bak" || exit /b 1
)
copy /y "%~dp0Automation\kadr.lua" "%dest%\kadr.lua" || exit /b 1
echo Installed. Restart Aegisub to load the Kadr macros.
pause
