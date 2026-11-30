# Tessera - Windows Setup & Build Script (counterpart to scripts/setup_macos.sh)
# Usage:
#   .\scripts\setup_windows.ps1 [--release | --debug] [--skip-tests] [--self-contained] [-h | --help]

$ErrorActionPreference = "Stop"

$Root = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
$BuildMode = "release"
$RunTests = $true
$SelfContained = $false

foreach ($arg in $args) {
    switch ($arg) {
        "--debug" { $BuildMode = "debug" }
        "--release" { $BuildMode = "release" }
        "--skip-tests" { $RunTests = $false }
        "--self-contained" { $SelfContained = $true }
        { $_ -eq "-h" -or $_ -eq "--help" } {
            @"
Tessera — Windows Setup & Build Script

Usage:
  .\scripts\setup_windows.ps1 [--release | --debug] [--skip-tests] [--self-contained]

Steps performed:
  1. Verifies Rust toolchain (or installs self-contained Rust into tools/{rustup,cargo} when missing or --self-contained).
  2. Verifies Vulkan loader (vulkan-1.dll) and downloads portable Slang compiler into tools/slang/ if missing.
  3. Compiles all 11 Slang shaders into shaders/compiled/*.spv.
  4. Runs cargo test --workspace (unless --skip-tests).
  5. Builds tessera_launcher + tessera_client and generates Launch Tessera.exe + Jugar Tessera.lnk.
"@
            exit 0
        }
        default {
            Write-Error "Unknown argument: $arg (use --help for usage)"
            exit 2
        }
    }
}

Write-Host "================================================================"
Write-Host "  TESSERA · DEVAND ENGINE — Windows Setup ($BuildMode)"
Write-Host "================================================================"

New-Item -ItemType Directory -Force -Path (Join-Path $Root "tools") | Out-Null

# [1/5] Rust toolchain
Write-Host "[1/5] Checking Rust toolchain..."
$localCargoExe = Join-Path $Root "tools\cargo\bin\cargo.exe"
$sysCargoCmd = Get-Command "cargo.exe" -ErrorAction SilentlyContinue
if ($SelfContained -or (-not (Test-Path $localCargoExe -PathType Leaf) -and -not $sysCargoCmd)) {
    if (-not (Test-Path $localCargoExe -PathType Leaf)) {
        Write-Host "      Installing self-contained Rust toolchain into tools/{rustup,cargo}..."
        $tmpRustup = Join-Path $Root "tools\.tmp_rustup"
        New-Item -ItemType Directory -Force -Path $tmpRustup | Out-Null
        $archSlug = if ($env:PROCESSOR_ARCHITECTURE -eq "ARM64") { "aarch64" } else { "x86_64" }
        $rustupExe = Join-Path $tmpRustup "rustup-init.exe"
        Invoke-WebRequest -Uri "https://win.rustup.rs/$archSlug" -OutFile $rustupExe -UseBasicParsing
        $prevRustup = $env:RUSTUP_HOME
        $prevCargo = $env:CARGO_HOME
        $env:RUSTUP_HOME = Join-Path $Root "tools\rustup"
        $env:CARGO_HOME = Join-Path $Root "tools\cargo"
        try {
            & $rustupExe -y --no-modify-path --default-toolchain stable --component rustfmt,clippy,rust-src,rust-analyzer
            if ($LASTEXITCODE -ne 0) {
                throw "rustup-init.exe failed with exit code $LASTEXITCODE"
            }
        }
        finally {
            Remove-Item -Recurse -Force -Path $tmpRustup -ErrorAction SilentlyContinue
        }
    }
}

# [2/5] Slang compiler & Vulkan 1.3/1.4 loader
Write-Host "[2/5] Checking Slang compiler & Vulkan 1.3+ loader..."
$localSlangExe = Join-Path $Root "tools\slang\bin\slangc.exe"
$needSlang = $SelfContained -or (-not (Test-Path $localSlangExe -PathType Leaf))
if (-not $SelfContained -and -not (Test-Path $localSlangExe -PathType Leaf)) {
    if ($env:VULKAN_SDK -and (Test-Path (Join-Path $env:VULKAN_SDK "Bin\slangc.exe"))) {
        $needSlang = $false
    } elseif (Test-Path "C:\VulkanSDK" -PathType Container) {
        $sdkSlang = Get-ChildItem -Path "C:\VulkanSDK" -Directory -ErrorAction SilentlyContinue |
            Where-Object { Test-Path (Join-Path $_.FullName "Bin\slangc.exe") } |
            Select-Object -First 1
        if ($sdkSlang) { $needSlang = $false }
    } elseif (Get-Command "slangc.exe" -ErrorAction SilentlyContinue) {
        $needSlang = $false
    }
}

if ($needSlang -and -not (Test-Path $localSlangExe -PathType Leaf)) {
    Write-Host "      Downloading portable Slang compiler into tools/slang..."
    $tmpSlang = Join-Path $Root "tools\.tmp_slang"
    $slangDir = Join-Path $Root "tools\slang"
    Remove-Item -Recurse -Force -Path $tmpSlang, $slangDir -ErrorAction SilentlyContinue
    New-Item -ItemType Directory -Force -Path $tmpSlang, $slangDir | Out-Null
    $archToken = if ($env:PROCESSOR_ARCHITECTURE -eq "ARM64") { "windows-aarch64" } else { "windows-x86_64" }
    $release = Invoke-RestMethod -Uri "https://api.github.com/repos/shader-slang/slang/releases/latest" -Headers @{ "User-Agent" = "TesseraSetup" }
    $asset = $release.assets | Where-Object { $_.name -like "*$archToken*.zip" } | Select-Object -First 1
    if (-not $asset) {
        throw "Could not find a Slang release asset matching $archToken."
    }
    $zipPath = Join-Path $tmpSlang "slang.zip"
    Invoke-WebRequest -Uri $asset.browser_download_url -OutFile $zipPath -UseBasicParsing
    Expand-Archive -Path $zipPath -DestinationPath $slangDir -Force
    Remove-Item -Recurse -Force -Path $tmpSlang -ErrorAction SilentlyContinue
}

# Activate workspace dev environment
. (Join-Path $Root "dev_env.ps1")

$sysVk = Join-Path $env:SystemRoot "System32\vulkan-1.dll"
$localVk = Join-Path $Root "tools\vulkan\Bin\vulkan-1.dll"
if (-not (Test-Path $sysVk) -and -not (Test-Path $localVk) -and -not ($env:VULKAN_SDK -and (Test-Path (Join-Path $env:VULKAN_SDK "Bin\vulkan-1.dll")))) {
    Write-Warning "vulkan-1.dll not found in System32, tools\vulkan\Bin, or VULKAN_SDK\Bin. Install GPU drivers or LunarG Vulkan Runtime."
}

Write-Host "      Rust:       $(rustc --version)"
Write-Host "      VULKAN_SDK: $($env:VULKAN_SDK)"

# [3/5] Compile 11 Slang shaders
Write-Host "[3/5] Compiling 11 Slang shaders to SPIR-V 1.5..."
& (Join-Path $PSScriptRoot "compile_shaders.ps1")
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

# [4/5] Workspace tests
if ($RunTests) {
    Write-Host "[4/5] Running workspace unit tests..."
    cargo test --workspace
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
} else {
    Write-Host "[4/5] Skipping tests (--skip-tests)."
}

# [5/5] Build workspace & Launch Tessera.exe
Write-Host "[5/5] Building Tessera workspace ($BuildMode) and Launch Tessera.exe..."
if ($BuildMode -eq "release") {
    cargo build --workspace --release
} else {
    cargo build --workspace
}
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

& (Join-Path $PSScriptRoot "create_windows_app.ps1")
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

Write-Host ""
Write-Host "================================================================"
Write-Host "  Tessera Windows environment is ready!"
Write-Host "  Develop in PowerShell: . .\dev_env.ps1  (or .\dev_env.ps1 cargo ...)"
Write-Host "  Compile shaders:       .\scripts\compile_shaders.ps1"
Write-Host "  Launch app:            Launch Tessera.exe / Jugar Tessera.lnk / Launch Tessera.bat"
Write-Host "================================================================"
