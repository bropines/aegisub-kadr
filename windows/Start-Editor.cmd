@echo off
set "KADR_BRIDGE=%LOCALAPPDATA%\Kadr\bridge"
if not exist "%KADR_BRIDGE%" mkdir "%KADR_BRIDGE%"
start "" "%~dp0Aegisub\aegisub.exe" %*
