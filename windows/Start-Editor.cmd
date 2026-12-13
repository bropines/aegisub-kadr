@echo off
setlocal EnableExtensions DisableDelayedExpansion
set "ERRORLEVEL="
set "RC="
set "OLDCP="
for /f "tokens=2 delims=:" %%C in ('chcp') do set "OLDCP=%%C"
if defined OLDCP chcp 65001 >nul
set "KADR_LOG=%TEMP%\aegisub-kadr-start.log"
echo [aegisub-kadr] Checking the portable editor...
if not defined LOCALAPPDATA goto :noAppData
if not defined KADR_BRIDGE set "KADR_BRIDGE=%LOCALAPPDATA%\Kadr\bridge"
if not exist "%LOCALAPPDATA%\Kadr\" mkdir "%LOCALAPPDATA%\Kadr" 2>nul
if exist "%LOCALAPPDATA%\Kadr\" set "KADR_LOG=%LOCALAPPDATA%\Kadr\start-editor.log"
>"%KADR_LOG%" echo [%DATE% %TIME%] aegisub-kadr
if errorlevel 1 goto :logError
echo Log: "%KADR_LOG%"
>>"%KADR_LOG%" echo Folder: "%~dp0"
>>"%KADR_LOG%" echo Bridge: "%KADR_BRIDGE%"
ver >>"%KADR_LOG%"
if not exist "%~dp0Aegisub\aegisub.exe" goto :missingEditor
pushd "%~dp0Aegisub" || goto :badFolder
if not exist "config.json" goto :missingConfig
set "MISSING="
for %%F in (
  ffms2.dll lua51.dll libass-9.dll libboost_filesystem-mt.dll
  libboost_locale-mt.dll libboost_thread-mt.dll libbrotlicommon.dll
  libbrotlidec.dll libbz2-1.dll libdeflate.dll libexpat-1.dll libfontconfig-1.dll
  libfreetype-6.dll libfribidi-0.dll libgcc_s_seh-1.dll libglib-2.0-0.dll
  libgraphite2.dll libharfbuzz-0.dll libiconv-2.dll libicudt76.dll libicuin76.dll
  libicuuc76.dll libintl-8.dll libjbig-0.dll libjpeg-8.dll libLerc.dll liblzma-5.dll
  libpcre2-16-0.dll libpcre2-8-0.dll libpng16-16.dll libsharpyuv-0.dll
  libstdc++-6.dll libtiff-6.dll libunibreak-7.dll libwebp-7.dll libwinpthread-1.dll
  libz-1.dll libzstd.dll wxbase32u_gcc_custom.dll wxbase32u_xml_gcc_custom.dll
  wxmsw32u_core_gcc_custom.dll wxmsw32u_gl_gcc_custom.dll wxmsw32u_stc_gcc_custom.dll zlib1.dll
) do if not exist "%%F" (
  set "MISSING=1"
  >>"%KADR_LOG%" echo Missing: %%F
)
if defined MISSING goto :missingDLL
if not exist "%KADR_BRIDGE%\" mkdir "%KADR_BRIDGE%" 2>>"%KADR_LOG%"
if not exist "%KADR_BRIDGE%\" goto :badBridge
call :probe "%KADR_BRIDGE%"
if errorlevel 1 goto :badBridge
call :probe "."
if errorlevel 1 goto :badFolder
echo Launching Aegisub. This console waits until the editor closes.
>>"%KADR_LOG%" echo [%TIME%] Starting "%CD%\aegisub.exe"
".\aegisub.exe" %* >>"%KADR_LOG%" 2>&1
set "RC=%ERRORLEVEL%"
popd
>>"%KADR_LOG%" echo [%TIME%] Aegisub exit code: %RC%
if "%RC%"=="0" goto :done
set "WHY=Aegisub exited with code %RC%. See also Aegisub\log."
if "%RC%"=="-1073741515" set "WHY=Windows could not load a required DLL (0xC0000135)."
if "%RC%"=="-1073741511" set "WHY=Incompatible DLL entry point (0xC0000139). Extract into a fresh folder."
if "%RC%"=="-1073741701" set "WHY=Invalid executable or wrong DLL architecture (0xC000007B)."
if "%RC%"=="-1073741819" set "WHY=Aegisub crashed with an access violation (0xC0000005)."
goto :fail

:probe
set "PROBE=%~1\.kadr-write-%RANDOM%-%RANDOM%.tmp"
if exist "%PROBE%" exit /b 1
>"%PROBE%" echo test
if not exist "%PROBE%" exit /b 1
del /q "%PROBE%"
if exist "%PROBE%" exit /b 1
exit /b 0

:missingEditor
set "WHY=Missing Aegisub\aegisub.exe. Extract the full Windows x64 ZIP, then run this file next to the Aegisub folder."
goto :fail
:missingConfig
set "WHY=Missing Aegisub\config.json. Restore the portable configuration from the full ZIP."
goto :fail
:missingDLL
set "WHY=Missing DLL files. See the list below. Extract the complete ZIP into a new folder."
goto :fail
:badFolder
set "WHY=Cannot write to the portable editor folder. Extract to a writable folder outside Program Files."
goto :fail
:badBridge
set "WHY=Cannot create or write to the bridge directory."
goto :fail
:noAppData
set "WHY=LOCALAPPDATA is not defined."
goto :fail
:logError
echo Cannot write log: "%KADR_LOG%"
goto :hold
:fail
>>"%KADR_LOG%" echo ERROR: %WHY%
type "%KADR_LOG%"
echo Log: "%KADR_LOG%"
:hold
if not defined KADR_NO_PAUSE pause
:done
if defined OLDCP chcp %OLDCP% >nul
if not defined RC exit /b 1
exit /b %RC%
