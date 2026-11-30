#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod news;
mod screens;
mod versions;

use devand_core::paths::AppPaths;
use devand_core::{ENGINE_NAME, ENGINE_VERSION, GAME_NAME};
use iced::font::{Font, Weight};
use iced::widget::{
    button, checkbox, column, container, image, pick_list, row, scrollable, space, text, text_input,
};
use iced::{
    Alignment, Background, Border, Color, ContentFit, Element, Length, Shadow, Subscription, Task,
    Theme, Vector,
};
use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
use versions::{
    CLIENT_EXE, InstalledVersion, LauncherConfig, LauncherLanguage, RegistrationError,
    VersionChoice,
};

// Official Tessera v2 Brand Palette (`assets/brand/supervivencia-v2/tessera-identidad-visual.png`)
const BG_BASALTO: Color = Color::from_rgb(
    0x12 as f32 / 255.0,
    0x18 as f32 / 255.0,
    0x19 as f32 / 255.0,
);
const BG_BASALTO_DEEP: Color = Color::from_rgb(
    0x0C as f32 / 255.0,
    0x11 as f32 / 255.0,
    0x12 as f32 / 255.0,
);
const BG_HOVER_NAV: Color = Color::from_rgb(
    0x17 as f32 / 255.0,
    0x1F as f32 / 255.0,
    0x20 as f32 / 255.0,
);
const BG_DOCK: Color = Color::from_rgb(
    0x1A as f32 / 255.0,
    0x22 as f32 / 255.0,
    0x23 as f32 / 255.0,
);
const BG_PIZARRA: Color = Color::from_rgb(
    0x27 as f32 / 255.0,
    0x32 as f32 / 255.0,
    0x32 as f32 / 255.0,
);
const BG_PIZARRA_ELEV: Color = Color::from_rgb(
    0x31 as f32 / 255.0,
    0x3F as f32 / 255.0,
    0x3F as f32 / 255.0,
);
const BORDER_SUBTLE: Color = Color::from_rgb(
    0x24 as f32 / 255.0,
    0x2F as f32 / 255.0,
    0x30 as f32 / 255.0,
);
const BORDER_PIZARRA: Color = Color::from_rgb(
    0x33 as f32 / 255.0,
    0x41 as f32 / 255.0,
    0x41 as f32 / 255.0,
);
const BORDER_FOCUS: Color = Color::from_rgb(
    0x4E as f32 / 255.0,
    0x67 as f32 / 255.0,
    0x64 as f32 / 255.0,
);
const TEXT_HUESO: Color = Color::from_rgb(
    0xF1 as f32 / 255.0,
    0xE9 as f32 / 255.0,
    0xD6 as f32 / 255.0,
);
const TEXT_MUTED: Color = Color::from_rgb(
    0xA2 as f32 / 255.0,
    0xAE as f32 / 255.0,
    0xAA as f32 / 255.0,
);
const TEXT_DIM: Color = Color::from_rgb(
    0x7C as f32 / 255.0,
    0x89 as f32 / 255.0,
    0x86 as f32 / 255.0,
);
const PATINA: Color = Color::from_rgb(
    0xA5 as f32 / 255.0,
    0xD9 as f32 / 255.0,
    0xC2 as f32 / 255.0,
);
const PATINA_HOVER: Color = Color::from_rgb(
    0xBC as f32 / 255.0,
    0xE6 as f32 / 255.0,
    0xD4 as f32 / 255.0,
);
const PATINA_PRESSED: Color = Color::from_rgb(
    0x8D as f32 / 255.0,
    0xC6 as f32 / 255.0,
    0xAE as f32 / 255.0,
);
const BRONCE: Color = Color::from_rgb(
    0xBA as f32 / 255.0,
    0x9C as f32 / 255.0,
    0x77 as f32 / 255.0,
);
const BRASA: Color = Color::from_rgb(
    0xEF as f32 / 255.0,
    0x96 as f32 / 255.0,
    0x6F as f32 / 255.0,
);
const RADIUS_CARD: f32 = 4.0;
const RADIUS_CTRL: f32 = 3.0;

const MAX_LOG_LINES: usize = 500;
const CONSOLE_SCROLL: &str = "console-scroll";
const TESSERA_WORDMARK: &[u8] =
    include_bytes!("../../../assets/brand/supervivencia-v2/logos/imagotipo-horizontal.png");
const TESSERA_SYMBOL: &[u8] =
    include_bytes!("../../../assets/brand/supervivencia-v2/logos/isotipo-bicolor.png");
const TESSERA_ICON: &[u8] =
    include_bytes!("../../../assets/brand/supervivencia-v2/logos/icono-tessera.png");
const LAUNCHER_FONT: Font = Font::with_name("IBM Plex Sans");
const LAUNCHER_MONO: Font = Font::with_name("IBM Plex Mono");
const SANS_REGULAR: &[u8] =
    include_bytes!("../../../assets/launcher/fonts/IBMPlexSans-Regular.ttf");
const SANS_SEMIBOLD: &[u8] =
    include_bytes!("../../../assets/launcher/fonts/IBMPlexSans-SemiBold.ttf");
const MONO_REGULAR: &[u8] =
    include_bytes!("../../../assets/launcher/fonts/IBMPlexMono-Regular.ttf");

fn main() -> iced::Result {
    iced::application(LauncherApp::boot, LauncherApp::update, LauncherApp::view)
        .title("Tessera  ·  Devand")
        .default_font(LAUNCHER_FONT)
        .font(SANS_REGULAR)
        .font(SANS_SEMIBOLD)
        .font(MONO_REGULAR)
        .theme(LauncherApp::theme)
        .subscription(LauncherApp::subscription)
        .window(iced::window::Settings {
            size: iced::Size::new(1180.0, 760.0),
            min_size: Some(iced::Size::new(920.0, 580.0)),
            icon: load_launcher_icon(),
            ..Default::default()
        })
        .run()
}

fn decode_png_rgba(png: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(png));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().ok()?;
    let mut buf = vec![0u8; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buf).ok()?;
    let bytes = &buf[..info.buffer_size()];

    let rgba = match info.color_type {
        png::ColorType::Rgba => bytes.to_vec(),
        png::ColorType::Rgb => {
            let mut out = Vec::with_capacity((info.width * info.height * 4) as usize);
            for chunk in bytes.chunks_exact(3) {
                out.extend_from_slice(&[chunk[0], chunk[1], chunk[2], 255]);
            }
            out
        }
        png::ColorType::GrayscaleAlpha => {
            let mut out = Vec::with_capacity((info.width * info.height * 4) as usize);
            for chunk in bytes.chunks_exact(2) {
                out.extend_from_slice(&[chunk[0], chunk[0], chunk[0], chunk[1]]);
            }
            out
        }
        png::ColorType::Grayscale => {
            let mut out = Vec::with_capacity((info.width * info.height * 4) as usize);
            for &g in bytes {
                out.extend_from_slice(&[g, g, g, 255]);
            }
            out
        }
        _ => return None,
    };
    Some((info.width, info.height, rgba))
}

fn downscale_rgba_box(src: &[u8], sw: u32, sh: u32, dw: u32, dh: u32) -> Vec<u8> {
    let mut dst = vec![0u8; (dw * dh * 4) as usize];
    let sx_scale = sw as f32 / dw as f32;
    let sy_scale = sh as f32 / dh as f32;
    for y in 0..dh {
        let y0 = (y as f32 * sy_scale).floor() as u32;
        let y1 = (((y + 1) as f32 * sy_scale).ceil() as u32)
            .min(sh)
            .max(y0 + 1);
        for x in 0..dw {
            let x0 = (x as f32 * sx_scale).floor() as u32;
            let x1 = (((x + 1) as f32 * sx_scale).ceil() as u32)
                .min(sw)
                .max(x0 + 1);
            let mut acc = [0u64; 4];
            let mut count = 0u64;
            for sy in y0..y1 {
                for sx in x0..x1 {
                    let i = ((sy * sw + sx) * 4) as usize;
                    for c in 0..4 {
                        acc[c] += src[i + c] as u64;
                    }
                    count += 1;
                }
            }
            let di = ((y * dw + x) * 4) as usize;
            let div = count.max(1);
            for c in 0..4 {
                dst[di + c] = (acc[c] / div) as u8;
            }
        }
    }
    dst
}

fn load_launcher_icon() -> Option<iced::window::Icon> {
    let (width, height, rgba) = decode_png_rgba(TESSERA_ICON)?;
    let size = 128;
    let pixels = downscale_rgba_box(&rgba, width, height, size, size);
    iced::window::icon::from_rgba(pixels, size, size).ok()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Play,
    Versions,
    News,
    Preferences,
    Console,
}

#[derive(Debug, Clone)]
enum Message {
    SelectTab(Tab),
    SelectVersion(VersionChoice),
    LaunchGame,
    PlayVersion(Option<PathBuf>),
    VersionFolderChanged(String),
    VersionNumberChanged(String),
    ToggleInstallationForm,
    RegisterVersion,
    ForgetVersion(PathBuf),
    SearchInstallations(String),
    FilterFavorites(bool),
    ShowVersionActions(Option<PathBuf>),
    ToggleFavorite(Option<PathBuf>),
    OpenInstallationFolder(Option<PathBuf>),
    SetLanguage(LauncherLanguage),
    ConsoleOnError(bool),
    CopyLogs,
    OpenWebChangelog,
    ShowRelease(usize),
    SearchNews(String),
    ClearLogs,
    FollowConsole(bool),
    PollProcess,
}

#[derive(Default)]
struct SharedLogs {
    lines: VecDeque<String>,
    cursor: usize,
    exit: Option<std::io::Result<ExitStatus>>,
}

impl SharedLogs {
    fn push(&mut self, line: impl Into<String>) {
        if self.lines.len() == MAX_LOG_LINES {
            self.lines.pop_front();
        }
        self.lines.push_back(line.into());
        self.cursor += 1;
    }
}

struct LauncherApp {
    paths: AppPaths,
    tab: Tab,
    hero: Option<image::Handle>,
    hero_crop: Option<iced::Rectangle<u32>>,
    tessera_wordmark: image::Handle,
    tessera_symbol: image::Handle,
    devand_logo_path: PathBuf,
    config: LauncherConfig,
    version_store_error: Option<String>,
    version_folder: String,
    version_number: String,
    installation_form_open: bool,
    version_status: String,
    installation_query: String,
    favorites_only: bool,
    version_actions: Option<Option<PathBuf>>,
    preferences_status: String,
    console_notice: String,
    status_banner: String,
    releases: Vec<news::Release>,
    news_query: String,
    selected_release: usize,
    news_status: String,
    session: Option<String>,
    console_cursor: usize,
    logs: Arc<Mutex<SharedLogs>>,
}

impl LauncherApp {
    fn boot() -> (Self, Task<Message>) {
        let paths = AppPaths::discover();
        let _ = std::fs::create_dir_all(&paths.config_dir);
        let (config, version_store_error) =
            match LauncherConfig::load(&paths.config_dir.join("launcher.ron")) {
                Ok(versions) => (versions, None),
                Err(error) => (LauncherConfig::default(), Some(error.to_string())),
            };

        let clearing = paths.assets_dir.join("launcher/clearing.jpg");
        let hero_v2 = paths
            .assets_dir
            .join("brand/supervivencia-v2/arte/tessera-la-fractura.png");
        let (hero_path, hero_crop) = if clearing.is_file() {
            // The left 500 pixels of the game capture contain its menu.
            (
                clearing,
                Some(iced::Rectangle {
                    x: 508,
                    y: 28,
                    width: 1200,
                    height: 820,
                }),
            )
        } else if hero_v2.is_file() {
            (hero_v2, None)
        } else {
            (paths.assets_dir.join("launcher/hero_banner.jpg"), None)
        };
        let hero = hero_path
            .is_file()
            .then(|| image::Handle::from_path(hero_path));
        let devand_logo_path = paths
            .assets_dir
            .join("brand/devand/devand-isologo-blanco.png");

        let mut logs = SharedLogs::default();
        logs.push(format!(
            "[Tessera] {GAME_NAME} {ENGINE_VERSION} · {ENGINE_NAME}"
        ));
        logs.push(format!("[Tessera] {}", paths.root_dir.display()));

        (
            Self {
                paths,
                tab: Tab::Play,
                hero,
                hero_crop,
                tessera_wordmark: image::Handle::from_bytes(TESSERA_WORDMARK),
                tessera_symbol: image::Handle::from_bytes(TESSERA_SYMBOL),
                devand_logo_path,
                config,
                version_store_error,
                version_folder: String::new(),
                version_number: String::new(),
                installation_form_open: false,
                version_status: String::new(),
                installation_query: String::new(),
                favorites_only: false,
                version_actions: None,
                preferences_status: String::new(),
                console_notice: String::new(),
                status_banner: String::new(),
                releases: news::read_releases(),
                news_query: String::new(),
                selected_release: 0,
                news_status: String::new(),
                session: None,
                console_cursor: 0,
                logs: Arc::new(Mutex::new(logs)),
            },
            Task::none(),
        )
    }

    fn theme(&self) -> Theme {
        static THEME: OnceLock<Theme> = OnceLock::new();
        THEME
            .get_or_init(|| {
                Theme::custom(
                    "Tessera",
                    iced::theme::Palette {
                        background: BG_BASALTO,
                        text: TEXT_HUESO,
                        primary: PATINA,
                        success: PATINA,
                        warning: BRONCE,
                        danger: BRASA,
                    },
                )
            })
            .clone()
    }

    fn label(&self, english: &'static str, spanish: &'static str) -> &'static str {
        match self.config.preferences.language {
            LauncherLanguage::En => english,
            LauncherLanguage::Es => spanish,
        }
    }

    fn subscription(&self) -> Subscription<Message> {
        if self.session.is_some() {
            iced::time::every(Duration::from_millis(250)).map(|_| Message::PollProcess)
        } else {
            Subscription::none()
        }
    }

    fn log(&self, line: impl Into<String>) {
        if let Ok(mut guard) = self.logs.lock() {
            guard.push(line);
        }
    }

    fn version_choices(&self) -> Vec<VersionChoice> {
        std::iter::once(VersionChoice {
            root: None,
            label: self.label("Local build", "Compilación local").to_owned(),
        })
        .chain(self.config.installed.iter().map(|installation| {
            let suffix = if !installation.is_available() {
                self.label("Unavailable", "No disponible").into()
            } else if self.config.installed.iter().any(|other| {
                other.version == installation.version && other.root != installation.root
            }) || installation.version == format!("v{ENGINE_VERSION}")
            {
                installation
                    .root
                    .file_name()
                    .unwrap_or(installation.root.as_os_str())
                    .to_string_lossy()
            } else {
                self.label("Installed", "Instalada").into()
            };
            VersionChoice {
                root: Some(installation.root.clone()),
                label: format!("{} · {suffix}", installation.version),
            }
        }))
        .collect()
    }

    fn save_config(&mut self, updated: LauncherConfig) -> std::io::Result<()> {
        if let Some(error) = &self.version_store_error {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                error.clone(),
            ));
        }
        updated.save(&self.paths.config_dir.join("launcher.ron"))?;
        self.config = updated;
        Ok(())
    }

    fn save_version_registry(&mut self, updated: LauncherConfig) -> bool {
        match self.save_config(updated) {
            Ok(()) => {
                self.version_status.clear();
                true
            }
            Err(error) => {
                self.version_status = format!(
                    "{} {error}",
                    self.label(
                        "Could not save the installation list.",
                        "No se pudo guardar la lista de instalaciones.",
                    )
                );
                false
            }
        }
    }

    fn select_version(&mut self, root: Option<PathBuf>) -> bool {
        if root == self.config.selected {
            return true;
        }
        let mut updated = self.config.clone();
        updated.selected = root;
        if self.save_version_registry(updated) {
            self.status_banner.clear();
            true
        } else {
            self.status_banner.clone_from(&self.version_status);
            false
        }
    }

    fn register_version(&mut self) {
        if self.version_folder.trim().is_empty() {
            return;
        }
        let folder = Path::new(self.version_folder.trim().trim_matches('"'));
        let result =
            InstalledVersion::from_folder(folder, &self.paths.root_dir, self.version_number.trim());
        let installation =
            match result {
                Ok(installation) => installation,
                Err(error) => {
                    self.version_status = match error {
                    RegistrationError::Folder(error) => format!("{} {error}", self.label(
                        "Could not open that folder.", "No se pudo abrir esa carpeta."
                    )),
                    RegistrationError::Workspace => self.label(
                        "This is already listed as the local build.",
                        "Esta carpeta ya figura como compilación local.",
                    ).to_owned(),
                    RegistrationError::MissingFiles => self.label(
                        "The folder must contain the Tessera client, assets and shaders.",
                        "La carpeta debe contener el ejecutable de Tessera, assets y shaders.",
                    ).to_owned(),
                    RegistrationError::Version => self.label(
                        "Enter the version of this build, such as 0.3.0-alpha.",
                        "Escribe la versión de esta compilación, por ejemplo 0.3.0-alpha.",
                    ).to_owned(),
                };
                    return;
                }
            };

        let mut updated = self.config.clone();
        updated.selected = Some(installation.root.clone());
        updated
            .installed
            .retain(|other| other.root != installation.root);
        updated.installed.push(installation);
        if self.save_version_registry(updated) {
            self.status_banner.clear();
            self.version_folder.clear();
            self.version_number.clear();
            self.installation_form_open = false;
            self.installation_query.clear();
            self.favorites_only = false;
            self.version_status = self
                .label("Installation added.", "Instalación agregada.")
                .to_owned();
        }
    }

    fn forget_version(&mut self, root: &Path) {
        let mut updated = self.config.clone();
        updated.forget(root);
        if self.save_version_registry(updated) {
            self.version_actions = None;
            self.status_banner.clear();
            self.version_status = self
                .label(
                    "Removed from the list.",
                    "Instalación retirada de la lista.",
                )
                .to_owned();
        }
    }

    fn toggle_favorite(&mut self, root: Option<PathBuf>) {
        let mut updated = self.config.clone();
        if let Some(index) = updated
            .favorites
            .iter()
            .position(|favorite| favorite == &root)
        {
            updated.favorites.remove(index);
        } else {
            updated.favorites.push(root);
        }
        self.save_version_registry(updated);
    }

    fn set_preferences(&mut self, change: impl FnOnce(&mut versions::Preferences)) -> bool {
        let mut updated = self.config.clone();
        change(&mut updated.preferences);
        match self.save_config(updated) {
            Ok(()) => {
                self.preferences_status = self
                    .label("Preferences saved.", "Preferencias guardadas.")
                    .to_owned();
                true
            }
            Err(error) => {
                self.preferences_status = format!(
                    "{} {error}",
                    self.label(
                        "Could not save launcher preferences.",
                        "No se pudieron guardar las preferencias del launcher."
                    )
                );
                false
            }
        }
    }

    fn find_client_binary(&self) -> Option<PathBuf> {
        if let Ok(cur_exe) = std::env::current_exe() {
            if let Some(dir) = cur_exe.parent() {
                let sibling = dir.join(CLIENT_EXE);
                if sibling.is_file() {
                    return Some(sibling);
                }
            }
        }
        if let Ok(target_dir) = std::env::var("CARGO_TARGET_DIR") {
            let td = PathBuf::from(target_dir);
            for profile in ["release", "debug"] {
                let candidate = td.join(profile).join(CLIENT_EXE);
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
        for profile in ["release", "debug"] {
            let candidate = self
                .paths
                .root_dir
                .join("target")
                .join(profile)
                .join(CLIENT_EXE);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
        #[cfg(windows)]
        {
            let vox_target = Path::new(r"C:\VoxRust\target");
            for profile in ["release", "debug"] {
                let candidate = vox_target.join(profile).join(CLIENT_EXE);
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
        None
    }

    fn launch_client(&mut self) {
        if self.session.is_some() {
            return;
        }

        let target = match self.config.selected_version() {
            Some(installation) if installation.is_available() => Some((
                installation.client_exe(),
                installation.root.clone(),
                installation.version.clone(),
            )),
            Some(_) => {
                self.status_banner = self
                    .label(
                        "This build is unavailable. Check its folder in Installations.",
                        "Esta versión no está disponible. Revisa su carpeta en Instalaciones.",
                    )
                    .to_owned();
                return;
            }
            None => self.find_client_binary().map(|client| {
                (
                    client,
                    self.paths.root_dir.clone(),
                    self.label("Local build", "Compilación local").to_owned(),
                )
            }),
        };
        let Some((client_exe, root_dir, version)) = target else {
            self.status_banner = self
                .label(
                    "Game executable missing. Run cargo build --workspace.",
                    "No se encontró el ejecutable. Ejecuta cargo build --workspace.",
                )
                .to_owned();
            self.log("[Error] Could not find tessera_client executable.");
            return;
        };

        self.log(format!(
            "[Launch] {version} · {}",
            versions::path_label(&client_exe)
        ));
        let mut cmd = Command::new(&client_exe);
        cmd.current_dir(&root_dir)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        #[cfg(target_os = "macos")]
        if let Some(sdk_info) = configure_macos_vulkan_env(&mut cmd, &root_dir) {
            self.log(format!("[Vulkan/macOS] {sdk_info}"));
        }
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
            if let Some(sdk_info) = configure_windows_vulkan_env(&mut cmd, &root_dir) {
                self.log(format!("[Vulkan/Windows] {sdk_info}"));
            }
        }

        match cmd.spawn() {
            Ok(mut child) => {
                self.session = Some(version);
                self.status_banner.clear();
                self.console_notice.clear();
                let mut updated = self.config.clone();
                updated.record_launch(self.config.selected.clone());
                if updated.recent != self.config.recent
                    && let Err(error) = self.save_config(updated)
                {
                    self.log(format!("[Error] Could not record launch history: {error}"));
                }

                let stdout = child
                    .stdout
                    .take()
                    .map(|stream| capture_output(stream, "", Arc::clone(&self.logs)));
                let stderr = child
                    .stderr
                    .take()
                    .map(|stream| capture_output(stream, "[stderr] ", Arc::clone(&self.logs)));
                let logs = Arc::clone(&self.logs);
                std::thread::spawn(move || {
                    let status = child.wait();
                    if let Some(reader) = stdout {
                        let _ = reader.join();
                    }
                    if let Some(reader) = stderr {
                        let _ = reader.join();
                    }
                    if let Ok(mut logs) = logs.lock() {
                        match &status {
                            Ok(s) => logs.push(format!("[Process] Tessera exited ({s})")),
                            Err(e) => logs.push(format!("[Error] Wait failed: {e}")),
                        };
                        logs.exit = Some(status);
                    }
                });
            }
            Err(e) => {
                self.status_banner = format!(
                    "{} {e}",
                    self.label("Could not start Tessera.", "No se pudo iniciar Tessera.")
                );
                self.log(format!("[Error] Launch failed: {e}"));
                if self.config.preferences.console_on_error {
                    self.tab = Tab::Console;
                }
            }
        }
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::SelectTab(tab) => {
                self.tab = tab;
                if tab == Tab::Console && self.config.preferences.follow_console {
                    return iced::widget::operation::snap_to_end(CONSOLE_SCROLL);
                }
            }
            Message::SelectVersion(choice) => {
                self.select_version(choice.root);
            }
            Message::LaunchGame => self.launch_client(),
            Message::PlayVersion(root) => {
                if self.select_version(root) {
                    self.tab = Tab::Play;
                    self.launch_client();
                }
            }
            Message::VersionFolderChanged(value) => self.version_folder = value,
            Message::VersionNumberChanged(value) => self.version_number = value,
            Message::ToggleInstallationForm => {
                self.installation_form_open = !self.installation_form_open;
                self.version_status.clear();
            }
            Message::RegisterVersion => self.register_version(),
            Message::ForgetVersion(root) => self.forget_version(&root),
            Message::SearchInstallations(query) => self.installation_query = query,
            Message::FilterFavorites(enabled) => self.favorites_only = enabled,
            Message::ShowVersionActions(root) => {
                self.version_actions = if self.version_actions.as_ref() == Some(&root) {
                    None
                } else {
                    Some(root)
                };
            }
            Message::ToggleFavorite(root) => self.toggle_favorite(root),
            Message::OpenInstallationFolder(root) => {
                let folder = root.as_deref().unwrap_or(&self.paths.root_dir);
                let result = if folder.is_dir() {
                    open_in_system(folder)
                } else {
                    Err(std::io::Error::from(std::io::ErrorKind::NotFound))
                };
                self.version_status = match result {
                    Ok(()) => String::new(),
                    Err(error) => format!(
                        "{} {error}",
                        self.label("Could not open the folder.", "No se pudo abrir la carpeta.")
                    ),
                };
            }
            Message::SetLanguage(language) => {
                self.set_preferences(|preferences| preferences.language = language);
            }
            Message::ConsoleOnError(enabled) => {
                self.set_preferences(|preferences| preferences.console_on_error = enabled);
            }
            Message::OpenWebChangelog => self.open_web_changelog(),
            Message::ShowRelease(index) => {
                if self.tab != Tab::News {
                    self.news_query.clear();
                    self.tab = Tab::News;
                }
                self.selected_release = index;
                return iced::widget::operation::snap_to(
                    screens::NEWS_DETAIL_SCROLL,
                    scrollable::RelativeOffset::START,
                );
            }
            Message::SearchNews(query) => {
                self.news_query = query;
                return Task::batch([
                    iced::widget::operation::snap_to(
                        screens::NEWS_LIST_SCROLL,
                        scrollable::RelativeOffset::START,
                    ),
                    iced::widget::operation::snap_to(
                        screens::NEWS_DETAIL_SCROLL,
                        scrollable::RelativeOffset::START,
                    ),
                ]);
            }
            Message::ClearLogs => {
                if let Ok(mut g) = self.logs.lock() {
                    g.lines.clear();
                }
                self.console_notice.clear();
            }
            Message::CopyLogs => {
                let report = self
                    .logs
                    .lock()
                    .map(|logs| {
                        logs.lines
                            .iter()
                            .map(String::as_str)
                            .collect::<Vec<_>>()
                            .join("\n")
                    })
                    .unwrap_or_default();
                if !report.is_empty() {
                    self.console_notice = self.label("Log copied.", "Registro copiado.").to_owned();
                    return iced::clipboard::write(report);
                }
            }
            Message::FollowConsole(enabled) => {
                let saved =
                    self.set_preferences(|preferences| preferences.follow_console = enabled);
                if !saved && self.tab == Tab::Console {
                    self.console_notice.clone_from(&self.preferences_status);
                }
                if saved && enabled && self.tab == Tab::Console {
                    return iced::widget::operation::snap_to_end(CONSOLE_SCROLL);
                }
            }
            Message::PollProcess => {
                let (cursor, exit) = self
                    .logs
                    .lock()
                    .map(|mut logs| (logs.cursor, logs.exit.take()))
                    .unwrap_or_default();
                if let Some(exit) = exit {
                    self.finish_session(exit);
                }
                if cursor != self.console_cursor {
                    self.console_cursor = cursor;
                    if self.tab == Tab::Console && self.config.preferences.follow_console {
                        return iced::widget::operation::snap_to_end(CONSOLE_SCROLL);
                    }
                }
            }
        }
        Task::none()
    }

    fn finish_session(&mut self, exit: std::io::Result<ExitStatus>) {
        self.session = None;
        if !exit.as_ref().is_ok_and(ExitStatus::success) && self.config.preferences.console_on_error
        {
            self.tab = Tab::Console;
        }
        self.status_banner = match exit {
            Ok(status) if status.success() => self
                .label("Game session ended.", "Terminó la sesión de juego.")
                .to_owned(),
            Ok(status) => format!(
                "{} ({status})",
                self.label(
                    "Tessera closed unexpectedly",
                    "Tessera se cerró inesperadamente"
                )
            ),
            Err(error) => format!(
                "{} {error}",
                self.label(
                    "Could not get the game exit status.",
                    "No se pudo consultar el cierre del juego."
                )
            ),
        };
    }

    fn view(&self) -> Element<'_, Message> {
        let sidebar = self.view_sidebar();
        let body = match self.tab {
            Tab::Play => self.view_play_tab(),
            Tab::Versions => self.view_versions_tab(),
            Tab::News => self.view_news_tab(),
            Tab::Preferences => self.view_preferences_tab(),
            Tab::Console => self.view_console_tab(),
        };

        let root = row![sidebar, v_hairline(), body]
            .width(Length::Fill)
            .height(Length::Fill);

        container(root)
            .width(Length::Fill)
            .height(Length::Fill)
            .style(|_| container::Style {
                background: Some(Background::Color(BG_BASALTO)),
                text_color: Some(TEXT_HUESO),
                ..Default::default()
            })
            .into()
    }

    fn view_sidebar(&self) -> Element<'_, Message> {
        let brand_header = container(
            image(self.tessera_symbol.clone())
                .width(40)
                .height(40)
                .content_fit(ContentFit::Contain),
        )
        .padding([0, 7]);

        let nav = column![
            self.nav_button(self.label("Play", "Jugar"), Tab::Play, false),
            self.nav_button(
                self.label("Installations", "Instalaciones"),
                Tab::Versions,
                false
            ),
            self.nav_button(self.label("Release news", "Novedades"), Tab::News, false),
            self.nav_button(
                self.label("Console", "Consola"),
                Tab::Console,
                self.session.is_some(),
            ),
        ]
        .spacing(4);

        let devand_mark: Element<'_, Message> = if self.devand_logo_path.is_file() {
            image(&self.devand_logo_path)
                .width(Length::Fixed(72.0))
                .content_fit(ContentFit::Contain)
                .into()
        } else {
            text("DEVAND").size(12).color(TEXT_HUESO).into()
        };

        let footer = column![
            container(
                row![
                    devand_mark,
                    space::horizontal(),
                    text(format!("v{ENGINE_VERSION}"))
                        .size(10.5)
                        .color(TEXT_DIM),
                ]
                .align_y(Alignment::Center)
                .width(Length::Fill),
            )
            .padding([0, 8]),
        ]
        .spacing(0);

        container(
            column![
                brand_header,
                space::vertical().height(28),
                nav,
                space::vertical(),
                self.nav_button(
                    self.label("Preferences", "Preferencias"),
                    Tab::Preferences,
                    false
                ),
                space::vertical().height(12),
                footer,
            ]
            .height(Length::Fill),
        )
        .width(Length::Fixed(186.0))
        .height(Length::Fill)
        .padding([24, 13])
        .style(|_| container::Style {
            background: Some(Background::Color(BG_BASALTO_DEEP)),
            ..Default::default()
        })
        .into()
    }

    fn nav_button<'a>(&self, label: &'a str, target: Tab, live_dot: bool) -> Element<'a, Message> {
        let active = self.tab == target;
        let mut inner = row![
            text(label)
                .size(14)
                .font(Font {
                    weight: if active {
                        Weight::Semibold
                    } else {
                        Weight::Normal
                    },
                    ..LAUNCHER_FONT
                })
                .width(Length::Fill),
        ]
        .spacing(12)
        .align_y(Alignment::Center);

        if live_dot {
            inner = inner.push(
                container(space::horizontal().width(6.0))
                    .height(Length::Fixed(6.0))
                    .style(|_| container::Style {
                        background: Some(Background::Color(PATINA)),
                        border: Border {
                            radius: 3.0.into(),
                            ..Default::default()
                        },
                        ..Default::default()
                    }),
            );
        }

        button(inner)
            .width(Length::Fill)
            .padding([10, 12])
            .on_press(Message::SelectTab(target))
            .style(move |_, status| {
                let bg = if active {
                    BG_PIZARRA
                } else if matches!(status, button::Status::Pressed) {
                    BG_PIZARRA
                } else if matches!(status, button::Status::Hovered) {
                    BG_HOVER_NAV
                } else {
                    Color::TRANSPARENT
                };
                button::Style {
                    background: Some(Background::Color(bg)),
                    text_color: if active { TEXT_HUESO } else { TEXT_MUTED },
                    border: Border {
                        radius: RADIUS_CTRL.into(),
                        ..Default::default()
                    },
                    ..Default::default()
                }
            })
            .into()
    }

    fn view_preferences_tab(&self) -> Element<'_, Message> {
        let preferences = self.config.preferences;
        let header = screens::heading(
            self.label("Launcher preferences", "Preferencias del launcher"),
            30.0,
        );
        let options = column![
            section_header(self.label("Interface", "Interfaz")),
            row![
                text(self.label("Launcher language", "Idioma del launcher")).width(Length::Fill),
                button(text("English").size(13))
                    .padding([8, 14])
                    .on_press(Message::SetLanguage(LauncherLanguage::En))
                    .style(move |_, status| segment_btn_style(
                        preferences.language == LauncherLanguage::En,
                        status
                    )),
                button(text("Español").size(13))
                    .padding([8, 14])
                    .on_press(Message::SetLanguage(LauncherLanguage::Es))
                    .style(move |_, status| segment_btn_style(
                        preferences.language == LauncherLanguage::Es,
                        status
                    )),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
            section_header(self.label("Console", "Consola")),
            checkbox(preferences.follow_console)
                .label(self.label(
                    "Scroll to new log entries",
                    "Desplazar a las entradas nuevas"
                ))
                .on_toggle(Message::FollowConsole)
                .size(16)
                .text_size(14)
                .style(|_, status| checkbox_style(status)),
            checkbox(preferences.console_on_error)
                .label(self.label(
                    "Open the console when the game fails",
                    "Abrir la consola si el juego falla"
                ))
                .on_toggle(Message::ConsoleOnError)
                .size(16)
                .text_size(14)
                .style(|_, status| checkbox_style(status)),
        ]
        .spacing(16);
        let mut page = column![
            header,
            container(options)
                .padding([18, 22])
                .width(Length::Fill)
                .max_width(620)
                .style(|_| card_style(BG_DOCK, BORDER_PIZARRA, RADIUS_CARD))
        ]
        .spacing(16);
        if !self.preferences_status.is_empty() {
            page = page.push(text(&self.preferences_status).size(13).color(TEXT_MUTED));
        }
        page.padding([24, 28])
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }

    fn view_console_tab(&self) -> Element<'_, Message> {
        let lines_snapshot = self
            .logs
            .lock()
            .map(|logs| logs.lines.clone())
            .unwrap_or_default();
        let line_count = lines_snapshot.len();

        let header = page_header(
            self.label("Console", "Consola"),
            row![
                text(if self.session.is_some() {
                    self.label("Game running", "Juego en ejecución")
                } else {
                    self.label("Game closed", "Juego cerrado")
                })
                .size(12)
                .color(if self.session.is_some() {
                    PATINA
                } else {
                    TEXT_MUTED
                }),
                checkbox(self.config.preferences.follow_console)
                    .label(self.label("Follow output", "Seguir registro"))
                    .size(16)
                    .text_size(13.0)
                    .style(|_, status| checkbox_style(status))
                    .on_toggle(Message::FollowConsole),
            ]
            .spacing(14)
            .align_y(Alignment::Center)
            .into(),
        );

        let mut log_col = column![].spacing(2);
        for line in lines_snapshot {
            let color = if line.contains("ERROR")
                || line.contains("[Error]")
                || line.contains("[stderr]")
            {
                BRASA
            } else if line.contains("WARN") {
                BRONCE
            } else if line.contains("[Launch]") || line.contains("[Tessera]") {
                PATINA
            } else {
                Color::from_rgb(0.84, 0.86, 0.82)
            };
            log_col = log_col.push(
                text(line)
                    .font(LAUNCHER_MONO)
                    .size(13)
                    .line_height(1.36)
                    .color(color),
            );
        }

        let log_header = container(
            row![
                text(self.label("Game output", "Salida del juego"))
                    .size(13)
                    .color(TEXT_MUTED),
                space::horizontal(),
                button(text(self.label("Copy log", "Copiar registro")).size(12))
                    .padding([6, 9])
                    .on_press_maybe((line_count > 0).then_some(Message::CopyLogs))
                    .style(|_, status| secondary_btn_style(status)),
                button(text(self.label("Clear", "Limpiar")).size(12))
                    .padding([6, 9])
                    .on_press_maybe((line_count > 0).then_some(Message::ClearLogs))
                    .style(|_, status| secondary_btn_style(status)),
                text(format!(
                    "{line_count} {}",
                    if line_count == 1 {
                        self.label("line", "línea")
                    } else {
                        self.label("lines", "líneas")
                    }
                ))
                .size(12)
                .color(TEXT_MUTED),
            ]
            .align_y(Alignment::Center)
            .spacing(10),
        )
        .padding([9, 14])
        .width(Length::Fill)
        .style(|_| container::Style {
            background: Some(Background::Color(BG_DOCK)),
            ..Default::default()
        });

        let log_box = container(
            column![
                log_header,
                hairline(),
                container(
                    scrollable(log_col)
                        .id(CONSOLE_SCROLL)
                        .spacing(8)
                        .width(Length::Fill)
                        .height(Length::Fill),
                )
                .padding([12, 16])
                .width(Length::Fill)
                .height(Length::Fill),
            ]
            .width(Length::Fill)
            .height(Length::Fill),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .clip(true)
        .style(|_| card_style(BG_BASALTO_DEEP, BORDER_PIZARRA, RADIUS_CARD));

        let mut page = column![header];
        if !self.status_banner.is_empty() {
            page = page.push(text(&self.status_banner).size(13).color(TEXT_MUTED));
        }
        if !self.console_notice.is_empty() {
            page = page.push(text(&self.console_notice).size(13).color(PATINA));
        }
        page.push(log_box)
            .spacing(16)
            .padding([24, 28])
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }

    fn find_changelog_html(&self) -> Option<PathBuf> {
        let primary = self.paths.root_dir.join("docs").join("changelog.html");
        if primary.is_file() {
            return Some(primary);
        }
        if let Ok(cwd) = std::env::current_dir() {
            let candidate = cwd.join("docs").join("changelog.html");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
        None
    }

    fn open_web_changelog(&mut self) {
        let Some(path) = self.find_changelog_html() else {
            self.news_status = self
                .label(
                    "Could not find the full changelog.",
                    "No se encontró el historial completo.",
                )
                .to_owned();
            self.log("[Changelog] docs/changelog.html not found.");
            return;
        };

        let resolved = path.canonicalize().unwrap_or(path);
        match open_in_system(&resolved) {
            Ok(()) => {
                self.news_status.clear();
                self.log(format!("[Changelog] Opened {}", resolved.display()));
            }
            Err(e) => {
                self.news_status = format!(
                    "{} {e}",
                    self.label(
                        "Could not open the changelog.",
                        "No se pudo abrir el historial."
                    )
                );
                self.log(format!("[Error] Could not open changelog: {e}"));
            }
        }
    }
}

#[cfg(windows)]
fn open_in_system(path: &Path) -> std::io::Result<()> {
    use std::ffi::c_void;
    use std::ptr::null;

    #[link(name = "shell32")]
    unsafe extern "system" {
        fn ShellExecuteW(
            hwnd: *const c_void,
            operation: *const u16,
            file: *const u16,
            parameters: *const u16,
            directory: *const u16,
            show: i32,
        ) -> isize;
    }

    let verb = [b'o' as u16, b'p' as u16, b'e' as u16, b'n' as u16, 0];
    let path: Vec<_> = versions::path_label(path)
        .encode_utf16()
        .chain([0])
        .collect();
    // The verb and path are NUL-terminated UTF-16 and live through the call.
    let result = unsafe { ShellExecuteW(null(), verb.as_ptr(), path.as_ptr(), null(), null(), 1) };
    if result > 32 {
        Ok(())
    } else {
        Err(std::io::Error::other(format!("Windows Shell ({result})")))
    }
}

#[cfg(unix)]
fn open_in_system(path: &Path) -> std::io::Result<()> {
    let opener = if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    let mut child = Command::new(opener).arg(path).spawn()?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

fn capture_output(
    stream: impl Read + Send + 'static,
    prefix: &'static str,
    logs: Arc<Mutex<SharedLogs>>,
) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        let mut stream = BufReader::new(stream);
        let mut line = Vec::new();
        while stream
            .read_until(b'\n', &mut line)
            .is_ok_and(|bytes| bytes > 0)
        {
            if let Ok(mut logs) = logs.lock() {
                let text = String::from_utf8_lossy(&line);
                logs.push(format!("{prefix}{}", text.trim_end_matches(['\r', '\n'])));
            }
            line.clear();
        }
    })
}

fn hairline<'a>() -> Element<'a, Message> {
    container(space::vertical().height(1.0))
        .width(Length::Fill)
        .style(|_| container::Style {
            background: Some(Background::Color(BORDER_SUBTLE)),
            ..Default::default()
        })
        .into()
}

fn v_hairline<'a>() -> Element<'a, Message> {
    container(space::horizontal().width(1.0))
        .height(Length::Fill)
        .style(|_| container::Style {
            background: Some(Background::Color(BORDER_SUBTLE)),
            ..Default::default()
        })
        .into()
}

fn section_header<'a>(title: &'a str) -> Element<'a, Message> {
    screens::heading(title, 15.0).into()
}

fn page_header<'a>(title: &'a str, trailing: Element<'a, Message>) -> Element<'a, Message> {
    row![screens::heading(title, 30.0), space::horizontal(), trailing]
        .spacing(14)
        .align_y(Alignment::Center)
        .width(Length::Fill)
        .into()
}

fn card_style(bg: Color, border: Color, radius: f32) -> container::Style {
    container::Style {
        background: Some(Background::Color(bg)),
        border: Border {
            color: border,
            width: 1.0,
            radius: radius.into(),
        },
        ..Default::default()
    }
}

fn primary_btn_style(status: button::Status) -> button::Style {
    let (bg, fg, border) = match status {
        button::Status::Disabled => (BG_PIZARRA, TEXT_MUTED, BORDER_PIZARRA),
        button::Status::Pressed => (PATINA_PRESSED, BG_BASALTO_DEEP, PATINA_PRESSED),
        button::Status::Hovered => (PATINA_HOVER, BG_BASALTO_DEEP, PATINA_HOVER),
        button::Status::Active => (PATINA, BG_BASALTO_DEEP, PATINA),
    };
    button::Style {
        background: Some(Background::Color(bg)),
        text_color: fg,
        border: Border {
            color: border,
            width: 1.0,
            radius: RADIUS_CTRL.into(),
        },
        ..Default::default()
    }
}

fn secondary_btn_style(status: button::Status) -> button::Style {
    let (bg, border) = match status {
        button::Status::Disabled => (BG_BASALTO_DEEP, BORDER_SUBTLE),
        button::Status::Pressed => (BG_DOCK, PATINA),
        button::Status::Hovered => (BG_PIZARRA_ELEV, BORDER_FOCUS),
        button::Status::Active => (BG_PIZARRA, BORDER_PIZARRA),
    };
    button::Style {
        background: Some(Background::Color(bg)),
        text_color: if status == button::Status::Disabled {
            TEXT_DIM
        } else {
            TEXT_HUESO
        },
        border: Border {
            color: border,
            width: 1.0,
            radius: RADIUS_CTRL.into(),
        },
        ..Default::default()
    }
}

fn quiet_button(status: button::Status) -> button::Style {
    let background = match status {
        button::Status::Hovered => Some(Background::Color(BG_HOVER_NAV)),
        button::Status::Pressed => Some(Background::Color(BG_PIZARRA)),
        _ => None,
    };
    button::Style {
        background,
        text_color: if status == button::Status::Disabled {
            TEXT_DIM
        } else {
            TEXT_HUESO
        },
        border: Border {
            radius: RADIUS_CTRL.into(),
            ..Default::default()
        },
        ..Default::default()
    }
}

fn segment_btn_style(selected: bool, status: button::Status) -> button::Style {
    if selected {
        let mut style = secondary_btn_style(status);
        style.background = Some(Background::Color(BG_PIZARRA_ELEV));
        style.text_color = PATINA;
        style
    } else {
        quiet_button(status)
    }
}

fn input_style(status: text_input::Status) -> text_input::Style {
    let border_col = match status {
        text_input::Status::Focused { .. } => PATINA,
        text_input::Status::Hovered => BORDER_FOCUS,
        text_input::Status::Active => BORDER_PIZARRA,
        text_input::Status::Disabled => BORDER_SUBTLE,
    };
    text_input::Style {
        background: Background::Color(BG_BASALTO_DEEP),
        border: Border {
            color: border_col,
            width: 1.0,
            radius: RADIUS_CTRL.into(),
        },
        icon: TEXT_MUTED,
        placeholder: TEXT_DIM,
        value: TEXT_HUESO,
        selection: Color { a: 0.32, ..PATINA },
    }
}

fn pick_list_style(status: pick_list::Status) -> pick_list::Style {
    let (bg, border_col, handle_col) = match status {
        pick_list::Status::Opened { .. } => (BG_BASALTO_DEEP, PATINA, PATINA),
        pick_list::Status::Hovered => (BG_BASALTO, BORDER_FOCUS, TEXT_HUESO),
        pick_list::Status::Active => (BG_BASALTO_DEEP, BORDER_PIZARRA, TEXT_MUTED),
    };
    pick_list::Style {
        text_color: TEXT_HUESO,
        placeholder_color: TEXT_DIM,
        handle_color: handle_col,
        background: Background::Color(bg),
        border: Border {
            color: border_col,
            width: 1.0,
            radius: RADIUS_CTRL.into(),
        },
    }
}

fn pick_menu_style() -> iced::overlay::menu::Style {
    iced::overlay::menu::Style {
        background: Background::Color(BG_BASALTO_DEEP),
        border: Border {
            color: BORDER_PIZARRA,
            width: 1.0,
            radius: RADIUS_CTRL.into(),
        },
        text_color: TEXT_HUESO,
        selected_text_color: BG_BASALTO_DEEP,
        selected_background: Background::Color(PATINA),
        shadow: Shadow {
            color: Color::from_rgba(0.0, 0.0, 0.0, 0.55),
            offset: Vector::new(0.0, 4.0),
            blur_radius: 12.0,
        },
    }
}

fn checkbox_style(status: checkbox::Status) -> checkbox::Style {
    let (checked, hovered, disabled) = match status {
        checkbox::Status::Active { is_checked } => (is_checked, false, false),
        checkbox::Status::Hovered { is_checked } => (is_checked, true, false),
        checkbox::Status::Disabled { is_checked } => (is_checked, false, true),
    };
    let (bg, border_col) = if disabled {
        (BG_BASALTO_DEEP, BORDER_SUBTLE)
    } else if checked {
        (
            if hovered { PATINA_HOVER } else { PATINA },
            if hovered { PATINA_HOVER } else { PATINA },
        )
    } else {
        (
            BG_BASALTO_DEEP,
            if hovered { PATINA } else { BORDER_PIZARRA },
        )
    };
    checkbox::Style {
        background: Background::Color(bg),
        icon_color: BG_BASALTO_DEEP,
        border: Border {
            color: border_col,
            width: 1.0,
            radius: RADIUS_CTRL.into(),
        },
        text_color: Some(if disabled { TEXT_DIM } else { TEXT_HUESO }),
    }
}

#[cfg(any(target_os = "macos", test))]
fn has_macos_vulkan_files(root: &Path) -> bool {
    root.join("lib/libvulkan.1.dylib").is_file()
        || root.join("share/vulkan/icd.d/MoltenVK_icd.json").is_file()
        || root.join("etc/vulkan/icd.d/MoltenVK_icd.json").is_file()
}

#[cfg(any(target_os = "macos", test))]
fn detect_macos_vulkan_sdk_in(
    env_sdk: Option<&str>,
    home_dir: Option<&Path>,
    system_prefixes: &[&Path],
) -> Option<PathBuf> {
    if let Some(sdk) = env_sdk.filter(|s| !s.trim().is_empty()) {
        let p = PathBuf::from(sdk);
        if p.is_dir() {
            return Some(p);
        }
    }

    if let Some(home) = home_dir {
        let sdk_parent = home.join("VulkanSDK");
        if let Ok(entries) = std::fs::read_dir(&sdk_parent) {
            let mut candidates: Vec<PathBuf> = entries
                .flatten()
                .map(|e| e.path().join("macOS"))
                .filter(|p| p.is_dir() && has_macos_vulkan_files(p))
                .collect();
            candidates.sort();
            if let Some(latest) = candidates.pop() {
                return Some(latest);
            }
        }
    }

    for prefix in system_prefixes {
        if has_macos_vulkan_files(prefix) {
            return Some(prefix.to_path_buf());
        }
    }

    None
}

#[cfg(any(target_os = "macos", test))]
fn detect_macos_vulkan_sdk_for_workspace(
    workspace_root: Option<&Path>,
    env_sdk: Option<&str>,
    home_dir: Option<&Path>,
    system_prefixes: &[&Path],
) -> Option<PathBuf> {
    if let Some(root) = workspace_root {
        let local = root.join("tools").join("vulkan");
        if local.is_dir() && has_macos_vulkan_files(&local) {
            return Some(local);
        }
    }
    detect_macos_vulkan_sdk_in(env_sdk, home_dir, system_prefixes)
}

#[cfg(target_os = "macos")]
fn configure_macos_vulkan_env(cmd: &mut Command, root_dir: &Path) -> Option<String> {
    let env_sdk = std::env::var("VULKAN_SDK").ok();
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let system_prefixes = [Path::new("/usr/local"), Path::new("/opt/homebrew")];
    let local_sdk = root_dir.join("tools").join("vulkan");
    let sdk_root = detect_macos_vulkan_sdk_for_workspace(
        Some(root_dir),
        env_sdk.as_deref(),
        home.as_deref(),
        &system_prefixes,
    )?;

    let using_local_sdk = sdk_root == local_sdk;
    if using_local_sdk || env_sdk.as_deref().map_or(true, |v| v.trim().is_empty()) {
        cmd.env("VULKAN_SDK", &sdk_root);
    }

    let mut configured = vec![format!("SDK={}", sdk_root.display())];

    let lib_dir = sdk_root.join("lib");
    // Use DYLD_FALLBACK_LIBRARY_PATH (never DYLD_LIBRARY_PATH) so Apple's ImageIO
    // never loads non-system image dylibs over system frameworks on macOS.
    if lib_dir.is_dir() {
        let existing = std::env::var("DYLD_FALLBACK_LIBRARY_PATH").ok();
        let new_dyld = match existing.filter(|v| !v.is_empty()) {
            Some(prev) if !prev.split(':').any(|p| Path::new(p) == lib_dir) => {
                format!("{}:{prev}", lib_dir.display())
            }
            Some(prev) => prev,
            None => lib_dir.display().to_string(),
        };
        cmd.env("DYLD_FALLBACK_LIBRARY_PATH", &new_dyld);
        configured.push(format!("DYLD_FALLBACK_LIBRARY_PATH={new_dyld}"));
    }

    if using_local_sdk
        || (std::env::var_os("VK_ICD_FILENAMES").is_none()
            && std::env::var_os("VK_DRIVER_FILES").is_none())
    {
        let icd_candidates = [
            sdk_root.join("share/vulkan/icd.d/MoltenVK_icd.json"),
            sdk_root.join("etc/vulkan/icd.d/MoltenVK_icd.json"),
            PathBuf::from("/usr/local/share/vulkan/icd.d/MoltenVK_icd.json"),
            PathBuf::from("/usr/local/etc/vulkan/icd.d/MoltenVK_icd.json"),
            PathBuf::from("/opt/homebrew/share/vulkan/icd.d/MoltenVK_icd.json"),
            PathBuf::from("/opt/homebrew/etc/vulkan/icd.d/MoltenVK_icd.json"),
        ];
        if let Some(icd) = icd_candidates.into_iter().find(|p| p.is_file()) {
            cmd.env("VK_ICD_FILENAMES", &icd);
            configured.push(format!("VK_ICD_FILENAMES={}", icd.display()));
        }
    }

    let layers_dir = sdk_root.join("share/vulkan/explicit_layer.d");
    if layers_dir.is_dir() && (using_local_sdk || std::env::var_os("VK_LAYER_PATH").is_none()) {
        cmd.env("VK_LAYER_PATH", &layers_dir);
    }

    Some(configured.join(" · "))
}

#[cfg(any(target_os = "windows", test))]
fn has_windows_vulkan_files(root: &Path) -> bool {
    for sub in ["Bin", "bin"] {
        let dir = root.join(sub);
        if dir.join("vulkan-1.dll").is_file()
            || dir.join("slangc.exe").is_file()
            || dir.join("VkLayer_khronos_validation.json").is_file()
        {
            return true;
        }
    }
    false
}

#[cfg(any(target_os = "windows", test))]
fn detect_windows_vulkan_sdk_in(
    env_sdk: Option<&str>,
    system_sdk_parent: &Path,
) -> Option<PathBuf> {
    if let Some(sdk) = env_sdk.map(str::trim).filter(|s| !s.is_empty()) {
        let p = PathBuf::from(sdk);
        if p.is_dir() {
            return Some(p);
        }
    }
    if let Ok(entries) = std::fs::read_dir(system_sdk_parent) {
        let mut candidates: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_dir() && has_windows_vulkan_files(p))
            .collect();
        candidates.sort();
        if let Some(latest) = candidates.pop() {
            return Some(latest);
        }
    }
    None
}

#[cfg(any(target_os = "windows", test))]
fn detect_windows_vulkan_sdk_for_workspace(
    workspace_root: Option<&Path>,
    env_sdk: Option<&str>,
    system_sdk_parent: &Path,
) -> Option<PathBuf> {
    if let Some(root) = workspace_root {
        let local = root.join("tools").join("vulkan");
        if local.is_dir() && has_windows_vulkan_files(&local) {
            return Some(local);
        }
    }
    detect_windows_vulkan_sdk_in(env_sdk, system_sdk_parent)
}

#[cfg(target_os = "windows")]
fn configure_windows_vulkan_env(cmd: &mut Command, root_dir: &Path) -> Option<String> {
    let env_sdk = std::env::var("VULKAN_SDK").ok();
    let local_sdk = root_dir.join("tools").join("vulkan");
    let sdk_root = detect_windows_vulkan_sdk_for_workspace(
        Some(root_dir),
        env_sdk.as_deref(),
        Path::new(r"C:\VulkanSDK"),
    )?;

    let using_local_sdk = sdk_root == local_sdk;
    if using_local_sdk || env_sdk.as_deref().map_or(true, |v| v.trim().is_empty()) {
        cmd.env("VULKAN_SDK", &sdk_root);
    }

    let mut configured = vec![format!("SDK={}", sdk_root.display())];

    let bin_dir = ["Bin", "bin"]
        .into_iter()
        .map(|s| sdk_root.join(s))
        .find(|d| d.is_dir());
    if let Some(bin) = &bin_dir {
        let existing = std::env::var("PATH").ok();
        let new_path = match existing.filter(|v| !v.is_empty()) {
            Some(prev) if !prev.split(';').any(|p| Path::new(p) == bin) => {
                format!("{};{prev}", bin.display())
            }
            Some(prev) => prev,
            None => bin.display().to_string(),
        };
        cmd.env("PATH", &new_path);

        if bin.join("VkLayer_khronos_validation.json").is_file()
            && (using_local_sdk || std::env::var_os("VK_LAYER_PATH").is_none())
        {
            cmd.env("VK_LAYER_PATH", bin);
            configured.push(format!("VK_LAYER_PATH={}", bin.display()));
        }
    }

    Some(configured.join(" · "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_vulkan_sdk_detection_prefers_env_then_newest_home_sdk() {
        let base = std::env::temp_dir().join(format!(
            "tessera_launcher_macos_sdk_test_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&base);
        let old_sdk = base.join("VulkanSDK/1.3.290.0/macOS/share/vulkan/icd.d");
        let new_sdk = base.join("VulkanSDK/1.4.309.0/macOS/share/vulkan/icd.d");
        std::fs::create_dir_all(&old_sdk).unwrap();
        std::fs::create_dir_all(&new_sdk).unwrap();
        std::fs::write(old_sdk.join("MoltenVK_icd.json"), "{}").unwrap();
        std::fs::write(new_sdk.join("MoltenVK_icd.json"), "{}").unwrap();

        let detected = detect_macos_vulkan_sdk_in(None, Some(&base), &[]);
        assert_eq!(detected, Some(base.join("VulkanSDK/1.4.309.0/macOS")));

        let env_dir = base.join("custom_sdk");
        std::fs::create_dir_all(&env_dir).unwrap();
        let env_detected = detect_macos_vulkan_sdk_in(env_dir.to_str(), Some(&base), &[]);
        assert_eq!(env_detected, Some(env_dir));

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn macos_vulkan_sdk_for_workspace_prefers_local_tools_vulkan() {
        let base = std::env::temp_dir().join(format!(
            "tessera_launcher_workspace_sdk_test_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&base);
        let local_icd = base.join("workspace/tools/vulkan/share/vulkan/icd.d");
        let home_icd = base.join("home/VulkanSDK/1.4.309.0/macOS/share/vulkan/icd.d");
        let env_dir = base.join("env_sdk");
        std::fs::create_dir_all(&local_icd).unwrap();
        std::fs::create_dir_all(&home_icd).unwrap();
        std::fs::create_dir_all(&env_dir).unwrap();
        std::fs::write(local_icd.join("MoltenVK_icd.json"), "{}").unwrap();
        std::fs::write(home_icd.join("MoltenVK_icd.json"), "{}").unwrap();

        let detected = detect_macos_vulkan_sdk_for_workspace(
            Some(&base.join("workspace")),
            env_dir.to_str(),
            Some(&base.join("home")),
            &[],
        );
        assert_eq!(detected, Some(base.join("workspace/tools/vulkan")));

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn windows_vulkan_sdk_for_workspace_prefers_local_tools_then_env_then_c_vulkansdk() {
        let base = std::env::temp_dir().join(format!(
            "tessera_launcher_windows_sdk_test_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&base);
        let ws = base.join("workspace");
        let local_bin = ws.join("tools/vulkan/Bin");
        let env_dir = base.join("env_sdk");
        let sys_root = base.join("VulkanSDK");
        let old_sys = sys_root.join("1.3.290.0/Bin");
        let new_sys = sys_root.join("1.4.309.0/Bin");

        std::fs::create_dir_all(&local_bin).unwrap();
        std::fs::create_dir_all(&env_dir).unwrap();
        std::fs::create_dir_all(&old_sys).unwrap();
        std::fs::create_dir_all(&new_sys).unwrap();
        std::fs::write(local_bin.join("vulkan-1.dll"), b"").unwrap();
        std::fs::write(old_sys.join("vulkan-1.dll"), b"").unwrap();
        std::fs::write(new_sys.join("vulkan-1.dll"), b"").unwrap();

        // 1. Local tools/vulkan wins over env and system SDKs
        assert_eq!(
            detect_windows_vulkan_sdk_for_workspace(Some(&ws), env_dir.to_str(), &sys_root),
            Some(ws.join("tools/vulkan"))
        );
        // 2. Without local tools/vulkan, env_sdk wins over C:\VulkanSDK
        assert_eq!(
            detect_windows_vulkan_sdk_for_workspace(None, env_dir.to_str(), &sys_root),
            Some(env_dir)
        );
        // 3. Without local or env, newest C:\VulkanSDK version wins
        assert_eq!(
            detect_windows_vulkan_sdk_for_workspace(None, None, &sys_root),
            Some(sys_root.join("1.4.309.0"))
        );

        let _ = std::fs::remove_dir_all(&base);
    }
}
