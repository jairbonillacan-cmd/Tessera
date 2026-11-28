use serde::{Deserialize, Serialize};
use std::{
    fmt, fs, io,
    path::{Path, PathBuf},
};

pub(super) const CLIENT_EXE: &str = if cfg!(windows) {
    "tessera_client.exe"
} else {
    "tessera_client"
};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct LauncherConfig {
    pub selected: Option<PathBuf>,
    pub installed: Vec<InstalledVersion>,
    // A missing folder identifies the workspace build, including after a rebuild.
    pub favorites: Vec<Option<PathBuf>>,
    pub recent: Vec<Option<PathBuf>>,
    pub preferences: Preferences,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum LauncherLanguage {
    #[default]
    En,
    Es,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Preferences {
    pub language: LauncherLanguage,
    pub follow_console: bool,
    pub console_on_error: bool,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            language: LauncherLanguage::En,
            follow_console: true,
            console_on_error: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct InstalledVersion {
    pub version: String,
    pub root: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct VersionChoice {
    pub root: Option<PathBuf>,
    pub label: String,
}

impl fmt::Display for VersionChoice {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.label)
    }
}

impl LauncherConfig {
    pub fn load(path: &Path) -> io::Result<Self> {
        match fs::read_to_string(path) {
            Ok(contents) => ron::from_str(&contents).map_err(io::Error::other),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(error),
        }
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        let contents = ron::ser::to_string_pretty(self, ron::ser::PrettyConfig::default())
            .map_err(io::Error::other)?;
        let pending = path.with_extension(format!("{}.tmp", std::process::id()));
        if let Err(error) = fs::write(&pending, contents).and_then(|()| fs::rename(&pending, path))
        {
            let _ = fs::remove_file(pending);
            return Err(error);
        }
        Ok(())
    }

    pub fn selected_version(&self) -> Option<&InstalledVersion> {
        let root = self.selected.as_ref()?;
        self.installed.iter().find(|version| &version.root == root)
    }

    pub fn record_launch(&mut self, root: Option<PathBuf>) {
        self.recent.retain(|previous| previous != &root);
        self.recent.insert(0, root);
        self.recent.truncate(5);
    }

    pub fn forget(&mut self, root: &Path) {
        self.installed
            .retain(|installation| installation.root != root);
        self.favorites
            .retain(|entry| entry.as_deref() != Some(root));
        self.recent.retain(|entry| entry.as_deref() != Some(root));
        if self.selected.as_deref() == Some(root) {
            self.selected = None;
        }
    }
}

#[derive(Debug)]
pub(super) enum RegistrationError {
    Folder(io::Error),
    Workspace,
    MissingFiles,
    Version,
}

impl InstalledVersion {
    pub fn from_folder(
        root: &Path,
        workspace: &Path,
        version: &str,
    ) -> Result<Self, RegistrationError> {
        let canonical_root = root.canonicalize().map_err(RegistrationError::Folder)?;
        if workspace.canonicalize().ok().as_ref() == Some(&canonical_root) {
            return Err(RegistrationError::Workspace);
        }
        let root = canonical_root;
        let version = if version.is_empty() {
            discover_version(&root).ok_or(RegistrationError::Version)?
        } else {
            normalize_version(version).ok_or(RegistrationError::Version)?
        };
        let installation = Self { version, root };
        if !installation.is_available() {
            return Err(RegistrationError::MissingFiles);
        }
        Ok(installation)
    }

    pub fn client_exe(&self) -> PathBuf {
        self.root.join(CLIENT_EXE)
    }

    pub fn is_available(&self) -> bool {
        self.root.is_absolute()
            && self.client_exe().is_file()
            && self.root.join("assets").is_dir()
            && self.root.join("shaders").is_dir()
    }
}

pub(super) fn path_label(path: &Path) -> std::borrow::Cow<'_, str> {
    let raw = path.to_string_lossy();
    #[cfg(windows)]
    if let Some(tail) = raw.strip_prefix(r"\\?\UNC\") {
        return format!(r"\\{tail}").into();
    } else if let Some(tail) = raw.strip_prefix(r"\\?\") {
        return tail.to_owned().into();
    }
    raw
}

fn discover_version(root: &Path) -> Option<String> {
    fs::read_to_string(root.join("version.txt"))
        .ok()
        .as_deref()
        .and_then(normalize_version)
        .or_else(|| {
            let changelog = fs::read_to_string(root.join("CHANGELOG.md")).ok()?;
            let (version, _) = changelog.lines().find_map(super::news::version_heading)?;
            normalize_version(version)
        })
        .or_else(|| normalize_version(root.file_name()?.to_str()?))
}

fn normalize_version(version: &str) -> Option<String> {
    let version = version.trim();
    let version = version.strip_prefix('v').unwrap_or(version);
    if version.len() > 64 {
        return None;
    }
    semver::Version::parse(version)
        .ok()
        .map(|version| format!("v{version}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn previous_launcher_files_keep_their_selection_and_get_default_preferences() {
        let config: LauncherConfig = ron::from_str(
            r#"(selected: Some("archive"), installed: [(version: "v0.3.0-alpha", root: "archive")])"#,
        ).unwrap();
        assert_eq!(config.selected_version().unwrap().version, "v0.3.0-alpha");
        assert!(config.favorites.is_empty() && config.recent.is_empty());
        assert_eq!(config.preferences.language, LauncherLanguage::En);
        assert!(config.preferences.follow_console && config.preferences.console_on_error);
    }

    #[test]
    fn launch_history_moves_repeated_entries_and_forgetting_clears_shortcuts() {
        let mut config = LauncherConfig::default();
        for index in 0..6 {
            config.record_launch(Some(PathBuf::from(format!("build-{index}"))));
        }
        let last = PathBuf::from("build-3");
        config.record_launch(Some(last.clone()));
        config.record_launch(None);
        assert_eq!(config.recent.len(), 5);
        assert_eq!(&config.recent[..2], &[None, Some(last.clone())]);
        assert_eq!(
            config
                .recent
                .iter()
                .filter(|root| root.as_ref() == Some(&last))
                .count(),
            1
        );
        config.favorites.push(Some(last.clone()));
        config.selected = Some(last.clone());
        config.forget(&last);
        assert_eq!(config.selected, None);
        assert!(config.favorites.is_empty());
        assert!(!config.recent.contains(&Some(last)));
    }

    #[test]
    fn local_installation_requires_its_own_game_files_and_persists_selection() -> io::Result<()> {
        let fixture =
            std::env::temp_dir().join(format!("tessera-registry-test-{}", std::process::id()));
        fs::create_dir(&fixture)?;
        let result = (|| {
            let bundle = fixture.join("archive");
            fs::create_dir_all(bundle.join("assets"))?;
            fs::write(bundle.join(CLIENT_EXE), b"")?;
            fs::write(
                bundle.join("CHANGELOG.md"),
                "## [v0.3.0-alpha] — 2026-11-27\n",
            )?;

            assert!(matches!(
                InstalledVersion::from_folder(&bundle, &fixture, ""),
                Err(RegistrationError::MissingFiles)
            ));
            fs::create_dir(bundle.join("shaders"))?;
            let version = InstalledVersion::from_folder(&bundle, &fixture, "").unwrap();
            assert_eq!(version.version, "v0.3.0-alpha");
            assert!(matches!(
                InstalledVersion::from_folder(&bundle, &bundle, ""),
                Err(RegistrationError::Workspace)
            ));

            let config = fixture.join("launcher.ron");
            let mut registry = LauncherConfig {
                selected: Some(version.root.clone()),
                installed: vec![version],
                ..LauncherConfig::default()
            };
            registry.save(&config)?;
            assert_eq!(
                LauncherConfig::load(&config)?
                    .selected_version()
                    .unwrap()
                    .root,
                bundle.canonicalize()?
            );

            registry.selected = None;
            registry.save(&config)?;
            assert!(LauncherConfig::load(&config)?.selected_version().is_none());
            assert_eq!(LauncherConfig::load(&config)?.installed.len(), 1);
            Ok(())
        })();
        let cleanup = fs::remove_dir_all(&fixture);
        result.and(cleanup)
    }
}
