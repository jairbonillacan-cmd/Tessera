use anyhow::{Context, Result, anyhow};
use ash::vk;
use std::path::{Path, PathBuf};
use std::process::Command;
use tracing::info;

/// Locates `slangc` automatically across environment variables, LunarG Vulkan SDK installs,
/// workspace `tools/`, and `PATH`.
pub fn find_slangc(workspace_root: &Path) -> Option<PathBuf> {
    // 1. Workspace portable tool folder
    let local_slang = workspace_root
        .join("tools")
        .join("slang")
        .join("bin")
        .join("slangc.exe");
    if local_slang.is_file() {
        return Some(local_slang);
    }

    // 2. VULKAN_SDK environment variable
    if let Ok(sdk) = std::env::var("VULKAN_SDK") {
        let p = PathBuf::from(sdk).join("Bin").join("slangc.exe");
        if p.is_file() {
            return Some(p);
        }
    }

    // 3. Scan C:\VulkanSDK\* (works immediately after installing SDK without restarting shell)
    let sdk_root = Path::new(r"C:\VulkanSDK");
    if let Ok(entries) = std::fs::read_dir(sdk_root) {
        let mut versions: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path().join("Bin").join("slangc.exe"))
            .filter(|p| p.is_file())
            .collect();
        versions.sort();
        if let Some(latest) = versions.pop() {
            return Some(latest);
        }
    }

    // 4. System PATH fallback
    let exe_name = if cfg!(windows) { "slangc.exe" } else { "slangc" };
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
