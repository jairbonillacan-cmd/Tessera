# Compiles Tessera Slang shaders into SPIR-V 1.5 (`shaders\compiled\*.spv`).
# Usage:
#   .\scripts\compile_shaders.ps1              # compiles all 11 shaders
#   .\scripts\compile_shaders.ps1 voxel water  # compiles selected shader(s)

$ErrorActionPreference = "Stop"

$Root = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
. (Join-Path $Root "dev_env.ps1")

function Find-TesseraSlangc {
    param([string]$RepoRoot)

    $candidates = @(
        (Join-Path $RepoRoot "tools\slang\bin\slangc.exe")
    )
    if (-not [string]::IsNullOrWhiteSpace($env:VULKAN_SDK)) {
        $candidates += (Join-Path $env:VULKAN_SDK "Bin\slangc.exe")
        $candidates += (Join-Path $env:VULKAN_SDK "bin\slangc.exe")
    }
    foreach ($c in $candidates) {
        if (Test-Path $c -PathType Leaf) {
            return $c
        }
    }
    if (Test-Path "C:\VulkanSDK" -PathType Container) {
        $sdkSlang = Get-ChildItem -Path "C:\VulkanSDK" -Directory -ErrorAction SilentlyContinue |
            Sort-Object -Property Name |
            ForEach-Object { Join-Path $_.FullName "Bin\slangc.exe" } |
            Where-Object { Test-Path $_ -PathType Leaf } |
            Select-Object -Last 1
        if ($sdkSlang) {
            return $sdkSlang
        }
    }
    $cmd = Get-Command "slangc.exe" -ErrorAction SilentlyContinue
    if ($cmd) {
        return $cmd.Source
    }
    return $null
}

$slangc = Find-TesseraSlangc -RepoRoot $Root
if (-not $slangc) {
    Write-Error "[Error] slangc.exe not found in $Root\tools\slang\bin, VULKAN_SDK\Bin, C:\VulkanSDK, or PATH."
    exit 1
}

$shaders = if ($args.Count -gt 0) {
    @($args)
} else {
    @("avatar", "bloom", "clouds", "egui", "line", "particles", "post", "shadow", "sky", "voxel", "water")
}

$outDir = Join-Path $Root "shaders\compiled"
New-Item -ItemType Directory -Force -Path $outDir | Out-Null

Write-Host "[Tessera] Compiling $($shaders.Count) Slang shader(s) with $slangc..."
foreach ($name in $shaders) {
    $base = $name -replace '\.slang$', ''
    $srcPath = Join-Path $Root "shaders\$base.slang"
    $incPath = Join-Path $Root "shaders"
    $spvPath = Join-Path $outDir "$base.spv"
    & $slangc $srcPath `
        -I $incPath `
        -target spirv `
        -profile spirv_1_5 `
        -matrix-layout-column-major `
        -fvk-use-entrypoint-name `
        -O2 `
        -o $spvPath
    if ($LASTEXITCODE -ne 0) {
        Write-Error "[Error] Slang compilation failed for $base.slang (exit $LASTEXITCODE)."
        exit $LASTEXITCODE
    }
}
Write-Host "[Tessera] Compiled $($shaders.Count) shader(s) into shaders/compiled/*.spv."
