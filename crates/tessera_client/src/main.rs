mod brand;
mod chat;
mod intro;
mod keybind;
mod ui;

use brand::{load_tessera_window_icon, BrandTextures};
use chat::{execute_chat_line, ChatState};
use devand_core::config::{FpsLimit, GameSettings};
use devand_core::launch::LaunchOptions;
use devand_core::paths::AppPaths;
use devand_core::time::{FixedTimestep, FrameMetrics};
use devand_core::world_meta::{create_world, ensure_default_world, list_worlds};
use devand_core::{ENGINE_NAME, ENGINE_VERSION, GAME_NAME, SIM_TICK_HZ, STUDIO_NAME};
use devand_physics::{controller::CameraMatrices, CameraMode, MoveInput};
use devand_render::{AvatarRenderState, FirstPersonItemState, RenderSceneInput, TesseraRenderer};
use devand_voxel::{BlockId, EmitterLight, HOTBAR_BLOCKS};
use glam::{Mat4, Vec3};
use keybind::{keycode_to_str, pretty_key_name, ControlAction};
use raw_window_handle::{HasDisplayHandle, HasWindowHandle};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tessera_sim::TesseraSim;
use tracing::{error, info};
use ui::{
    configure_devand_egui_style, draw_client_ui, ClientUiState, MenuSubPanel, ScreenState, UiAction,
};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{DeviceEvent, DeviceId, ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{CursorGrabMode, Fullscreen, Window, WindowId};

fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let paths = AppPaths::discover();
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

    let mut sim = TesseraSim::new(paths.worlds_dir.clone(), world_meta, settings.render_distance);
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
        sim.selected_slot = slot.min(HOTBAR_BLOCKS.len() - 1);
    }
    // Pre-stream immediate chunks around any overridden spawn location
    sim.stream_chunks_around_player(96);

    let ui_state = ClientUiState::new(launch.skip_intro, launch.skip_menu, settings.show_debug_hud);

    let event_loop = EventLoop::new()?;
    event_loop.set_control_flow(ControlFlow::Poll);

    let mut app = TesseraApp {
        paths,
        settings,
        sim,
        ui_state,
        chat: ChatState::default(),
        brand: BrandTextures::default(),
        window: None,
        renderer: None,
        egui_ctx: egui::Context::default(),
        egui_winit: None,
        timestep: FixedTimestep::new(SIM_TICK_HZ),
        metrics: FrameMetrics::default(),
        start_time: Instant::now(),
        last_frame: Instant::now(),
        keys_down: HashSet::new(),
        jump_just_pressed: false,
        toggle_fly_pressed: false,
        cursor_locked: false,
        pending_screenshot: None,
        auto_capture_path: launch.capture_path.map(PathBuf::from),
        rendered_frames: 0,
        day_cycle_angle: 0.45,
    };

    event_loop.run_app(&mut app)?;
    Ok(())
}

struct TesseraApp {
    paths: AppPaths,
    settings: GameSettings,
    sim: TesseraSim,
    ui_state: ClientUiState,
    chat: ChatState,
    brand: BrandTextures,
    window: Option<Arc<Window>>,
    renderer: Option<TesseraRenderer>,
    egui_ctx: egui::Context,
    egui_winit: Option<egui_winit::State>,
    timestep: FixedTimestep,
    metrics: FrameMetrics,
    start_time: Instant,
    last_frame: Instant,
    keys_down: HashSet<KeyCode>,
    jump_just_pressed: bool,
    toggle_fly_pressed: bool,
    cursor_locked: bool,
    pending_screenshot: Option<PathBuf>,
    auto_capture_path: Option<PathBuf>,
    rendered_frames: u32,
    day_cycle_angle: f32,
}

impl TesseraApp {
    fn set_cursor_locked(&mut self, locked: bool) {
        self.cursor_locked = locked;
        if let Some(win) = &self.window {
            if locked {
                let res = win
                    .set_cursor_grab(CursorGrabMode::Locked)
                    .or_else(|_| win.set_cursor_grab(CursorGrabMode::Confined));
                if res.is_ok() {
                    win.set_cursor_visible(false);
                }
            } else {
                let _ = win.set_cursor_grab(CursorGrabMode::None);
                win.set_cursor_visible(true);
            }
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

    fn finish_intro(&mut self) {
        self.ui_state.screen = self.ui_state.after_intro_screen;
        self.timestep.reset();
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
                UiAction::Play | UiAction::Resume => {
                    self.ui_state.screen = ScreenState::Playing;
                    self.ui_state.sub_panel = MenuSubPanel::Home;
                    self.ui_state.listening_rebind = None;
                    self.timestep.reset();
                    self.set_cursor_locked(true);
                }
                UiAction::SaveWorld => match self.sim.save_world() {
                    Ok(n) => self
                        .ui_state
                        .notify(format!("Saved world ({n} modified chunks)")),
                    Err(e) => self.ui_state.notify(format!("Save failed: {e}")),
                },
                UiAction::ResetWorld => {
                    if let Some(r) = &mut self.renderer {
                        r.clear_chunks();
                    }
                    self.sim.reset_current_world();
                    self.ui_state
                        .notify("Woodland flat world reset to fresh playground");
                }
                UiAction::SwitchWorld(meta) => {
                    if let Some(r) = &mut self.renderer {
                        r.clear_chunks();
                    }
                    self.settings.last_world_id = Some(meta.id.clone());
                    let _ = self.settings.save(&self.paths.settings_file);
                    self.sim.switch_world(meta);
                    self.ui_state
                        .notify(format!("Loaded world: {}", self.sim.world_meta.name));
                }
                UiAction::CreateWorld { name, seed } => {
                    match create_world(&self.paths.worlds_dir, &name, seed) {
                        Ok(meta) => {
                            if let Some(r) = &mut self.renderer {
                                r.clear_chunks();
                            }
                            self.settings.last_world_id = Some(meta.id.clone());
                            let _ = self.settings.save(&self.paths.settings_file);
                            self.sim.switch_world(meta);
                            self.ui_state
                                .notify(format!("Created world: {}", self.sim.world_meta.name));
                        }
                        Err(e) => self.ui_state.notify(format!("Create failed: {e}")),
                    }
                }
                UiAction::ReturnToMainMenu => {
                    let _ = self.sim.save_world();
                    self.ui_state.screen = ScreenState::MainMenu;
                    self.ui_state.sub_panel = MenuSubPanel::Home;
                    self.ui_state.listening_rebind = None;
                    self.keys_down.clear();
                    self.set_cursor_locked(false);
                }
                UiAction::SettingsChanged => {
                    self.sim.set_render_distance(self.settings.render_distance);
                    if let Some(r) = &mut self.renderer {
                        r.set_vsync(self.settings.vsync);
                    }
                    let _ = self.settings.save(&self.paths.settings_file);
                }
                UiAction::ChatSubmitted(line) => {
                    let elapsed = (Instant::now() - self.start_time).as_secs_f32();
                    let changed = execute_chat_line(
                        &line,
                        &mut self.chat,
                        &mut self.sim,
                        &mut self.settings,
                        elapsed,
                    );
                    if changed {
                        self.sim.set_render_distance(self.settings.render_distance);
                        if let Some(r) = &mut self.renderer {
                            r.set_vsync(self.settings.vsync);
                        }
                        let _ = self.settings.save(&self.paths.settings_file);
                    }
                    self.chat.close();
                    self.keys_down.clear();
                    if self.ui_state.screen == ScreenState::Playing && self.auto_capture_path.is_none() {
                        self.set_cursor_locked(true);
                    }
                }
                UiAction::Quit => {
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
        let elapsed = (frame_start - self.start_time).as_secs_f32();
        self.metrics.record_frame(frame_dt as f32);
        self.ui_state.tick_timers(frame_dt as f32);
        self.chat.tick(frame_dt as f32);

        // Optional Dynamic Day/Night Cycle
        if self.settings.day_cycle_enabled
            && self.auto_capture_path.is_none()
            && self.ui_state.screen == ScreenState::Playing
        {
            self.day_cycle_angle = (self.day_cycle_angle
                + frame_dt as f32 * 0.055 * self.settings.day_cycle_speed.clamp(0.1, 8.0))
                % std::f32::consts::TAU;
            self.settings.sun_elevation = self.day_cycle_angle.sin() * 58.0 + 14.0;
            self.settings.sun_azimuth =
                (142.0 + self.day_cycle_angle.to_degrees() * 0.5).rem_euclid(360.0);
        }

        // 1. Fixed 60 Hz Simulation Step
        // IMPORTANT: Edge-triggered inputs (`jump_just_pressed`, `toggle_fly_pressed`) are ONLY
        // consumed when a 60 Hz simulation tick actually runs — preventing dropped Space taps at >60 FPS!
        let sim_start = Instant::now();
        let is_playing = self.ui_state.screen == ScreenState::Playing;
        let allow_input = is_playing && !self.chat.open && self.auto_capture_path.is_none();
        if !allow_input {
            self.jump_just_pressed = false;
            self.toggle_fly_pressed = false;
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

        let sim = &mut self.sim;
        let jump_edge = &mut self.jump_just_pressed;
        let fly_edge = &mut self.toggle_fly_pressed;
        let alpha = self.timestep.advance(frame_dt, |dt| {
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
                };
                *jump_edge = false;
                *fly_edge = false;
                mi
            } else {
                MoveInput::default()
            };
            sim.tick(move_input, dt, is_playing);
        });
        self.metrics.sim_ms = sim_start.elapsed().as_secs_f32() * 1000.0;

        // 2. Upload newly meshed chunks (parallelized with rayon!), unload far chunks & upload props
        let mesh_budget = if self.auto_capture_path.is_some() { 32 } else { 16 };
        let dirty_meshes = self.sim.build_dirty_meshes(mesh_budget);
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
            for mesh in dirty_meshes {
                if let Err(e) = renderer.upload_chunk_mesh(mesh) {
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
        let ppp = window.scale_factor() as f32;
        raw_input.screen_rect = Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(swap_w.max(1) as f32 / ppp, swap_h.max(1) as f32 / ppp),
        ));
        self.brand.ensure_loaded(&self.egui_ctx, &self.paths.assets_dir);
        let mut actions = Vec::new();
        let full_output = self.egui_ctx.run(raw_input, |ctx| {
            actions = draw_client_ui(
                ctx,
                &mut self.ui_state,
                &mut self.chat,
                &self.brand,
                &mut self.settings,
                &self.sim,
                &self.metrics,
                elapsed,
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
                    self.rendered_frames >= 24
                };
                if ready {
                    active_capture = Some(auto_path.clone());
                    captured_and_should_exit = true;
                }
            }
        }

        if let Some(renderer) = &mut self.renderer {
            let aspect = (swap_w.max(1) as f32) / (swap_h.max(1) as f32);
            let mut extra_lights: Vec<EmitterLight> = Vec::with_capacity(2);

            let (camera, shadow_focus, wireframe_selection, avatar, fp_held_item) =
                if matches!(
                    self.ui_state.screen,
                    ScreenState::MainMenu | ScreenState::DevandIntro
                ) {
                    let angle = elapsed * 0.11;
                    let target = Vec3::new(0.0, 18.8, -2.5);
                    let eye = target + Vec3::new(angle.cos() * 23.0, 7.6, angle.sin() * 23.0);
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
                    let held_block =
                        HOTBAR_BLOCKS[self.sim.selected_slot.min(HOTBAR_BLOCKS.len() - 1)];

                    // Real-time held Amber Lantern dynamic light (illuminates dark caves & trees live!)
                    if held_block == BlockId::AMBER_LANTERN {
                        let look = player.look_direction();
                        let right = look.cross(Vec3::Y).normalize_or_zero();
                        let light_pos = interp_pos
                            + Vec3::Y * (player.eye_height - 0.28)
                            + look * 0.48
                            + right * 0.30;
                        extra_lights.push(EmitterLight {
                            world_pos: light_pos,
                            color: Vec3::new(1.0, 0.56, 0.16),
                            radius: 13.0,
                        });
                    }

                    let (avatar, fp_item) = if player.camera_mode != CameraMode::FirstPerson {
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
                                swing_progress: player.swing_progress,
                                elapsed_secs: elapsed,
                                held_block,
                            }),
                            None,
                        )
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
                                elapsed_secs: elapsed,
                            }),
                        )
                    };

                    let sel = if self.ui_state.screen == ScreenState::Playing {
                        self.sim
                            .aimed_hit
                            .map(|h| (h.selection_min, h.selection_max))
                    } else {
                        None
                    };
                    (cam, interp_pos, sel, avatar, fp_item)
                };

            let scene_input = RenderSceneInput {
                camera,
                shadow_focus,
                elapsed_secs: elapsed,
                sun_elevation_deg: self.settings.sun_elevation,
                sun_azimuth_deg: self.settings.sun_azimuth,
                god_rays_strength: self.settings.god_rays_strength,
                cloud_shadow_strength: self.settings.cloud_shadow_strength,
                bloom_strength: self.settings.bloom_strength,
                render_distance_chunks: self.settings.render_distance,
                wireframe_selection,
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

        // 5. Optional precision frame limiter when VSync is OFF and a specific FPS cap is selected
        if !self.settings.vsync {
            if let FpsLimit::Cap(cap) = self.settings.fps_limit {
                if cap > 0 {
                    let target = Duration::from_secs_f64(1.0 / cap as f64);
                    let spent = frame_start.elapsed();
                    if spent < target {
                        let remaining = target - spent;
                        if remaining > Duration::from_millis(2) {
                            std::thread::sleep(remaining - Duration::from_millis(1));
                        }
                        while frame_start.elapsed() < target {
                            std::hint::spin_loop();
                        }
                    }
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

        let window = Arc::new(
            event_loop
                .create_window(attrs)
                .expect("Failed to create window"),
        );
        let phys = window.inner_size();

        let renderer = TesseraRenderer::new(
            window.display_handle().unwrap().as_raw(),
            window.window_handle().unwrap().as_raw(),
            phys.width.max(1),
            phys.height.max(1),
            self.settings.vsync,
            &self.paths.root_dir,
            &self.paths.shaders_dir,
        )
        .expect("Failed to initialize Vulkan 1.3/1.4 renderer");

        configure_devand_egui_style(&self.egui_ctx);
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

        if self.ui_state.screen == ScreenState::Playing && self.auto_capture_path.is_none() {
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
            WindowEvent::Focused(false) => {
                self.keys_down.clear();
                if self.ui_state.screen == ScreenState::Playing {
                    self.ui_state.screen = ScreenState::Paused;
                    self.set_cursor_locked(false);
                }
            }
            WindowEvent::KeyboardInput { event: key_ev, .. } => {
                let PhysicalKey::Code(code) = key_ev.physical_key else {
                    return;
                };
                if key_ev.state == ElementState::Pressed {
                    let fresh = !key_ev.repeat;

                    // 1. Skip Devand Intro cleanly on Space / Enter / Escape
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

                    // 3. When chat input is open, Esc cancels chat and all typing goes straight to egui!
                    if self.chat.open {
                        if fresh && code == KeyCode::Escape {
                            self.chat.close();
                            self.keys_down.clear();
                            if self.ui_state.screen == ScreenState::Playing
                                && self.auto_capture_path.is_none()
                            {
                                self.set_cursor_locked(true);
                            }
                        }
                        return;
                    }

                    self.keys_down.insert(code);

                    if fresh {
                        if code == KeyCode::Escape {
                            match self.ui_state.screen {
                                ScreenState::Playing => {
                                    self.ui_state.screen = ScreenState::Paused;
                                    self.ui_state.sub_panel = MenuSubPanel::Home;
                                    self.keys_down.clear();
                                    self.set_cursor_locked(false);
                                }
                                ScreenState::Paused => {
                                    self.ui_state.screen = ScreenState::Playing;
                                    self.ui_state.sub_panel = MenuSubPanel::Home;
                                    self.timestep.reset();
                                    self.set_cursor_locked(true);
                                }
                                ScreenState::MainMenu => {
                                    self.ui_state.sub_panel = MenuSubPanel::Home;
                                }
                                ScreenState::DevandIntro => {}
                            }
                            return;
                        }

                        if code == KeyCode::F2 {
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
                        } else if self.matches_action(ControlAction::ToggleDebugHud, code)
                            || code == KeyCode::F3
                        {
                            self.ui_state.show_debug_hud = !self.ui_state.show_debug_hud;
                            self.settings.show_debug_hud = self.ui_state.show_debug_hud;
                            let _ = self.settings.save(&self.paths.settings_file);
                        } else if self.matches_action(ControlAction::ToggleFullscreen, code) {
                            if let Some(win) = &self.window {
                                self.settings.fullscreen = !self.settings.fullscreen;
                                win.set_fullscreen(if self.settings.fullscreen {
                                    Some(Fullscreen::Borderless(None))
                                } else {
                                    None
                                });
                            }
                        } else if self.ui_state.screen == ScreenState::Playing {
                            if code == KeyCode::KeyT {
                                self.chat.open_with("");
                                self.keys_down.clear();
                                self.set_cursor_locked(false);
                            } else if code == KeyCode::Slash {
                                self.chat.open_with("/");
                                self.keys_down.clear();
                                self.set_cursor_locked(false);
                            } else if self.matches_action(ControlAction::ToggleHideHud, code) {
                                self.ui_state.hide_hud = !self.ui_state.hide_hud;
                            } else if self.matches_action(ControlAction::CycleCamera, code)
                                || code == KeyCode::F5
                            {
                                let mode = self.sim.cycle_camera();
                                self.ui_state.notify(format!("Camera: {}", mode.label()));
                            } else if self.matches_action(ControlAction::ToggleFly, code) {
                                self.toggle_fly_pressed = true;
                            } else if self.matches_action(ControlAction::Jump, code) {
                                self.jump_just_pressed = true;
                            } else {
                                match code {
                                    KeyCode::Digit1 => self.sim.selected_slot = 0,
                                    KeyCode::Digit2 => self.sim.selected_slot = 1,
                                    KeyCode::Digit3 => self.sim.selected_slot = 2,
                                    KeyCode::Digit4 => self.sim.selected_slot = 3,
                                    KeyCode::Digit5 => self.sim.selected_slot = 4,
                                    KeyCode::Digit6 => self.sim.selected_slot = 5,
                                    _ => {}
                                }
                            }
                        }
                    }
                } else {
                    self.keys_down.remove(&code);
                }
            }
            WindowEvent::MouseInput { state, button, .. } => {
                if self.ui_state.screen == ScreenState::DevandIntro
                    && state == ElementState::Pressed
                {
                    self.finish_intro();
                    return;
                }
                if self.ui_state.screen == ScreenState::Playing
                    && !self.chat.open
                    && !consumed_by_ui
                    && state == ElementState::Pressed
                {
                    if !self.cursor_locked {
                        self.set_cursor_locked(true);
                        return;
                    }
                    match button {
                        MouseButton::Left => {
                            self.sim.player_mut().trigger_arm_swing();
                            self.sim.break_aimed_block();
                        }
                        MouseButton::Right => {
                            let block = HOTBAR_BLOCKS[self.sim.selected_slot];
                            self.sim.player_mut().trigger_arm_swing();
                            self.sim.place_block_at_aim(block);
                        }
                        _ => {}
                    }
                }
            }
            WindowEvent::MouseWheel { delta, .. }
                if self.ui_state.screen == ScreenState::Playing && !consumed_by_ui =>
            {
                let scroll = match delta {
                    MouseScrollDelta::LineDelta(_, y) => y,
                    MouseScrollDelta::PixelDelta(pos) => pos.y as f32 / 32.0,
                };
                if scroll > 0.1 {
                    self.sim.selected_slot =
                        (self.sim.selected_slot + HOTBAR_BLOCKS.len() - 1) % HOTBAR_BLOCKS.len();
                } else if scroll < -0.1 {
                    self.sim.selected_slot = (self.sim.selected_slot + 1) % HOTBAR_BLOCKS.len();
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
        if self.ui_state.screen == ScreenState::Playing && self.cursor_locked {
            if let DeviceEvent::MouseMotion { delta: (dx, dy) } = event {
                let mut p = self.sim.player_mut();
                p.apply_mouse_delta(dx as f32, dy as f32, self.settings.mouse_sensitivity);
            }
        }
    }

    fn about_to_wait(&mut self, _event_loop: &ActiveEventLoop) {
        if let Some(win) = &self.window {
            win.request_redraw();
        }
    }
}
