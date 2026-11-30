# Builds native zero-console Win32 GUI stub `Launch Tessera.exe` + `Jugar Tessera.lnk` shortcut.

$ErrorActionPreference = "Stop"

$Root = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
$OutExe = Join-Path $Root "Launch Tessera.exe"
$IconPath = Join-Path $Root "assets\brand\supervivencia-v2\logos\icono-tessera.ico"
if (-not (Test-Path $IconPath -PathType Leaf)) {
    $IconPath = $null
}

$EngineLib = Get-Content -Path (Join-Path $Root "crates\devand_core\src\lib.rs") -Raw
$EngineVer = "0.1.0"
if ($EngineLib -match 'ENGINE_VERSION\s*:\s*&str\s*=\s*"([^"]+)"') {
    $EngineVer = $Matches[1]
}
$NumericVer = ($EngineVer -replace '[^0-9.].*$', '')
if ($NumericVer -notmatch '^\d+\.\d+\.\d+') {
    $NumericVer = "0.1.0"
}
$AsmVer = "$NumericVer.0"

$Csc = $null
foreach ($cand in @(
    (Join-Path $env:SystemRoot "Microsoft.NET\Framework64\v4.0.30319\csc.exe"),
    (Join-Path $env:SystemRoot "Microsoft.NET\Framework\v4.0.30319\csc.exe")
)) {
    if (Test-Path $cand -PathType Leaf) {
        $Csc = $cand
        break
    }
}
if (-not $Csc) {
    Write-Error "[Error] csc.exe (.NET Framework 4.x) was not found under $env:SystemRoot\Microsoft.NET."
    exit 1
}

Write-Host "[Devand] Building native Windows GUI stub ($EngineVer): $OutExe"

$EscapedRoot = $Root.Replace('\', '\\').Replace('"', '\"')
$CsSource = @"
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Reflection;
using System.Runtime.InteropServices;
using System.Windows.Forms;

[assembly: AssemblyTitle("Tessera")]
[assembly: AssemblyProduct("Tessera - Devand Engine")]
[assembly: AssemblyCompany("Devand")]
[assembly: AssemblyVersion("$AsmVer")]
[assembly: AssemblyFileVersion("$AsmVer")]
[assembly: AssemblyInformationalVersion("$EngineVer")]

internal static class TesseraWindowsLauncherStub
{
    private const string FallbackRoot = "$EscapedRoot";

    [DllImport("user32.dll")]
    private static extern bool SetProcessDPIAware();

    private static bool HasWorkspaceMarkers(string dir)
    {
        if (string.IsNullOrEmpty(dir)) return false;
        return Directory.Exists(Path.Combine(dir, "assets")) &&
               Directory.Exists(Path.Combine(dir, "shaders"));
    }

    private static string ResolveWorkspaceRoot()
    {
        try
        {
            string cur = AppDomain.CurrentDomain.BaseDirectory;
            for (int i = 0; i < 4 && !string.IsNullOrEmpty(cur); i++)
            {
                if (HasWorkspaceMarkers(cur))
                {
                    return Path.GetFullPath(cur);
                }
                DirectoryInfo parent = Directory.GetParent(cur.TrimEnd(Path.DirectorySeparatorChar, Path.AltDirectorySeparatorChar));
                cur = parent != null ? parent.FullName : null;
            }
        }
        catch { }

        if (HasWorkspaceMarkers(FallbackRoot))
        {
            return Path.GetFullPath(FallbackRoot);
        }
        return null;
    }

    private static bool HasWindowsVulkanSdkFiles(string root)
    {
        if (string.IsNullOrEmpty(root) || !Directory.Exists(root)) return false;
        string[] subs = { "Bin", "bin" };
        foreach (string sub in subs)
        {
            string dir = Path.Combine(root, sub);
            if (File.Exists(Path.Combine(dir, "vulkan-1.dll")) ||
                File.Exists(Path.Combine(dir, "slangc.exe")) ||
                File.Exists(Path.Combine(dir, "VkLayer_khronos_validation.json")))
            {
                return true;
            }
        }
        return false;
    }

    private static string DetectVulkanSdk(string rootDir)
    {
        string local = Path.Combine(rootDir, "tools", "vulkan");
        if (HasWindowsVulkanSdkFiles(local))
        {
            return local;
        }

        string envSdk = Environment.GetEnvironmentVariable("VULKAN_SDK");
        if (!string.IsNullOrWhiteSpace(envSdk) && Directory.Exists(envSdk))
        {
            return envSdk;
        }

        const string systemSdkRoot = @"C:\VulkanSDK";
        if (Directory.Exists(systemSdkRoot))
        {
            string[] dirs = Directory.GetDirectories(systemSdkRoot);
            Array.Sort(dirs, StringComparer.OrdinalIgnoreCase);
            for (int i = dirs.Length - 1; i >= 0; i--)
            {
                if (HasWindowsVulkanSdkFiles(dirs[i]))
                {
                    return dirs[i];
                }
            }
        }
        return null;
    }

    private static string PickNewestExisting(IEnumerable<string> candidates)
    {
        string bestPath = null;
        DateTime bestTime = DateTime.MinValue;
        foreach (string path in candidates)
        {
            if (string.IsNullOrEmpty(path) || !File.Exists(path)) continue;
            DateTime mtime = File.GetLastWriteTimeUtc(path);
            if (bestPath == null || mtime > bestTime)
            {
                bestPath = path;
                bestTime = mtime;
            }
        }
        return bestPath;
    }

    private static string FindLauncherExe(string rootDir)
    {
        var roots = new List<string>();
        string envTarget = Environment.GetEnvironmentVariable("CARGO_TARGET_DIR");
        if (!string.IsNullOrWhiteSpace(envTarget)) roots.Add(envTarget);
        roots.Add(Path.Combine(rootDir, "target"));
        roots.Add(@"C:\VoxRust\target");

        foreach (string profile in new[] { "release", "debug" })
        {
            var candidates = new List<string>();
            foreach (string tdir in roots)
            {
                candidates.Add(Path.Combine(tdir, profile, "tessera_launcher.exe"));
            }
            string hit = PickNewestExisting(candidates);
            if (hit != null) return hit;
        }
        return null;
    }

    private static void PrependPath(List<string> dirs)
    {
        string current = Environment.GetEnvironmentVariable("PATH") ?? string.Empty;
        var parts = current.Split(new[] { ';' }, StringSplitOptions.RemoveEmptyEntries);
        var toAdd = new List<string>();
        foreach (string d in dirs)
        {
            if (string.IsNullOrWhiteSpace(d) || !Directory.Exists(d)) continue;
            string norm = d.TrimEnd('\\');
            bool exists = false;
            foreach (string p in parts)
            {
                if (string.Equals(p.TrimEnd('\\'), norm, StringComparison.OrdinalIgnoreCase))
                {
                    exists = true;
                    break;
                }
            }
            if (!exists) toAdd.Add(norm);
        }
        if (toAdd.Count > 0)
        {
            Environment.SetEnvironmentVariable("PATH", string.Join(";", toAdd) + ";" + current);
        }
    }

    private static string QuoteArg(string arg)
    {
        if (string.IsNullOrEmpty(arg)) return "\"\"";
        if (arg.IndexOfAny(new[] { ' ', '\t', '"' }) < 0) return arg;
        return "\"" + arg.Replace("\"", "\\\"") + "\"";
    }

    [STAThread]
    private static int Main(string[] args)
    {
        try { SetProcessDPIAware(); } catch { }

        string rootDir = ResolveWorkspaceRoot();
        if (rootDir == null)
        {
            MessageBox.Show(
                "No se encontro la carpeta del proyecto Tessera (assets\\ y shaders\\). Mueve Launch Tessera.exe junto a la carpeta del proyecto.",
                "Tessera",
                MessageBoxButtons.OK,
                MessageBoxIcon.Error);
            return 1;
        }

        try { Directory.SetCurrentDirectory(rootDir); } catch { }

        string localRustup = Path.Combine(rootDir, "tools", "rustup");
        string localCargo = Path.Combine(rootDir, "tools", "cargo");
        string localCargoBin = Path.Combine(localCargo, "bin");
        if (Directory.Exists(localCargoBin) && Directory.Exists(localRustup))
        {
            Environment.SetEnvironmentVariable("RUSTUP_HOME", localRustup);
            Environment.SetEnvironmentVariable("CARGO_HOME", localCargo);
        }

        var pathDirs = new List<string>
        {
            localCargoBin,
            Path.Combine(rootDir, "tools", "slang", "bin")
        };

        string sdk = DetectVulkanSdk(rootDir);
        if (!string.IsNullOrEmpty(sdk))
        {
            Environment.SetEnvironmentVariable("VULKAN_SDK", sdk);
            string binDir = Directory.Exists(Path.Combine(sdk, "Bin"))
                ? Path.Combine(sdk, "Bin")
                : Path.Combine(sdk, "bin");
            if (Directory.Exists(binDir))
            {
                pathDirs.Add(binDir);
                if (File.Exists(Path.Combine(binDir, "VkLayer_khronos_validation.json")) &&
                    string.IsNullOrWhiteSpace(Environment.GetEnvironmentVariable("VK_LAYER_PATH")))
                {
                    Environment.SetEnvironmentVariable("VK_LAYER_PATH", binDir);
                }
            }
        }
        PrependPath(pathDirs);

        string launcherExe = FindLauncherExe(rootDir);
        if (launcherExe == null)
        {
            MessageBox.Show(
                "No se encontro tessera_launcher.exe compilado. Ejecuta .\\scripts\\setup_windows.ps1 en PowerShell.",
                "Tessera",
                MessageBoxButtons.OK,
                MessageBoxIcon.Error);
            return 1;
        }

        try
        {
            var psi = new ProcessStartInfo
            {
                FileName = launcherExe,
                WorkingDirectory = rootDir,
                UseShellExecute = false,
                CreateNoWindow = true
            };
            if (args != null && args.Length > 0)
            {
                var quoted = new string[args.Length];
                for (int i = 0; i < args.Length; i++) quoted[i] = QuoteArg(args[i]);
                psi.Arguments = string.Join(" ", quoted);
            }
            Process.Start(psi);
            return 0;
        }
        catch (Exception ex)
        {
            MessageBox.Show(
                "No se pudo iniciar tessera_launcher.exe:\n" + ex.Message,
                "Tessera",
                MessageBoxButtons.OK,
                MessageBoxIcon.Error);
            return 1;
        }
    }
}
"@

$TmpDir = Join-Path ([System.IO.Path]::GetTempPath()) ("tessera_win_stub_" + $PID)
New-Item -ItemType Directory -Force -Path $TmpDir | Out-Null
$TmpCs = Join-Path $TmpDir "TesseraLauncherStub.cs"

try {
    [System.IO.File]::WriteAllText($TmpCs, $CsSource, [System.Text.UTF8Encoding]::new($false))
    $cscArgs = @(
        "/nologo",
        "/target:winexe",
        "/optimize+",
        "/platform:anycpu",
        "/r:System.Windows.Forms.dll",
        "/out:$OutExe"
    )
    if ($IconPath) {
        $cscArgs += "/win32icon:$IconPath"
    }
    $cscArgs += $TmpCs

    & $Csc @cscArgs
    if ($LASTEXITCODE -ne 0) {
        Write-Error "[Error] csc.exe failed with exit code $LASTEXITCODE."
        exit $LASTEXITCODE
    }
}
finally {
    Remove-Item -Recurse -Force -Path $TmpDir -ErrorAction SilentlyContinue
}

# Refresh Jugar Tessera.lnk desktop-ready shortcut inside repo root
$LnkPath = Join-Path $Root "Jugar Tessera.lnk"
try {
    $shell = New-Object -ComObject WScript.Shell
    $sc = $shell.CreateShortcut($LnkPath)
    $sc.TargetPath = $OutExe
    $sc.WorkingDirectory = $Root
    $sc.Description = "Tessera ($EngineVer) - Devand Engine"
    if ($IconPath) {
        $sc.IconLocation = $IconPath
    }
    $sc.Save()
}
catch {
    Write-Warning "Could not refresh Jugar Tessera.lnk: $_"
}

Write-Host "[Devand] Created $OutExe ($EngineVer) successfully!"
