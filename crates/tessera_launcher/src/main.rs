use devand_core::config::{
    CloudQuality, FpsLimit, GameSettings, Language, QualityPreset, ShaderQuality, ShadowQuality,
};
use devand_core::launch::LaunchOptions;
use devand_core::paths::AppPaths;
use devand_core::world_meta::{
    create_world, delete_world, ensure_default_world, list_worlds, reset_world_chunks, WorldMeta,
};
use devand_core::{ENGINE_NAME, ENGINE_VERSION, GAME_NAME, STUDIO_DOMAIN};
use iced::widget::{
    button, checkbox, column, container, image, pick_list, row, scrollable, slider, space, stack,
    text, text_input,
};
use iced::{
    Alignment, Background, Border, Color, ContentFit, Element, Length, Subscription, Task, Theme,
};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

// Official Tessera v2 Brand Palette (`assets/brand/supervivencia-v2/tessera-identidad-visual.png`)
const BG_BASALTO: Color = Color::from_rgb(0x12 as f32 / 255.0, 0x18 as f32 / 255.0, 0x19 as f32 / 255.0);
const BG_BASALTO_DEEP: Color = Color::from_rgb(0x0D as f32 / 255.0, 0x12 as f32 / 255.0, 0x13 as f32 / 255.0);
const BG_DOCK: Color = Color::from_rgb(0x1A as f32 / 255.0, 0x22 as f32 / 255.0, 0x23 as f32 / 255.0);
const BG_PIZARRA: Color = Color::from_rgb(0x27 as f32 / 255.0, 0x32 as f32 / 255.0, 0x32 as f32 / 255.0);
const BG_PIZARRA_ELEV: Color = Color::from_rgb(0x31 as f32 / 255.0, 0x3F as f32 / 255.0, 0x3F as f32 / 255.0);
const BORDER_PIZARRA: Color = Color::from_rgb(0x33 as f32 / 255.0, 0x41 as f32 / 255.0, 0x41 as f32 / 255.0);
const TEXT_HUESO: Color = Color::from_rgb(0xF1 as f32 / 255.0, 0xE9 as f32 / 255.0, 0xD6 as f32 / 255.0);
const TEXT_MUTED: Color = Color::from_rgb(0x9D as f32 / 255.0, 0xA8 as f32 / 255.0, 0xA3 as f32 / 255.0);
const PATINA: Color = Color::from_rgb(0xA5 as f32 / 255.0, 0xD9 as f32 / 255.0, 0xC2 as f32 / 255.0);
const PATINA_HOVER: Color = Color::from_rgb(0xBC as f32 / 255.0, 0xE6 as f32 / 255.0, 0xD4 as f32 / 255.0);
const BRONCE: Color = Color::from_rgb(0xBA as f32 / 255.0, 0x9C as f32 / 255.0, 0x77 as f32 / 255.0);
const BRASA: Color = Color::from_rgb(0xEF as f32 / 255.0, 0x96 as f32 / 255.0, 0x6F as f32 / 255.0);
const DANGER_BG: Color = Color::from_rgb(0x2B as f32 / 255.0, 0x19 as f32 / 255.0, 0x17 as f32 / 255.0);

const RESOLUTIONS: [[u32; 2]; 4] = [
    [1280, 720],
    [1600, 900],
    [1920, 1080],
    [2560, 1440],
];

struct ChangelogEntry {
    category: &'static str,
    title: &'static str,
    detail: &'static str,
}

struct ChangelogRelease {
    version: &'static str,
    badge: &'static str,
    date: &'static str,
    headline: &'static str,
    featured: bool,
    entries: &'static [ChangelogEntry],
}

const CHANGELOG_RELEASES: &[ChangelogRelease] = &[
    ChangelogRelease {
        version: "v0.4.1-alpha",
        badge: "En integración · macOS M1 & CI",
        date: "2026-11-28",
        headline: "Portabilidad macOS Apple Silicon (M1–M4 / MoltenVK), Scripts Nativos y CI",
        featured: true,
        entries: &[
            ChangelogEntry {
                category: "MOTOR",
                title: "Soporte completo Vulkan / MoltenVK en macOS Apple Silicon",
                detail: "Carga automática de libvulkan.1.dylib, VK_KHR_portability_enumeration/subset, consulta dinámica de features Vulkan 1.2/1.3, timestamps seguros y búsqueda multiplataforma de slangc.",
            },
            ChangelogEntry {
                category: "FÍSICAS",
                title: "Cursor lock macOS, scroll suave de trackpad y Retina 2× HiDPI",
                detail: "CursorGrabMode::Locked prioritario en macOS, acumulador PixelDelta (~24 px/slot) para trackpad/Magic Mouse, escala Retina 1:1 y etiquetas Cmd/Option.",
            },
            ChangelogEntry {
                category: "UI",
                title: "Launcher macOS auto-SDK, Launch_Tessera.command y GitHub Actions CI",
                detail: "Inyección automática de DYLD_LIBRARY_PATH / VK_ICD_FILENAMES al lanzar el cliente, scripts setup_macos.sh + Launch_Tessera.command y CI en windows-latest + macos-14 (ARM64).",
            },
        ],
    },
    ChangelogRelease {
        version: "v0.4.0-alpha",
        badge: "Commit 1457f40",
        date: "2026-11-27",
        headline: "Cuevas Oscuras Reales, Bloques Esculpidos, Presets Gráficos y Audio Orgánico",
        featured: false,
        entries: &[
            ChangelogEntry {
                category: "MOTOR",
                title: "Cero fugas de luz subterráneas y partículas PBR 32×32 iluminadas",
                detail: "Cuevas selladas (Y = -287) realmente oscuras incluyendo objeto en mano; partículas con textura real del bloque (invisibles sin luz) y mejora general de luz/wireframe.",
            },
            ChangelogEntry {
                category: "VOXELS",
                title: "Bloques esculpidos en conjunto y límite exacto Y = -512..=512",
                detail: "Carved Stone Pillar, Stone Lantern Post, Timber Crossbeam, Carved Stone Slab y Mossy Ruin Plinth sustituyen a los micro-bloques diminutos; techo inclusivo en Y = 512.",
            },
            ChangelogEntry {
                category: "FÍSICAS",
                title: "Modelos 3D 1:1 estables, turbo vuelo ~2.6× y colocación continua",
                detail: "Mano anclada a cámara ortonormal sin deriva; vuelo sprint a 35 m/s con FOV dinámico; clic derecho sostenido coloca bloques automáticamente.",
            },
            ChangelogEntry {
                category: "UI",
                title: "Presets de Calidad (Low..Ultra/Custom) y Audio Foley orgánico",
                detail: "Control de Shaders, Sombras, Nubes, Bloom, distancia hasta 20 chunks y volumen en Launcher y juego; sonidos secos y naturales sin tonos tipo 'slot'.",
            },
        ],
    },
    ChangelogRelease {
        version: "v0.3.0-alpha",
        badge: "Audio Espacial & PBR 32²",
        date: "2026-11-27",
        headline: "Audio Procedural Espacial, Paralelismo Rayon 5.63× y PBR 32×32",
        featured: false,
        entries: &[
            ChangelogEntry {
                category: "AUDIO",
                title: "Motor de audio procedural 3D (devand_audio · cpal · 32 voces)",
                detail: "Foley único por material (pasto, tierra, piedra, madera, follaje, ámbar, agua), pasos, salto, natación, filtro submarino 460 Hz y congelación en pausa.",
            },
            ChangelogEntry {
                category: "CPU/GPU",
                title: "Meshing paralelo Rayon 5.63× (~0.33 ms/chunk) y cero bloqueos Vulkan",
                detail: "Caché 3×3×3 de vecindario, presupuesto por frame, cola diferida sin vkDeviceWaitIdle() y shadow cascade ortho frustum culling ajustado.",
            },
            ChangelogEntry {
                category: "PBR 32²",
                title: "Atlas PBR artesanal 32×32, Ground-Bounce GI y astillas 3D táctiles",
                detail: "20 capas × 3 canales PBR con normales desde altura, rebote solar en sombras, brillo húmedo en orillas, neblina aérea y astillas 3D congelables en pausa.",
            },
            ChangelogEntry {
                category: "UI",
                title: "Controles de volumen en Ajustes y comandos /volume y /mute",
                detail: "Volumen Maestro, SFX y Silenciar persistidos en settings.ron, más sonido táctil en clics de menú, hotbar e inventario (E).",
            },
        ],
    },
    ChangelogRelease {
        version: "v0.2.0-alpha",
        badge: "Motor & Gameplay Overhaul",
        date: "2026-11-27",
        headline: "Revisión mayor de Motor, Físicas, Micro-Voxels e Interfaz",
        featured: false,
        entries: &[
            ChangelogEntry {
                category: "UI",
                title: "Menú principal 100% independiente e Inventario (E)",
                detail: "Aislado de F3/HUD/chat; nuevo inventario completo con categorías, hotbar de 9 slots y badge superior derecho 'Tessera - versión'.",
            },
            ChangelogEntry {
                category: "FÍSICAS",
                title: "Pausa real sin temblor, caminata suave, vuelo (F) y natación",
                detail: "ESC congela reloj del mundo y alpha sin vibración en el aire; caminata sin saltitos; regreso de F para volar y natación 3D con flotabilidad.",
            },
            ChangelogEntry {
                category: "VOXELS",
                title: "Micro-voxels 0.125 m y rotura instantánea sin lag",
                detail: "Capa dispersa 8×8×8 (1/8 m) sin romper 1 m, ramas/hojas/flores/hierba rompibles al instante con caché por cubeta y catálogo ampliado.",
            },
            ChangelogEntry {
                category: "MOTOR",
                title: "Nubes sin rejilla, agua submarina, sombras CSM y modelos 3D en mano",
                detail: "2D Greedy Merging en nubes por altura, agua con reflejos y visión submarina turquesa, sombras más nítidas, modelos 3D multiparte y orbes desactivados.",
            },
        ],
    },
    ChangelogRelease {
        version: "v0.1.2-alpha",
        badge: "Commit 763d419",
        date: "2026-11-27",
        headline: "Mundo Vertical Y -512..+512, Nubes 3 Capas, Chat e Identidad v2",
        featured: false,
        entries: &[
            ChangelogEntry {
                category: "VOXELS",
                title: "Mundo vertical Y = -512..+512",
                detail: "Rango vertical de 1024 bloques con generación y streaming preparados para gran altura y profundidad.",
            },
            ChangelogEntry {
                category: "MOTOR",
                title: "3 capas de nubes isométricas con sombras y niebla interior",
                detail: "Tres niveles atmosféricos con sombras diferenciadas en el terreno y vapor volumétrico al atravesarlas.",
            },
            ChangelogEntry {
                category: "UI",
                title: "Chat/consola (T / /) e identidad Devand v2 + Tessera v2",
                detail: "Comandos en partida e identidad oficial devand.net aplicada en intro, cliente, launcher e íconos del SO.",
            },
        ],
    },
    ChangelogRelease {
        version: "v0.1.1-alpha",
        badge: "Commit 457c5c0",
        date: "2026-11-27",
        headline: "Salto Continuo Responsivo y Árboles Micro-Voxel 0.25 m",
        featured: false,
        entries: &[
            ChangelogEntry {
                category: "FÍSICAS",
                title: "Salto continuo corregido al mantener Space",
                detail: "Respuesta inmediata y constante al mantener presionada la tecla de salto en tierra.",
            },
            ChangelogEntry {
                category: "VOXELS",
                title: "Árboles esculpidos en micro-voxels 0.25 m",
                detail: "Geometría limpia sin Z-fighting y totalmente talable y rompible célula por célula.",
            },
        ],
    },
    ChangelogRelease {
        version: "v0.1.0-alpha",
        badge: "Commit 198dbdf",
        date: "2026-11-27",
        headline: "Fundación de Devand Engine y Primer Prototipo de Tessera",
        featured: false,
        entries: &[
            ChangelogEntry {
                category: "MOTOR",
                title: "Devand Engine en Rust + Vulkan 1.4 HDR 16F + 4× MSAA",
                detail: "Shaders Slang a SPIR-V, sombras CSM Poisson, tonemapping AgX y Bloom Dual-Kawase.",
            },
            ChangelogEntry {
                category: "VOXELS",
                title: "Binary Greedy Meshing 32³ y persistencia Zstd",
                detail: "Mallado voxel de alto rendimiento con almacenamiento por paleta y guardado comprimido.",
            },
            ChangelogEntry {
                category: "UI",
                title: "F3 completo, vista 3ra persona y Launcher iced",
                detail: "Telemetría en vivo, cámara 3ra persona frontal/trasera y lanzador nativo de escritorio.",
            },
        ],
    },
];

fn main() -> iced::Result {
    let paths = AppPaths::discover();
    let window_icon = load_launcher_icon(&paths.assets_dir);

    iced::application(LauncherApp::boot, LauncherApp::update, LauncherApp::view)
        .title("Tessera  ·  Devand")
        .theme(LauncherApp::theme)
        .subscription(LauncherApp::subscription)
        .window(iced::window::Settings {
            size: iced::Size::new(1160.0, 690.0),
            min_size: Some(iced::Size::new(920.0, 580.0)),
            icon: window_icon,
            ..Default::default()
        })
        .run()
}

fn decode_png_rgba(path: &Path) -> Option<(u32, u32, Vec<u8>)> {
    let file = std::fs::File::open(path).ok()?;
    let mut decoder = png::Decoder::new(std::io::BufReader::new(file));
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
        let y1 = (((y + 1) as f32 * sy_scale).ceil() as u32).min(sh).max(y0 + 1);
        for x in 0..dw {
            let x0 = (x as f32 * sx_scale).floor() as u32;
            let x1 = (((x + 1) as f32 * sx_scale).ceil() as u32).min(sw).max(x0 + 1);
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

fn load_launcher_icon(assets_dir: &Path) -> Option<iced::window::Icon> {
    let candidates = [
        assets_dir.join("brand/supervivencia-v2/logos/icono-tessera.png"),
        assets_dir.join("brand/tessera-icono.png"),
    ];
    for p in candidates {
        if let Some((w, h, rgba)) = decode_png_rgba(&p) {
            let (fw, fh, data) = if w > 128 || h > 128 {
                (128, 128, downscale_rgba_box(&rgba, w, h, 128, 128))
            } else {
                (w, h, rgba)
            };
            if let Ok(icon) = iced::window::icon::from_rgba(data, fw, fh) {
                return Some(icon);
            }
        }
    }
    None
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Play,
    Worlds,
    Changelog,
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
    QualityPresetSelected(QualityPreset),
    ShaderQualitySelected(ShaderQuality),
    ShadowQualitySelected(ShadowQuality),
    CloudQualitySelected(CloudQuality),
    ToggleBloom(bool),
    RenderDistanceChanged(u32),
    MasterVolumeChanged(f32),
    SfxVolumeChanged(f32),
    ToggleAudioMuted(bool),
    FovChanged(f32),
    SensitivityChanged(f32),
    LanguageSelected(Language),
    SaveSettings,
    OpenWebChangelog,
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
    tessera_logo_path: PathBuf,
    devand_logo_path: PathBuf,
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

        // Official Tessera v2 & Devand v2 brand media with clean fallbacks
        let hero_v2 = paths
            .assets_dir
            .join("brand/supervivencia-v2/arte/tessera-la-fractura.png");
        let hero_path = if hero_v2.is_file() {
            hero_v2
        } else {
            paths.assets_dir.join("launcher/hero_banner.jpg")
        };
        let tessera_logo_path = paths
            .assets_dir
            .join("brand/supervivencia-v2/logos/imagotipo-horizontal.png");
        let devand_logo_path = paths
            .assets_dir
            .join("brand/devand/devand-isologo-blanco.png");

        let logs = Arc::new(Mutex::new(SharedLogs {
            lines: vec![
                format!("[Devand Launcher] {GAME_NAME} {ENGINE_VERSION} ({ENGINE_NAME} · Vulkan 1.4)"),
                format!("[Devand Launcher] World vertical bounds: Y -512..+512 · 3-Layer Volumetric Clouds"),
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
                tessera_logo_path,
                devand_logo_path,
                new_world_name: String::new(),
                new_world_seed: "20261127".to_string(),
                status_banner: format!("Ready to enter {GAME_NAME}"),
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

        if let Ok(cur_exe) = std::env::current_exe() {
            if let Some(dir) = cur_exe.parent() {
                let sibling = dir.join(exe_name);
                if sibling.is_file() {
                    return Some(sibling);
                }
            }
        }
        if let Ok(target_dir) = std::env::var("CARGO_TARGET_DIR") {
            let td = PathBuf::from(target_dir);
            for profile in ["release", "debug"] {
                let candidate = td.join(profile).join(exe_name);
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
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

        let mut cmd = Command::new(&client_exe);
        cmd.args(&args)
            .current_dir(&self.paths.root_dir)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        #[cfg(target_os = "macos")]
        if let Some(sdk_info) = configure_macos_vulkan_env(&mut cmd) {
            self.log(format!("[Vulkan/macOS] {sdk_info}"));
        }

        match cmd.spawn() {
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
            Message::ResetWorld(id) => match reset_world_chunks(&self.paths.worlds_dir, &id) {
                Ok(()) => {
                    self.worlds = list_worlds(&self.paths.worlds_dir);
                    self.status_banner = format!("Reset world '{id}'");
                    self.log(format!("[Worlds] Reset chunks for '{id}'"));
                }
                Err(e) => self.status_banner = format!("Reset failed: {e}"),
            },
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
            Message::QualityPresetSelected(preset) => {
                self.settings.apply_quality_preset(preset);
                self.status_banner = format!(
                    "Applied {} quality preset ({} chunks). Click Save Settings to persist.",
                    preset.label(),
                    self.settings.render_distance
                );
            }
            Message::ShaderQualitySelected(q) => {
                self.settings.shader_quality = q;
                self.settings.quality_preset = QualityPreset::Custom;
            }
            Message::ShadowQualitySelected(q) => {
                self.settings.shadow_quality = q;
                self.settings.quality_preset = QualityPreset::Custom;
            }
            Message::CloudQualitySelected(q) => {
                self.settings.cloud_quality = q;
                self.settings.quality_preset = QualityPreset::Custom;
            }
            Message::ToggleBloom(v) => {
                self.settings.bloom_enabled = v;
                if v && self.settings.bloom_strength <= 0.01 {
                    self.settings.bloom_strength = 0.42;
                }
                self.settings.quality_preset = QualityPreset::Custom;
            }
            Message::RenderDistanceChanged(v) => {
                self.settings.set_render_distance(v);
                self.settings.quality_preset = QualityPreset::Custom;
            }
            Message::MasterVolumeChanged(v) => {
                self.settings.master_volume = v.clamp(0.0, 1.0);
            }
            Message::SfxVolumeChanged(v) => {
                self.settings.sfx_volume = v.clamp(0.0, 1.0);
            }
            Message::ToggleAudioMuted(v) => self.settings.audio_muted = v,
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
            Message::OpenWebChangelog => self.open_web_changelog(),
            Message::ClearLogs => {
                if let Ok(mut g) = self.logs.lock() {
                    g.lines.clear();
                }
            }
            Message::PollProcess => {
                if !self.is_running() && self.status_banner.starts_with("Running") {
                    self.status_banner = format!("Ready to enter {GAME_NAME}");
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
            Tab::Changelog => self.view_changelog_tab(),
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
                background: Some(Background::Color(BG_BASALTO)),
                text_color: Some(TEXT_HUESO),
                ..Default::default()
            })
            .into()
    }

    fn view_sidebar(&self) -> Element<'_, Message> {
        let brand_header: Element<'_, Message> = if self.tessera_logo_path.is_file() {
            column![
                image(&self.tessera_logo_path)
                    .width(Length::Fixed(186.0))
                    .content_fit(ContentFit::Contain),
                text(format!("{ENGINE_NAME}  ·  VULKAN 1.4"))
                    .size(10.5)
                    .color(TEXT_MUTED),
            ]
            .spacing(8)
            .into()
        } else {
            column![
                text(GAME_NAME.to_uppercase()).size(26).color(TEXT_HUESO),
                text(format!("{ENGINE_NAME}  ·  VULKAN 1.4"))
                    .size(10.5)
                    .color(PATINA),
            ]
            .spacing(4)
            .into()
        };

        let nav = column![
            self.nav_button("Play", Tab::Play),
            self.nav_button("Worlds", Tab::Worlds),
            self.nav_button("Changelog", Tab::Changelog),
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
        .spacing(4);

        let devand_mark: Element<'_, Message> = if self.devand_logo_path.is_file() {
            image(&self.devand_logo_path)
                .width(Length::Fixed(108.0))
                .content_fit(ContentFit::Contain)
                .into()
        } else {
            text("DEVAND").size(13).color(TEXT_HUESO).into()
        };

        let footer = column![
            devand_mark,
            space::vertical().height(6),
            text(format!("Build {ENGINE_VERSION}  ·  Y -512..512"))
                .size(10.5)
                .color(TEXT_MUTED),
            text(STUDIO_DOMAIN).size(10.5).color(BRONCE),
        ]
        .spacing(3);

        container(
            column![
                brand_header,
                space::vertical().height(28),
                nav,
                space::vertical(),
                container(footer)
                    .padding([12, 6])
                    .width(Length::Fill)
                    .style(|_| container::Style {
                        border: Border {
                            color: Color::from_rgba(0.20, 0.25, 0.25, 0.65),
                            width: 1.0,
                            radius: 2.0.into(),
                        },
                        background: Some(Background::Color(BG_BASALTO)),
                        ..Default::default()
                    }),
            ]
            .spacing(4)
            .height(Length::Fill),
        )
        .width(Length::Fixed(236.0))
        .height(Length::Fill)
        .padding(20)
        .style(|_| container::Style {
            background: Some(Background::Color(BG_BASALTO_DEEP)),
            border: Border {
                color: BORDER_PIZARRA,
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
                    .height(Length::Fixed(20.0))
                    .style(move |_| container::Style {
                        background: Some(Background::Color(if active {
                            PATINA
                        } else {
                            Color::TRANSPARENT
                        })),
                        ..Default::default()
                    }),
                text(label)
                    .size(14.5)
                    .color(if active { TEXT_HUESO } else { TEXT_MUTED }),
            ]
            .spacing(12)
            .align_y(Alignment::Center),
        )
        .width(Length::Fill)
        .padding([10, 10])
        .on_press(Message::SelectTab(target))
        .style(move |_, status| {
            let bg = if active {
                BG_PIZARRA
            } else if matches!(status, button::Status::Hovered) {
                BG_DOCK
            } else {
                Color::TRANSPARENT
            };
            button::Style {
                background: Some(Background::Color(bg)),
                text_color: TEXT_HUESO,
                border: Border {
                    color: if active {
                        BORDER_PIZARRA
                    } else {
                        Color::TRANSPARENT
                    },
                    width: if active { 1.0 } else { 0.0 },
                    radius: 2.0.into(),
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
                .style(|_| card_style(BG_DOCK, BORDER_PIZARRA, 2.0))
                .into()
        };

        // Editorial Tessera v2 hero overlay matching `tessera-maqueta-launcher.png`
        let hero_overlay = container(
            column![
                space::vertical(),
                container(
                    column![
                        text("Sobrevive a lo\nque despiertes.")
                            .size(42)
                            .color(TEXT_HUESO),
                        space::vertical().height(6),
                        text("SUPERVIVENCIA VOXEL   ·   Y -512..+512   ·   VOLUMETRIC CLOUDS")
                            .size(11.5)
                            .color(PATINA),
                        text(
                            "32³ Binary Greedy Meshing · Sub-voxel flora · 3-layer isometric cloud decks with layered real shadows & inside-cloud vapor · Vulkan 1.4 HDR."
                        )
                        .size(12.5)
                        .color(Color::from_rgb(0.84, 0.85, 0.80)),
                    ]
                    .spacing(5),
                )
                .padding([24, 30])
                .width(Length::Fill)
                .style(|_| container::Style {
                    background: Some(Background::Color(Color::from_rgba(
                        0x12 as f32 / 255.0,
                        0x18 as f32 / 255.0,
                        0x19 as f32 / 255.0,
                        0.76,
                    ))),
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
            .style(|_| card_style(BG_DOCK, BORDER_PIZARRA, 2.0));

        // Bottom Tessera v2 launch dock (exact architectural layout of `tessera-maqueta-launcher.png`)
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
        .spacing(6);

        let quick_toggles = column![
            checkbox(self.skip_menu)
                .label("Enter world immediately (skip live menu)")
                .on_toggle(Message::ToggleSkipMenu)
                .size(15)
                .text_size(12.5),
            checkbox(self.settings.show_debug_hud)
                .label("Start with F3 Telemetry HUD")
                .on_toggle(Message::ToggleLaunchDebugHud)
                .size(15)
                .text_size(12.5),
        ]
        .spacing(8);

        let running = self.is_running();
        let play_label = if running {
            "RUNNING..."
        } else {
            "▶   ENTER WORLD"
        };
        let play_btn = button(
            container(text(play_label).size(15.5).color(BG_BASALTO))
                .center_x(Length::Fill)
                .center_y(Length::Fill),
        )
        .width(Length::Fixed(228.0))
        .height(Length::Fixed(50.0))
        .on_press_maybe((!running).then_some(Message::LaunchGame(None)))
        .style(move |_, status| {
            let bg = if running {
                BG_PIZARRA_ELEV
            } else if matches!(status, button::Status::Hovered) {
                PATINA_HOVER
            } else {
                PATINA
            };
            button::Style {
                background: Some(Background::Color(bg)),
                text_color: if running { TEXT_MUTED } else { BG_BASALTO },
                border: Border {
                    color: if running { BORDER_PIZARRA } else { PATINA_HOVER },
                    width: 1.0,
                    radius: 2.0.into(),
                },
                ..Default::default()
            }
        });

        let dock = container(
            column![
                row![
                    world_picker,
                    space::horizontal().width(22),
                    quick_toggles,
                    space::horizontal(),
                    play_btn,
                ]
                .align_y(Alignment::Center),
                row![
                    text(&self.status_banner).size(11.5).color(TEXT_MUTED),
                    space::horizontal(),
                    text(format!(
                        "{}x{}  ·  {}  ·  {} chunks",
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
                    .color(BRONCE),
                ]
                .align_y(Alignment::Center),
            ]
            .spacing(12),
        )
        .padding([18, 22])
        .width(Length::Fill)
        .style(|_| card_style(BG_DOCK, BORDER_PIZARRA, 2.0));

        column![hero_card, dock]
            .spacing(16)
            .padding(22)
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }

    fn view_worlds_tab(&self) -> Element<'_, Message> {
        let header = column![
            text("WORLDS MANAGER").size(11.5).color(PATINA),
            text("Flat Playgrounds & Zstd Storage").size(26).color(TEXT_HUESO),
        ]
        .spacing(4);

        let create_bar = container(
            row![
                text_input("New world name (e.g. Monolith Outpost)", &self.new_world_name)
                    .on_input(Message::NewWorldNameChanged)
                    .padding(10)
                    .width(Length::FillPortion(3)),
                text_input("Seed", &self.new_world_seed)
                    .on_input(Message::NewWorldSeedChanged)
                    .padding(10)
                    .width(Length::FillPortion(1)),
                button(text("+ Create World").size(13.5).color(BG_BASALTO))
                    .padding([10, 18])
                    .on_press(Message::CreateWorld)
                    .style(|_, status| primary_btn_style(status)),
            ]
            .spacing(10)
            .align_y(Alignment::Center),
        )
        .padding(14)
        .width(Length::Fill)
        .style(|_| card_style(BG_DOCK, BORDER_PIZARRA, 2.0));

        let mut list_col = column![].spacing(10);
        for w in &self.worlds {
            let is_selected = w.id == self.selected_world_id;
            let id_launch = w.id.clone();
            let id_reset = w.id.clone();
            let id_delete = w.id.clone();

            let card = container(
                row![
                    column![
                        text(&w.name).size(16.5).color(TEXT_HUESO),
                        text(format!(
                            "ID: {}  ·  Seed: {}  ·  Spawn ({:.1}, {:.1}, {:.1})",
                            w.id, w.seed, w.player_pos[0], w.player_pos[1], w.player_pos[2]
                        ))
                        .size(11.5)
                        .color(TEXT_MUTED),
                    ]
                    .spacing(4),
                    space::horizontal(),
                    button(text("Enter").size(13).color(BG_BASALTO))
                        .padding([8, 16])
                        .on_press(Message::LaunchGame(Some(id_launch)))
                        .style(|_, status| primary_btn_style(status)),
                    button(text("Reset").size(13).color(TEXT_HUESO))
                        .padding([8, 14])
                        .on_press(Message::ResetWorld(id_reset))
                        .style(|_, status| secondary_btn_style(status)),
                    button(text("Delete").size(13).color(BRASA))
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
                    if is_selected { BG_PIZARRA } else { BG_DOCK },
                    if is_selected { PATINA } else { BORDER_PIZARRA },
                    2.0,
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
        let header = row![
            column![
                text("ENGINE & CLIENT CONFIGURATION").size(11.5).color(PATINA),
                text("Graphics, Audio & Profile").size(26).color(TEXT_HUESO),
            ]
            .spacing(4),
            space::horizontal(),
            container(
                text(format!(
                    "PRESET: {}",
                    self.settings.quality_preset.label().to_uppercase()
                ))
                .size(11.5)
                .color(if self.settings.quality_preset == QualityPreset::Custom {
                    BRONCE
                } else {
                    PATINA
                }),
            )
            .padding([5, 11])
            .style(|_| card_style(BG_BASALTO_DEEP, BORDER_PIZARRA, 2.0)),
        ]
        .align_y(Alignment::Center);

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

        // Quality Presets row (Low / Medium / High / Ultra + auto Custom indicator)
        let mut preset_row = row![
            text("Quality Preset")
                .width(Length::Fixed(180.0))
                .color(TEXT_MUTED),
        ]
        .spacing(8)
        .align_y(Alignment::Center);
        for &preset in QualityPreset::SELECTABLE {
            let selected = self.settings.quality_preset == preset;
            preset_row = preset_row.push(
                button(text(preset.label()).size(13).color(if selected {
                    BG_BASALTO
                } else {
                    TEXT_HUESO
                }))
                .padding([7, 15])
                .on_press(Message::QualityPresetSelected(preset))
                .style(move |_, status| {
                    if selected {
                        primary_btn_style(status)
                    } else {
                        secondary_btn_style(status)
                    }
                }),
            );
        }
        if self.settings.quality_preset == QualityPreset::Custom {
            preset_row = preset_row.push(
                container(text("Custom").size(12).color(BRONCE))
                    .padding([6, 12])
                    .style(|_| card_style(BG_BASALTO_DEEP, BRONCE, 2.0)),
            );
        }

        // Shader Quality row
        let mut shader_row = row![
            text("Shader Quality")
                .width(Length::Fixed(180.0))
                .color(TEXT_MUTED),
        ]
        .spacing(8)
        .align_y(Alignment::Center);
        for &tier in ShaderQuality::ALL {
            let selected = self.settings.shader_quality == tier;
            shader_row = shader_row.push(
                button(text(tier.label()).size(12.5).color(if selected {
                    BG_BASALTO
                } else {
                    TEXT_HUESO
                }))
                .padding([6, 13])
                .on_press(Message::ShaderQualitySelected(tier))
                .style(move |_, status| {
                    if selected {
                        primary_btn_style(status)
                    } else {
                        secondary_btn_style(status)
                    }
                }),
            );
        }

        // Shadow Quality row
        let mut shadow_row = row![
            text("Shadow Quality")
                .width(Length::Fixed(180.0))
                .color(TEXT_MUTED),
        ]
        .spacing(8)
        .align_y(Alignment::Center);
        for &tier in ShadowQuality::ALL {
            let selected = self.settings.shadow_quality == tier;
            shadow_row = shadow_row.push(
                button(text(tier.label()).size(12.5).color(if selected {
                    BG_BASALTO
                } else {
                    TEXT_HUESO
                }))
                .padding([6, 13])
                .on_press(Message::ShadowQualitySelected(tier))
                .style(move |_, status| {
                    if selected {
                        primary_btn_style(status)
                    } else {
                        secondary_btn_style(status)
                    }
                }),
            );
        }

        // Cloud Quality row
        let mut cloud_row = row![
            text("Cloud Quality")
                .width(Length::Fixed(180.0))
                .color(TEXT_MUTED),
        ]
        .spacing(8)
        .align_y(Alignment::Center);
        for &tier in CloudQuality::ALL {
            let selected = self.settings.cloud_quality == tier;
            cloud_row = cloud_row.push(
                button(text(tier.label()).size(12.5).color(if selected {
                    BG_BASALTO
                } else {
                    TEXT_HUESO
                }))
                .padding([6, 13])
                .on_press(Message::CloudQualitySelected(tier))
                .style(move |_, status| {
                    if selected {
                        primary_btn_style(status)
                    } else {
                        secondary_btn_style(status)
                    }
                }),
            );
        }

        let graphics_card = container(
            column![
                text("GRAPHICS & QUALITY").size(11.5).color(PATINA),
                preset_row,
                shader_row,
                shadow_row,
                cloud_row,
                row![
                    text(format!(
                        "Render Distance ({} chunks)",
                        self.settings.render_distance
                    ))
                    .width(Length::Fixed(220.0))
                    .color(TEXT_MUTED),
                    slider(
                        4..=20,
                        self.settings.render_distance.clamp(4, 20),
                        Message::RenderDistanceChanged
                    )
                    .width(Length::Fixed(300.0)),
                ]
                .align_y(Alignment::Center),
                row![
                    text("Window Resolution")
                        .width(Length::Fixed(180.0))
                        .color(TEXT_MUTED),
                    pick_list(res_options, Some(current_res), Message::ResolutionSelected)
                        .width(Length::Fixed(190.0))
                        .padding([7, 12]),
                    space::horizontal().width(18),
                    text("Max FPS").width(Length::Fixed(68.0)).color(TEXT_MUTED),
                    pick_list(fps_options, Some(current_fps), Message::FpsLimitSelected)
                        .width(Length::Fixed(205.0))
                        .padding([7, 12]),
                ]
                .align_y(Alignment::Center),
                row![
                    text("Display & Post-FX")
                        .width(Length::Fixed(180.0))
                        .color(TEXT_MUTED),
                    row![
                        checkbox(self.settings.fullscreen)
                            .label("Fullscreen")
                            .on_toggle(Message::ToggleFullscreen),
                        checkbox(self.settings.vsync)
                            .label("VSync")
                            .on_toggle(Message::ToggleVsync),
                        checkbox(self.settings.bloom_enabled)
                            .label("HDR Bloom")
                            .on_toggle(Message::ToggleBloom),
                        checkbox(self.settings.head_bob)
                            .label("Head-Bob")
                            .on_toggle(Message::ToggleHeadBob),
                    ]
                    .spacing(16),
                ]
                .align_y(Alignment::Center),
            ]
            .spacing(13),
        )
        .padding(18)
        .width(Length::Fill)
        .style(|_| card_style(BG_DOCK, BORDER_PIZARRA, 2.0));

        let audio_card = container(
            column![
                text("PROCEDURAL AUDIO").size(11.5).color(PATINA),
                row![
                    text("Output")
                        .width(Length::Fixed(220.0))
                        .color(TEXT_MUTED),
                    checkbox(self.settings.audio_muted)
                        .label("Mute Audio")
                        .on_toggle(Message::ToggleAudioMuted),
                ]
                .align_y(Alignment::Center),
                row![
                    text(format!(
                        "Master Volume ({:.0}%)",
                        self.settings.master_volume * 100.0
                    ))
                    .width(Length::Fixed(220.0))
                    .color(TEXT_MUTED),
                    slider(
                        0.0..=1.0,
                        self.settings.master_volume,
                        Message::MasterVolumeChanged
                    )
                    .step(0.01_f32)
                    .width(Length::Fixed(300.0)),
                ]
                .align_y(Alignment::Center),
                row![
                    text(format!(
                        "SFX Volume ({:.0}%)",
                        self.settings.sfx_volume * 100.0
                    ))
                    .width(Length::Fixed(220.0))
                    .color(TEXT_MUTED),
                    slider(0.0..=1.0, self.settings.sfx_volume, Message::SfxVolumeChanged)
                        .step(0.01_f32)
                        .width(Length::Fixed(300.0)),
                ]
                .align_y(Alignment::Center),
            ]
            .spacing(12),
        )
        .padding(18)
        .width(Length::Fill)
        .style(|_| card_style(BG_DOCK, BORDER_PIZARRA, 2.0));

        let profile_card = container(
            column![
                text("PROFILE & CONTROLS").size(11.5).color(PATINA),
                row![
                    text("Player Name")
                        .width(Length::Fixed(180.0))
                        .color(TEXT_MUTED),
                    text_input("Explorer", &self.settings.player_name)
                        .on_input(Message::PlayerNameChanged)
                        .padding(8)
                        .width(Length::Fixed(260.0)),
                ]
                .align_y(Alignment::Center),
                row![
                    text(format!("Field of View ({:.0}°)", self.settings.fov_degrees))
                        .width(Length::Fixed(220.0))
                        .color(TEXT_MUTED),
                    slider(60.0..=110.0, self.settings.fov_degrees, Message::FovChanged)
                        .width(Length::Fixed(300.0)),
                ]
                .align_y(Alignment::Center),
                row![
                    text(format!(
                        "Mouse Sensitivity ({:.2})",
                        self.settings.mouse_sensitivity
                    ))
                    .width(Length::Fixed(220.0))
                    .color(TEXT_MUTED),
                    slider(
                        0.04..=0.45,
                        self.settings.mouse_sensitivity,
                        Message::SensitivityChanged
                    )
                    .step(0.01_f32)
                    .width(Length::Fixed(300.0)),
                ]
                .align_y(Alignment::Center),
                row![
                    text("UI Language")
                        .width(Length::Fixed(180.0))
                        .color(TEXT_MUTED),
                    button(text("English").size(13).color(
                        if self.settings.language == Language::En {
                            BG_BASALTO
                        } else {
                            TEXT_HUESO
                        }
                    ))
                    .padding([7, 14])
                    .on_press(Message::LanguageSelected(Language::En))
                    .style(move |_, status| {
                        if self.settings.language == Language::En {
                            primary_btn_style(status)
                        } else {
                            secondary_btn_style(status)
                        }
                    }),
                    button(text("Español").size(13).color(
                        if self.settings.language == Language::Es {
                            BG_BASALTO
                        } else {
                            TEXT_HUESO
                        }
                    ))
                    .padding([7, 14])
                    .on_press(Message::LanguageSelected(Language::Es))
                    .style(move |_, status| {
                        if self.settings.language == Language::Es {
                            primary_btn_style(status)
                        } else {
                            secondary_btn_style(status)
                        }
                    }),
                ]
                .spacing(10)
                .align_y(Alignment::Center),
            ]
            .spacing(12),
        )
        .padding(18)
        .width(Length::Fill)
        .style(|_| card_style(BG_DOCK, BORDER_PIZARRA, 2.0));

        let sections = column![graphics_card, audio_card, profile_card].spacing(14);

        let save_bar = container(
            row![
                button(text("Save Settings").size(14.5).color(BG_BASALTO))
                    .padding([10, 22])
                    .on_press(Message::SaveSettings)
                    .style(|_, status| primary_btn_style(status)),
                text(&self.status_banner).size(12.0).color(TEXT_MUTED),
                space::horizontal(),
                text(format!(
                    "{} · {} Shaders · {} Shadows · {} Clouds",
                    self.settings.quality_preset.label(),
                    self.settings.shader_quality.label(),
                    self.settings.shadow_quality.label(),
                    self.settings.cloud_quality.label(),
                ))
                .size(11.0)
                .color(BRONCE),
            ]
            .spacing(14)
            .align_y(Alignment::Center),
        )
        .padding([12, 16])
        .width(Length::Fill)
        .style(|_| card_style(BG_BASALTO_DEEP, BORDER_PIZARRA, 2.0));

        column![
            header,
            scrollable(sections).width(Length::Fill).height(Length::Fill),
            save_bar,
        ]
        .spacing(14)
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
                text("ENGINE OUTPUT & VULKAN DIAGNOSTICS")
                    .size(11.5)
                    .color(PATINA),
                text("Live Console").size(26).color(TEXT_HUESO),
            ]
            .spacing(4),
            space::horizontal(),
            button(text("Clear Logs").size(13).color(TEXT_HUESO))
                .padding([8, 16])
                .on_press(Message::ClearLogs)
                .style(|_, status| secondary_btn_style(status)),
        ]
        .align_y(Alignment::Center);

        let mut log_col = column![].spacing(4);
        for line in lines_snapshot {
            let color = if line.contains("ERROR") || line.contains("[Error]") {
                BRASA
            } else if line.contains("WARN") {
                BRONCE
            } else if line.contains("[Launch]") {
                PATINA
            } else {
                Color::from_rgb(0.84, 0.85, 0.80)
            };
            log_col = log_col.push(text(line).size(12.5).color(color));
        }

        let log_box = container(scrollable(log_col).width(Length::Fill).height(Length::Fill))
            .padding(14)
            .width(Length::Fill)
            .height(Length::Fill)
            .style(|_| card_style(BG_BASALTO_DEEP, BORDER_PIZARRA, 2.0));

        column![header, log_box]
            .spacing(14)
            .padding(24)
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
            self.status_banner = "Could not locate docs/changelog.html.".to_string();
            self.log("[Changelog] docs/changelog.html not found.");
            return;
        };

        let resolved = path.canonicalize().unwrap_or(path);
        #[cfg(target_os = "windows")]
        let spawn_result = {
            // Strip verbatim `\\?\` prefix so Windows shell `start` opens the file cleanly
            let raw = resolved.to_string_lossy();
            let clean = raw.strip_prefix(r"\\?\").unwrap_or(&raw).to_string();
            Command::new("cmd")
                .args(["/C", "start", "", &clean])
                .spawn()
        };
        #[cfg(target_os = "macos")]
        let spawn_result = Command::new("open").arg(&resolved).spawn();
        #[cfg(all(unix, not(target_os = "macos")))]
        let spawn_result = Command::new("xdg-open").arg(&resolved).spawn();

        match spawn_result {
            Ok(_) => {
                self.status_banner = "Opened full web changelog in default browser.".to_string();
                self.log(format!("[Changelog] Opened {}", resolved.display()));
            }
            Err(e) => {
                self.status_banner = format!("Failed to open web changelog: {e}");
                self.log(format!("[Error] Could not open changelog: {e}"));
            }
        }
    }

    fn view_changelog_tab(&self) -> Element<'_, Message> {
        let header = row![
            column![
                text("RELEASE HISTORY & ENGINE NOTES")
                    .size(11.5)
                    .color(PATINA),
                text("Changelog").size(26).color(TEXT_HUESO),
            ]
            .spacing(4),
            space::horizontal(),
            button(text("Open Full Web Changelog ↗").size(13.5).color(BG_BASALTO))
                .padding([10, 18])
                .on_press(Message::OpenWebChangelog)
                .style(|_, status| primary_btn_style(status)),
        ]
        .align_y(Alignment::Center);

        let mut timeline_col = column![].spacing(14);
        for release in CHANGELOG_RELEASES {
            let featured = release.featured;
            let version_pill = container(
                text(release.version).size(12.5).color(if featured {
                    BG_BASALTO
                } else {
                    TEXT_HUESO
                }),
            )
            .padding([4, 10])
            .style(move |_| {
                card_style(
                    if featured { PATINA } else { BG_PIZARRA_ELEV },
                    if featured { PATINA_HOVER } else { BORDER_PIZARRA },
                    2.0,
                )
            });

            let status_color = if featured { BRASA } else { BRONCE };
            let status_pill = container(text(release.badge).size(11.0).color(status_color))
                .padding([4, 9])
                .style(move |_| {
                    card_style(
                        BG_BASALTO_DEEP,
                        if featured {
                            Color::from_rgba(
                                0xEF as f32 / 255.0,
                                0x96 as f32 / 255.0,
                                0x6F as f32 / 255.0,
                                0.45,
                            )
                        } else {
                            BORDER_PIZARRA
                        },
                        2.0,
                    )
                });

            let top_row = row![
                version_pill,
                status_pill,
                space::horizontal(),
                text(release.date).size(11.5).color(TEXT_MUTED),
            ]
            .spacing(8)
            .align_y(Alignment::Center);

            let mut entries_col = column![].spacing(8);
            for entry in release.entries {
                let tag_color = match entry.category {
                    "MOTOR" | "PBR 32²" => PATINA,
                    "AUDIO" => PATINA_HOVER,
                    "FÍSICAS" => BRASA,
                    "VOXELS" | "CPU/GPU" => BRONCE,
                    _ => TEXT_HUESO,
                };
                let cat_badge = container(text(entry.category).size(10.0).color(tag_color))
                    .padding([2, 7])
                    .width(Length::Fixed(64.0))
                    .center_x(Length::Fixed(64.0))
                    .style(|_| card_style(BG_BASALTO_DEEP, BORDER_PIZARRA, 2.0));

                let entry_row = row![
                    cat_badge,
                    column![
                        text(entry.title).size(13.0).color(TEXT_HUESO),
                        text(entry.detail).size(11.8).color(TEXT_MUTED),
                    ]
                    .spacing(2)
                    .width(Length::Fill),
                ]
                .spacing(10)
                .align_y(Alignment::Start);

                entries_col = entries_col.push(entry_row);
            }

            let card = container(
                column![
                    top_row,
                    text(release.headline).size(16.0).color(TEXT_HUESO),
                    entries_col,
                ]
                .spacing(10),
            )
            .padding(16)
            .width(Length::Fill)
            .style(move |_| {
                card_style(
                    if featured { BG_PIZARRA } else { BG_DOCK },
                    if featured { PATINA } else { BORDER_PIZARRA },
                    2.0,
                )
            });

            timeline_col = timeline_col.push(card);
        }

        let footer_row = row![
            text(&self.status_banner).size(12.0).color(TEXT_MUTED),
            space::horizontal(),
            text("docs/changelog.html  ·  CHANGELOG.md")
                .size(11.5)
                .color(BRONCE),
        ]
        .align_y(Alignment::Center);

        column![
            header,
            scrollable(timeline_col)
                .width(Length::Fill)
                .height(Length::Fill),
            footer_row,
        ]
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

fn primary_btn_style(status: button::Status) -> button::Style {
    let bg = if matches!(status, button::Status::Hovered) {
        PATINA_HOVER
    } else {
        PATINA
    };
    button::Style {
        background: Some(Background::Color(bg)),
        text_color: BG_BASALTO,
        border: Border {
            color: PATINA_HOVER,
            width: 1.0,
            radius: 2.0.into(),
        },
        ..Default::default()
    }
}

fn secondary_btn_style(status: button::Status) -> button::Style {
    let bg = if matches!(status, button::Status::Hovered) {
        BG_PIZARRA_ELEV
    } else {
        BG_PIZARRA
    };
    button::Style {
        background: Some(Background::Color(bg)),
        text_color: TEXT_HUESO,
        border: Border {
            color: BORDER_PIZARRA,
            width: 1.0,
            radius: 2.0.into(),
        },
        ..Default::default()
    }
}

fn danger_btn_style() -> button::Style {
    button::Style {
        background: Some(Background::Color(DANGER_BG)),
        text_color: BRASA,
        border: Border {
            color: Color::from_rgb(0.45, 0.24, 0.19),
            width: 1.0,
            radius: 2.0.into(),
        },
        ..Default::default()
    }
}

#[cfg(any(target_os = "macos", test))]
fn detect_macos_vulkan_sdk_in(
    env_sdk: Option<&str>,
    home_dir: Option<&Path>,
    system_prefixes: &[&Path],
) -> Option<PathBuf> {
    let has_vulkan_files = |root: &Path| {
        root.join("lib/libvulkan.1.dylib").is_file()
            || root
                .join("share/vulkan/icd.d/MoltenVK_icd.json")
                .is_file()
    };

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
                .filter(|p| p.is_dir() && has_vulkan_files(p))
                .collect();
            candidates.sort();
            if let Some(latest) = candidates.pop() {
                return Some(latest);
            }
        }
    }

    for prefix in system_prefixes {
        if has_vulkan_files(prefix) {
            return Some(prefix.to_path_buf());
        }
    }

    None
}

#[cfg(target_os = "macos")]
fn configure_macos_vulkan_env(cmd: &mut Command) -> Option<String> {
    let env_sdk = std::env::var("VULKAN_SDK").ok();
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let system_prefixes = [Path::new("/usr/local"), Path::new("/opt/homebrew")];
    let sdk_root = detect_macos_vulkan_sdk_in(env_sdk.as_deref(), home.as_deref(), &system_prefixes)?;

    if env_sdk.as_deref().map_or(true, |v| v.trim().is_empty()) {
        cmd.env("VULKAN_SDK", &sdk_root);
    }

    let mut configured = vec![format!("SDK={}", sdk_root.display())];

    let lib_dir = sdk_root.join("lib");
    if lib_dir.is_dir() && std::env::var_os("DYLD_LIBRARY_PATH").is_none() {
        cmd.env("DYLD_LIBRARY_PATH", &lib_dir);
        configured.push(format!("DYLD_LIBRARY_PATH={}", lib_dir.display()));
    }

    if std::env::var_os("VK_ICD_FILENAMES").is_none()
        && std::env::var_os("VK_DRIVER_FILES").is_none()
    {
        let icd_candidates = [
            sdk_root.join("share/vulkan/icd.d/MoltenVK_icd.json"),
            PathBuf::from("/usr/local/share/vulkan/icd.d/MoltenVK_icd.json"),
            PathBuf::from("/opt/homebrew/share/vulkan/icd.d/MoltenVK_icd.json"),
        ];
        if let Some(icd) = icd_candidates.into_iter().find(|p| p.is_file()) {
            cmd.env("VK_ICD_FILENAMES", &icd);
            configured.push(format!("VK_ICD_FILENAMES={}", icd.display()));
        }
    }

    let layers_dir = sdk_root.join("share/vulkan/explicit_layer.d");
    if layers_dir.is_dir() && std::env::var_os("VK_LAYER_PATH").is_none() {
        cmd.env("VK_LAYER_PATH", &layers_dir);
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
        let env_detected =
            detect_macos_vulkan_sdk_in(env_dir.to_str(), Some(&base), &[]);
        assert_eq!(env_detected, Some(env_dir));

        let _ = std::fs::remove_dir_all(&base);
    }
}
