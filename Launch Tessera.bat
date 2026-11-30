@echo off
setlocal EnableDelayedExpansion
cd /d "%~dp0"

if exist "%~dp0dev_env.bat" (
    call "%~dp0dev_env.bat"
)

if exist "%~dp0Launch Tessera.exe" if not "%~1"=="--console" (
    start "" /D "%~dp0" "%~dp0Launch Tessera.exe"
    exit /b 0
)

set "LAUNCHER_EXE="

for %%P in (release debug) do (
    if not defined LAUNCHER_EXE (
        if defined CARGO_TARGET_DIR if exist "%CARGO_TARGET_DIR%\%%P\tessera_launcher.exe" if exist "%CARGO_TARGET_DIR%\%%P\tessera_client.exe" (
            set "LAUNCHER_EXE=%CARGO_TARGET_DIR%\%%P\tessera_launcher.exe"
        )
    )
    if not defined LAUNCHER_EXE (
        if exist "%~dp0target\%%P\tessera_launcher.exe" if exist "%~dp0target\%%P\tessera_client.exe" (
            set "LAUNCHER_EXE=%~dp0target\%%P\tessera_launcher.exe"
        )
    )
    if not defined LAUNCHER_EXE (
        if exist "C:\VoxRust\target\%%P\tessera_launcher.exe" if exist "C:\VoxRust\target\%%P\tessera_client.exe" (
            set "LAUNCHER_EXE=C:\VoxRust\target\%%P\tessera_launcher.exe"
        )
    )
)

if not defined LAUNCHER_EXE (
    echo [Devand] Building Tessera workspace first...
    cargo build --workspace --release
    if errorlevel 1 (
        echo.
        echo [Devand] Build failed. Press any key to close.
        pause >nul
        exit /b 1
    )
    if defined CARGO_TARGET_DIR if exist "%CARGO_TARGET_DIR%\release\tessera_launcher.exe" (
        set "LAUNCHER_EXE=%CARGO_TARGET_DIR%\release\tessera_launcher.exe"
    ) else if exist "%~dp0target\release\tessera_launcher.exe" (
        set "LAUNCHER_EXE=%~dp0target\release\tessera_launcher.exe"
    ) else if exist "C:\VoxRust\target\release\tessera_launcher.exe" (
        set "LAUNCHER_EXE=C:\VoxRust\target\release\tessera_launcher.exe"
    )
)

start "" /D "%~dp0" "%LAUNCHER_EXE%"
exit /b 0
