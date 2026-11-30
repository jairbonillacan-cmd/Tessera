@echo off
set "TESSERA_ROOT=%~dp0"
if "%TESSERA_ROOT:~-1%"=="\" set "TESSERA_ROOT=%TESSERA_ROOT:~0,-1%"

if exist "%TESSERA_ROOT%\tools\cargo\bin\cargo.exe" if exist "%TESSERA_ROOT%\tools\rustup" (
    set "RUSTUP_HOME=%TESSERA_ROOT%\tools\rustup"
    set "CARGO_HOME=%TESSERA_ROOT%\tools\cargo"
)

if exist "%TESSERA_ROOT%\tools\vulkan\Bin\vulkan-1.dll" (
    set "VULKAN_SDK=%TESSERA_ROOT%\tools\vulkan"
) else if exist "%TESSERA_ROOT%\tools\vulkan\Bin\VkLayer_khronos_validation.json" (
    set "VULKAN_SDK=%TESSERA_ROOT%\tools\vulkan"
) else if not defined VULKAN_SDK (
    if exist "C:\VulkanSDK" (
        for /f "delims=" %%D in ('dir /b /ad /o:n "C:\VulkanSDK" 2^>nul') do (
            if exist "C:\VulkanSDK\%%D\Bin\vulkan-1.dll" set "VULKAN_SDK=C:\VulkanSDK\%%D"
        )
    )
)

if defined VULKAN_SDK if not defined VK_LAYER_PATH (
    if exist "%VULKAN_SDK%\Bin\VkLayer_khronos_validation.json" (
        set "VK_LAYER_PATH=%VULKAN_SDK%\Bin"
    )
)

if defined VULKAN_SDK if exist "%VULKAN_SDK%\Bin" (
    set "PATH=%VULKAN_SDK%\Bin;%PATH%"
)
if exist "%TESSERA_ROOT%\tools\slang\bin" (
    set "PATH=%TESSERA_ROOT%\tools\slang\bin;%PATH%"
)
if defined CARGO_HOME if exist "%CARGO_HOME%\bin" (
    set "PATH=%CARGO_HOME%\bin;%PATH%"
)

if "%~1"=="" exit /b 0
%*
exit /b %ERRORLEVEL%
