# Tessera self-contained / workspace-aware Windows PowerShell environment.
# Usage:
#   . .\dev_env.ps1                # activate in current PowerShell session
#   .\dev_env.ps1 cargo test       # run a single command inside the env

$ErrorActionPreference = "Stop"

$tesseraRoot = $PSScriptRoot
$env:TESSERA_ROOT = $tesseraRoot

$localRustup = Join-Path $tesseraRoot "tools\rustup"
$localCargo = Join-Path $tesseraRoot "tools\cargo"
$localCargoBin = Join-Path $localCargo "bin"
if ((Test-Path (Join-Path $localCargoBin "cargo.exe")) -and (Test-Path $localRustup)) {
    $env:RUSTUP_HOME = $localRustup
    $env:CARGO_HOME = $localCargo
}

function Test-TesseraWindowsVulkanDir {
    param([string]$Root)
    if ([string]::IsNullOrWhiteSpace($Root) -or -not (Test-Path $Root -PathType Container)) {
        return $false
    }
    foreach ($sub in @("Bin", "bin")) {
        $dir = Join-Path $Root $sub
        if ((Test-Path (Join-Path $dir "vulkan-1.dll")) -or
            (Test-Path (Join-Path $dir "slangc.exe")) -or
            (Test-Path (Join-Path $dir "VkLayer_khronos_validation.json"))) {
            return $true
        }
    }
    return $false
}

$localVulkan = Join-Path $tesseraRoot "tools\vulkan"
$detectedSdk = $null
$usingLocalVulkan = $false

if (Test-TesseraWindowsVulkanDir $localVulkan) {
    $detectedSdk = $localVulkan
    $usingLocalVulkan = $true
} elseif (-not [string]::IsNullOrWhiteSpace($env:VULKAN_SDK) -and (Test-Path $env:VULKAN_SDK -PathType Container)) {
    $detectedSdk = $env:VULKAN_SDK
} elseif (Test-Path "C:\VulkanSDK" -PathType Container) {
    $sdkCandidates = Get-ChildItem -Path "C:\VulkanSDK" -Directory -ErrorAction SilentlyContinue |
        Sort-Object -Property Name |
        Where-Object { Test-TesseraWindowsVulkanDir $_.FullName }
    if ($sdkCandidates) {
        $detectedSdk = ($sdkCandidates | Select-Object -Last 1).FullName
    }
}

$vulkanBinDir = $null
if ($detectedSdk) {
    $env:VULKAN_SDK = $detectedSdk
    foreach ($sub in @("Bin", "bin")) {
        $cand = Join-Path $detectedSdk $sub
        if (Test-Path $cand -PathType Container) {
            $vulkanBinDir = $cand
            break
        }
    }
    if ($vulkanBinDir -and (Test-Path (Join-Path $vulkanBinDir "VkLayer_khronos_validation.json"))) {
        if ($usingLocalVulkan -or [string]::IsNullOrWhiteSpace($env:VK_LAYER_PATH)) {
            $env:VK_LAYER_PATH = $vulkanBinDir
        }
    }
}

$binsToPrepend = @()
if ($env:CARGO_HOME) {
    $cargoHomeBin = Join-Path $env:CARGO_HOME "bin"
    if (Test-Path $cargoHomeBin -PathType Container) {
        $binsToPrepend += $cargoHomeBin
    }
}
$localSlangBin = Join-Path $tesseraRoot "tools\slang\bin"
if (Test-Path $localSlangBin -PathType Container) {
    $binsToPrepend += $localSlangBin
}
if ($vulkanBinDir) {
    $binsToPrepend += $vulkanBinDir
}

if ($binsToPrepend.Count -gt 0) {
    $existingParts = @($env:PATH -split ";" | Where-Object { -not [string]::IsNullOrWhiteSpace($_) })
    $filtered = @()
    foreach ($b in $binsToPrepend) {
        $norm = $b.TrimEnd("\")
        $already = $existingParts | Where-Object { $_.TrimEnd("\") -ieq $norm }
        if (-not $already) {
            $filtered += $norm
        }
    }
    if ($filtered.Count -gt 0) {
        $env:PATH = ($filtered -join ";") + ";" + $env:PATH
    }
}

$isDotSourced = ($MyInvocation.InvocationName -eq ".")

if (-not $isDotSourced) {
    if ($args.Count -gt 0) {
        $cmd = $args[0]
        $rest = @()
        if ($args.Count -gt 1) {
            $rest = $args[1..($args.Count - 1)]
        }
        & $cmd @rest
        exit $LASTEXITCODE
    } else {
        Write-Host "Tessera Windows dev environment ($tesseraRoot):"
        Write-Host "  Activate in current PowerShell:  . .\dev_env.ps1"
        Write-Host "  Run a one-off command:           .\dev_env.ps1 cargo check --workspace"
        Write-Host "                                   .\dev_env.ps1 cargo test --workspace"
        Write-Host "                                   .\scripts\compile_shaders.ps1"
    }
}
