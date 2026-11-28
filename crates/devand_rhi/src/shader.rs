use anyhow::{anyhow, Context, Result};
use ash::vk;
use std::path::{Path, PathBuf};
use std::process::Command;
use tracing::info;

/// Platform-appropriate `slangc` executable filename.
pub const fn slangc_exe_name() -> &'static str {
    if cfg!(windows) {
        "slangc.exe"
    } else {
        "slangc"
    }
}

/// Scans a VulkanSDK root directory (`C:\VulkanSDK` or `$HOME/VulkanSDK`) and returns the
/// newest version directory containing `rel_subpath` (e.g. `["Bin", "slangc.exe"]` or
/// `["macOS", "bin", "slangc"]`).
pub fn find_newest_in_sdk_root(sdk_root: &Path, rel_subpath: &[&str]) -> Option<PathBuf> {
    let entries = std::fs::read_dir(sdk_root).ok()?;
    let mut versions: Vec<PathBuf> = entries
        .flatten()
        .map(|e| {
            let mut p = e.path();
            for part in rel_subpath {
                p.push(part);
            }
            p
        })
        .filter(|p| p.is_file())
        .collect();
    versions.sort();
    versions.pop()
}

/// Locates `slangc` automatically across workspace `tools/`, `$VULKAN_SDK`, macOS & Windows
/// LunarG Vulkan SDK installs, Homebrew/system prefixes, and `PATH`.
pub fn find_slangc(workspace_root: &Path) -> Option<PathBuf> {
    let exe_name = slangc_exe_name();

    // 1. Workspace portable tool folder (`tools/slang/bin/<exe>`)
    let local_slang = workspace_root
        .join("tools")
        .join("slang")
        .join("bin")
        .join(exe_name);
    if local_slang.is_file() {
        return Some(local_slang);
    }

    // 2. VULKAN_SDK environment variable (`Bin/<exe>` on Windows, `bin/<exe>` on macOS/Linux)
    if let Ok(sdk) = std::env::var("VULKAN_SDK") {
        let sdk_path = PathBuf::from(sdk);
        for sub in ["Bin", "bin"] {
            let candidate = sdk_path.join(sub).join(exe_name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }

    // 3. Platform-specific LunarG Vulkan SDK & package manager locations
    #[cfg(target_os = "macos")]
    {
        if let Ok(home) = std::env::var("HOME") {
            let sdk_root = PathBuf::from(home).join("VulkanSDK");
            if let Some(latest) = find_newest_in_sdk_root(&sdk_root, &["macOS", "bin", "slangc"]) {
                return Some(latest);
            }
        }
        for fixed in ["/usr/local/bin/slangc", "/opt/homebrew/bin/slangc"] {
            let p = Path::new(fixed);
            if p.is_file() {
                return Some(p.to_path_buf());
            }
        }
    }

    #[cfg(windows)]
    {
        if let Some(latest) =
            find_newest_in_sdk_root(Path::new(r"C:\VulkanSDK"), &["Bin", "slangc.exe"])
        {
            return Some(latest);
        }
    }

    // 4. System PATH fallback
    if let Ok(path_var) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let candidate = dir.join(exe_name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

/// Compiles a Slang shader file to SPIR-V bytecode (cached under `target/spv_cache` or `shaders/cache`)
/// and returns validated `Vec<u32>` SPIR-V words ready for Vulkan.
pub fn compile_slang_to_spirv(
    workspace_root: &Path,
    shaders_dir: &Path,
    slang_file: &str,
    cache_name: &str,
) -> Result<Vec<u32>> {
    let cache_dir = workspace_root.join("shaders").join("compiled");
    std::fs::create_dir_all(&cache_dir)?;

    let src_path = shaders_dir.join(slang_file);
    let common_path = shaders_dir.join("common.slang");
    let spv_path = cache_dir.join(format!("{cache_name}.spv"));

    let needs_compile = if !spv_path.is_file() {
        true
    } else {
        let spv_mtime = std::fs::metadata(&spv_path).and_then(|m| m.modified()).ok();
        let src_mtime = std::fs::metadata(&src_path).and_then(|m| m.modified()).ok();
        let common_mtime = std::fs::metadata(&common_path).and_then(|m| m.modified()).ok();
        match (spv_mtime, src_mtime) {
            (Some(spv_t), Some(src_t)) => {
                src_t > spv_t || common_mtime.is_some_and(|ct| ct > spv_t)
            }
            _ => true,
        }
    };

    if needs_compile {
        let slangc = find_slangc(workspace_root).ok_or_else(|| {
            anyhow!(
                "Could not locate `slangc` (install LunarG Vulkan SDK 1.4 or place slangc in tools/slang/bin/)"
            )
        })?;

        info!(shader = slang_file, compiler = %slangc.display(), "Compiling Slang shader to SPIR-V");

        let output = Command::new(&slangc)
            .arg(&src_path)
            .arg("-I")
            .arg(shaders_dir)
            .arg("-target")
            .arg("spirv")
            .arg("-profile")
            .arg("spirv_1_5")
            .arg("-matrix-layout-column-major")
            .arg("-fvk-use-entrypoint-name")
            .arg("-O2")
            .arg("-o")
            .arg(&spv_path)
            .output()
            .with_context(|| format!("Failed to launch slangc at {}", slangc.display()))?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            let stdout = String::from_utf8_lossy(&output.stdout);
            return Err(anyhow!(
                "Slang compilation failed for {slang_file}:\n{stderr}\n{stdout}"
            ));
        }
    }

    let bytes = std::fs::read(&spv_path)
        .with_context(|| format!("Failed to read compiled SPIR-V at {}", spv_path.display()))?;
    if bytes.len() % 4 != 0 || bytes.is_empty() {
        return Err(anyhow!("Invalid SPIR-V bytecode length for {cache_name}"));
    }
    let words: Vec<u32> = bytes
        .chunks_exact(4)
        .map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect();
    Ok(words)
}

pub fn create_shader_module(device: &ash::Device, words: &[u32]) -> Result<vk::ShaderModule> {
    let info = vk::ShaderModuleCreateInfo::default().code(words);
    Ok(unsafe { device.create_shader_module(&info, None)? })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slangc_platform_exe_and_sdk_scanner_work_cleanly() {
        if cfg!(windows) {
            assert_eq!(slangc_exe_name(), "slangc.exe");
        } else {
            assert_eq!(slangc_exe_name(), "slangc");
        }

        // Verify find_newest_in_sdk_root handles missing directories gracefully
        let missing = Path::new("__tessera_nonexistent_sdk_dir__");
        assert!(find_newest_in_sdk_root(missing, &["macOS", "bin", "slangc"]).is_none());

        // Verify find_slangc runs cleanly with zero panics on arbitrary workspace root
        let _ = find_slangc(missing);
    }
}
