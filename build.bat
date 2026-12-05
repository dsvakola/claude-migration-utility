@echo off
rem Claude Migration Utility - release build
rem Vidyasagar Academy - https://vsa.edu.in/software/
setlocal EnableExtensions
cd /d "%~dp0"

set "APPNAME=ClaudeMigrationUtility"

for /f "usebackq delims=" %%V in (`powershell -NoProfile -Command "(Get-Content -Raw 'src-tauri\tauri.conf.json' | ConvertFrom-Json).version"`) do set "VERSION=%%V"
if not defined VERSION (
  echo Could not read the version from src-tauri\tauri.conf.json
  goto :fail
)

echo.
echo === Building %APPNAME% v%VERSION% ===
echo.

call corepack enable >nul 2>&1

echo --- pnpm install ---
call pnpm install
if errorlevel 1 goto :fail

echo --- pnpm tauri build ---
call pnpm tauri build
if errorlevel 1 goto :fail

set "BUNDLE=src-tauri\target\release\bundle\nsis"
set "SETUP="
for %%F in ("%BUNDLE%\*_%VERSION%_x64-setup.exe") do set "SETUP=%%~fF"
if not defined SETUP (
  echo NSIS installer for v%VERSION% not found in %BUNDLE%
  goto :fail
)

if not exist "Release" mkdir "Release"
copy /y "%SETUP%" "Release\%APPNAME%_%VERSION%_Setup.exe" >nul || goto :fail
set "EXE=src-tauri\target\release\%APPNAME%.exe"
if not exist "%EXE%" set "EXE=src-tauri\target\release\claude-migration-utility.exe"
copy /y "%EXE%" "Release\%APPNAME%_%VERSION%_Portable.exe" >nul || goto :fail

echo.
echo === Done ===
echo   Release\%APPNAME%_%VERSION%_Setup.exe
echo   Release\%APPNAME%_%VERSION%_Portable.exe
echo.
pause
exit /b 0

:fail
echo.
echo *** Build failed. See the messages above. ***
echo.
pause
exit /b 1
