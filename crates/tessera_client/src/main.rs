#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod block_icons;
#[allow(dead_code)]
mod brand;
mod chat;
mod intro;
mod inventory;
mod keybind;
mod skin_studio;
mod ui;
#[allow(dead_code)]
mod ui_theme;

use block_icons::BlockIconCache;
use brand::{load_tessera_window_icon, BrandTextures};
use chat::{execute_chat_line, ChatState};
use devand_audio::{AudioEngine, SoundMaterial};
use devand_core::config::{FpsLimit, GameSettings, SkinPreset};
use devand_core::day_cycle::{phase_from_sun, shortest_angle_delta_deg};
use devand_core::launch::LaunchOptions;
use devand_core::paths::AppPaths;
use devand_core::time::{FixedTimestep, FrameMetrics};
use devand_core::world_meta::{
    create_world_with_mode, delete_world, ensure_default_world, list_worlds, GameMode,
};
use devand_core::{ENGINE_NAME, ENGINE_VERSION, GAME_NAME, SIM_TICK_HZ, STUDIO_NAME};
use devand_physics::{controller::CameraMatrices, CameraMode, MoveInput};
use devand_render::{
    AvatarRenderState, DroppedItemVisual, FirstPersonItemState, RenderSceneInput, TesseraRenderer,
};
use devand_voxel::{BlockId, EmitterLight};
use glam::{Mat4, Vec3};
use inventory::{InventoryState, SlotTarget, HOTBAR_SIZE};
use keybind::{keycode_to_str, pretty_key_name, ControlAction};
use raw_window_handle::{HasDisplayHandle, HasWindowHandle};
use skin_studio::{SkinStudioState, SkinStudioTab, TurntableCameraMode, TurntableHeldPreview};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tessera_sim::{ItemStack, SimSoundEvent, TesseraSim, BACKPACK_SLOTS, FLAT_SURFACE_Y, MAX_ITEM_STACK};
use tracing::{error, info};
use ui::{draw_client_ui, ClientUiState, MenuSubPanel, ScreenState, SettingsTab, UiAction};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{DeviceEvent, DeviceId, ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{CursorGrabMode, Fullscreen, Window, WindowId};

const RMB_PLACE_REPEAT_SECS: f32 = 0.18;
const LMB_MINE_SWING_SECS: f32 = 0.22;
const FREEPLAY_BREAK_REPEAT_SECS: f32 = 0.16;
const PICKUP_ZIP_SECS: f32 = 0.14;
const TRACKPAD_SCROLL_STEP_PX: f32 = 24.0;

/// Advances the world day/night clock strictly during active gameplay (`is_playing == true`),
/// freezing 100% in pause and menus while smoothly decaying any residual manual `/sun` offset.
#[allow(clippy::too_many_arguments)]
fn step_active_day_cycle(
    is_playing: bool,
    day_cycle_enabled: bool,
    is_auto_capture: bool,
    clamped_dt: f32,
    sim: &mut TesseraSim,
    settings: &mut GameSettings,
    sun_elev_residual_deg: &mut f32,
    sun_azim_residual_deg: &mut f32,
) {
    if !is_playing || !day_cycle_enabled || is_auto_capture {
        return;
    }
    let state = sim.advance_world_time(clamped_dt as f64, settings.day_cycle_speed);
    let decay = (-clamped_dt * 1.5).exp();
    *sun_elev_residual_deg *= decay;
    *sun_azim_residual_deg *= decay;
    if sun_elev_residual_deg.abs() < 0.01 {
        *sun_elev_residual_deg = 0.0;
    }
    if sun_azim_residual_deg.abs() < 0.01 {
        *sun_azim_residual_deg = 0.0;
    }
    settings.sun_elevation = (state.sun_elevation_deg + *sun_elev_residual_deg).clamp(-88.0, 88.0);
    settings.sun_azimuth = (state.sun_azimuth_deg + *sun_azim_residual_deg).rem_euclid(360.0);
}

#[derive(Debug, Clone, Copy)]
struct ActivePickupAnim {
    block: BlockId,
    count: u32,
    from_pos: Vec3,
    bob_phase: f32,
    elapsed: f32,
}

/// Accumulates smooth continuous pixel-scroll deltas (macOS trackpad / Magic Mouse)
/// and returns signed discrete hotbar steps (`+1` per `24 px` upward, `-1` per `24 px` downward).
/// Reversing direction clears opposite-sign fractional residue immediately for crisp responsiveness.
fn consume_pixel_scroll(accum: &mut f32, delta_px: f32) -> i32 {
    if !delta_px.is_finite() || delta_px == 0.0 {
        return 0;
    }
    if (*accum > 0.0 && delta_px < 0.0) || (*accum < 0.0 && delta_px > 0.0) {
        *accum = 0.0;
    }
    *accum += delta_px;
    let mut steps = 0;
    while *accum >= TRACKPAD_SCROLL_STEP_PX {
        *accum -= TRACKPAD_SCROLL_STEP_PX;
        steps += 1;
    }
    while *accum <= -TRACKPAD_SCROLL_STEP_PX {
        *accum += TRACKPAD_SCROLL_STEP_PX;
        steps -= 1;
    }
    steps
}

/// Accumulates wheel notches (`±1.0`) and fractional Windows Precision Touchpad `LineDelta`
/// scroll events, resetting opposite-sign residue immediately on direction reversal.
fn consume_line_scroll(accum: &mut f32, delta_lines: f32) -> i32 {
    if !delta_lines.is_finite() || delta_lines.abs() < 1e-4 {
        return 0;
    }
    if *accum * delta_lines < 0.0 {
        *accum = 0.0;
    }
    *accum += delta_lines;
    if accum.abs() < 0.95 {
        return 0;
    }
    let raw = if *accum > 0.0 {
        (*accum + 0.05).floor() as i32
    } else {
        (*accum - 0.05).ceil() as i32
    };
    *accum = (*accum - raw as f32).clamp(-0.94, 0.94);
    if accum.abs() < 0.06 {
        *accum = 0.0;
    }
    raw
}

/// Builds a flattering showcase camera for the Live 3D Turntable Skin Studio across
/// `FullBody` (`48°` FOV, `2.85 m`), `HeadCloseUp` (`35°` tight portrait FOV, `1.22 m`),
/// and `BackView` (`48°` FOV, `2.85 m`), framing the Explorer cleanly in the RIGHT ~60%
/// of the viewport beside the left-docked studio sidebar (`NDC x ≈ +0.31`).
/// Returns `(CameraMatrices, base_facing_yaw)` where `base_facing_yaw` faces the Explorer toward `eye`.
fn build_skin_turntable_camera(
    feet_pos: Vec3,
    look_dir_xz: Vec3,
    aspect: f32,
    mode: TurntableCameraMode,
) -> (CameraMatrices, f32) {
    let mut fwd_xz = Vec3::new(look_dir_xz.x, 0.0, look_dir_xz.z);
    if fwd_xz.length_squared() < 1e-6 {
        fwd_xz = Vec3::NEG_Z;
    } else {
        fwd_xz = fwd_xz.normalize();
    }
    let right = fwd_xz.cross(Vec3::Y).normalize();
    let (fov_deg, dist, target_y, eye_lift, min_shift, max_shift) = match mode {
        TurntableCameraMode::HeadCloseUp => (35.0_f32, 1.22_f32, 1.48_f32, 0.04_f32, 0.18_f32, 0.44_f32),
        TurntableCameraMode::FullBody | TurntableCameraMode::BackView => {
            (48.0_f32, 2.85_f32, 0.94_f32, 0.22_f32, 0.46_f32, 0.84_f32)
        }
    };
    let fov_y = fov_deg.to_radians();
    let half_h = dist * (fov_y * 0.5).tan();
    let half_w = half_h * aspect.max(0.5);
    let right_shift = (0.31 * half_w).clamp(min_shift, max_shift);
    let char_focus = feet_pos + Vec3::Y * target_y;
    let target = char_focus - right * right_shift;
    let eye = target - fwd_xz * dist + Vec3::Y * eye_lift;
    let view = Mat4::look_at_rh(eye, target, Vec3::Y);
    let mut proj = Mat4::perspective_rh(fov_y, aspect.max(0.5), 0.1, 1200.0);
    proj.y_axis.y *= -1.0;
    let to_cam = eye - feet_pos;
    let base_facing_yaw = to_cam.z.atan2(to_cam.x);
    (
        CameraMatrices {
            eye,
            forward: (target - eye).normalize(),
            view,
            proj,
            view_proj: proj * view,
        },
        base_facing_yaw,
    )
}

#[cfg(any(target_os = "macos", test))]
fn resolve_macos_vulkan_icd_and_layers(
    root_dir: &std::path::Path,
) -> Option<(PathBuf, PathBuf, Option<PathBuf>)> {
    let local_sdk = root_dir.join("tools").join("vulkan");
    if !local_sdk.is_dir() {
        return None;
    }
    let icd_candidates = [
        local_sdk.join("share/vulkan/icd.d/MoltenVK_icd.json"),
        local_sdk.join("etc/vulkan/icd.d/MoltenVK_icd.json"),
    ];
    let icd = icd_candidates.into_iter().find(|p| p.is_file())?;
    let layers_dir = local_sdk.join("share/vulkan/explicit_layer.d");
    let layers = layers_dir.is_dir().then_some(layers_dir);
    Some((local_sdk, icd, layers))
}

/// Ensures macOS Vulkan loader discovers the workspace-local `tools/vulkan` MoltenVK ICD and
/// validation layers even if `tessera_client` is launched directly with an empty environment.
/// Must be called once at the very beginning of `main()` before any worker threads are spawned.
#[cfg(target_os = "macos")]
fn ensure_macos_local_vulkan_env(root_dir: &std::path::Path) {
    let Some((sdk, icd, layers_opt)) = resolve_macos_vulkan_icd_and_layers(root_dir) else {
        return;
    };
    let has_valid_icd = std::env::var_os("VK_ICD_FILENAMES")
        .is_some_and(|v| std::path::Path::new(&v).is_file())
        || std::env::var_os("VK_DRIVER_FILES")
            .is_some_and(|v| std::path::Path::new(&v).is_file());
    if !has_valid_icd {
        // SAFETY: Called strictly at single-threaded process startup in `main()` prior to
        // initializing tracing, rayon, audio, or winit.
        unsafe {
            std::env::set_var("VK_ICD_FILENAMES", &icd);
        }
    }
    let has_valid_sdk =
        std::env::var_os("VULKAN_SDK").is_some_and(|v| std::path::Path::new(&v).is_dir());
    if !has_valid_sdk {
        unsafe {
            std::env::set_var("VULKAN_SDK", &sdk);
        }
    }
    if let Some(layers) = layers_opt {
        let has_valid_layers =
            std::env::var_os("VK_LAYER_PATH").is_some_and(|v| std::path::Path::new(&v).is_dir());
        if !has_valid_layers {
            unsafe {
                std::env::set_var("VK_LAYER_PATH", &layers);
            }
        }
    }
}

#[cfg(any(target_os = "windows", test))]
fn find_windows_layers_dir(sdk_root: &std::path::Path) -> Option<PathBuf> {
    for sub in ["Bin", "bin"] {
        let candidate = sdk_root.join(sub);
        if candidate.join("VkLayer_khronos_validation.json").is_file() {
            return Some(candidate);
        }
    }
    let explicit = sdk_root.join("share").join("vulkan").join("explicit_layer.d");
    if explicit.join("VkLayer_khronos_validation.json").is_file() {
        return Some(explicit);
    }
    None
}

#[cfg(any(target_os = "windows", test))]
fn has_windows_vulkan_sdk_files(sdk_root: &std::path::Path) -> bool {
    for sub in ["Bin", "bin"] {
        let dir = sdk_root.join(sub);
        if dir.join("vulkan-1.dll").is_file()
            || dir.join("slangc.exe").is_file()
            || dir.join("VkLayer_khronos_validation.json").is_file()
        {
            return true;
        }
    }
    false
}

/// Resolves workspace-local `tools/vulkan`, `$VULKAN_SDK`, or the newest LunarG `C:\VulkanSDK\<ver>`
/// along with its explicit validation layer directory on Windows.
#[cfg(any(target_os = "windows", test))]
fn resolve_windows_vulkan_sdk_and_layers(
    root_dir: &std::path::Path,
    env_sdk: Option<&str>,
    system_sdk_parent: &std::path::Path,
) -> Option<(PathBuf, Option<PathBuf>)> {
    let local_sdk = root_dir.join("tools").join("vulkan");
    if local_sdk.is_dir() && has_windows_vulkan_sdk_files(&local_sdk) {
        let layers = find_windows_layers_dir(&local_sdk);
        return Some((local_sdk, layers));
    }

    if let Some(sdk) = env_sdk.map(str::trim).filter(|s| !s.is_empty()) {
        let p = PathBuf::from(sdk);
        if p.is_dir() {
            let layers = find_windows_layers_dir(&p);
            return Some((p, layers));
        }
    }

    if let Ok(entries) = std::fs::read_dir(system_sdk_parent) {
        let mut versions: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_dir() && has_windows_vulkan_sdk_files(p))
            .collect();
        versions.sort();
        if let Some(latest) = versions.pop() {
            let layers = find_windows_layers_dir(&latest);
            return Some((latest, layers));
        }
    }
    None
}

/// Configures `VULKAN_SDK` and `VK_LAYER_PATH` on Windows from `tools/vulkan` or installed
/// LunarG Vulkan SDKs without touching `VK_ICD_FILENAMES` (preserving hardware GPU ICD discovery).
#[cfg(target_os = "windows")]
fn ensure_windows_local_vulkan_env(root_dir: &std::path::Path) {
    let env_sdk = std::env::var("VULKAN_SDK").ok();
    let Some((sdk, layers_opt)) = resolve_windows_vulkan_sdk_and_layers(
        root_dir,
        env_sdk.as_deref(),
        std::path::Path::new(r"C:\VulkanSDK"),
    ) else {
        return;
    };
    let using_local_sdk = sdk == root_dir.join("tools").join("vulkan");
    let has_valid_sdk =
        std::env::var_os("VULKAN_SDK").is_some_and(|v| std::path::Path::new(&v).is_dir());
    if using_local_sdk || !has_valid_sdk {
        // SAFETY: Called strictly at single-threaded process startup in `main()` prior to
        // initializing tracing, rayon, audio, or winit.
        unsafe {
            std::env::set_var("VULKAN_SDK", &sdk);
        }
    }
    if let Some(layers) = layers_opt {
        let has_valid_layers =
            std::env::var_os("VK_LAYER_PATH").is_some_and(|v| std::path::Path::new(&v).is_dir());
        if !has_valid_layers {
            unsafe {
                std::env::set_var("VK_LAYER_PATH", &layers);
            }
        }
    }
}

fn main() -> anyhow::Result<()> {
    #[cfg(all(windows, not(debug_assertions)))]
    {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn AttachConsole(dwProcessId: u32) -> i32;
        }
        // Attach to parent terminal stdout/stderr when invoked from CLI; silent no-op from Explorer/Launcher.
        unsafe {
            let _ = AttachConsole(0xFFFF_FFFF);
        }
    }

    let paths = AppPaths::discover();
    #[cfg(target_os = "macos")]
    ensure_macos_local_vulkan_env(&paths.root_dir);
    #[cfg(target_os = "windows")]
    ensure_windows_local_vulkan_env(&paths.root_dir);

    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    paths.ensure_runtime_dirs()?;

    let launch = LaunchOptions::from_env();
    let mut settings = GameSettings::load_or_default(&paths.settings_file);

    if let (Some(w), Some(h)) = (launch.width, launch.height) {
        settings.resolution = [w, h];
    }
    if let Some(fs) = launch.fullscreen {
        settings.fullscreen = fs;
    }
    if let Some(vs) = launch.vsync {
        settings.vsync = vs;
    }
    if let Some(cap) = launch.max_fps {
        settings.fps_limit = if cap == 0 {
            FpsLimit::Unlimited
        } else {
            FpsLimit::Cap(cap)
        };
    }
    if let Some(rd) = launch.render_distance {
        settings.render_distance = rd;
    }
    if let Some(dbg) = launch.debug_hud {
        settings.show_debug_hud = dbg;
    }
    if let Some(elev) = launch.sun_elev_override {
        settings.sun_elevation = elev;
        settings.day_cycle_enabled = false;
    }
    let is_auto_capture = launch.capture_path.is_some();

    let world_meta = if let Some(req_id) = launch
        .world_id
        .as_deref()
        .or(settings.last_world_id.as_deref())
    {
        list_worlds(&paths.worlds_dir)
            .into_iter()
            .find(|w| w.id == req_id)
            .unwrap_or_else(|| {
                ensure_default_world(&paths.worlds_dir).expect("Failed to create default world")
            })
    } else {
        ensure_default_world(&paths.worlds_dir)?
    };

    if !is_auto_capture {
        settings.last_world_id = Some(world_meta.id.clone());
        let _ = settings.save(&paths.settings_file);
    }

    info!(
        studio = STUDIO_NAME,
        engine = ENGINE_NAME,
        version = ENGINE_VERSION,
        world = %world_meta.name,
        vsync = settings.vsync,
        fps_limit = ?settings.fps_limit,
        "Starting Tessera Client"
    );

    let cli_args: Vec<String> = std::env::args().skip(1).collect();
    let cli_fluid_demo: Option<String> = cli_args
        .iter()
        .position(|a| a == "--fluid-demo")
        .and_then(|pos| cli_args.get(pos + 1))
        .cloned();
    let buoyant_wood_demo = cli_fluid_demo
        .as_deref()
        .is_some_and(|n| n.eq_ignore_ascii_case("buoyant-wood"));

    let mut sim = TesseraSim::new(paths.worlds_dir.clone(), world_meta, settings.render_distance);
    if launch.sun_elev_override.is_none() {
        let init_day = sim.day_cycle_state();
        settings.sun_elevation = init_day.sun_elevation_deg;
        settings.sun_azimuth = init_day.sun_azimuth_deg;
    }
    if let Some(ref demo_name) = cli_fluid_demo {
        if let Some((pos, yaw_deg, pitch_deg)) = sim.setup_fluid_demo(demo_name) {
            if launch.spawn_override.is_none() {
                let mut p = sim.player_mut();
                p.pos = Vec3::new(pos[0], pos[1], pos[2]);
                p.prev_pos = p.pos;
                p.vel = Vec3::ZERO;
                p.yaw = yaw_deg.to_radians();
                p.pitch = pitch_deg.to_radians();
                p.body_yaw = p.yaw;
                p.prev_body_yaw = p.yaw;
                if pos[1] > 20.0 {
                    p.flying = true;
                }
            }
        }
    }
    if let Some([x, y, z, yaw_deg, pitch_deg]) = launch.spawn_override {
        let mut p = sim.player_mut();
        p.pos = Vec3::new(x, y, z);
        p.prev_pos = p.pos;
        p.vel = Vec3::ZERO;
        p.yaw = yaw_deg.to_radians();
        p.pitch = pitch_deg.to_radians();
        p.body_yaw = p.yaw;
        p.prev_body_yaw = p.yaw;
        if y > 26.0 {
            p.flying = true;
        }
    }
    if let Some(cam_idx) = launch.camera_mode_override {
        let mut p = sim.player_mut();
        p.camera_mode = match cam_idx {
            1 => CameraMode::ThirdPersonBack,
            2 => CameraMode::ThirdPersonFront,
            3 => CameraMode::Isometric,
            _ => CameraMode::FirstPerson,
        };
    }
    if let Some(slot) = launch.hold_slot_override {
        sim.selected_slot = slot.min(HOTBAR_SIZE - 1);
    }
    let cli_game_mode: Option<GameMode> = cli_args
        .iter()
        .position(|a| a == "--game-mode")
        .and_then(|pos| cli_args.get(pos + 1))
        .and_then(|val| match val.to_ascii_lowercase().as_str() {
            "story" | "survival" => Some(GameMode::Story),
            "freeplay" | "creative" => Some(GameMode::Freeplay),
            _ => None,
        });
    let cli_fly = cli_args.iter().any(|a| a == "--fly");
    let cli_trigger_break = cli_args.iter().any(|a| a == "--trigger-break");
    let cli_mining_preview: Option<f32> = cli_args
        .iter()
        .position(|a| a == "--mining-preview")
        .and_then(|pos| cli_args.get(pos + 1))
        .and_then(|val| val.parse::<f32>().ok())
        .filter(|v| v.is_finite())
        .map(|v| v.clamp(0.0, 0.99));

    if let Some(mode) = cli_game_mode {
        sim.set_game_mode(mode);
    } else if cli_trigger_break {
        sim.set_game_mode(GameMode::Freeplay);
    }

    if cli_fly && sim.game_mode().is_freeplay() {
        let mut p = sim.player_mut();
        p.flying = true;
        if launch.spawn_override.is_none() {
            p.pos = Vec3::new(1.5, 26.0, 12.5);
            p.prev_pos = p.pos;
            p.vel = Vec3::ZERO;
            p.yaw = (-96.0_f32).to_radians();
            p.pitch = (-14.0_f32).to_radians();
            p.body_yaw = p.yaw;
            p.prev_body_yaw = p.yaw;
        }
    }

    // Pre-stream immediate chunks around any overridden spawn location
    sim.stream_chunks_around_player(96);

    if launch.spawn_demo_drops {
        if cli_game_mode.is_none() {
            sim.set_game_mode(GameMode::Story);
        }
        let (p_pos, look) = {
            let p = sim.player();
            (p.pos, p.look_direction())
        };
        let mut fwd_xz = Vec3::new(look.x, 0.0, look.z);
        if fwd_xz.length_squared() < 1e-4 {
            fwd_xz = Vec3::NEG_Z;
        } else {
            fwd_xz = fwd_xz.normalize();
        }
        let right_xz = fwd_xz.cross(Vec3::Y).normalize_or_zero();
        let showcase = [
            (BlockId::STONE, 1u32, -1.05_f32, 2.05_f32),
            (BlockId::WOOD, 8u32, -0.52_f32, 2.35_f32),
            (BlockId::CARVED_PILLAR, 24u32, 0.0_f32, 2.55_f32),
            (BlockId::AMBER_LANTERN, 1u32, 0.52_f32, 2.35_f32),
            (BlockId::BLUEBELL, 3u32, 1.05_f32, 2.05_f32),
        ];
        for (block, count, side, dist) in showcase {
            let pos = Vec3::new(
                p_pos.x + fwd_xz.x * dist + right_xz.x * side,
                p_pos.y + 0.55,
                p_pos.z + fwd_xz.z * dist + right_xz.z * side,
            );
            sim.spawn_dropped_item_at(block, count, pos, Vec3::ZERO, 30.0);
        }
    }

    let open_skin_menu = cli_args.iter().any(|a| a == "--open-skin-menu");
    let open_skin_painter = cli_args.iter().any(|a| a == "--open-skin-painter");
    let open_skin_library = cli_args.iter().any(|a| a == "--open-skin-library");
    let open_worlds = cli_args.iter().any(|a| a == "--open-worlds");
    let open_create_world = cli_args.iter().any(|a| a == "--open-create-world");
    let open_settings = cli_args.iter().any(|a| a == "--open-settings");
    let open_audio_settings = cli_args.iter().any(|a| a == "--open-audio-settings");
    let open_inventory = cli_args.iter().any(|a| a == "--open-inventory");
    let open_pause = cli_args.iter().any(|a| a == "--open-pause");
    if let Some(slug) = cli_args
        .iter()
        .position(|a| a == "--skin-preset")
        .and_then(|pos| cli_args.get(pos + 1))
    {
        if let Some(preset) = SkinPreset::from_cli_slug(slug) {
            settings.player_skin.apply_preset(preset);
        }
    }
    let any_direct_screen = open_skin_menu
        || open_skin_painter
        || open_skin_library
        || open_worlds
        || open_create_world
        || open_settings
        || open_audio_settings
        || open_inventory
        || open_pause;

    let mut ui_state = ClientUiState::new(
        launch.skip_intro || any_direct_screen,
        launch.skip_menu
            && !(open_skin_menu
                || open_skin_painter
                || open_skin_library
                || open_worlds
                || open_create_world
                || open_settings
                || open_audio_settings),
        settings.show_debug_hud,
    );
    if cli_args.iter().any(|a| a == "--hide-hud") {
        ui_state.hide_hud = true;
    }

    let mut skin_studio = SkinStudioState::new(&settings.player_skin);
    if open_skin_painter {
        ui_state.screen = ScreenState::MainMenu;
        ui_state.sub_panel = MenuSubPanel::SkinStudio;
        skin_studio.apply_demo_paint_mark();
    } else if open_skin_library {
        ui_state.screen = ScreenState::MainMenu;
        ui_state.sub_panel = MenuSubPanel::SkinStudio;
        skin_studio.active_tab = SkinStudioTab::Library;
    } else if open_skin_menu {
        ui_state.screen = ScreenState::MainMenu;
        ui_state.sub_panel = MenuSubPanel::SkinStudio;
        skin_studio.active_tab = SkinStudioTab::Builder;
        skin_studio.camera_mode = TurntableCameraMode::FullBody;
    } else if open_create_world {
        ui_state.screen = ScreenState::MainMenu;
        ui_state.sub_panel = MenuSubPanel::CreateWorld;
    } else if open_worlds {
        ui_state.screen = ScreenState::MainMenu;
        ui_state.sub_panel = MenuSubPanel::Worlds;
    } else if open_audio_settings {
        ui_state.screen = ScreenState::MainMenu;
        ui_state.sub_panel = MenuSubPanel::Settings;
        ui_state.settings_tab = SettingsTab::Audio;
    } else if open_settings {
        ui_state.screen = ScreenState::MainMenu;
        ui_state.sub_panel = MenuSubPanel::Settings;
        ui_state.settings_tab = SettingsTab::General;
    } else if open_pause {
        ui_state.screen = ScreenState::Paused;
        ui_state.sub_panel = MenuSubPanel::Home;
    } else if open_inventory {
        ui_state.screen = ScreenState::Playing;
        ui_state.sub_panel = MenuSubPanel::Home;
    }

    let audio = if is_auto_capture {
        AudioEngine::new_headless(48_000)
    } else {
        AudioEngine::new()
    };
    audio.set_volumes(
        settings.master_volume,
        settings.sfx_volume,
        settings.audio_muted,
    );
    audio.set_music_volume(settings.music_volume);

    let event_loop = EventLoop::new()?;
    event_loop.set_control_flow(ControlFlow::Poll);

    let mut inventory = InventoryState::default();
    if let Some(pos) = cli_args.iter().position(|a| a == "--hold-block") {
        if let Some(key) = cli_args.get(pos + 1) {
            if key.eq_ignore_ascii_case("air") || key.eq_ignore_ascii_case("empty") {
                sim.set_hotbar_slot(sim.selected_slot, None);
            } else if let Some(blk) = BlockId::parse_id_or_name(key) {
                sim.set_hotbar_slot(
                    sim.selected_slot,
                    ItemStack::sanitized(blk, if sim.game_mode().is_story() { 8 } else { 1 }),
                );
            }
        }
    }
    inventory.sync_from_sim(&sim);
    ui_state.new_world_game_mode = sim.game_mode();
    if open_inventory {
        inventory.open();
    }

    let egui_ctx = egui::Context::default();
    ui_theme::install_tessera_theme(&egui_ctx);

    let was_day_cycle_enabled = settings.day_cycle_enabled;
    let mut app = TesseraApp {
        paths,
        settings,
        sim,
        audio,
        ui_state,
        chat: ChatState::default(),
        inventory,
        skin_studio,
        block_icons: BlockIconCache::new(),
        brand: BrandTextures::default(),
        window: None,
        renderer: None,
        egui_ctx,
        egui_winit: None,
        timestep: FixedTimestep::new(SIM_TICK_HZ),
        metrics: FrameMetrics::default(),
        start_time: Instant::now(),
        last_frame: Instant::now(),
        world_elapsed: 0.0,
        paused_alpha: 0.0,
        equip_dip: 0.0,
        keys_down: HashSet::new(),
        mouse_delta: (0.0, 0.0),
        scroll_pixel_accum: 0.0,
        scroll_line_accum: 0.0,
        turntable_dragging: false,
        last_cursor_x: None,
        rmb_held: false,
        rmb_repeat_timer: 0.0,
        lmb_held: false,
        lmb_repeat_timer: 0.0,
        jump_just_pressed: false,
        fly_toggle_just_pressed: false,
        cursor_locked: false,
        pending_screenshot: None,
        auto_capture_path: launch.capture_path.map(PathBuf::from),
        capture_frames_target: launch.capture_frames.unwrap_or(24).max(2),
        pickup_anims: Vec::with_capacity(16),
        trigger_break_pending: cli_trigger_break,
        trigger_break_active: false,
        buoyant_wood_demo,
        mining_preview: cli_mining_preview,
        mining_preview_swung: false,
        rendered_frames: 0,
        sun_elev_residual_deg: 0.0,
        sun_azim_residual_deg: 0.0,
        was_day_cycle_enabled,
        water_ambience_timer: 1.0,
        cached_water_ambience: (0.0, 0.0, 0.0),
        init_error: None,
    };

    event_loop.run_app(&mut app)?;
    if let Some(err) = app.init_error {
        anyhow::bail!("Failed to initialize graphics: {err}");
    }
    Ok(())
}

struct TesseraApp {
    paths: AppPaths,
    settings: GameSettings,
    sim: TesseraSim,
    audio: AudioEngine,
    ui_state: ClientUiState,
    chat: ChatState,
    inventory: InventoryState,
    skin_studio: SkinStudioState,
    block_icons: BlockIconCache,
    brand: BrandTextures,
    window: Option<Arc<Window>>,
    renderer: Option<TesseraRenderer>,
    egui_ctx: egui::Context,
    egui_winit: Option<egui_winit::State>,
    timestep: FixedTimestep,
    metrics: FrameMetrics,
    start_time: Instant,
    last_frame: Instant,
    /// Gameplay-only elapsed clock: advances strictly in `ScreenState::Playing` and freezes 100% when paused.
    world_elapsed: f32,
    /// Snapshotted fixed-timestep interpolation alpha frozen on entering `ScreenState::Paused`.
    paused_alpha: f32,
    /// Brief first-person dip-and-raise transition triggered on hotbar slot switch (`1.0 -> 0.0`).
    equip_dip: f32,
    keys_down: HashSet<KeyCode>,
    mouse_delta: (f32, f32),
    /// Smooth pixel-scroll accumulator for macOS trackpads / Magic Mouse (`24 logical px` per hotbar slot).
    scroll_pixel_accum: f32,
    /// Line-scroll accumulator for notched wheels and Windows Precision Touchpad fractional `LineDelta`.
    scroll_line_accum: f32,
    /// Active left-drag state inside the open right-side Live 3D Skin Turntable viewport.
    turntable_dragging: bool,
    last_cursor_x: Option<f32>,
    rmb_held: bool,
    rmb_repeat_timer: f32,
    lmb_held: bool,
    lmb_repeat_timer: f32,
    jump_just_pressed: bool,
    fly_toggle_just_pressed: bool,
    cursor_locked: bool,
    pending_screenshot: Option<PathBuf>,
    auto_capture_path: Option<PathBuf>,
    capture_frames_target: u32,
    pickup_anims: Vec<ActivePickupAnim>,
    trigger_break_pending: bool,
    trigger_break_active: bool,
    buoyant_wood_demo: bool,
    mining_preview: Option<f32>,
    mining_preview_swung: bool,
    rendered_frames: u32,
    sun_elev_residual_deg: f32,
    sun_azim_residual_deg: f32,
    was_day_cycle_enabled: bool,
    water_ambience_timer: f32,
    cached_water_ambience: (f32, f32, f32),
    init_error: Option<String>,
}

impl TesseraApp {
    fn set_cursor_locked(&mut self, locked: bool) {
        if let Some(win) = &self.window {
            if locked {
                // Try `Locked` first (required on macOS where `Confined` is unsupported),
                // falling back cleanly to `Confined` on platforms where `Locked` is unavailable.
                let res = win
                    .set_cursor_grab(CursorGrabMode::Locked)
                    .or_else(|_| win.set_cursor_grab(CursorGrabMode::Confined));
                self.cursor_locked = res.is_ok();
                win.set_cursor_visible(!self.cursor_locked);
            } else {
                self.cursor_locked = false;
                let _ = win.set_cursor_grab(CursorGrabMode::None);
                win.set_cursor_visible(true);
            }
        } else {
            self.cursor_locked = false;
        }
    }

    fn is_action_down(&self, action: ControlAction) -> bool {
        action
            .keycode(&self.settings.keybindings)
            .is_some_and(|k| self.keys_down.contains(&k))
    }

    fn matches_action(&self, action: ControlAction, code: KeyCode) -> bool {
        action.keycode(&self.settings.keybindings) == Some(code)
    }

    fn is_key_bound_to_other_action(&self, code: KeyCode, excluded: ControlAction) -> bool {
        ControlAction::ALL
            .iter()
            .copied()
            .filter(|&a| a != excluded)
            .any(|a| self.matches_action(a, code))
    }

    #[inline]
    fn selected_block(&self) -> BlockId {
        self.sim.selected_held_block()
    }

    fn sync_sun_from_world_clock(&mut self) {
        let state = self.sim.day_cycle_state();
        self.settings.sun_elevation = state.sun_elevation_deg;
        self.settings.sun_azimuth = state.sun_azimuth_deg;
        self.sun_elev_residual_deg = 0.0;
        self.sun_azim_residual_deg = 0.0;
    }

    fn capture_sun_resume_residuals(&mut self) {
        let state = self.sim.day_cycle_state();
        let elev_d = self.settings.sun_elevation - state.sun_elevation_deg;
        let azim_d = shortest_angle_delta_deg(self.settings.sun_azimuth, state.sun_azimuth_deg);
        self.sun_elev_residual_deg = if elev_d.abs() > 0.05 { elev_d } else { 0.0 };
        self.sun_azim_residual_deg = if azim_d.abs() > 0.05 { azim_d } else { 0.0 };
    }

    fn sync_audio_volumes(&self) {
        self.audio.set_volumes(
            self.settings.master_volume,
            self.settings.sfx_volume,
            self.settings.audio_muted,
        );
        self.audio.set_music_volume(self.settings.music_volume);
    }

    fn sync_renderer_quality(&mut self) {
        if let Some(r) = &mut self.renderer {
            r.set_vsync(self.settings.vsync);
            r.set_render_scale(self.settings.render_scale);
            r.set_quality_tiers(
                self.settings.shader_quality.as_tier_u32(),
                self.settings.shadow_quality.as_tier_u32(),
                self.settings.cloud_quality.as_tier_u32(),
                self.settings.bloom_enabled,
            );
        }
    }

    fn sync_player_skin(&mut self) {
        if let Some(r) = &mut self.renderer {
            r.update_player_skin(&self.settings.player_skin);
        }
    }

    fn apply_game_mode(&mut self, mode: GameMode, notify: bool) {
        self.sim.set_game_mode(mode);
        self.inventory.sync_from_sim(&self.sim);
        self.settings.preferred_game_mode = mode;
        self.ui_state.new_world_game_mode = mode;
        if self.auto_capture_path.is_none() {
            let _ = self.settings.save(&self.paths.settings_file);
            let _ = self.sim.save_world();
        }
        if notify {
            self.ui_state.notify(if mode.is_story() {
                "Modo Historia"
            } else {
                "Modo Libre"
            });
        }
    }

    fn sync_inventory_survival(&mut self) {
        self.inventory.sync_from_sim(&self.sim);
    }

    fn quick_move_inventory_slot(&mut self, target: SlotTarget) {
        let Some(mut moving) = (match target {
            SlotTarget::Hotbar(i) => self.sim.hotbar_slot(i),
            SlotTarget::Backpack(i) => self.sim.backpack_slot(i),
        }) else {
            return;
        };

        let dst_range: std::ops::Range<usize> = match target {
            SlotTarget::Hotbar(_) => 0..BACKPACK_SLOTS,
            SlotTarget::Backpack(_) => 0..HOTBAR_SIZE,
        };
        let to_hotbar = matches!(target, SlotTarget::Backpack(_));

        for dst_idx in dst_range.clone() {
            if moving.count == 0 {
                break;
            }
            let cur = if to_hotbar {
                self.sim.hotbar_slot(dst_idx)
            } else {
                self.sim.backpack_slot(dst_idx)
            };
            if let Some(mut dst) = cur {
                if dst.item == moving.item && dst.count < MAX_ITEM_STACK {
                    let take = (MAX_ITEM_STACK - dst.count).min(moving.count);
                    dst.count += take;
                    moving.count -= take;
                    if to_hotbar {
                        self.sim.set_hotbar_slot(dst_idx, Some(dst));
                    } else {
                        self.sim.set_backpack_slot(dst_idx, Some(dst));
                    }
                }
            }
        }
        for dst_idx in dst_range {
            if moving.count == 0 {
                break;
            }
            let cur = if to_hotbar {
                self.sim.hotbar_slot(dst_idx)
            } else {
                self.sim.backpack_slot(dst_idx)
            };
            if cur.is_none() {
                let take = moving.count.min(MAX_ITEM_STACK);
                let placed = ItemStack::sanitized(moving.item, take);
                moving.count -= take;
                if to_hotbar {
                    self.sim.set_hotbar_slot(dst_idx, placed);
                } else {
                    self.sim.set_backpack_slot(dst_idx, placed);
                }
            }
        }
        let rem_stack = ItemStack::sanitized(moving.item, moving.count);
        match target {
            SlotTarget::Hotbar(i) => self.sim.set_hotbar_slot(i, rem_stack),
            SlotTarget::Backpack(i) => self.sim.set_backpack_slot(i, rem_stack),
        }
    }

    fn dispatch_sim_events(&mut self) {
        for ev in self.sim.drain_sound_events() {
            match ev {
                SimSoundEvent::BlockHit {
                    pos,
                    block,
                    progress,
                } => {
                    self.audio
                        .play_block_hit(SoundMaterial::from_block(block), pos, progress);
                }
                SimSoundEvent::BlockBreak {
                    pos,
                    block,
                    is_micro,
                } => {
                    self.audio
                        .play_block_break(SoundMaterial::from_block(block), pos, is_micro);
                }
                SimSoundEvent::BlockPlace {
                    pos,
                    block,
                    is_micro,
                } => {
                    self.audio
                        .play_block_place(SoundMaterial::from_block(block), pos, is_micro);
                }
                SimSoundEvent::FloraBreak { pos, block } => {
                    self.audio
                        .play_block_break(SoundMaterial::from_block(block), pos, true);
                }
                SimSoundEvent::Footstep {
                    pos,
                    block,
                    sprinting,
                } => {
                    self.audio
                        .play_footstep(SoundMaterial::from_block(block), pos, sprinting);
                }
                SimSoundEvent::Jump { pos } => {
                    self.audio.play_jump(pos);
                }
                SimSoundEvent::Land {
                    pos,
                    block,
                    impact_speed,
                } => {
                    self.audio
                        .play_land(SoundMaterial::from_block(block), pos, impact_speed);
                }
                SimSoundEvent::WaterSplash { pos, intensity } => {
                    self.audio.play_water_splash(pos, intensity);
                }
                SimSoundEvent::SwimStroke { pos } => {
                    self.audio.play_swim_stroke(pos);
                }
                SimSoundEvent::ItemPickup { pos, stack_count } => {
                    let bonus = (stack_count.saturating_sub(1).min(16) as f32) * 0.012;
                    self.audio.play_item_pickup(pos, bonus);
                }
                SimSoundEvent::ItemDrop { pos } => {
                    self.audio.play_item_drop(pos);
                }
            }
        }

        for anim in self.sim.drain_pickup_anims() {
            self.pickup_anims.push(ActivePickupAnim {
                block: anim.block,
                count: anim.count,
                from_pos: anim.from_pos,
                bob_phase: anim.bob_phase,
                elapsed: 0.0,
            });
        }

        let chips = self.sim.drain_break_chips();
        let sparks = self.sim.drain_hit_sparks();
        let leaves = self.sim.drain_falling_leaves();
        if let Some(renderer) = &mut self.renderer {
            for chip in chips {
                renderer.spawn_block_shatter_fluid(
                    chip.pos,
                    chip.block,
                    chip.block_origin,
                    chip.face_tiles,
                    chip.sky_light,
                    chip.is_micro,
                    chip.floor_y,
                    chip.restitution,
                    chip.density,
                    chip.water_surface_y,
                );
            }
            for spark in sparks {
                renderer.spawn_mining_hit_sparks(
                    spark.pos,
                    spark.normal,
                    spark.face_tiles,
                    spark.sky_light,
                );
            }
            for leaf in leaves {
                renderer.spawn_falling_leaves(
                    leaf.pos,
                    leaf.tile,
                    leaf.sky_light,
                    leaf.floor_y,
                    leaf.water_surface_y,
                    leaf.count as usize,
                );
            }
        }
    }

    fn clear_mouse_buttons(&mut self) {
        self.rmb_held = false;
        self.rmb_repeat_timer = 0.0;
        self.lmb_held = false;
        self.lmb_repeat_timer = 0.0;
        self.scroll_pixel_accum = 0.0;
        self.sim.cancel_mining();
    }

    fn enter_pause(&mut self) {
        // Snapshot the exact interpolation alpha so mid-air jumps freeze with ZERO screen shake!
        self.paused_alpha = self.timestep.alpha();
        self.ui_state.screen = ScreenState::Paused;
        self.ui_state.sub_panel = MenuSubPanel::Home;
        self.ui_state.listening_rebind = None;
        self.chat.close();
        self.inventory.close();
        self.keys_down.clear();
        self.mouse_delta = (0.0, 0.0);
        self.clear_mouse_buttons();
        self.jump_just_pressed = false;
        self.fly_toggle_just_pressed = false;
        let _ = self.sim.drain_sound_events();
        let _ = self.sim.drain_break_chips();
        let _ = self.sim.drain_falling_leaves();
        self.audio.set_paused(true);
        self.audio.set_underwater(false);
        self.set_cursor_locked(false);
    }

    fn resume_from_pause(&mut self) {
        self.ui_state.screen = ScreenState::Playing;
        self.ui_state.sub_panel = MenuSubPanel::Home;
        self.ui_state.listening_rebind = None;
        self.keys_down.clear();
        self.mouse_delta = (0.0, 0.0);
        self.clear_mouse_buttons();
        self.jump_just_pressed = false;
        self.fly_toggle_just_pressed = false;
        self.audio.set_paused(false);
        // Reset frame clock on resume so there is ZERO dt spike after spending time paused.
        // We intentionally keep `self.timestep`'s accumulator intact so resuming continues
        // seamlessly from `self.paused_alpha` without even a 1-frame snap.
        self.last_frame = Instant::now();
        if self.auto_capture_path.is_none() {
            self.set_cursor_locked(true);
        }
    }

    fn open_inventory(&mut self) {
        if self.ui_state.screen != ScreenState::Playing {
            return;
        }
        self.chat.close();
        self.sync_inventory_survival();
        self.inventory.open();
        self.audio.play_inventory_toggle(true);
        self.keys_down.clear();
        self.mouse_delta = (0.0, 0.0);
        self.clear_mouse_buttons();
        self.jump_just_pressed = false;
        self.fly_toggle_just_pressed = false;
        self.set_cursor_locked(false);
    }

    fn close_inventory(&mut self) {
        let was_open = self.inventory.open;
        if let Some(held) = self.inventory.close() {
            let rem = self.sim.add_item_to_inventory(held.item, held.count);
            if rem > 0 {
                self.sim.spawn_thrown_drop(held.item, rem);
            }
            self.sync_inventory_survival();
        }
        if was_open {
            self.audio.play_inventory_toggle(false);
        }
        self.keys_down.clear();
        self.mouse_delta = (0.0, 0.0);
        self.clear_mouse_buttons();
        self.jump_just_pressed = false;
        self.fly_toggle_just_pressed = false;
        if self.ui_state.screen == ScreenState::Playing && self.auto_capture_path.is_none() {
            self.set_cursor_locked(true);
        }
    }

    fn request_fly_toggle(&mut self) {
        if self.sim.game_mode().is_freeplay() {
            self.fly_toggle_just_pressed = true;
        }
    }

    fn finish_intro(&mut self) {
        self.ui_state.screen = self.ui_state.after_intro_screen;
        self.timestep.reset();
        self.paused_alpha = 0.0;
        self.mouse_delta = (0.0, 0.0);
        self.last_frame = Instant::now();
        if self.ui_state.screen == ScreenState::Playing && self.auto_capture_path.is_none() {
            self.set_cursor_locked(true);
        }
    }

    fn handle_ui_actions(&mut self, actions: Vec<UiAction>, event_loop: &ActiveEventLoop) {
        for act in actions {
            match act {
                UiAction::IntroFinished => {
                    self.finish_intro();
                }
                UiAction::Play => {
                    self.audio.play_ui_click();
                    self.audio.set_paused(false);
                    self.ui_state.screen = ScreenState::Playing;
                    self.ui_state.sub_panel = MenuSubPanel::Home;
                    self.ui_state.listening_rebind = None;
                    self.ui_state.bump_hotbar_label();
                    self.chat.close();
                    self.inventory.close();
                    self.sync_inventory_survival();
                    self.keys_down.clear();
                    self.mouse_delta = (0.0, 0.0);
                    self.clear_mouse_buttons();
                    self.jump_just_pressed = false;
                    self.timestep.reset();
                    self.paused_alpha = 0.0;
                    self.last_frame = Instant::now();
                    if self.auto_capture_path.is_none() {
                        self.set_cursor_locked(true);
                    }
                }
                UiAction::Resume => {
                    self.audio.play_ui_click();
                    self.ui_state.bump_hotbar_label();
                    self.resume_from_pause();
                }
                UiAction::SetGameMode(mode) => {
                    self.audio.play_ui_click();
                    self.apply_game_mode(mode, false);
                }
                UiAction::SaveWorld => {
                    self.audio.play_ui_click();
                    match self.sim.save_world() {
                        Ok(n) => self
                            .ui_state
                            .notify(format!("Saved world ({n} modified chunks)")),
                        Err(e) => self.ui_state.notify(format!("Save failed: {e}")),
                    }
                }
                UiAction::ResetWorld => {
                    self.audio.play_ui_click();
                    if let Some(r) = &mut self.renderer {
                        r.clear_chunks();
                    }
                    self.sim.reset_current_world();
                    self.sync_sun_from_world_clock();
                    self.sync_inventory_survival();
                    let _ = self.sim.drain_sound_events();
                    let _ = self.sim.drain_break_chips();
                    self.timestep.reset();
                    self.paused_alpha = 0.0;
                    self.mouse_delta = (0.0, 0.0);
                    self.ui_state.notify("World reset");
                }
                UiAction::DeleteWorld(world_id) => {
                    self.audio.play_ui_click();
                    if world_id == self.sim.world_meta.id {
                        self.ui_state.notify("No puedes eliminar el mundo activo");
                    } else if let Err(e) = delete_world(&self.paths.worlds_dir, &world_id) {
                        self.ui_state.notify(format!("Error al eliminar: {e}"));
                    } else {
                        self.ui_state.selected_world_id = Some(self.sim.world_meta.id.clone());
                        self.ui_state.notify("Mundo eliminado");
                    }
                }
                UiAction::SwitchWorld(meta) => {
                    self.audio.play_ui_click();
                    if let Some(r) = &mut self.renderer {
                        r.clear_chunks();
                    }
                    self.settings.last_world_id = Some(meta.id.clone());
                    self.settings.preferred_game_mode = meta.game_mode;
                    let _ = self.settings.save(&self.paths.settings_file);
                    self.sim.switch_world(meta);
                    self.sync_sun_from_world_clock();
                    self.sync_inventory_survival();
                    self.ui_state.new_world_game_mode = self.sim.game_mode();
                    let _ = self.sim.drain_sound_events();
                    let _ = self.sim.drain_break_chips();
                    self.timestep.reset();
                    self.paused_alpha = 0.0;
                    self.mouse_delta = (0.0, 0.0);
                    self.ui_state
                        .notify(format!("Loaded {}", self.sim.world_meta.name));
                }
                UiAction::CreateWorld {
                    name,
                    seed,
                    game_mode,
                } => {
                    self.audio.play_ui_click();
                    match create_world_with_mode(&self.paths.worlds_dir, &name, seed, game_mode) {
                        Ok(meta) => {
                            if let Some(r) = &mut self.renderer {
                                r.clear_chunks();
                            }
                            self.settings.last_world_id = Some(meta.id.clone());
                            self.settings.preferred_game_mode = game_mode;
                            let _ = self.settings.save(&self.paths.settings_file);
                            self.sim.switch_world(meta);
                            self.sync_sun_from_world_clock();
                            self.sync_inventory_survival();
                            self.ui_state.new_world_game_mode = self.sim.game_mode();
                            let _ = self.sim.drain_sound_events();
                            let _ = self.sim.drain_break_chips();
                            self.timestep.reset();
                            self.paused_alpha = 0.0;
                            self.mouse_delta = (0.0, 0.0);
                            self.ui_state
                                .notify(format!("Created {}", self.sim.world_meta.name));
                        }
                        Err(e) => self.ui_state.notify(format!("Create failed: {e}")),
                    }
                }
                UiAction::ReturnToMainMenu => {
                    self.audio.play_ui_click();
                    self.audio.set_paused(false);
                    self.audio.set_underwater(false);
                    let _ = self.sim.save_world();
                    let _ = self.sim.drain_sound_events();
                    let _ = self.sim.drain_break_chips();
                    self.ui_state.screen = ScreenState::MainMenu;
                    self.ui_state.sub_panel = MenuSubPanel::Home;
                    self.ui_state.listening_rebind = None;
                    self.chat.close();
                    self.inventory.close();
                    self.keys_down.clear();
                    self.mouse_delta = (0.0, 0.0);
                    self.clear_mouse_buttons();
                    self.jump_just_pressed = false;
                    self.set_cursor_locked(false);
                }
                UiAction::SettingsChanged => {
                    self.sync_audio_volumes();
                    self.sim.set_render_distance(self.settings.render_distance);
                    self.sync_renderer_quality();
                    let _ = self.settings.save(&self.paths.settings_file);
                }
                UiAction::DayCycleToggled => {
                    if self.settings.day_cycle_enabled && !self.was_day_cycle_enabled {
                        self.capture_sun_resume_residuals();
                    } else if !self.settings.day_cycle_enabled {
                        self.sun_elev_residual_deg = 0.0;
                        self.sun_azim_residual_deg = 0.0;
                    }
                    self.was_day_cycle_enabled = self.settings.day_cycle_enabled;
                    let _ = self.settings.save(&self.paths.settings_file);
                }
                UiAction::SunManualChanged => {
                    let new_phase = phase_from_sun(
                        self.settings.sun_elevation,
                        Some(self.settings.sun_azimuth),
                        self.sim.world_time_phase(),
                    );
                    self.sim.set_world_time_phase(new_phase);
                    self.settings.day_cycle_enabled = false;
                    self.was_day_cycle_enabled = false;
                    self.sun_elev_residual_deg = 0.0;
                    self.sun_azim_residual_deg = 0.0;
                    let _ = self.settings.save(&self.paths.settings_file);
                }
                UiAction::SkinLiveRgbaChanged => {
                    if let Some(r) = &mut self.renderer {
                        r.update_player_skin_rgba(64, 64, &self.skin_studio.canvas_rgba);
                    }
                }
                UiAction::SkinConfigChanged => {
                    if !self.skin_studio.has_custom_paint {
                        self.sync_player_skin();
                    }
                    let _ = self.settings.save(&self.paths.settings_file);
                }
                UiAction::ChatSubmitted(line) => {
                    let was_enabled = self.was_day_cycle_enabled;
                    let changed = execute_chat_line(
                        &line,
                        &mut self.chat,
                        &mut self.sim,
                        &mut self.settings,
                        self.world_elapsed,
                    );
                    if self.settings.day_cycle_enabled && !was_enabled {
                        self.capture_sun_resume_residuals();
                    } else if !self.settings.day_cycle_enabled {
                        self.sun_elev_residual_deg = 0.0;
                        self.sun_azim_residual_deg = 0.0;
                    }
                    self.was_day_cycle_enabled = self.settings.day_cycle_enabled;
                    if let Some(is_freeplay) = self.chat.pending_gamemode_freeplay.take() {
                        let mode = if is_freeplay {
                            GameMode::Freeplay
                        } else {
                            GameMode::Story
                        };
                        self.apply_game_mode(mode, true);
                    }
                    if changed {
                        self.sync_audio_volumes();
                        self.sim.set_render_distance(self.settings.render_distance);
                        self.sync_renderer_quality();
                        let _ = self.settings.save(&self.paths.settings_file);
                    }
                    self.sync_inventory_survival();
                    self.chat.close();
                    self.keys_down.clear();
                    self.mouse_delta = (0.0, 0.0);
                    if self.ui_state.screen == ScreenState::Playing
                        && !self.inventory.open
                        && self.auto_capture_path.is_none()
                    {
                        self.set_cursor_locked(true);
                    }
                }
                UiAction::CloseInventory => {
                    self.close_inventory();
                }
                UiAction::InventorySetHotbar { slot, stack } => {
                    self.sim.set_hotbar_slot(slot, stack);
                    self.sync_inventory_survival();
                    self.audio.play_hotbar_tick();
                }
                UiAction::InventorySetBackpack { slot, stack } => {
                    self.sim.set_backpack_slot(slot, stack);
                    self.sync_inventory_survival();
                    self.audio.play_hotbar_tick();
                }
                UiAction::InventoryQuickMove(target) => {
                    self.quick_move_inventory_slot(target);
                    self.sync_inventory_survival();
                    self.audio.play_hotbar_tick();
                }
                UiAction::InventoryDropStack(stack) => {
                    self.sim.spawn_thrown_drop(stack.item, stack.count);
                    self.sync_inventory_survival();
                    self.dispatch_sim_events();
                }
                UiAction::UiClick => {
                    self.audio.play_ui_click();
                }
                UiAction::Quit => {
                    self.audio.play_ui_click();
                    let _ = self.sim.save_world();
                    let _ = self.settings.save(&self.paths.settings_file);
                    if let Some(r) = self.renderer.take() {
                        r.shutdown();
                    }
                    event_loop.exit();
                }
            }
        }
    }

    fn render_frame(&mut self, event_loop: &ActiveEventLoop) {
        let frame_start = Instant::now();
        let frame_dt = (frame_start - self.last_frame).as_secs_f64();
        self.last_frame = frame_start;
        let clamped_dt = frame_dt.clamp(0.0, 0.1) as f32;
        let real_elapsed = (frame_start - self.start_time).as_secs_f32();
        self.metrics.record_frame(frame_dt as f32);
        self.ui_state.tick_timers(frame_dt as f32);

        let is_playing = self.ui_state.screen == ScreenState::Playing;
        self.audio.set_paused(self.ui_state.screen == ScreenState::Paused);

        // 1. World Clock, Day/Night Cycle, Chat Fade & Fixed 60 Hz Simulation Step
        // STRICT PAUSE GUARANTEE: ONLY advance `world_elapsed`, day/night cycle, chat fade ages,
        // and `timestep.advance(...)` when `ScreenState::Playing`! When `Paused`, everything in
        // the 3D world freezes 100% motionless with zero mid-air interpolation tremor.
        let alpha = if is_playing {
            let world_dt = if self.trigger_break_active {
                clamped_dt.max(0.040)
            } else if self.buoyant_wood_demo && self.auto_capture_path.is_some() {
                clamped_dt.max(0.036)
            } else {
                clamped_dt
            };
            self.world_elapsed += world_dt;
            self.equip_dip = (self.equip_dip - clamped_dt * 6.5).max(0.0);
            self.chat.tick(clamped_dt);

            step_active_day_cycle(
                is_playing,
                self.settings.day_cycle_enabled,
                self.auto_capture_path.is_some(),
                clamped_dt,
                &mut self.sim,
                &mut self.settings,
                &mut self.sun_elev_residual_deg,
                &mut self.sun_azim_residual_deg,
            );

            let allow_input =
                !self.chat.open && !self.inventory.open && self.auto_capture_path.is_none();
            if allow_input && self.cursor_locked {
                if self.mouse_delta != (0.0, 0.0) {
                    let (dx, dy) = self.mouse_delta;
                    self.mouse_delta = (0.0, 0.0);
                    self.sim
                        .player_mut()
                        .apply_mouse_delta(dx, dy, self.settings.mouse_sensitivity);
                }
            } else {
                self.mouse_delta = (0.0, 0.0);
                self.jump_just_pressed = false;
            }

            let forward_axis = if allow_input {
                (self.is_action_down(ControlAction::MoveForward) as i32
                    - self.is_action_down(ControlAction::MoveBackward) as i32) as f32
            } else {
                0.0
            };
            let right_axis = if allow_input {
                (self.is_action_down(ControlAction::MoveRight) as i32
                    - self.is_action_down(ControlAction::MoveLeft) as i32) as f32
            } else {
                0.0
            };
            let jump_held = allow_input && self.is_action_down(ControlAction::Jump);
            let sneak = allow_input && self.is_action_down(ControlAction::Sneak);
            let sprint = allow_input && self.is_action_down(ControlAction::Sprint);

            let sim_start = Instant::now();
            let was_flying = self.sim.player().flying;
            let sim = &mut self.sim;
            let jump_edge = &mut self.jump_just_pressed;
            let fly_edge = &mut self.fly_toggle_just_pressed;
            let sim_alpha = self.timestep.advance(frame_dt, |dt| {
                let is_freeplay = sim.game_mode().is_freeplay();
                let player_pos = sim.player().pos;
                let water_current = sim.voxel_world.sample_water_current(player_pos);
                let move_input = if allow_input {
                    let mi = MoveInput {
                        forward: forward_axis,
                        right: right_axis,
                        jump_held,
                        jump_just_pressed: *jump_edge,
                        sprint,
                        sneak,
                        fly_up: jump_held,
                        fly_down: sneak,
                        toggle_fly: *fly_edge,
                        allow_fly: is_freeplay,
                        double_tap_fly: is_freeplay,
                        water_current,
                    };
                    *jump_edge = false;
                    *fly_edge = false;
                    mi
                } else {
                    MoveInput {
                        allow_fly: is_freeplay,
                        double_tap_fly: false,
                        water_current,
                        ..Default::default()
                    }
                };
                sim.tick(move_input, dt, true);
            });
            let now_flying = self.sim.player().flying;
            if now_flying != was_flying {
                self.ui_state.notify(if now_flying {
                    "Flight Mode: ON"
                } else {
                    "Flight Mode: OFF"
                });
            }
            self.metrics.sim_ms = sim_start.elapsed().as_secs_f32() * 1000.0;

            // CLI showcase trigger: force instant shatter 5 frames before auto-capture (frame 19)
            if self.trigger_break_pending && self.rendered_frames == 19 {
                self.trigger_break_pending = false;
                self.trigger_break_active = true;
                if self.sim.break_aimed_block() {
                    self.sim.player_mut().trigger_arm_swing();
                }
            }

            // Smooth hold-Right-Click auto-place (~0.18 s) and Left-Click mining / breaking
            if allow_input && self.cursor_locked {
                if self.rmb_held {
                    self.rmb_repeat_timer -= clamped_dt;
                    if self.rmb_repeat_timer <= 0.0 {
                        self.rmb_repeat_timer = RMB_PLACE_REPEAT_SECS;
                        let block = self.selected_block();
                        if !block.is_air() && self.sim.place_block_at_aim(block) {
                            self.sync_inventory_survival();
                            self.sim.player_mut().trigger_arm_swing();
                        }
                    }
                }
                if self.lmb_held {
                    if self.sim.game_mode().is_freeplay() {
                        self.lmb_repeat_timer -= clamped_dt;
                        if self.lmb_repeat_timer <= 0.0 {
                            self.lmb_repeat_timer = FREEPLAY_BREAK_REPEAT_SECS;
                            self.sim.player_mut().trigger_arm_swing();
                            let _ = self.sim.step_mining(clamped_dt);
                        }
                    } else if self.sim.step_mining(clamped_dt) {
                        self.sim.player_mut().trigger_arm_swing();
                        self.lmb_repeat_timer = LMB_MINE_SWING_SECS;
                    } else if self.sim.mining_progress() > 0.01 {
                        self.lmb_repeat_timer -= clamped_dt;
                        if self.lmb_repeat_timer <= 0.0 {
                            self.lmb_repeat_timer = LMB_MINE_SWING_SECS;
                            self.sim.player_mut().trigger_arm_swing();
                        }
                    }
                }
            } else {
                self.clear_mouse_buttons();
            }

            // Advance transient item-pickup zip animations strictly while Playing (freezes on pause!)
            self.pickup_anims.retain_mut(|anim| {
                anim.elapsed += clamped_dt;
                anim.elapsed < PICKUP_ZIP_SECS
            });

            // CLI deterministic mining-progress preview (applied after clear_mouse_buttons so auto-capture preserves the ring!)
            if let Some(preview) = self.mining_preview {
                self.sim.set_mining_progress_preview(preview);
                let swing_frame = if self.auto_capture_path.is_some() { 21 } else { 1 };
                if !self.mining_preview_swung && self.rendered_frames >= swing_frame {
                    self.mining_preview_swung = true;
                    self.sim.player_mut().trigger_arm_swing();
                }
            }

            self.sync_inventory_survival();
            self.dispatch_sim_events();
            sim_alpha
        } else {
            self.mouse_delta = (0.0, 0.0);
            self.clear_mouse_buttons();
            self.jump_just_pressed = false;
            self.fly_toggle_just_pressed = false;
            self.metrics.sim_ms = 0.0;
            if matches!(
                self.ui_state.screen,
                ScreenState::MainMenu | ScreenState::DevandIntro
            ) {
                // Allow scenic menu backdrop chunks to finish streaming without ticking simulation.
                self.sim.stream_chunks_around_player(8);
            }
            self.paused_alpha
        };

        // 2. Upload newly meshed chunks (parallelized with rayon!), unload far chunks & upload props
        // Drain all dirty chunks on initial frame / auto-capture, capped at 14/frame during live gameplay
        // so high-speed flight stays silky-smooth without frame hitches.
        let mesh_budget = if self.rendered_frames == 0 || self.auto_capture_path.is_some() {
            None
        } else {
            Some(14)
        };
        let dirty_meshes = self.sim.take_dirty_meshes(mesh_budget);
        let unloaded = self.sim.take_unloaded_chunks();
        if let Some(renderer) = &mut self.renderer {
            if !unloaded.is_empty() {
                renderer.unload_chunk_meshes(&unloaded);
            }
            if self.sim.props_dirty {
                if let Err(e) = renderer.upload_prop_mesh(&self.sim.prop_mesh) {
                    error!("Woodland prop GPU upload error: {e:#}");
                }
                self.sim.props_dirty = false;
            }
            if !dirty_meshes.is_empty() {
                if let Err(e) = renderer.upload_chunk_meshes_batch(dirty_meshes) {
                    error!("Chunk GPU upload error: {e:#}");
                }
            }
        }

        // 3. Build egui frame locked strictly to Vulkan's exact swapchain logical viewport!
        let Some(window) = self.window.clone() else {
            return;
        };
        let Some(egui_winit) = &mut self.egui_winit else {
            return;
        };
        let Some((swap_w, swap_h)) = self.renderer.as_ref().map(|r| r.extent()) else {
            return;
        };

        let mut raw_input = egui_winit.take_egui_input(&window);
        let ppp = (window.scale_factor() as f32).max(0.5);
        raw_input
            .viewports
            .entry(egui::ViewportId::ROOT)
            .or_default()
            .native_pixels_per_point = Some(ppp);
        let effective_ppp = (ppp * self.egui_ctx.zoom_factor()).max(0.5);
        raw_input.screen_rect = Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(
                swap_w.max(1) as f32 / effective_ppp,
                swap_h.max(1) as f32 / effective_ppp,
            ),
        ));
        self.brand.ensure_loaded(&self.egui_ctx, &self.paths.assets_dir);
        let mut actions = Vec::new();
        let full_output = self.egui_ctx.run(raw_input, |ctx| {
            actions = draw_client_ui(
                ctx,
                &mut self.ui_state,
                &mut self.chat,
                &mut self.inventory,
                &mut self.skin_studio,
                &mut self.block_icons,
                &self.brand,
                &mut self.settings,
                &self.sim,
                &self.metrics,
                self.world_elapsed,
            );
        });
        egui_winit.handle_platform_output(&window, full_output.platform_output);
        let pixels_per_point = full_output.pixels_per_point;
        let clipped_primitives = self.egui_ctx.tessellate(full_output.shapes, pixels_per_point);

        // 4. Render 3D Vulkan Frame (Linear HDR + 4x MSAA + PBR + Water + Bloom + AgX + egui)
        let render_start = Instant::now();
        let mut captured_and_should_exit = false;
        let mut active_capture = self.pending_screenshot.take();
        if active_capture.is_none() {
            if let Some(ref auto_path) = self.auto_capture_path {
                let ready = if self.ui_state.screen == ScreenState::DevandIntro {
                    self.ui_state.intro_elapsed >= 1.9 && self.rendered_frames >= 12
                } else {
                    self.rendered_frames >= self.capture_frames_target
                };
                if ready {
                    active_capture = Some(auto_path.clone());
                    captured_and_should_exit = true;
                }
            }
        }

        // Menu/Intro scenic showcase orbits gently on `real_elapsed`;
        // Playing AND Paused strictly use `self.world_elapsed` (100% frozen while Paused!).
        let skin_turntable_open = self.ui_state.is_skin_studio_open();
        let home_explorer_open = self.ui_state.is_home_menu_open();
        if skin_turntable_open {
            if self.skin_studio.auto_spin && !self.turntable_dragging {
                self.skin_studio.turntable_yaw = (self.skin_studio.turntable_yaw
                    + clamped_dt * 0.55)
                    .rem_euclid(std::f32::consts::TAU);
            }
        } else if !home_explorer_open {
            self.turntable_dragging = false;
        }
        let render_elapsed = if matches!(
            self.ui_state.screen,
            ScreenState::MainMenu | ScreenState::DevandIntro
        ) {
            real_elapsed
        } else {
            self.world_elapsed
        };
        let held_block = self.selected_block();

        if let Some(renderer) = &mut self.renderer {
            let aspect = (swap_w.max(1) as f32) / (swap_h.max(1) as f32);
            let mut extra_lights: Vec<EmitterLight> = Vec::with_capacity(2);

            let (camera, shadow_focus, wireframe_selection, avatar, fp_held_item) =
                if skin_turntable_open || home_explorer_open {
                    // Main-Menu Live 3D Showcase on the sunlit south clearing trail,
                    // with the Mossy Archway Pavilion & birch grove framing the backdrop.
                    let feet_pos = if home_explorer_open {
                        Vec3::new(-0.35, FLAT_SURFACE_Y as f32, 9.25)
                    } else {
                        Vec3::new(-0.35, FLAT_SURFACE_Y as f32, 8.2)
                    };
                    let look_dir_xz = Vec3::new(-0.18, 0.0, -0.984);
                    let (mut cam, base_facing_yaw) = build_skin_turntable_camera(
                        feet_pos,
                        look_dir_xz,
                        aspect,
                        if home_explorer_open {
                            TurntableCameraMode::FullBody
                        } else {
                            self.skin_studio.camera_mode
                        },
                    );
                    if home_explorer_open {
                        // Gentle heroic framing slightly right of center in full afternoon sunlight!
                        let eye = feet_pos + Vec3::new(0.28, 1.32, 3.05);
                        let target = feet_pos + Vec3::new(-0.46, 0.98, 0.0);
                        let view = Mat4::look_at_rh(eye, target, Vec3::Y);
                        let mut proj =
                            Mat4::perspective_rh(46.0_f32.to_radians(), aspect.max(0.5), 0.1, 1200.0);
                        proj.y_axis.y *= -1.0;
                        cam = CameraMatrices {
                            eye,
                            forward: (target - eye).normalize(),
                            view,
                            proj,
                            view_proj: proj * view,
                        };
                    }
                    let yaw = base_facing_yaw
                        + if home_explorer_open {
                            self.ui_state.home_avatar_yaw
                        } else {
                            self.skin_studio.turntable_yaw
                        };
                    let preview_held = if home_explorer_open {
                        BlockId::AIR
                    } else {
                        match self.skin_studio.held_preview {
                            TurntableHeldPreview::None => BlockId::AIR,
                            TurntableHeldPreview::Stick => BlockId::STICK,
                            TurntableHeldPreview::Lantern => BlockId::AMBER_LANTERN,
                            TurntableHeldPreview::Grass => BlockId::GRASS,
                        }
                    };
                    if preview_held == BlockId::AMBER_LANTERN {
                        extra_lights.push(EmitterLight {
                            world_pos: feet_pos + Vec3::new(0.28, 1.02, 0.32),
                            color: Vec3::new(1.0, 0.58, 0.20),
                            radius: 10.5,
                        });
                    }
                    let avatar = Some(AvatarRenderState {
                        feet_pos,
                        body_yaw: yaw,
                        head_yaw: yaw,
                        head_pitch: 0.0,
                        gait_phase: 0.0,
                        gait_blend: 0.0,
                        air_blend: 0.0,
                        vel_y: 0.0,
                        sneaking: false,
                        sprinting: false,
                        flying: false,
                        in_water: false,
                        swim_phase: 0.0,
                        landing_squash: 0.0,
                        swing_progress: 0.0,
                        elapsed_secs: real_elapsed,
                        held_block: preview_held,
                        skin: self.settings.player_skin.clone(),
                    });
                    (cam, feet_pos, None, avatar, None)
                } else if matches!(
                    self.ui_state.screen,
                    ScreenState::MainMenu | ScreenState::DevandIntro
                ) {
                    // Tree-free, wall-free panoramic sway in the open south clearing (>5.2 m clear of
                    // every tree & structure for all t), framing the pavilion, composite showcase,
                    // crystal pond, and birch grove cleanly beside the 500 px left sidebar.
                    let sway = (render_elapsed * 0.14).sin();
                    let target = Vec3::new(-1.5, 18.0, 2.0);
                    let eye = Vec3::new(
                        2.2 + sway * 2.2,
                        22.8 + (render_elapsed * 0.18).cos() * 0.5,
                        14.2 - sway.abs() * 0.6,
                    );
                    let view = Mat4::look_at_rh(eye, target, Vec3::Y);
                    let mut proj = Mat4::perspective_rh(60.0f32.to_radians(), aspect, 0.1, 1200.0);
                    proj.y_axis.y *= -1.0;
                    (
                        CameraMatrices {
                            eye,
                            forward: (target - eye).normalize(),
                            view,
                            proj,
                            view_proj: proj * view,
                        },
                        target,
                        None,
                        None,
                        None,
                    )
                } else {
                    let player = self.sim.player();
                    let cam = player.build_camera(
                        &self.sim.voxel_world,
                        alpha,
                        aspect,
                        self.settings.fov_degrees,
                        self.settings.head_bob,
                    );
                    let interp_pos = player.prev_pos.lerp(player.pos, alpha);

                    // Real-time held Amber Lantern / Stone Lantern Post dynamic light!
                    if held_block == BlockId::AMBER_LANTERN || held_block == BlockId::LANTERN_POST {
                        let look = player.look_direction();
                        let right = look.cross(Vec3::Y).normalize_or_zero();
                        let light_pos = interp_pos
                            + Vec3::Y * (player.eye_height - 0.28)
                            + look * 0.48
                            + right * 0.30;
                        extra_lights.push(EmitterLight {
                            world_pos: light_pos,
                            color: Vec3::new(1.0, 0.56, 0.16),
                            radius: if held_block == BlockId::LANTERN_POST {
                                14.0
                            } else {
                                13.0
                            },
                        });
                    }

                    let (avatar, fp_item) = if player.camera_mode != CameraMode::FirstPerson {
                        let swim_phase = player.prev_swim_phase
                            + (player.swim_phase - player.prev_swim_phase) * alpha;
                        let landing_squash = player.prev_landing_squash
                            + (player.landing_squash - player.prev_landing_squash) * alpha;
                        (
                            Some(AvatarRenderState {
                                feet_pos: interp_pos,
                                body_yaw: player.interpolated_body_yaw(alpha),
                                head_yaw: player.yaw,
                                head_pitch: player.pitch,
                                gait_phase: player.gait_phase,
                                gait_blend: player.gait_blend,
                                air_blend: player.air_blend,
                                vel_y: player.vel.y,
                                sneaking: player.sneaking,
                                sprinting: player.sprinting,
                                flying: player.flying,
                                in_water: player.in_water,
                                swim_phase,
                                landing_squash,
                                swing_progress: player.swing_progress,
                                elapsed_secs: render_elapsed,
                                held_block,
                                skin: self.settings.player_skin.clone(),
                            }),
                            None,
                        )
                    } else if self.ui_state.hide_hud {
                        (None, None)
                    } else {
                        (
                            None,
                            Some(FirstPersonItemState {
                                eye_pos: cam.eye,
                                forward: cam.forward,
                                held_block,
                                gait_phase: player.gait_phase,
                                gait_blend: player.gait_blend,
                                swing_progress: player.swing_progress,
                                equip_dip: self.equip_dip,
                                elapsed_secs: render_elapsed,
                                skin: self.settings.player_skin.clone(),
                            }),
                        )
                    };

                    let sel = if self.ui_state.screen == ScreenState::Playing
                        && !self.inventory.open
                        && !self.ui_state.hide_hud
                    {
                        self.sim
                            .aimed_hit
                            .map(|h| (h.selection_min, h.selection_max))
                    } else {
                        None
                    };
                    (cam, interp_pos, sel, avatar, fp_item)
                };

            let camera_underwater = matches!(
                self.ui_state.screen,
                ScreenState::Playing | ScreenState::Paused
            ) && self
                .sim
                .player()
                .is_eye_underwater(&self.sim.voxel_world, camera.eye);
            renderer.set_camera_underwater(camera_underwater);

            let player_sky_light = if matches!(
                self.ui_state.screen,
                ScreenState::MainMenu | ScreenState::DevandIntro
            ) {
                1.0
            } else if skin_turntable_open {
                self.sim.player_sky_light().max(0.75)
            } else {
                self.sim.player_sky_light()
            };
            renderer.set_player_sky_light(player_sky_light);

            // Sync 3D audio listener basis & underwater Butterworth low-pass filter
            let mut listener_right = camera.forward.cross(Vec3::Y);
            if listener_right.length_squared() < 1e-6 {
                listener_right = Vec3::X;
            } else {
                listener_right = listener_right.normalize();
            }
            self.audio
                .update_listener(camera.eye, camera.forward, listener_right);
            self.audio
                .set_underwater(camera_underwater && self.ui_state.screen == ScreenState::Playing);
            let (env_sky, env_alt) = if matches!(
                self.ui_state.screen,
                ScreenState::MainMenu | ScreenState::DevandIntro
            ) {
                (1.0, 22.0)
            } else {
                (player_sky_light, camera.eye.y)
            };
            self.audio.set_environment(env_sky, env_alt);
            let in_menu = matches!(
                self.ui_state.screen,
                ScreenState::MainMenu | ScreenState::DevandIntro
            );
            self.audio
                .set_music_state(in_menu, self.settings.sun_elevation);
            self.water_ambience_timer += clamped_dt;
            let (w_prox, w_flow, w_pan) = match self.ui_state.screen {
                ScreenState::Playing => {
                    if self.water_ambience_timer >= 0.10 {
                        self.water_ambience_timer = 0.0;
                        self.cached_water_ambience =
                            self.sim.sample_water_ambience(camera.eye, listener_right);
                    }
                    self.cached_water_ambience
                }
                ScreenState::MainMenu | ScreenState::DevandIntro => (0.22, 0.12, 0.20),
                ScreenState::Paused => (0.0, 0.0, 0.0),
            };
            self.audio.set_water_ambience(w_prox, w_flow, w_pan);

            let mut dropped_visuals: Vec<DroppedItemVisual> = Vec::new();
            if !skin_turntable_open {
                let player_waist = {
                    let p = self.sim.player();
                    p.prev_pos.lerp(p.pos, alpha) + Vec3::Y * 0.85
                };
                dropped_visuals.reserve(self.sim.dropped_items().len() + self.pickup_anims.len());
                for d in self.sim.dropped_items() {
                    let interp = d.prev_pos.lerp(d.pos, alpha);
                    let bob = (render_elapsed * 2.6 + d.bob_phase).sin() * 0.035 + 0.045;
                    let yaw_rad = render_elapsed * 1.05 + d.bob_phase;
                    let despawn_scale = (300.0 - d.age).clamp(0.0, 1.0);
                    let world_pos = interp + Vec3::Y * bob;
                    dropped_visuals.push(DroppedItemVisual {
                        block: d.block,
                        count: d.count,
                        world_pos,
                        yaw_rad,
                        scale: despawn_scale,
                        sky_light: self.sim.voxel_world.sample_sky_light_at(world_pos),
                    });
                    if d.block == BlockId::AMBER_LANTERN || d.block == BlockId::LANTERN_POST {
                        extra_lights.push(EmitterLight {
                            world_pos: world_pos + Vec3::Y * 0.08,
                            color: Vec3::new(1.0, 0.56, 0.16),
                            radius: 8.5,
                        });
                    }
                }
                for anim in &self.pickup_anims {
                    let u = (anim.elapsed / PICKUP_ZIP_SECS).clamp(0.0, 1.0);
                    let ease = u * u;
                    let world_pos = anim.from_pos.lerp(player_waist, ease);
                    let yaw_rad = render_elapsed * 2.4 + anim.bob_phase;
                    dropped_visuals.push(DroppedItemVisual {
                        block: anim.block,
                        count: anim.count,
                        world_pos,
                        yaw_rad,
                        scale: 1.0 - 0.55 * ease,
                        sky_light: self.sim.voxel_world.sample_sky_light_at(world_pos),
                    });
                }
            }

            let mining_target_box = if !skin_turntable_open && self.sim.mining_progress() > 0.005 {
                self.sim.aimed_hit.map(|h| {
                    (
                        h.selection_min,
                        h.selection_max,
                        self.sim.mining_progress(),
                        self.sim.mining_hit_pulse(),
                    )
                })
            } else {
                None
            };

            let scene_input = RenderSceneInput {
                camera,
                shadow_focus,
                elapsed_secs: render_elapsed,
                sun_elevation_deg: self.settings.sun_elevation,
                sun_azimuth_deg: self.settings.sun_azimuth,
                god_rays_strength: self.settings.god_rays_strength,
                cloud_shadow_strength: self.settings.cloud_shadow_strength,
                bloom_strength: self.settings.bloom_strength,
                render_distance_chunks: self.settings.render_distance,
                wireframe_selection,
                mining_target_box,
                dropped_items: &dropped_visuals,
                avatar,
                fp_held_item,
                extra_lights: &extra_lights,
                egui_primitives: &clipped_primitives,
                egui_textures_delta: &full_output.textures_delta,
                pixels_per_point,
                capture_png_path: active_capture.as_deref(),
            };

            if let Err(e) = renderer.render_frame(scene_input, &mut self.metrics) {
                error!("Vulkan render error: {e:#}");
            } else if let Some(ref p) = active_capture {
                info!(path = %p.display(), "Saved Vulkan HDR screenshot PNG");
                if !captured_and_should_exit {
                    self.ui_state.notify(format!("Saved screenshot: {}", p.display()));
                }
            }
        }
        self.rendered_frames = self.rendered_frames.saturating_add(1);
        self.metrics.render_cpu_ms = render_start.elapsed().as_secs_f32() * 1000.0;

        if captured_and_should_exit {
            if let Some(r) = self.renderer.take() {
                r.shutdown();
            }
            event_loop.exit();
            return;
        }

        self.handle_ui_actions(actions, event_loop);

        // 5. Frame limiter: cap paused screens at 30 FPS to keep thermals low, or apply user FPS cap when VSync is OFF
        let effective_cap = if self.ui_state.screen == ScreenState::Paused
            && self.auto_capture_path.is_none()
        {
            let user_cap = if !self.settings.vsync {
                match self.settings.fps_limit {
                    FpsLimit::Cap(cap) if cap > 0 => cap,
                    _ => 30,
                }
            } else {
                30
            };
            Some((user_cap.min(30), false))
        } else if !self.settings.vsync {
            match self.settings.fps_limit {
                FpsLimit::Cap(cap) if cap > 0 => Some((cap, true)),
                _ => None,
            }
        } else {
            None
        };
        if let Some((cap, spin_wait)) = effective_cap {
            let target = Duration::from_secs_f64(1.0 / cap as f64);
            let spent = frame_start.elapsed();
            if spent < target {
                let remaining = target - spent;
                if spin_wait {
                    if remaining > Duration::from_millis(2) {
                        std::thread::sleep(remaining - Duration::from_millis(1));
                    }
                    while frame_start.elapsed() < target {
                        std::hint::spin_loop();
                    }
                } else {
                    std::thread::sleep(remaining);
                }
            }
        }
    }
}

impl ApplicationHandler for TesseraApp {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let [w, h] = self.settings.resolution;
        let mut attrs = Window::default_attributes()
            .with_title(format!(
                "{GAME_NAME}  ·  {STUDIO_NAME} ({ENGINE_NAME} {ENGINE_VERSION})"
            ))
            .with_inner_size(LogicalSize::new(w, h));
        if let Some(icon) = load_tessera_window_icon(&self.paths.assets_dir) {
            attrs = attrs.with_window_icon(Some(icon));
        }
        if self.settings.fullscreen {
            attrs = attrs.with_fullscreen(Some(Fullscreen::Borderless(None)));
        }

        let window = match event_loop.create_window(attrs) {
            Ok(win) => Arc::new(win),
            Err(e) => {
                error!("Failed to create window: {e:#}");
                eprintln!("[Tessera] Failed to create window: {e:#}");
                self.init_error = Some(format!("Failed to create window: {e:#}"));
                event_loop.exit();
                return;
            }
        };
        let phys = window.inner_size();

        let (display_handle, window_handle) =
            match (window.display_handle(), window.window_handle()) {
                (Ok(dh), Ok(wh)) => (dh.as_raw(), wh.as_raw()),
                (Err(e), _) | (_, Err(e)) => {
                    error!("Failed to acquire native window handles: {e:#}");
                    eprintln!("[Tessera] Failed to acquire native window handles: {e:#}");
                    self.init_error = Some(format!("Native window handle error: {e:#}"));
                    event_loop.exit();
                    return;
                }
            };

        let mut renderer = match TesseraRenderer::new(
            display_handle,
            window_handle,
            phys.width.max(1),
            phys.height.max(1),
            self.settings.vsync,
            self.settings.render_scale,
            &self.paths.root_dir,
            &self.paths.shaders_dir,
        ) {
            Ok(r) => r,
            Err(e) => {
                error!("Failed to initialize Vulkan 1.3/1.4 renderer: {e:#}");
                eprintln!("[Tessera] Failed to initialize Vulkan 1.3/1.4 renderer: {e:#}");
                self.init_error = Some(format!("Failed to initialize Vulkan 1.3/1.4 renderer: {e:#}"));
                event_loop.exit();
                return;
            }
        };
        renderer.set_quality_tiers(
            self.settings.shader_quality.as_tier_u32(),
            self.settings.shadow_quality.as_tier_u32(),
            self.settings.cloud_quality.as_tier_u32(),
            self.settings.bloom_enabled,
        );
        if self.skin_studio.has_custom_paint {
            renderer.update_player_skin_rgba(64, 64, &self.skin_studio.canvas_rgba);
        } else {
            renderer.update_player_skin(&self.settings.player_skin);
        }

        ui_theme::install_tessera_theme(&self.egui_ctx);
        let egui_winit = egui_winit::State::new(
            self.egui_ctx.clone(),
            egui::ViewportId::ROOT,
            &window,
            Some(window.scale_factor() as f32),
            None,
            None,
        );

        self.window = Some(window);
        self.renderer = Some(renderer);
        self.egui_winit = Some(egui_winit);
        self.last_frame = Instant::now();

        if self.ui_state.screen == ScreenState::Playing
            && !self.inventory.open
            && self.auto_capture_path.is_none()
        {
            self.set_cursor_locked(true);
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        let mut consumed_by_ui = false;
        if let (Some(win), Some(ew)) = (&self.window, &mut self.egui_winit) {
            if !self.cursor_locked
                || matches!(
                    event,
                    WindowEvent::ScaleFactorChanged { .. } | WindowEvent::Resized(_)
                )
            {
                let resp = ew.on_window_event(win, &event);
                consumed_by_ui = resp.consumed;
            }
        }

        match event {
            WindowEvent::CloseRequested => {
                let _ = self.sim.save_world();
                let _ = self.settings.save(&self.paths.settings_file);
                if let Some(r) = self.renderer.take() {
                    r.shutdown();
                }
                event_loop.exit();
            }
            WindowEvent::Resized(size) => {
                if let Some(r) = &mut self.renderer {
                    r.request_resize(size.width, size.height);
                }
            }
            WindowEvent::ScaleFactorChanged { .. } => {
                // `egui_winit::on_window_event` already updates `native_pixels_per_point`.
                // Avoid calling `egui_ctx.set_pixels_per_point(scale_factor)`, which mutates
                // `zoom_factor` relative to the previous frame's native PPP and double-scales
                // Retina 2x UI to 4x on macOS startup / monitor moves.
                if let (Some(win), Some(r)) = (&self.window, &mut self.renderer) {
                    let phys = win.inner_size();
                    r.request_resize(phys.width, phys.height);
                }
            }
            WindowEvent::Focused(false) => {
                self.turntable_dragging = false;
                self.clear_mouse_buttons();
                if self.ui_state.screen == ScreenState::Playing && self.auto_capture_path.is_none() {
                    self.enter_pause();
                } else {
                    self.keys_down.clear();
                    self.mouse_delta = (0.0, 0.0);
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                let x = position.x as f32;
                if self.turntable_dragging
                    && (self.ui_state.is_skin_studio_open() || self.ui_state.is_home_menu_open())
                {
                    if let Some(prev_x) = self.last_cursor_x {
                        let scale = self
                            .window
                            .as_ref()
                            .map(|w| w.scale_factor().max(1.0) as f32)
                            .unwrap_or(1.0);
                        let dx = (x - prev_x) / scale;
                        if self.ui_state.is_home_menu_open() {
                            self.ui_state.home_avatar_yaw = (self.ui_state.home_avatar_yaw
                                + dx * 0.012)
                                .rem_euclid(std::f32::consts::TAU);
                        } else {
                            self.skin_studio.turntable_yaw = (self.skin_studio.turntable_yaw
                                + dx * 0.012)
                                .rem_euclid(std::f32::consts::TAU);
                        }
                    }
                }
                self.last_cursor_x = Some(x);
            }
            WindowEvent::KeyboardInput { event: key_ev, .. } => {
                let PhysicalKey::Code(code) = key_ev.physical_key else {
                    return;
                };
                if key_ev.state == ElementState::Pressed {
                    let fresh = !key_ev.repeat;

                    // 1. Devand Intro: ONLY Space / Enter / Escape skips intro; ignore all gameplay keys!
                    if self.ui_state.screen == ScreenState::DevandIntro {
                        if fresh
                            && matches!(code, KeyCode::Space | KeyCode::Enter | KeyCode::Escape)
                        {
                            self.finish_intro();
                        }
                        return;
                    }

                    // 2. Capture live key rebinding in Controls menu
                    if let Some(action) = self.ui_state.listening_rebind {
                        if fresh {
                            if code == KeyCode::Escape {
                                self.ui_state.listening_rebind = None;
                            } else if let Some(name) = keycode_to_str(code) {
                                action.set_key_name(
                                    &mut self.settings.keybindings,
                                    name.to_string(),
                                );
                                self.ui_state.listening_rebind = None;
                                let _ = self.settings.save(&self.paths.settings_file);
                                self.ui_state.notify(format!(
                                    "{} bound to {}",
                                    action.label(),
                                    pretty_key_name(name)
                                ));
                            }
                        }
                        return;
                    }

                    // 3. Main Menu: strictly ignore F3, T, /, E, I, F, and hotbar keys 1-9!
                    if self.ui_state.screen == ScreenState::MainMenu {
                        if fresh {
                            if code == KeyCode::Escape {
                                if self.ui_state.sub_panel == MenuSubPanel::CreateWorld {
                                    self.ui_state.sub_panel = MenuSubPanel::Worlds;
                                } else {
                                    self.ui_state.sub_panel = MenuSubPanel::Home;
                                }
                            } else if !self.egui_ctx.wants_keyboard_input() {
                                if code == KeyCode::F2 {
                                    self.queue_screenshot();
                                } else if self.matches_action(ControlAction::ToggleFullscreen, code)
                                {
                                    self.toggle_fullscreen();
                                }
                            }
                        }
                        return;
                    }

                    // 4. Paused: Escape returns to Pause Home or resumes cleanly; ignore gameplay keys!
                    if self.ui_state.screen == ScreenState::Paused {
                        if fresh {
                            if code == KeyCode::Escape {
                                if self.ui_state.sub_panel != MenuSubPanel::Home {
                                    self.ui_state.sub_panel = MenuSubPanel::Home;
                                } else {
                                    self.resume_from_pause();
                                }
                            } else if !self.egui_ctx.wants_keyboard_input() {
                                if code == KeyCode::F2 {
                                    self.queue_screenshot();
                                } else if self.matches_action(ControlAction::ToggleFullscreen, code)
                                {
                                    self.toggle_fullscreen();
                                }
                            }
                        }
                        return;
                    }

                    // 5. Playing with Chat open: Esc cancels chat and all typing goes straight to egui!
                    if self.chat.open {
                        if fresh && code == KeyCode::Escape {
                            self.chat.close();
                            self.keys_down.clear();
                            self.mouse_delta = (0.0, 0.0);
                            if self.auto_capture_path.is_none() {
                                self.set_cursor_locked(true);
                            }
                        }
                        return;
                    }

                    // 6. Playing with Inventory open: Esc closes inventory BEFORE pausing;
                    // Inventory key (E / I) closes when search box is not focused; typing & 1-9 go straight to egui!
                    if self.inventory.open {
                        if fresh {
                            if code == KeyCode::Escape {
                                self.close_inventory();
                            } else if !self.inventory.search_focused
                                && (self.matches_action(ControlAction::Inventory, code)
                                    || matches!(code, KeyCode::KeyE | KeyCode::KeyI))
                            {
                                self.close_inventory();
                            }
                        }
                        return;
                    }

                    // 7. Active 3D Gameplay (`ScreenState::Playing`)
                    self.keys_down.insert(code);

                    if fresh {
                        if code == KeyCode::Escape {
                            self.enter_pause();
                            return;
                        }

                        if code == KeyCode::F2 {
                            self.queue_screenshot();
                        } else if self.matches_action(ControlAction::ToggleDebugHud, code)
                            || code == KeyCode::F3
                        {
                            self.ui_state.show_debug_hud = !self.ui_state.show_debug_hud;
                            self.settings.show_debug_hud = self.ui_state.show_debug_hud;
                            let _ = self.settings.save(&self.paths.settings_file);
                        } else if self.matches_action(ControlAction::ToggleFullscreen, code) {
                            self.toggle_fullscreen();
                        } else if self.matches_action(ControlAction::Inventory, code)
                            || matches!(code, KeyCode::KeyE | KeyCode::KeyI)
                        {
                            self.open_inventory();
                        } else if code == KeyCode::KeyT {
                            self.chat.open_with("");
                            self.keys_down.clear();
                            self.mouse_delta = (0.0, 0.0);
                            self.clear_mouse_buttons();
                            self.set_cursor_locked(false);
                        } else if code == KeyCode::Slash {
                            self.chat.open_with("/");
                            self.keys_down.clear();
                            self.mouse_delta = (0.0, 0.0);
                            self.clear_mouse_buttons();
                            self.set_cursor_locked(false);
                        } else if self.matches_action(ControlAction::ToggleHideHud, code) {
                            self.ui_state.hide_hud = !self.ui_state.hide_hud;
                        } else if self.matches_action(ControlAction::CycleCamera, code)
                            || code == KeyCode::F5
                            || (code == KeyCode::KeyV
                                && !self.is_key_bound_to_other_action(
                                    KeyCode::KeyV,
                                    ControlAction::CycleCamera,
                                ))
                        {
                            let mode = self.sim.cycle_camera();
                            self.ui_state.notify(format!("Camera: {}", mode.label()));
                        } else if self.matches_action(ControlAction::ToggleFly, code)
                            || (code == KeyCode::KeyF
                                && !self.is_key_bound_to_other_action(
                                    KeyCode::KeyF,
                                    ControlAction::ToggleFly,
                                ))
                        {
                            self.request_fly_toggle();
                        } else if self.matches_action(ControlAction::Jump, code) {
                            self.jump_just_pressed = true;
                        } else if !(self.keys_down.contains(&KeyCode::SuperLeft)
                            || self.keys_down.contains(&KeyCode::SuperRight)
                            || self.keys_down.contains(&KeyCode::AltLeft)
                            || self.keys_down.contains(&KeyCode::AltRight))
                            && self.matches_action(ControlAction::DropItem, code)
                        {
                            let entire_stack = self.keys_down.contains(&KeyCode::ControlLeft)
                                || self.keys_down.contains(&KeyCode::ControlRight);
                            let block = self.selected_block();
                            if self.sim.drop_held_item(block, entire_stack) {
                                self.sim.player_mut().trigger_arm_swing();
                                self.sync_inventory_survival();
                                self.dispatch_sim_events();
                            }
                        } else {
                            let new_slot = match code {
                                KeyCode::Digit1 => Some(0),
                                KeyCode::Digit2 => Some(1),
                                KeyCode::Digit3 => Some(2),
                                KeyCode::Digit4 => Some(3),
                                KeyCode::Digit5 => Some(4),
                                KeyCode::Digit6 => Some(5),
                                KeyCode::Digit7 => Some(6),
                                KeyCode::Digit8 => Some(7),
                                KeyCode::Digit9 => Some(8),
                                _ => None,
                            };
                            if let Some(slot) = new_slot {
                                if self.sim.selected_slot != slot {
                                    self.sim.selected_slot = slot;
                                    self.equip_dip = 1.0;
                                    self.ui_state.bump_hotbar_label();
                                    self.audio.play_hotbar_tick();
                                }
                            }
                        }
                    }
                } else {
                    self.keys_down.remove(&code);
                }
            }
            WindowEvent::MouseInput { state, button, .. } => {
                if state == ElementState::Released {
                    match button {
                        MouseButton::Right => {
                            self.rmb_held = false;
                            self.rmb_repeat_timer = 0.0;
                        }
                        MouseButton::Left => {
                            self.lmb_held = false;
                            self.lmb_repeat_timer = 0.0;
                            self.sim.cancel_mining();
                            self.turntable_dragging = false;
                        }
                        _ => {}
                    }
                    return;
                }
                if self.ui_state.screen == ScreenState::DevandIntro
                    && state == ElementState::Pressed
                {
                    self.finish_intro();
                    return;
                }
                if (self.ui_state.is_skin_studio_open() || self.ui_state.is_home_menu_open())
                    && !consumed_by_ui
                    && state == ElementState::Pressed
                    && button == MouseButton::Left
                {
                    self.turntable_dragging = true;
                    if self.ui_state.is_skin_studio_open() {
                        self.skin_studio.auto_spin = false;
                    }
                    return;
                }
                if self.ui_state.screen == ScreenState::Playing
                    && !self.chat.open
                    && !self.inventory.open
                    && !consumed_by_ui
                    && state == ElementState::Pressed
                {
                    if !self.cursor_locked {
                        self.set_cursor_locked(true);
                        return;
                    }
                    match button {
                        MouseButton::Left => {
                            self.lmb_held = true;
                            self.lmb_repeat_timer = if self.sim.game_mode().is_freeplay() {
                                FREEPLAY_BREAK_REPEAT_SECS
                            } else {
                                LMB_MINE_SWING_SECS
                            };
                            self.sim.player_mut().trigger_arm_swing();
                            if self.sim.step_mining(0.016) {
                                self.sync_inventory_survival();
                                self.dispatch_sim_events();
                            }
                        }
                        MouseButton::Right => {
                            self.rmb_held = true;
                            self.rmb_repeat_timer = RMB_PLACE_REPEAT_SECS;
                            let block = self.selected_block();
                            if !block.is_air() {
                                self.sim.player_mut().trigger_arm_swing();
                                if self.sim.place_block_at_aim(block) {
                                    self.sync_inventory_survival();
                                    self.dispatch_sim_events();
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
            WindowEvent::MouseWheel { delta, .. }
                if self.ui_state.screen == ScreenState::Playing
                    && !self.chat.open
                    && !self.inventory.open
                    && !consumed_by_ui =>
            {
                let steps = match delta {
                    MouseScrollDelta::LineDelta(_, y) => {
                        self.scroll_pixel_accum = 0.0;
                        consume_line_scroll(&mut self.scroll_line_accum, y)
                    }
                    MouseScrollDelta::PixelDelta(pos) => {
                        self.scroll_line_accum = 0.0;
                        let scale = self
                            .window
                            .as_ref()
                            .map(|w| w.scale_factor().max(1.0) as f32)
                            .unwrap_or(1.0);
                        consume_pixel_scroll(&mut self.scroll_pixel_accum, pos.y as f32 / scale)
                    }
                };
                if steps != 0 {
                    let count = HOTBAR_SIZE as i32;
                    self.sim.selected_slot =
                        (self.sim.selected_slot as i32 - steps).rem_euclid(count) as usize;
                    self.equip_dip = 1.0;
                    self.ui_state.bump_hotbar_label();
                    self.audio.play_hotbar_tick();
                }
            }
            WindowEvent::RedrawRequested => {
                self.render_frame(event_loop);
            }
            _ => {}
        }
    }

    fn device_event(
        &mut self,
        _event_loop: &ActiveEventLoop,
        _device_id: DeviceId,
        event: DeviceEvent,
    ) {
        if self.ui_state.screen == ScreenState::Playing
            && self.cursor_locked
            && !self.chat.open
            && !self.inventory.open
        {
            if let DeviceEvent::MouseMotion { delta: (dx, dy) } = event {
                self.mouse_delta.0 += dx as f32;
                self.mouse_delta.1 += dy as f32;
            }
        }
    }

    fn about_to_wait(&mut self, _event_loop: &ActiveEventLoop) {
        if let Some(win) = &self.window {
            win.request_redraw();
        }
    }
}

impl TesseraApp {
    fn queue_screenshot(&mut self) {
        let ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        self.pending_screenshot = Some(
            self.paths
                .root_dir
                .join("screenshots")
                .join(format!("tessera_{ms}.png")),
        );
    }

    fn toggle_fullscreen(&mut self) {
        if let Some(win) = &self.window {
            self.settings.fullscreen = !self.settings.fullscreen;
            win.set_fullscreen(if self.settings.fullscreen {
                Some(Fullscreen::Borderless(None))
            } else {
                None
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use devand_physics::PlayerController;
    use devand_voxel::{BlockId, BlockSampler};
    use glam::IVec3;

    struct FlatTestWorld;
    impl BlockSampler for FlatTestWorld {
        fn get_block(&self, p: IVec3) -> BlockId {
            if p.y < 16 {
                BlockId::STONE
            } else {
                BlockId::AIR
            }
        }
    }

    #[test]
    fn mid_air_pause_with_frozen_alpha_has_zero_camera_shake() {
        let world = FlatTestWorld;
        let mut player = PlayerController::new(Vec3::new(0.5, 16.0, 0.5), 0.25, -0.1);
        let mut ts = FixedTimestep::new(SIM_TICK_HZ);
        // Settle on ground, then launch a jump and advance into mid-air with fractional alpha
        for _ in 0..6 {
            let _ = ts.advance(1.0 / 60.0, |dt| {
                player.step(&world, MoveInput::default(), dt);
            });
        }
        let jump_in = MoveInput {
            jump_held: true,
            jump_just_pressed: true,
            ..Default::default()
        };
        let last_alpha = ts.advance(0.025, |dt| {
            player.step(&world, jump_in, dt);
        });

        // Confirm player is truly mid-jump (`prev_pos != pos`) and alpha matches `ts.alpha()`!
        assert!((player.pos.y - player.prev_pos.y).abs() > 0.05);
        assert!((last_alpha - ts.alpha()).abs() < 1e-6);
        assert!(ts.alpha() > 0.01 && ts.alpha() < 0.99);

        // Snapshot frozen alpha on entering Pause and render 120 paused frames:
        // Camera MUST be bit-for-bit identical on every single frame (ZERO tremor!).
        let paused_alpha = ts.alpha();
        let first_cam = player.build_camera(&world, paused_alpha, 16.0 / 9.0, 78.0, true);
        for _ in 0..120 {
            let cam = player.build_camera(&world, paused_alpha, 16.0 / 9.0, 78.0, true);
            assert_eq!(cam.eye.to_array(), first_cam.eye.to_array());
            assert_eq!(cam.forward.to_array(), first_cam.forward.to_array());
            assert_eq!(
                cam.view_proj.to_cols_array(),
                first_cam.view_proj.to_cols_array()
            );
        }
    }

    #[test]
    fn skin_turntable_camera_frames_explorer_cleanly_in_right_showcase_pane() {
        let feet = Vec3::new(-0.35, FLAT_SURFACE_Y as f32, 8.2);
        let (cam, base_yaw) = build_skin_turntable_camera(
            feet,
            Vec3::new(-0.18, 0.0, -0.984),
            16.0 / 9.0,
            TurntableCameraMode::FullBody,
        );
        // Facing vector `(cos(base_yaw), 0, sin(base_yaw))` must point directly toward camera eye!
        let facing = Vec3::new(base_yaw.cos(), 0.0, base_yaw.sin());
        let to_eye_xz = Vec3::new(cam.eye.x - feet.x, 0.0, cam.eye.z - feet.z).normalize();
        assert!(
            facing.dot(to_eye_xz) > 0.999,
            "Explorer should face straight toward turntable camera"
        );
        // Boots, torso, and crown must all sit cleanly in the unobstructed right showcase pane.
        for (label, y_off) in [("boots", 0.0), ("chest", 0.94), ("crown", 1.82)] {
            let p = feet + Vec3::Y * y_off;
            let clip = cam.view_proj * p.extend(1.0);
            assert!(clip.w > 0.0, "{label} must be in front of camera");
            let ndc = clip.truncate() / clip.w;
            assert!(
                ndc.x > 0.18 && ndc.x < 0.54,
                "{label} expected in right showcase pane (0.18..0.54), got ndc.x={:.3}",
                ndc.x
            );
            assert!(
                ndc.y > -0.90 && ndc.y < 0.90,
                "{label} expected cleanly inside vertical frame, got ndc.y={:.3}",
                ndc.y
            );
        }

        // HeadCloseUp mode must frame the Explorer's face & crown tightly in the right pane!
        let (head_cam, _) = build_skin_turntable_camera(
            feet,
            Vec3::new(-0.18, 0.0, -0.984),
            16.0 / 9.0,
            TurntableCameraMode::HeadCloseUp,
        );
        for (label, y_off) in [("chin", 1.28), ("eyes", 1.50), ("crown", 1.78)] {
            let p = feet + Vec3::Y * y_off;
            let clip = head_cam.view_proj * p.extend(1.0);
            assert!(clip.w > 0.0);
            let ndc = clip.truncate() / clip.w;
            assert!(
                ndc.x > 0.18 && ndc.x < 0.54 && ndc.y > -0.90 && ndc.y < 0.90,
                "HeadCloseUp {label} out of showcase pane: ndc=({:.3}, {:.3})",
                ndc.x,
                ndc.y
            );
        }
    }

    #[test]
    fn trackpad_pixel_scroll_accumulator_steps_cleanly_at_24px_threshold() {
        let mut accum = 0.0_f32;

        // Small macOS trackpad sub-step gestures must NOT over-step
        assert_eq!(consume_pixel_scroll(&mut accum, 6.0), 0);
        assert_eq!(consume_pixel_scroll(&mut accum, 10.0), 0);
        assert_eq!(consume_pixel_scroll(&mut accum, 7.5), 0); // 23.5 px total

        // Crossing 24.0 px triggers exactly 1 slot step with remainder preserved
        assert_eq!(consume_pixel_scroll(&mut accum, 2.0), 1); // 25.5 -> 1.5 remainder
        assert!((accum - 1.5).abs() < 1e-4);

        // Reversing direction clears positive residue immediately before accumulating downward
        assert_eq!(consume_pixel_scroll(&mut accum, -12.0), 0);
        assert!((accum + 12.0).abs() < 1e-4);
        assert_eq!(consume_pixel_scroll(&mut accum, -12.0), -1); // exactly -24.0 px
        assert!(accum.abs() < 1e-4);

        // Larger flick steps proportionally
        assert_eq!(consume_pixel_scroll(&mut accum, 50.0), 2);
        assert!((accum - 2.0).abs() < 1e-4);
    }

    #[test]
    fn macos_local_vulkan_resolver_finds_icd_and_layers_in_tools() {
        let base = std::env::temp_dir().join(format!(
            "tessera_client_local_vk_test_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&base);
        let icd_dir = base.join("tools/vulkan/share/vulkan/icd.d");
        let layers_dir = base.join("tools/vulkan/share/vulkan/explicit_layer.d");
        std::fs::create_dir_all(&icd_dir).unwrap();
        std::fs::create_dir_all(&layers_dir).unwrap();
        let icd_file = icd_dir.join("MoltenVK_icd.json");
        std::fs::write(&icd_file, "{}").unwrap();

        let resolved = resolve_macos_vulkan_icd_and_layers(&base);
        assert_eq!(
            resolved,
            Some((base.join("tools/vulkan"), icd_file, Some(layers_dir)))
        );
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn windows_local_vulkan_resolver_finds_sdk_and_layers_in_tools() {
        let base = std::env::temp_dir().join(format!(
            "tessera_client_win_vk_test_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&base);
        let bin_dir = base.join("tools/vulkan/Bin");
        let sys_root = base.join("VulkanSDK");
        let newer_sys = sys_root.join("1.4.309.0/Bin");
        std::fs::create_dir_all(&bin_dir).unwrap();
        std::fs::create_dir_all(&newer_sys).unwrap();
        std::fs::write(bin_dir.join("vulkan-1.dll"), b"").unwrap();
        std::fs::write(bin_dir.join("VkLayer_khronos_validation.json"), "{}").unwrap();
        std::fs::write(newer_sys.join("vulkan-1.dll"), b"").unwrap();

        let resolved = resolve_windows_vulkan_sdk_and_layers(&base, None, &sys_root);
        assert_eq!(
            resolved,
            Some((base.join("tools/vulkan"), Some(bin_dir)))
        );
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn line_scroll_handles_notched_wheels_and_fractional_windows_touchpad() {
        let mut accum = 0.0_f32;
        assert_eq!(consume_line_scroll(&mut accum, 1.0), 1);
        assert!(accum.abs() < 1e-4);
        assert_eq!(consume_line_scroll(&mut accum, -1.0), -1);
        assert!(accum.abs() < 1e-4);

        // Windows Precision Touchpad fractional increments accumulate cleanly to 1 step
        assert_eq!(consume_line_scroll(&mut accum, 0.24), 0);
        assert_eq!(consume_line_scroll(&mut accum, 0.24), 0);
        assert_eq!(consume_line_scroll(&mut accum, 0.24), 0);
        assert_eq!(consume_line_scroll(&mut accum, 0.24), 1);
        assert!(accum.abs() < 1e-4);

        // Reversing direction clears positive residue before accumulating downward
        assert_eq!(consume_line_scroll(&mut accum, 0.40), 0);
        assert_eq!(consume_line_scroll(&mut accum, -0.50), 0);
        assert!((accum + 0.50).abs() < 1e-4);
        assert_eq!(consume_line_scroll(&mut accum, -0.50), -1);
    }

    #[test]
    fn day_cycle_ticks_only_during_active_gameplay_and_freezes_when_paused() {
        let root = std::env::temp_dir().join(format!(
            "tessera_client_day_cycle_pause_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        let mut sim = TesseraSim::new(
            root.clone(),
            devand_core::world_meta::WorldMeta::default(),
            2,
        );
        let mut settings = GameSettings::default();
        let mut elev_res = 0.0_f32;
        let mut azim_res = 0.0_f32;

        let initial_phase = sim.world_time_phase();
        let initial_elev = settings.sun_elevation;
        let initial_azim = settings.sun_azimuth;

        // Paused / Main Menu (`is_playing = false`): 300 frames must leave clock frozen bit-for-bit
        for _ in 0..300 {
            step_active_day_cycle(
                false,
                true,
                false,
                0.05,
                &mut sim,
                &mut settings,
                &mut elev_res,
                &mut azim_res,
            );
        }
        assert_eq!(sim.world_time_phase().to_bits(), initial_phase.to_bits());
        assert_eq!(settings.sun_elevation.to_bits(), initial_elev.to_bits());
        assert_eq!(settings.sun_azimuth.to_bits(), initial_azim.to_bits());

        // Active gameplay (`is_playing = true`): 150 seconds at 1.0x advances exactly +0.10 phase
        for _ in 0..1500 {
            step_active_day_cycle(
                true,
                true,
                false,
                0.1,
                &mut sim,
                &mut settings,
                &mut elev_res,
                &mut azim_res,
            );
        }
        assert!((sim.world_time_phase() - (initial_phase + 0.10)).abs() < 1e-6);
        assert!(settings.sun_elevation > initial_elev);

        let _ = std::fs::remove_dir_all(&root);
    }
}
