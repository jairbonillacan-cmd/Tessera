@echo off
setlocal
cd /d "%~dp0"

if defined CARGO_TARGET_DIR (
    set "TDIR=%CARGO_TARGET_DIR%"
) else (
    set "TDIR=%~dp0target"
)

set "LAUNCHER_EXE="
set "CLIENT_EXE="

if exist "%TDIR%\release\tessera_launcher.exe" if exist "%TDIR%\release\tessera_client.exe" (
    set "LAUNCHER_EXE=%TDIR%\release\tessera_launcher.exe"
    set "CLIENT_EXE=%TDIR%\release\tessera_client.exe"
)

if not defined LAUNCHER_EXE (
    if exist "%TDIR%\debug\tessera_launcher.exe" if exist "%TDIR%\debug\tessera_client.exe" (
        set "LAUNCHER_EXE=%TDIR%\debug\tessera_launcher.exe"
        set "CLIENT_EXE=%TDIR%\debug\tessera_client.exe"
    )
)

if not defined LAUNCHER_EXE (
    echo [Devand] Building Tessera workspace first...
    cargo build --workspace
    if errorlevel 1 (
        echo.
        echo [Devand] Build failed. Press any key to close.
        pause >nul
        exit /b 1
    )
    set "LAUNCHER_EXE=%TDIR%\debug\tessera_launcher.exe"
)

start "" /D "%~dp0" "%LAUNCHER_EXE%"
exit /b 0
