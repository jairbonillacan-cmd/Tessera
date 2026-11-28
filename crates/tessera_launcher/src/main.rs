use devand_core::config::{FpsLimit, GameSettings, Language};
use devand_core::launch::LaunchOptions;
use devand_core::paths::AppPaths;
use devand_core::world_meta::{
    create_world, delete_world, ensure_default_world, list_worlds, reset_world_chunks, WorldMeta,
};
use devand_core::{ENGINE_NAME, ENGINE_VERSION, GAME_NAME, STUDIO_DOMAIN, STUDIO_NAME};
use iced::widget::{
    button, checkbox, column, container, image, pick_list, row, scrollable, slider, space, stack,
    text, text_input,
};
use iced::{Alignment, Background, Border, Color, ContentFit, Element, Length, Shadow, Subscription, Task, Theme, Vector};
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

// Devand Obsidian/Slate + Warm Amber + Emerald Palette
const BG_DEEP: Color = Color::from_rgb(0.043, 0.055, 0.082);
const BG_SIDEBAR: Color = Color::from_rgb(0.067, 0.086, 0.125);
const BG_CARD: Color = Color::from_rgb(0.094, 0.122, 0.176);
const BG_ELEVATED: Color = Color::from_rgb(0.125, 0.161, 0.227);
const BORDER_SUBTLE: Color = Color::from_rgb(0.180, 0.227, 0.314);
const TEXT_PRIMARY: Color = Color::from_rgb(0.953, 0.965, 0.988);
const TEXT_MUTED: Color = Color::from_rgb(0.580, 0.647, 0.753);
const AMBER: Color = Color::from_rgb(0.961, 0.620, 0.043);
const EMERALD: Color = Color::from_rgb(0.063, 0.725, 0.506);
const EMERALD_HOVER: Color = Color::from_rgb(0.118, 0.816, 0.580);
const DANGER_BG: Color = Color::from_rgb(0.240, 0.105, 0.125);
const DANGER_TEXT: Color = Color::from_rgb(0.988, 0.647, 0.647);

const RESOLUTIONS: [[u32; 2]; 4] = [
    [1280, 720],
    [1600, 900],
    [1920, 1080],
    [2560, 1440],
];

fn main() -> iced::Result {
    iced::application(LauncherApp::boot, LauncherApp::update, LauncherApp::view)
        .title("Tessera Launcher  ·  Devand")
        .theme(LauncherApp::theme)
        .subscription(LauncherApp::subscription)
        .window_size(iced::Size::new(1120.0, 690.0))
        .run()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Play,
    Worlds,
    Settings,
    Console,
}

#[derive(Debug, Clone)]
enum Message {
    SelectTab(Tab),
    SelectWorldName(String),
    ToggleSkipMenu(bool),
    ToggleLaunchDebugHud(bool),
    LaunchGame(Option<String>),
    NewWorldNameChanged(String),
    NewWorldSeedChanged(String),
    CreateWorld,
    ResetWorld(String),
    DeleteWorld(String),
    PlayerNameChanged(String),
    ResolutionSelected(String),
    FpsLimitSelected(String),
    ToggleFullscreen(bool),
    ToggleVsync(bool),
    ToggleHeadBob(bool),
    RenderDistanceChanged(u32),
    FovChanged(f32),
    SensitivityChanged(f32),
    LanguageSelected(Language),
    SaveSettings,
    ClearLogs,
    PollProcess,
}

struct SharedLogs {
    lines: Vec<String>,
    running: bool,
}

struct LauncherApp {
    paths: AppPaths,
    settings: GameSettings,
    worlds: Vec<WorldMeta>,
    selected_world_id: String,
    tab: Tab,
    skip_menu: bool,
    hero_path: PathBuf,
    new_world_name: String,
    new_world_seed: String,
    status_banner: String,
    logs: Arc<Mutex<SharedLogs>>,
}

impl LauncherApp {
    fn boot() -> (Self, Task<Message>) {
        let paths = AppPaths::discover();
        let _ = paths.ensure_runtime_dirs();
        let mut settings = GameSettings::load_or_default(&paths.settings_file);
        let default_world = ensure_default_world(&paths.worlds_dir).ok();
        let worlds = list_worlds(&paths.worlds_dir);

        let selected_world_id = settings
            .last_world_id
            .clone()
            .filter(|id| worlds.iter().any(|w| &w.id == id))
            .or_else(|| worlds.first().map(|w| w.id.clone()))
            .or_else(|| default_world.map(|w| w.id))
            .unwrap_or_else(|| "flat-playground".to_string());

        settings.last_world_id = Some(selected_world_id.clone());
        let hero_path = paths.assets_dir.join("launcher").join("hero_banner.jpg");

        let logs = Arc::new(Mutex::new(SharedLogs {
            lines: vec![
                format!("[Devand Launcher] {GAME_NAME} {ENGINE_VERSION} ({ENGINE_NAME} · Vulkan 1.4)"),
                format!("[Devand Launcher] Workspace root: {}", paths.root_dir.display()),
                format!("[Devand Launcher] Ready — {} world(s) discovered.", worlds.len()),
            ],
            running: false,
        }));

        (
            Self {
                paths,
                settings,
                worlds,
                selected_world_id,
                tab: Tab::Play,
                skip_menu: false,
                hero_path,
                new_world_name: String::new(),
                new_world_seed: "20261127".to_string(),
                status_banner: format!("Ready to launch {GAME_NAME}"),
                logs,
            },
            Task::none(),
        )
    }

    fn theme(&self) -> Theme {
        Theme::Dark
    }

    fn subscription(&self) -> Subscription<Message> {
        iced::time::every(Duration::from_millis(250)).map(|_| Message::PollProcess)
    }

    fn log(&self, line: impl Into<String>) {
        if let Ok(mut guard) = self.logs.lock() {
            guard.lines.push(line.into());
            if guard.lines.len() > 500 {
                let excess = guard.lines.len() - 500;
                guard.lines.drain(0..excess);
            }
        }
    }

    fn is_running(&self) -> bool {
        self.logs.lock().map(|g| g.running).unwrap_or(false)
    }

    fn find_client_binary(&self) -> Option<PathBuf> {
        let exe_name = if cfg!(windows) {
            "tessera_client.exe"
        } else {
            "tessera_client"
        };

        // 1. Sibling binary right next to tessera_launcher.exe
        if let Ok(cur_exe) = std::env::current_exe() {
            if let Some(dir) = cur_exe.parent() {
                let sibling = dir.join(exe_name);
                if sibling.is_file() {
                    return Some(sibling);
                }
            }
        }
        // 2. CARGO_TARGET_DIR if configured on host
        if let Ok(target_dir) = std::env::var("CARGO_TARGET_DIR") {
            let td = PathBuf::from(target_dir);
            for profile in ["release", "debug"] {
                let candidate = td.join(profile).join(exe_name);
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
        // 3. Workspace target/release or target/debug
        for profile in ["release", "debug"] {
            let candidate = self.paths.root_dir.join("target").join(profile).join(exe_name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
        None
    }

    fn launch_client(&mut self, override_world: Option<String>) {
        if self.is_running() {
            self.status_banner = "Tessera is already running.".to_string();
            return;
        }

        let world_id = override_world.unwrap_or_else(|| self.selected_world_id.clone());
        self.selected_world_id = world_id.clone();
        self.settings.last_world_id = Some(world_id.clone());
        let _ = self.settings.save(&self.paths.settings_file);

        let Some(client_exe) = self.find_client_binary() else {
            self.status_banner =
                "tessera_client binary not found. Build with `cargo build --workspace`.".to_string();
            self.log("[Error] Could not find tessera_client executable.");
            return;
        };

        let opts = LaunchOptions {
            world_id: Some(world_id),
            skip_menu: self.skip_menu,
            skip_intro: false,
            debug_hud: self.settings.show_debug_hud.then_some(true),
            width: Some(self.settings.resolution[0]),
            height: Some(self.settings.resolution[1]),
            fullscreen: Some(self.settings.fullscreen),
            vsync: Some(self.settings.vsync),
            max_fps: Some(match self.settings.fps_limit {
                FpsLimit::Unlimited => 0,
                FpsLimit::Cap(v) => v,
            }),
            render_distance: Some(self.settings.render_distance),
            ..Default::default()
        };
        let args = opts.to_args();

        self.log(format!(
            "[Launch] {} {}",
            client_exe.display(),
            args.join(" ")
        ));

        match Command::new(&client_exe)
            .args(&args)
            .current_dir(&self.paths.root_dir)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
        {
            Ok(mut child) => {
                self.status_banner = format!("Running {GAME_NAME}...");
                if let Ok(mut g) = self.logs.lock() {
                    g.running = true;
                }

                let logs_stdout = Arc::clone(&self.logs);
                if let Some(stdout) = child.stdout.take() {
                    std::thread::spawn(move || {
                        let reader = BufReader::new(stdout);
                        for line in reader.lines().map_while(Result::ok) {
                            if let Ok(mut g) = logs_stdout.lock() {
                                g.lines.push(line);
                            }
                        }
                    });
                }

                let logs_stderr = Arc::clone(&self.logs);
                if let Some(stderr) = child.stderr.take() {
                    std::thread::spawn(move || {
                        let reader = BufReader::new(stderr);
                        for line in reader.lines().map_while(Result::ok) {
                            if let Ok(mut g) = logs_stderr.lock() {
                                g.lines.push(format!("[stderr] {line}"));
                            }
                        }
                    });
                }

                let logs_wait = Arc::clone(&self.logs);
                std::thread::spawn(move || {
                    let status = child.wait();
                    if let Ok(mut g) = logs_wait.lock() {
                        g.running = false;
                        match status {
                            Ok(s) => g.lines.push(format!("[Process] Tessera exited ({s})")),
                            Err(e) => g.lines.push(format!("[Process] Wait error: {e}")),
                        }
                    }
                });
            }
            Err(e) => {
                self.status_banner = format!("Failed to launch client: {e}");
                self.log(format!("[Error] Launch failed: {e}"));
            }
        }
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::SelectTab(tab) => {
                self.tab = tab;
                if tab == Tab::Worlds || tab == Tab::Play {
                    self.worlds = list_worlds(&self.paths.worlds_dir);
                }
            }
            Message::SelectWorldName(name) => {
                if let Some(w) = self.worlds.iter().find(|w| w.name == name) {
                    self.selected_world_id = w.id.clone();
                }
            }
            Message::ToggleSkipMenu(v) => self.skip_menu = v,
            Message::ToggleLaunchDebugHud(v) => self.settings.show_debug_hud = v,
            Message::LaunchGame(world_override) => self.launch_client(world_override),
            Message::NewWorldNameChanged(v) => self.new_world_name = v,
            Message::NewWorldSeedChanged(v) => self.new_world_seed = v,
            Message::CreateWorld => {
                let seed = self.new_world_seed.trim().parse::<u64>().unwrap_or(20261127);
                let name = if self.new_world_name.trim().is_empty() {
                    "New Flat World"
                } else {
                    self.new_world_name.trim()
                };
                match create_world(&self.paths.worlds_dir, name, seed) {
                    Ok(meta) => {
                        self.selected_world_id = meta.id.clone();
                        self.worlds = list_worlds(&self.paths.worlds_dir);
                        self.new_world_name.clear();
                        self.status_banner = format!("Created world '{}'", meta.name);
                        self.log(format!("[Worlds] Created '{}' (seed {})", meta.name, meta.seed));
                    }
                    Err(e) => self.status_banner = format!("Failed to create world: {e}"),
                }
            }
            Message::ResetWorld(id) => {
                match reset_world_chunks(&self.paths.worlds_dir, &id) {
                    Ok(()) => {
                        self.worlds = list_worlds(&self.paths.worlds_dir);
                        self.status_banner = format!("Reset flat world '{id}'");
                        self.log(format!("[Worlds] Reset chunks for '{id}'"));
                    }
                    Err(e) => self.status_banner = format!("Reset failed: {e}"),
                }
            }
            Message::DeleteWorld(id) => {
                if self.worlds.len() <= 1 {
                    self.status_banner = "Cannot delete the last remaining world.".to_string();
                } else if let Ok(()) = delete_world(&self.paths.worlds_dir, &id) {
                    self.worlds = list_worlds(&self.paths.worlds_dir);
                    if self.selected_world_id == id {
                        if let Some(first) = self.worlds.first() {
                            self.selected_world_id = first.id.clone();
                        }
                    }
                    self.status_banner = format!("Deleted world '{id}'");
                    self.log(format!("[Worlds] Deleted '{id}'"));
                }
            }
            Message::PlayerNameChanged(v) => self.settings.player_name = v,
            Message::ResolutionSelected(res) => {
                let parts: Vec<u32> = res.split('x').filter_map(|p| p.parse().ok()).collect();
                if parts.len() == 2 {
                    self.settings.resolution = [parts[0], parts[1]];
                }
            }
            Message::FpsLimitSelected(label) => {
                self.settings.fps_limit = FpsLimit::from_label(&label);
                if self.settings.fps_limit == FpsLimit::Unlimited {
                    self.settings.vsync = false;
                }
            }
            Message::ToggleFullscreen(v) => self.settings.fullscreen = v,
            Message::ToggleVsync(v) => self.settings.vsync = v,
            Message::ToggleHeadBob(v) => self.settings.head_bob = v,
            Message::RenderDistanceChanged(v) => self.settings.render_distance = v,
            Message::FovChanged(v) => self.settings.fov_degrees = v,
            Message::SensitivityChanged(v) => self.settings.mouse_sensitivity = v,
            Message::LanguageSelected(lang) => self.settings.language = lang,
            Message::SaveSettings => match self.settings.save(&self.paths.settings_file) {
                Ok(()) => {
                    self.status_banner = "Settings saved to config/settings.ron".to_string();
                    self.log("[Settings] Saved settings.ron");
                }
                Err(e) => self.status_banner = format!("Save failed: {e}"),
            },
            Message::ClearLogs => {
                if let Ok(mut g) = self.logs.lock() {
                    g.lines.clear();
                }
            }
            Message::PollProcess => {
                if !self.is_running() && self.status_banner.starts_with("Running") {
                    self.status_banner = format!("Ready to launch {GAME_NAME}");
                    self.worlds = list_worlds(&self.paths.worlds_dir);
                    self.settings = GameSettings::load_or_default(&self.paths.settings_file);
                }
            }
        }
        Task::none()
    }

    fn view(&self) -> Element<'_, Message> {
        let sidebar = self.view_sidebar();
        let body = match self.tab {
            Tab::Play => self.view_play_tab(),
            Tab::Worlds => self.view_worlds_tab(),
            Tab::Settings => self.view_settings_tab(),
            Tab::Console => self.view_console_tab(),
        };

        let root = row![sidebar, body]
            .width(Length::Fill)
            .height(Length::Fill);

        container(root)
            .width(Length::Fill)
            .height(Length::Fill)
            .style(|_| container::Style {
                background: Some(Background::Color(BG_DEEP)),
                text_color: Some(TEXT_PRIMARY),
                ..Default::default()
            })
            .into()
    }

    fn view_sidebar(&self) -> Element<'_, Message> {
        let brand = column![
            text(STUDIO_NAME.to_uppercase())
                .size(12)
                .color(AMBER),
            text(GAME_NAME.to_uppercase())
                .size(28)
                .color(TEXT_PRIMARY),
            text(format!("{ENGINE_NAME} · Vulkan 1.4"))
                .size(11)
                .color(TEXT_MUTED),
        ]
        .spacing(2);

        let nav = column![
            self.nav_button("Play", Tab::Play),
            self.nav_button("Worlds", Tab::Worlds),
            self.nav_button("Settings", Tab::Settings),
            self.nav_button(
                if self.is_running() {
                    "Console  ●"
                } else {
                    "Console"
                },
                Tab::Console
            ),
        ]
        .spacing(6);

        let footer = column![
            container(
                column![
                    text(format!("Build {ENGINE_VERSION}"))
                        .size(11.5)
                        .color(TEXT_PRIMARY),
                    text("Flat Playground · Milestone 1")
                        .size(10.5)
                        .color(TEXT_MUTED),
                    text(STUDIO_DOMAIN)
                        .size(10.5)
                        .color(AMBER),
                ]
                .spacing(3),
            )
            .padding(12)
            .width(Length::Fill)
            .style(|_| card_style(BG_CARD, BORDER_SUBTLE, 8.0)),
        ];

        container(
            column![brand, space::vertical().height(26), nav, space::vertical(), footer]
                .spacing(4)
                .height(Length::Fill),
        )
        .width(Length::Fixed(232.0))
        .height(Length::Fill)
        .padding(20)
        .style(|_| container::Style {
            background: Some(Background::Color(BG_SIDEBAR)),
            border: Border {
                color: BORDER_SUBTLE,
                width: 1.0,
                radius: 0.0.into(),
            },
            ..Default::default()
        })
        .into()
    }

    fn nav_button<'a>(&self, label: &'a str, target: Tab) -> Element<'a, Message> {
        let active = self.tab == target;
        button(
            row![
                container(space::horizontal().width(3.0))
                    .height(Length::Fixed(18.0))
                    .style(move |_| container::Style {
                        background: Some(Background::Color(if active {
                            AMBER
                        } else {
                            Color::TRANSPARENT
                        })),
                        border: Border {
                            radius: 2.0.into(),
                            ..Default::default()
                        },
                        ..Default::default()
                    }),
                text(label)
                    .size(15)
                    .color(if active { TEXT_PRIMARY } else { TEXT_MUTED }),
            ]
            .spacing(10)
            .align_y(Alignment::Center),
        )
        .width(Length::Fill)
        .padding([10, 12])
        .on_press(Message::SelectTab(target))
        .style(move |_, status| {
            let bg = if active {
                BG_ELEVATED
            } else if matches!(status, button::Status::Hovered) {
                BG_CARD
            } else {
                Color::TRANSPARENT
            };
            button::Style {
                background: Some(Background::Color(bg)),
                text_color: TEXT_PRIMARY,
                border: Border {
                    color: if active {
                        BORDER_SUBTLE
                    } else {
                        Color::TRANSPARENT
                    },
                    width: 1.0,
                    radius: 8.0.into(),
                },
                ..Default::default()
            }
        })
        .into()
    }

    fn view_play_tab(&self) -> Element<'_, Message> {
        let hero_img: Element<'_, Message> = if self.hero_path.is_file() {
            image(&self.hero_path)
                .width(Length::Fill)
                .height(Length::Fill)
                .content_fit(ContentFit::Cover)
                .into()
        } else {
            container(space::vertical())
                .width(Length::Fill)
                .height(Length::Fill)
                .style(|_| card_style(BG_CARD, BORDER_SUBTLE, 0.0))
                .into()
        };

        let hero_overlay = container(
            column![
                space::vertical(),
                container(
                    column![
                        text("DEVAND ENGINE  ·  VULKAN 1.4  ·  SLANG SHADERS")
                            .size(11.5)
                            .color(AMBER),
                        text(GAME_NAME)
                            .size(44)
                            .color(TEXT_PRIMARY),
                        text(
                            "Next-gen voxel survival crafted in Rust — 32³ palette chunks, Binary Greedy Meshing, sub-voxel detail, dynamic warm lighting & 60 Hz Swept-AABB physics."
                        )
                        .size(13.5)
                        .color(Color::from_rgb(0.84, 0.88, 0.94)),
                    ]
                    .spacing(6),
                )
                .padding([20, 26])
                .width(Length::Fill)
                .style(|_| container::Style {
                    background: Some(Background::Color(Color::from_rgba(0.04, 0.05, 0.08, 0.80))),
                    ..Default::default()
                }),
            ]
            .height(Length::Fill),
        )
        .width(Length::Fill)
        .height(Length::Fill);

        let hero_card = container(stack![hero_img, hero_overlay])
            .width(Length::Fill)
            .height(Length::FillPortion(6))
            .clip(true)
            .style(|_| card_style(BG_CARD, BORDER_SUBTLE, 12.0));

        // Bottom Minecraft-style launch dock
        let world_names: Vec<String> = self.worlds.iter().map(|w| w.name.clone()).collect();
        let active_world_name = self
            .worlds
            .iter()
            .find(|w| w.id == self.selected_world_id)
            .map(|w| w.name.clone())
            .or_else(|| world_names.first().cloned());

        let world_picker = column![
            text("ACTIVE WORLD").size(10.5).color(TEXT_MUTED),
            pick_list(world_names, active_world_name, Message::SelectWorldName)
                .width(Length::Fixed(230.0))
                .padding([8, 12]),
        ]
        .spacing(5);

        let quick_toggles = column![
            checkbox(self.skip_menu)
                .label("Skip live menu (enter world immediately)")
                .on_toggle(Message::ToggleSkipMenu)
                .size(16)
                .text_size(12.5),
            checkbox(self.settings.show_debug_hud)
                .label("Start with F3 Telemetry HUD")
                .on_toggle(Message::ToggleLaunchDebugHud)
                .size(16)
                .text_size(12.5),
        ]
        .spacing(8);

        let running = self.is_running();
        let play_label = if running {
            "RUNNING..."
        } else {
            "▶  PLAY TESSERA"
        };
        let play_btn = button(
            container(
                text(play_label)
                    .size(18)
                    .color(Color::from_rgb(0.03, 0.11, 0.08)),
            )
            .center_x(Length::Fill)
            .center_y(Length::Fill),
        )
        .width(Length::Fixed(235.0))
        .height(Length::Fixed(54.0))
        .on_press_maybe((!running).then_some(Message::LaunchGame(None)))
        .style(move |_, status| {
            let bg = if running {
                Color::from_rgb(0.25, 0.32, 0.36)
            } else if matches!(status, button::Status::Hovered) {
                EMERALD_HOVER
            } else {
                EMERALD
            };
            button::Style {
                background: Some(Background::Color(bg)),
                text_color: Color::from_rgb(0.03, 0.11, 0.08),
                border: Border {
                    color: Color::from_rgba(1.0, 1.0, 1.0, 0.18),
                    width: 1.0,
                    radius: 10.0.into(),
                },
                shadow: Shadow {
                    color: Color::from_rgba(0.06, 0.72, 0.50, 0.25),
                    offset: Vector::new(0.0, 4.0),
                    blur_radius: 16.0,
                },
                ..Default::default()
            }
        });

        let dock = container(
            column![
                row![
                    world_picker,
                    space::horizontal().width(20),
                    quick_toggles,
                    space::horizontal(),
                    play_btn,
                ]
                .align_y(Alignment::Center),
                row![
                    text(&self.status_banner).size(12).color(TEXT_MUTED),
                    space::horizontal(),
                    text(format!(
                        "{}x{} · {} · {} chunks",
                        self.settings.resolution[0],
                        self.settings.resolution[1],
                        if self.settings.vsync {
                            "VSync".to_string()
                        } else {
                            self.settings.fps_limit.label()
                        },
                        self.settings.render_distance
                    ))
                    .size(11.5)
                    .color(AMBER),
                ]
                .align_y(Alignment::Center),
            ]
            .spacing(12),
        )
        .padding([18, 22])
        .width(Length::Fill)
        .style(|_| card_style(BG_CARD, BORDER_SUBTLE, 12.0));

        column![hero_card, dock]
            .spacing(16)
            .padding(20)
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }

    fn view_worlds_tab(&self) -> Element<'_, Message> {
        let header = column![
            text("WORLDS MANAGER").size(12).color(AMBER),
            text("Flat Playgrounds & Zstd Storage").size(26).color(TEXT_PRIMARY),
        ]
        .spacing(4);

        let create_bar = container(
            row![
                text_input("New world name (e.g. Architecture Test)", &self.new_world_name)
                    .on_input(Message::NewWorldNameChanged)
                    .padding(10)
                    .width(Length::FillPortion(3)),
                text_input("Seed", &self.new_world_seed)
                    .on_input(Message::NewWorldSeedChanged)
                    .padding(10)
                    .width(Length::FillPortion(1)),
                button(text("+ Create World").size(14).color(Color::from_rgb(0.03, 0.11, 0.08)))
                    .padding([10, 18])
                    .on_press(Message::CreateWorld)
                    .style(|_, _| primary_btn_style(EMERALD)),
            ]
            .spacing(10)
            .align_y(Alignment::Center),
        )
        .padding(14)
        .width(Length::Fill)
        .style(|_| card_style(BG_CARD, BORDER_SUBTLE, 10.0));

        let mut list_col = column![].spacing(10);
        for w in &self.worlds {
            let is_selected = w.id == self.selected_world_id;
            let id_launch = w.id.clone();
            let id_reset = w.id.clone();
            let id_delete = w.id.clone();

            let card = container(
                row![
                    column![
                        text(&w.name).size(17).color(TEXT_PRIMARY),
                        text(format!(
                            "ID: {}  ·  Seed: {}  ·  Spawn ({:.1}, {:.1}, {:.1})",
                            w.id, w.seed, w.player_pos[0], w.player_pos[1], w.player_pos[2]
                        ))
                        .size(12)
                        .color(TEXT_MUTED),
                    ]
                    .spacing(4),
                    space::horizontal(),
                    button(text("Launch").size(13).color(Color::from_rgb(0.03, 0.11, 0.08)))
                        .padding([8, 16])
                        .on_press(Message::LaunchGame(Some(id_launch)))
                        .style(|_, _| primary_btn_style(EMERALD)),
                    button(text("Reset").size(13).color(TEXT_PRIMARY))
                        .padding([8, 14])
                        .on_press(Message::ResetWorld(id_reset))
                        .style(|_, _| secondary_btn_style()),
                    button(text("Delete").size(13).color(DANGER_TEXT))
                        .padding([8, 14])
                        .on_press(Message::DeleteWorld(id_delete))
                        .style(|_, _| danger_btn_style()),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            )
            .padding(14)
            .width(Length::Fill)
            .style(move |_| {
                card_style(
                    if is_selected { BG_ELEVATED } else { BG_CARD },
                    if is_selected { AMBER } else { BORDER_SUBTLE },
                    10.0,
                )
            });

            list_col = list_col.push(card);
        }

        column![
            header,
            create_bar,
            scrollable(list_col).height(Length::Fill),
            text(&self.status_banner).size(12).color(TEXT_MUTED),
        ]
        .spacing(14)
        .padding(24)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
    }

    fn view_settings_tab(&self) -> Element<'_, Message> {
        let header = column![
            text("ENGINE & CLIENT CONFIGURATION").size(12).color(AMBER),
            text("Graphics, Controls & Profile").size(26).color(TEXT_PRIMARY),
        ]
        .spacing(4);

        let res_options: Vec<String> = RESOLUTIONS
            .iter()
            .map(|[w, h]| format!("{w}x{h}"))
            .collect();
        let current_res = format!(
            "{}x{}",
            self.settings.resolution[0], self.settings.resolution[1]
        );
        let fps_options: Vec<String> = FpsLimit::PRESETS.iter().map(|p| p.label()).collect();
        let current_fps = self.settings.fps_limit.label();

        let form = container(
            column![
                row![
                    text("Player Name").width(Length::Fixed(180.0)).color(TEXT_MUTED),
                    text_input("Explorer", &self.settings.player_name)
                        .on_input(Message::PlayerNameChanged)
                        .padding(8)
                        .width(Length::Fixed(260.0)),
                ]
                .align_y(Alignment::Center),
                row![
                    text("Window Resolution").width(Length::Fixed(180.0)).color(TEXT_MUTED),
                    pick_list(res_options, Some(current_res), Message::ResolutionSelected)
                        .width(Length::Fixed(200.0))
                        .padding([7, 12]),
                    space::horizontal().width(18),
                    text("Max FPS").width(Length::Fixed(72.0)).color(TEXT_MUTED),
                    pick_list(fps_options, Some(current_fps), Message::FpsLimitSelected)
                        .width(Length::Fixed(210.0))
                        .padding([7, 12]),
                ]
                .align_y(Alignment::Center),
                row![
                    text("Display & Feel").width(Length::Fixed(180.0)).color(TEXT_MUTED),
                    row![
                        checkbox(self.settings.fullscreen)
                            .label("Borderless Fullscreen")
                            .on_toggle(Message::ToggleFullscreen),
                        checkbox(self.settings.vsync)
                            .label("VSync")
                            .on_toggle(Message::ToggleVsync),
                        checkbox(self.settings.head_bob)
                            .label("Head-Bob")
                            .on_toggle(Message::ToggleHeadBob),
                    ]
                    .spacing(18),
                ]
                .align_y(Alignment::Center),
                row![
                    text(format!("Render Distance ({} chunks)", self.settings.render_distance))
                        .width(Length::Fixed(220.0))
                        .color(TEXT_MUTED),
                    slider(4..=16, self.settings.render_distance, Message::RenderDistanceChanged)
                        .width(Length::Fixed(280.0)),
                ]
                .align_y(Alignment::Center),
                row![
                    text(format!("Field of View ({:.0}°)", self.settings.fov_degrees))
                        .width(Length::Fixed(220.0))
                        .color(TEXT_MUTED),
                    slider(60.0..=110.0, self.settings.fov_degrees, Message::FovChanged)
                        .width(Length::Fixed(280.0)),
                ]
                .align_y(Alignment::Center),
                row![
                    text(format!("Mouse Sensitivity ({:.2})", self.settings.mouse_sensitivity))
                        .width(Length::Fixed(220.0))
                        .color(TEXT_MUTED),
                    slider(0.04..=0.45, self.settings.mouse_sensitivity, Message::SensitivityChanged)
                        .step(0.01_f32)
                        .width(Length::Fixed(280.0)),
                ]
                .align_y(Alignment::Center),
                row![
                    text("UI Language").width(Length::Fixed(180.0)).color(TEXT_MUTED),
                    button(text("English").size(13))
                        .padding([7, 14])
                        .on_press(Message::LanguageSelected(Language::En))
                        .style(move |_, _| {
                            if self.settings.language == Language::En {
                                primary_btn_style(AMBER)
                            } else {
                                secondary_btn_style()
                            }
                        }),
                    button(text("Español").size(13))
                        .padding([7, 14])
                        .on_press(Message::LanguageSelected(Language::Es))
                        .style(move |_, _| {
                            if self.settings.language == Language::Es {
                                primary_btn_style(AMBER)
                            } else {
                                secondary_btn_style()
                            }
                        }),
                ]
                .spacing(10)
                .align_y(Alignment::Center),
                space::vertical().height(10),
                row![
                    button(
                        text("Save Settings")
                            .size(15)
                            .color(Color::from_rgb(0.03, 0.11, 0.08)),
                    )
                    .padding([10, 22])
                    .on_press(Message::SaveSettings)
                    .style(|_, _| primary_btn_style(EMERALD)),
                    text(&self.status_banner).size(12.5).color(TEXT_MUTED),
                ]
                .spacing(16)
                .align_y(Alignment::Center),
            ]
            .spacing(16),
        )
        .padding(22)
        .width(Length::Fill)
        .style(|_| card_style(BG_CARD, BORDER_SUBTLE, 12.0));

        column![header, form]
            .spacing(16)
            .padding(24)
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }

    fn view_console_tab(&self) -> Element<'_, Message> {
        let lines_snapshot: Vec<String> = self
            .logs
            .lock()
            .map(|g| g.lines.clone())
            .unwrap_or_default();

        let header = row![
            column![
                text("ENGINE OUTPUT & VULKAN DIAGNOSTICS").size(12).color(AMBER),
                text("Live Console").size(26).color(TEXT_PRIMARY),
            ]
            .spacing(4),
            space::horizontal(),
            button(text("Clear Logs").size(13).color(TEXT_PRIMARY))
                .padding([8, 16])
                .on_press(Message::ClearLogs)
                .style(|_, _| secondary_btn_style()),
        ]
        .align_y(Alignment::Center);

        let mut log_col = column![].spacing(4);
        for line in lines_snapshot {
            let color = if line.contains("ERROR") || line.contains("[Error]") {
                DANGER_TEXT
            } else if line.contains("WARN") {
                AMBER
            } else if line.contains("[Launch]") {
                EMERALD
            } else {
                Color::from_rgb(0.78, 0.84, 0.92)
            };
            log_col = log_col.push(text(line).size(12.5).color(color));
        }

        let log_box = container(scrollable(log_col).width(Length::Fill).height(Length::Fill))
            .padding(14)
            .width(Length::Fill)
            .height(Length::Fill)
            .style(|_| card_style(Color::from_rgb(0.03, 0.04, 0.065), BORDER_SUBTLE, 10.0));

        column![header, log_box]
            .spacing(14)
            .padding(24)
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }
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

fn primary_btn_style(bg: Color) -> button::Style {
    button::Style {
        background: Some(Background::Color(bg)),
        text_color: Color::from_rgb(0.03, 0.11, 0.08),
        border: Border {
            radius: 8.0.into(),
            ..Default::default()
        },
        ..Default::default()
    }
}

fn secondary_btn_style() -> button::Style {
    button::Style {
        background: Some(Background::Color(BG_ELEVATED)),
        text_color: TEXT_PRIMARY,
        border: Border {
            color: BORDER_SUBTLE,
            width: 1.0,
            radius: 8.0.into(),
        },
        ..Default::default()
    }
}

fn danger_btn_style() -> button::Style {
    button::Style {
        background: Some(Background::Color(DANGER_BG)),
        text_color: DANGER_TEXT,
        border: Border {
            color: Color::from_rgb(0.45, 0.18, 0.22),
            width: 1.0,
            radius: 8.0.into(),
        },
        ..Default::default()
    }
}
