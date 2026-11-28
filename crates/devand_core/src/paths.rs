use std::path::{Path, PathBuf};

/// Resolves workspace/application runtime directories consistently for both
/// `tessera-launcher` and `tessera-client`.
#[derive(Debug, Clone)]
pub struct AppPaths {
    pub root_dir: PathBuf,
    pub config_dir: PathBuf,
    pub settings_file: PathBuf,
    pub worlds_dir: PathBuf,
    pub assets_dir: PathBuf,
    pub shaders_dir: PathBuf,
    pub logs_dir: PathBuf,
}

impl AppPaths {
    pub fn discover() -> Self {
        let root_dir = Self::find_root();
        let config_dir = root_dir.join("config");
        let settings_file = config_dir.join("settings.ron");
        let worlds_dir = root_dir.join("worlds");
        let assets_dir = root_dir.join("assets");
        let shaders_dir = root_dir.join("shaders");
        let logs_dir = root_dir.join("logs");

        Self {
            root_dir,
            config_dir,
            settings_file,
            worlds_dir,
            assets_dir,
            shaders_dir,
            logs_dir,
        }
    }

    pub fn ensure_runtime_dirs(&self) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.config_dir)?;
        std::fs::create_dir_all(&self.worlds_dir)?;
        std::fs::create_dir_all(&self.logs_dir)?;
        Ok(())
    }

    fn find_root() -> PathBuf {
        // 1. Check current working directory and ancestors for Cargo.toml or assets/
        if let Ok(cwd) = std::env::current_dir() {
            if let Some(found) = Self::walk_up_for_markers(&cwd) {
                return found;
            }
        }
        // 2. Check executable directory and ancestors (covers running target/release/*.exe)
        if let Ok(exe) = std::env::current_exe() {
            if let Some(parent) = exe.parent() {
                if let Some(found) = Self::walk_up_for_markers(parent) {
                    return found;
                }
                return parent.to_path_buf();
            }
        }
        PathBuf::from(".")
    }

    fn walk_up_for_markers(start: &Path) -> Option<PathBuf> {
        let mut cur = Some(start);
        while let Some(dir) = cur {
            if dir.join("shaders").is_dir() || dir.join("assets").is_dir() {
                return Some(dir.to_path_buf());
            }
            cur = dir.parent();
        }
        None
    }
}
