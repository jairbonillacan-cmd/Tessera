use crate::ui_theme;
use devand_core::config::GameSettings;
use devand_core::day_cycle::{
    clamp_cycle_speed, eval_day_cycle, phase_from_sun, preset_to_phase, CYCLE_MIN_ELEVATION_DEG,
    DAY_CYCLE_SPEED_MAX, DAY_CYCLE_SPEED_MIN,
};
use devand_physics::CameraMode;
use devand_render::cloud_layer_at_pos;
use devand_voxel::BlockId;
use glam::{IVec3, Vec3};
use tessera_sim::{TesseraSim, WORLD_MAX_Y, WORLD_MIN_Y};

/// Seconds a message stays at full opacity while chat is closed before smoothly fading out.
pub const CHAT_HOLD_SECS: f32 = 6.0;
/// Seconds after which a closed-chat floating message has completely vanished (`6.0..9.0s` fade).
pub const CHAT_EXPIRE_SECS: f32 = 9.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChatTone {
    Player,
    System,
    Success,
    Warning,
    Error,
}

#[derive(Debug, Clone)]
pub struct ChatMessage {
    pub text: String,
    pub tone: ChatTone,
    pub age_secs: f32,
}

pub const KNOWN_COMMANDS: &[&str] = &[
    "/help",
    "/give",
    "/gamemode",
    "/tp",
    "/time",
    "/sun",
    "/daycycle",
    "/fly",
    "/clouds",
    "/godrays",
    "/bloom",
    "/camera",
    "/setblock",
    "/volume",
    "/mute",
    "/pos",
    "/clear",
];

pub struct ChatState {
    pub open: bool,
    pub focus_requested: bool,
    pub input: String,
    pub messages: Vec<ChatMessage>,
    pub history: Vec<String>,
    pub history_cursor: Option<usize>,
    /// Optional pending `/gamemode` toggle (`Some(true)` = Freeplay, `Some(false)` = Story)
    /// consumed by the client loop to sync `WorldMeta::game_mode` and `InventoryState::is_story_mode`.
    #[allow(dead_code)]
    pub pending_gamemode_freeplay: Option<bool>,
}

impl Default for ChatState {
    fn default() -> Self {
        let mut s = Self {
            open: false,
            focus_requested: false,
            input: String::new(),
            messages: Vec::new(),
            history: Vec::new(),
            history_cursor: None,
            pending_gamemode_freeplay: None,
        };
        // Short atmospheric greeting that fades out gracefully after ~5s so the HUD stays clean.
        s.messages.push(ChatMessage {
            text: "Welcome to Tessera · Press T or / for commands (/help)".to_string(),
            tone: ChatTone::System,
            age_secs: 4.0,
        });
        s
    }
}

impl ChatState {
    pub fn open_with(&mut self, prefix: &str) {
        self.open = true;
        self.focus_requested = true;
        self.input = prefix.to_string();
        self.history_cursor = None;
    }

    pub fn close(&mut self) {
        self.open = false;
        self.focus_requested = false;
        self.input.clear();
        self.history_cursor = None;
    }

    pub fn push(&mut self, text: impl Into<String>, tone: ChatTone) {
        self.messages.push(ChatMessage {
            text: text.into(),
            tone,
            age_secs: 0.0,
        });
        if self.messages.len() > 80 {
            let drop_n = self.messages.len() - 80;
            self.messages.drain(0..drop_n);
        }
    }

    pub fn tick(&mut self, dt: f32) {
        for m in &mut self.messages {
            m.age_secs += dt;
        }
    }

    pub fn history_prev(&mut self) {
        if self.history.is_empty() {
            return;
        }
        let next = match self.history_cursor {
            None => self.history.len() - 1,
            Some(0) => 0,
            Some(i) => i - 1,
        };
        self.history_cursor = Some(next);
        self.input = self.history[next].clone();
    }

    pub fn history_next(&mut self) {
        let Some(cur) = self.history_cursor else {
            return;
        };
        if cur + 1 >= self.history.len() {
            self.history_cursor = None;
            self.input.clear();
        } else {
            self.history_cursor = Some(cur + 1);
            self.input = self.history[cur + 1].clone();
        }
    }

    pub fn autocomplete(&mut self) {
        let trimmed = self.input.trim();
        if !trimmed.starts_with('/') || trimmed.contains(' ') {
            return;
        }
        if let Some(&cmd) = KNOWN_COMMANDS.iter().find(|c| c.starts_with(trimmed)) {
            self.input = format!("{cmd} ");
        }
    }

    /// Returns smooth eased alpha `[0.0, 1.0]` for a closed-chat floating message at `age_secs`.
    #[inline]
    pub fn floating_message_alpha(age_secs: f32) -> f32 {
        if age_secs <= CHAT_HOLD_SECS {
            1.0
        } else if age_secs >= CHAT_EXPIRE_SECS {
            0.0
        } else {
            let t = (CHAT_EXPIRE_SECS - age_secs) / (CHAT_EXPIRE_SECS - CHAT_HOLD_SECS);
            t * t * (3.0 - 2.0 * t)
        }
    }
}

/// Executes a chat line or `/command`, returning `true` if `settings` changed and should be saved.
pub fn execute_chat_line(
    raw: &str,
    chat: &mut ChatState,
    sim: &mut TesseraSim,
    settings: &mut GameSettings,
    elapsed_secs: f32,
) -> bool {
    let line = raw.trim();
    if line.is_empty() {
        return false;
    }
    if chat.history.last().map(String::as_str) != Some(line) {
        chat.history.push(line.to_string());
    }
    chat.history_cursor = None;

    if !line.starts_with('/') {
        chat.push(format!("<{}> {}", settings.player_name, line), ChatTone::Player);
        return false;
    }

    let parts: Vec<&str> = line.split_whitespace().collect();
    let cmd = parts[0].to_lowercase();
    let args = &parts[1..];
    let mut settings_changed = false;

    match cmd.as_str() {
        "/help" => {
            chat.push("– Tessera Controls & Command Reference –", ChatTone::System);
            chat.push(
                "Keys: Double-Space = Fly (Freeplay)  ·  E = Inventory  ·  1–9 = Hotbar  ·  V = Camera  ·  F3 = HUD",
                ChatTone::System,
            );
            chat.push(
                "/gamemode <story|freeplay>   Switch between Story & Freeplay modes",
                ChatTone::System,
            );
            chat.push(
                "/tp <x> <y> <z>   Teleport (-512..=512, supports ~ relative)",
                ChatTone::System,
            );
            chat.push(
                "/time <dawn|morning|day|noon|sunset|dusk|night>   Set sky time",
                ChatTone::System,
            );
            chat.push("/sun <elev> [azim]   Set exact sun angles", ChatTone::System);
            chat.push(
                format!(
                    "/daycycle <on|off> [{DAY_CYCLE_SPEED_MIN:.1}..{DAY_CYCLE_SPEED_MAX:.0}]   Toggle day/night cycle"
                ),
                ChatTone::System,
            );
            chat.push("/fly [on|off]   Toggle flight mode", ChatTone::System);
            chat.push(
                "/clouds <0..1>  ·  /godrays <0..1.5>  ·  /bloom <0..1.2>",
                ChatTone::System,
            );
            chat.push(
                "/camera <fp|back|front|iso>   Switch camera view",
                ChatTone::System,
            );
            chat.push(
                "/setblock <x> <y> <z> <id|tessera:name>   Place/remove block",
                ChatTone::System,
            );
            chat.push(
                "/give <id|tessera:name> [count]   Add items into inventory slots",
                ChatTone::System,
            );
            chat.push(
                "/volume <0..100> [sfx]  ·  /mute [on|off]   Audio volume & mute",
                ChatTone::System,
            );
            chat.push(
                "/pos   Show exact XYZ & cloud deck status  ·  /clear",
                ChatTone::System,
            );
        }
        "/gamemode" => {
            let Some(mode) = args.first().map(|s| s.to_lowercase()) else {
                chat.push("Usage: /gamemode <story|freeplay>", ChatTone::Warning);
                return false;
            };
            match mode.as_str() {
                "story" | "survival" => {
                    sim.player_mut().flying = false;
                    chat.pending_gamemode_freeplay = Some(false);
                    chat.push(
                        "Game mode set to Story (survival rules, flight disabled).",
                        ChatTone::Success,
                    );
                }
                "freeplay" | "creative" => {
                    chat.pending_gamemode_freeplay = Some(true);
                    chat.push(
                        "Game mode set to Freeplay (unlimited blocks, double-tap Space to fly).",
                        ChatTone::Success,
                    );
                }
                _ => {
                    chat.push("Usage: /gamemode <story|freeplay>", ChatTone::Warning);
                }
            }
        }
        "/clear" => {
            chat.messages.clear();
            chat.push("Chat cleared.", ChatTone::System);
        }
        "/pos" => {
            let p = sim.player();
            let pos = p.pos;
            let zone = if p.eyes_underwater {
                "Underwater (Submerged)".to_string()
            } else if p.in_water {
                "Swimming in Water".to_string()
            } else if pos.y < 0.0 {
                "Deep Underground".to_string()
            } else if let Some(layer) = cloud_layer_at_pos(pos + Vec3::Y * 1.6, elapsed_secs) {
                format!("INSIDE {} (y={:.0}m)", layer.name, layer.altitude)
            } else if pos.y > 378.0 {
                "Above Stratospheric Clouds".to_string()
            } else if pos.y > 246.0 {
                "Above Mid Cumulus Deck".to_string()
            } else if pos.y > 126.0 {
                "Between Low & Mid Cloud Decks".to_string()
            } else {
                "Surface Woodland".to_string()
            };
            chat.push(
                format!(
                    "Pos: ({:.2}, {:.2}, {:.2}) · Zone: {zone}",
                    pos.x, pos.y, pos.z
                ),
                ChatTone::Success,
            );
        }
        "/tp" => {
            if args.len() != 3 {
                chat.push(
                    "Usage: /tp <x> <y> <z>  (example: /tp ~ 170 ~)",
                    ChatTone::Warning,
                );
                return false;
            }
            let cur = sim.player().pos;
            let px = parse_coord(args[0], cur.x);
            let py = parse_coord(args[1], cur.y);
            let pz = parse_coord(args[2], cur.z);
            match (px, py, pz) {
                (Some(x), Some(y), Some(z)) => {
                    let clamped_y = y.clamp(WORLD_MIN_Y as f32, WORLD_MAX_Y as f32);
                    {
                        let mut p = sim.player_mut();
                        p.pos = Vec3::new(x, clamped_y, z);
                        p.prev_pos = p.pos;
                        p.vel = Vec3::ZERO;
                        if clamped_y > 24.0 {
                            p.flying = true;
                        }
                    }
                    sim.stream_chunks_around_player(32);
                    chat.push(
                        format!("Teleported to ({x:.1}, {clamped_y:.1}, {z:.1})"),
                        ChatTone::Success,
                    );
                }
                _ => chat.push(
                    "Invalid coordinates. Use numbers or ~ / ~10.",
                    ChatTone::Error,
                ),
            }
        }
        "/time" => {
            let Some(&preset) = args.first() else {
                chat.push(
                    "Usage: /time <dawn|morning|day|noon|sunset|dusk|night|midnight>",
                    ChatTone::Warning,
                );
                return false;
            };
            if let Some(phase) = preset_to_phase(preset) {
                sim.set_world_time_phase(phase);
                let sample = eval_day_cycle(phase);
                settings.sun_elevation = sample.sun_elevation_deg;
                settings.sun_azimuth = sample.sun_azimuth_deg;
                settings.day_cycle_enabled = false;
                settings_changed = true;
                chat.push(
                    format!(
                        "Time set to '{preset}' ({} · {} · sun {:.1}°, azim {:.0}°)",
                        sample.clock_hh_mm,
                        sample.phase.label(settings.language),
                        sample.sun_elevation_deg,
                        sample.sun_azimuth_deg
                    ),
                    ChatTone::Success,
                );
            } else {
                chat.push(
                    "Unknown time preset. Try: dawn, morning, day, noon, sunset, dusk, night, midnight.",
                    ChatTone::Error,
                );
            }
        }
        "/sun" => {
            if let Some(elev) = args
                .first()
                .and_then(|s| s.parse::<f32>().ok())
                .filter(|v| v.is_finite())
            {
                let clamped_elev = elev.clamp(CYCLE_MIN_ELEVATION_DEG, 88.0);
                let custom_azim = args
                    .get(1)
                    .and_then(|s| s.parse::<f32>().ok())
                    .filter(|v| v.is_finite())
                    .map(|a| a.rem_euclid(360.0));
                let new_phase = phase_from_sun(clamped_elev, custom_azim, sim.world_time_phase());
                sim.set_world_time_phase(new_phase);
                let sample = eval_day_cycle(new_phase);
                settings.sun_elevation = clamped_elev;
                settings.sun_azimuth = custom_azim.unwrap_or(sample.sun_azimuth_deg);
                settings.day_cycle_enabled = false;
                settings_changed = true;
                chat.push(
                    format!(
                        "Sun set to elev {:.1}°, azim {:.1}° ({} · {})",
                        settings.sun_elevation,
                        settings.sun_azimuth,
                        sample.clock_hh_mm,
                        sample.phase.label(settings.language)
                    ),
                    ChatTone::Success,
                );
            } else {
                chat.push(
                    "Usage: /sun <elevation_deg> [azimuth_deg]",
                    ChatTone::Warning,
                );
            }
        }
        "/daycycle" => {
            let Some(&mode) = args.first() else {
                settings.day_cycle_enabled = !settings.day_cycle_enabled;
                let state = sim.day_cycle_state();
                chat.push(
                    format!(
                        "Day/Night cycle: {} (speed {:.1}x · {} · {})",
                        if settings.day_cycle_enabled { "ON" } else { "OFF" },
                        settings.day_cycle_speed,
                        state.clock_hh_mm,
                        state.phase.label(settings.language)
                    ),
                    ChatTone::Success,
                );
                return true;
            };
            match mode.to_lowercase().as_str() {
                "on" | "true" | "1" => {
                    settings.day_cycle_enabled = true;
                    if let Some(spd) = args.get(1).and_then(|s| s.parse::<f32>().ok()) {
                        settings.day_cycle_speed = clamp_cycle_speed(spd);
                    }
                }
                "off" | "false" | "0" => {
                    settings.day_cycle_enabled = false;
                    if let Some(spd) = args.get(1).and_then(|s| s.parse::<f32>().ok()) {
                        settings.day_cycle_speed = clamp_cycle_speed(spd);
                    }
                }
                "speed" => {
                    let Some(spd) = args.get(1).and_then(|s| s.parse::<f32>().ok()) else {
                        chat.push(
                            format!("Usage: /daycycle speed <{DAY_CYCLE_SPEED_MIN:.1}..{DAY_CYCLE_SPEED_MAX:.0}>"),
                            ChatTone::Warning,
                        );
                        return false;
                    };
                    settings.day_cycle_speed = clamp_cycle_speed(spd);
                }
                other => {
                    if let Ok(spd) = other.parse::<f32>() {
                        settings.day_cycle_speed = clamp_cycle_speed(spd);
                    } else {
                        chat.push(
                            format!("Usage: /daycycle <on|off> [{DAY_CYCLE_SPEED_MIN:.1}..{DAY_CYCLE_SPEED_MAX:.0}]"),
                            ChatTone::Warning,
                        );
                        return false;
                    }
                }
            }
            settings_changed = true;
            let state = sim.day_cycle_state();
            chat.push(
                format!(
                    "Day/Night cycle {} (speed {:.1}x · {} · {})",
                    if settings.day_cycle_enabled { "ON" } else { "OFF" },
                    settings.day_cycle_speed,
                    state.clock_hh_mm,
                    state.phase.label(settings.language)
                ),
                ChatTone::Success,
            );
        }
        "/fly" => {
            let mut p = sim.player_mut();
            match args.first().map(|s| s.to_lowercase()).as_deref() {
                Some("on") | Some("true") => p.flying = true,
                Some("off") | Some("false") => p.flying = false,
                _ => p.flying = !p.flying,
            }
            p.vel.y = 0.0;
            let on = p.flying;
            drop(p);
            chat.push(
                format!("Flight mode: {}", if on { "ON" } else { "OFF" }),
                ChatTone::Success,
            );
        }
        "/clouds" => {
            if let Some(v) = args.first().and_then(|s| s.parse::<f32>().ok()) {
                settings.cloud_shadow_strength = v.clamp(0.0, 1.0);
                settings_changed = true;
                chat.push(
                    format!(
                        "Cloud shadow strength set to {:.2}",
                        settings.cloud_shadow_strength
                    ),
                    ChatTone::Success,
                );
            } else {
                chat.push("Usage: /clouds <0.0..1.0>", ChatTone::Warning);
            }
        }
        "/godrays" => {
            if let Some(v) = args.first().and_then(|s| s.parse::<f32>().ok()) {
                settings.god_rays_strength = v.clamp(0.0, 1.5);
                settings_changed = true;
                chat.push(
                    format!(
                        "Volumetric God Rays set to {:.2}",
                        settings.god_rays_strength
                    ),
                    ChatTone::Success,
                );
            } else {
                chat.push("Usage: /godrays <0.0..1.5>", ChatTone::Warning);
            }
        }
        "/bloom" => {
            if let Some(v) = args.first().and_then(|s| s.parse::<f32>().ok()) {
                settings.bloom_strength = v.clamp(0.0, 1.2);
                settings_changed = true;
                chat.push(
                    format!("HDR Bloom set to {:.2}", settings.bloom_strength),
                    ChatTone::Success,
                );
            } else {
                chat.push("Usage: /bloom <0.0..1.2>", ChatTone::Warning);
            }
        }
        "/camera" => {
            let mode = match args.first().map(|s| s.to_lowercase()).as_deref() {
                Some("fp") | Some("first") | Some("0") => Some(CameraMode::FirstPerson),
                Some("back") | Some("tp") | Some("1") => Some(CameraMode::ThirdPersonBack),
                Some("front") | Some("2") => Some(CameraMode::ThirdPersonFront),
                Some("iso") | Some("isometric") | Some("3") => Some(CameraMode::Isometric),
                _ => None,
            };
            if let Some(m) = mode {
                sim.player_mut().camera_mode = m;
                chat.push(
                    format!("Camera switched to {}", m.label()),
                    ChatTone::Success,
                );
            } else {
                chat.push("Usage: /camera <fp|back|front|iso>", ChatTone::Warning);
            }
        }
        "/volume" => {
            let Some(first) = args.first() else {
                chat.push(
                    format!(
                        "Audio: Master {:.0}% · SFX {:.0}% · Muted: {}",
                        settings.master_volume * 100.0,
                        settings.sfx_volume * 100.0,
                        if settings.audio_muted { "ON" } else { "OFF" }
                    ),
                    ChatTone::System,
                );
                return false;
            };
            if let Ok(master_pct) = first.parse::<f32>() {
                settings.master_volume = (master_pct.clamp(0.0, 100.0)) / 100.0;
                if let Some(sfx_pct) = args.get(1).and_then(|s| s.parse::<f32>().ok()) {
                    settings.sfx_volume = (sfx_pct.clamp(0.0, 100.0)) / 100.0;
                }
                if settings.master_volume > 0.0 {
                    settings.audio_muted = false;
                }
                settings_changed = true;
                chat.push(
                    format!(
                        "Volume set: Master {:.0}% · SFX {:.0}%",
                        settings.master_volume * 100.0,
                        settings.sfx_volume * 100.0
                    ),
                    ChatTone::Success,
                );
            } else {
                chat.push("Usage: /volume <0..100> [sfx_0..100]", ChatTone::Warning);
            }
        }
        "/mute" => {
            match args.first().map(|s| s.to_lowercase()).as_deref() {
                None => settings.audio_muted = !settings.audio_muted,
                Some("on") | Some("true") | Some("1") => settings.audio_muted = true,
                Some("off") | Some("false") | Some("0") => settings.audio_muted = false,
                _ => {
                    chat.push("Usage: /mute [on|off]", ChatTone::Warning);
                    return false;
                }
            }
            settings_changed = true;
            chat.push(
                format!(
                    "Audio muted: {}",
                    if settings.audio_muted { "ON" } else { "OFF" }
                ),
                ChatTone::Success,
            );
        }
        "/give" => {
            if args.is_empty() || args.len() > 2 {
                chat.push(
                    "Uso: /give <id|tessera:nombre|nombre> [cantidad]",
                    ChatTone::Warning,
                );
                return false;
            }
            let Some(item) = BlockId::parse_id_or_name(args[0]) else {
                chat.push(
                    format!("Artículo desconocido '{}'. Usa número (#24) o ID (tessera:stick).", args[0]),
                    ChatTone::Error,
                );
                return false;
            };
            if item.is_air() {
                chat.push("No se puede otorgar aire (#0 · tessera:air).", ChatTone::Error);
                return false;
            }
            let count = if let Some(raw_c) = args.get(1) {
                match raw_c.parse::<u32>() {
                    Ok(c) if (1..=640).contains(&c) => c,
                    _ => {
                        chat.push("Cantidad inválida (1..=640).", ChatTone::Warning);
                        return false;
                    }
                }
            } else {
                1
            };
            let _ = sim.give_item(item, count);
            chat.push(
                format!(
                    "Entregado {count}x {} ({})",
                    item.def().display_name,
                    item.format_id_badge()
                ),
                ChatTone::Success,
            );
        }
        "/setblock" => {
            if args.len() != 4 {
                chat.push(
                    "Uso: /setblock <x> <y> <z> <id|tessera:nombre|air>",
                    ChatTone::Warning,
                );
                return false;
            }
            let cur = sim.player().pos;
            let (Some(x), Some(y), Some(z)) = (
                parse_coord(args[0], cur.x),
                parse_coord(args[1], cur.y),
                parse_coord(args[2], cur.z),
            ) else {
                chat.push("Invalid block coordinates.", ChatTone::Error);
                return false;
            };
            let iy = (y.floor() as i32).clamp(WORLD_MIN_Y + 1, WORLD_MAX_Y);
            let pos = IVec3::new(x.floor() as i32, iy, z.floor() as i32);
            let Some(b) = BlockId::parse_id_or_name(args[3]) else {
                chat.push(
                    format!("Bloque desconocido '{}'.", args[3]),
                    ChatTone::Error,
                );
                return false;
            };
            if b.is_item_only() {
                chat.push(
                    format!(
                        "{} ({}) no es colocable en el mundo.",
                        b.def().display_name,
                        b.format_id_badge()
                    ),
                    ChatTone::Warning,
                );
                return false;
            }
            if b.is_micro_voxel() {
                sim.voxel_world
                    .set_micro_voxel(pos, IVec3::ZERO, b, true);
            } else if let Some(kind) = devand_voxel::FloraKind::from_block_id(b) {
                let base = Vec3::new(pos.x as f32 + 0.5, pos.y as f32, pos.z as f32 + 0.5);
                let seed = (pos.x as u64).wrapping_mul(73856093)
                    ^ (pos.z as u64).wrapping_mul(83492791);
                let inst = sim.prop_mesh.add_flora_exact(base, kind, seed);
                sim.voxel_world
                    .insert_flora_entry(inst.id, inst.aabb_min, inst.aabb_max, b);
                sim.props_dirty = true;
            } else {
                sim.voxel_world.set_block(pos, b, true);
            }
            chat.push(
                format!(
                    "Placed {} ({}) at ({}, {}, {})",
                    b.def().display_name,
                    b.format_id_badge(),
                    pos.x,
                    pos.y,
                    pos.z
                ),
                ChatTone::Success,
            );
        }
        _ => {
            chat.push(
                format!("Unknown command '{cmd}'. Type /help for all commands."),
                ChatTone::Error,
            );
        }
    }

    settings_changed
}

fn parse_coord(token: &str, base: f32) -> Option<f32> {
    if let Some(rest) = token.strip_prefix('~') {
        if rest.is_empty() {
            Some(base)
        } else {
            rest.parse::<f32>().ok().map(|off| base + off)
        }
    } else {
        token.parse::<f32>().ok()
    }
}

#[inline]
fn tone_color(tone: ChatTone) -> egui::Color32 {
    match tone {
        ChatTone::Player => ui_theme::HUESO,
        ChatTone::System => ui_theme::HUESO_DIM,
        ChatTone::Success => ui_theme::PATINA,
        ChatTone::Warning => ui_theme::BRONCE,
        ChatTone::Error => ui_theme::BRASA,
    }
}

/// Renders Tessera's minimalist auto-fading bottom-left Chat & Command Console:
/// - **Closed (`chat.open == false`)**: 100% transparent floating messages with subtle `1px` drop
///   shadow fading smoothly out between `6.0s` and `9.0s` (zero background box).
/// - **Open (`chat.open == true`)**: Clean `6px`-rounded smoked-obsidian log + input bar (zero
///   sci-fi bevel corners, zero noisy headers/dividers).
///
/// Returns `Some(submitted_line)` when the player presses Enter inside the input field.
pub fn draw_chat_overlay(ctx: &egui::Context, chat: &mut ChatState) -> Option<String> {
    let mut submitted: Option<String> = None;

    let visible: Vec<(String, ChatTone, f32)> = chat
        .messages
        .iter()
        .rev()
        .filter(|m| chat.open || m.age_secs < CHAT_EXPIRE_SECS)
        .take(if chat.open { 14 } else { 6 })
        .map(|m| (m.text.clone(), m.tone, m.age_secs))
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();

    if !chat.open && visible.is_empty() {
        return None;
    }

    if !chat.open {
        // Weightless floating gameplay chat — ZERO dark slab or background box
        egui::Area::new(egui::Id::new("tessera_chat_floating"))
            .movable(false)
            .interactable(false)
            .anchor(egui::Align2::LEFT_BOTTOM, egui::vec2(20.0, -116.0))
            .show(ctx, |ui| {
                let wrap_w = 460.0_f32;
                ui.set_width(wrap_w);
                ui.spacing_mut().item_spacing.y = 3.0;

                for (text, tone, age_secs) in &visible {
                    let fade = ChatState::floating_message_alpha(*age_secs);
                    if fade <= 0.005 {
                        continue;
                    }
                    let base = tone_color(*tone);
                    let fg_col = ui_theme::with_alpha(base, (fade * 255.0).round() as u8);
                    let shadow_col = egui::Color32::from_rgba_unmultiplied(
                        8,
                        12,
                        14,
                        (fade * 190.0).round() as u8,
                    );
                    let soft_shadow_col = egui::Color32::from_rgba_unmultiplied(
                        8,
                        12,
                        14,
                        (fade * 74.0).round() as u8,
                    );

                    let font = ui_theme::font_regular(13.0);
                    let fg_galley = ui.painter().layout(text.clone(), font.clone(), fg_col, wrap_w);
                    let sh_galley =
                        ui.painter()
                            .layout(text.clone(), font.clone(), shadow_col, wrap_w);
                    let soft_galley =
                        ui.painter()
                            .layout(text.clone(), font, soft_shadow_col, wrap_w);

                    let size = fg_galley.size();
                    let (rect, _) = ui.allocate_exact_size(
                        egui::vec2(size.x.min(wrap_w), size.y + 1.0),
                        egui::Sense::hover(),
                    );
                    let pos = rect.min;
                    ui.painter()
                        .galley(pos + egui::vec2(0.0, 1.5), soft_galley, soft_shadow_col);
                    ui.painter()
                        .galley(pos + egui::vec2(1.0, 1.0), sh_galley, shadow_col);
                    ui.painter().galley(pos, fg_galley, fg_col);
                }
            });
        return None;
    }

    // Open minimalist smoked-obsidian chat log + input bar
    let trimmed_input = chat.input.trim();
    let autocomplete_matches: Vec<&'static str> =
        if trimmed_input.starts_with('/') && !trimmed_input.contains(' ') {
            KNOWN_COMMANDS
                .iter()
                .copied()
                .filter(|cmd| cmd.starts_with(trimmed_input))
                .take(6)
                .collect()
        } else {
            Vec::new()
        };

    egui::Area::new(egui::Id::new("tessera_chat_console"))
        .movable(false)
        .anchor(egui::Align2::LEFT_BOTTOM, egui::vec2(18.0, -114.0))
        .show(ctx, |ui| {
            let panel_w = 468.0_f32;
            ui.set_width(panel_w);

            // 1. Minimalist 6px-rounded smoked-obsidian log container
            if !visible.is_empty() || !autocomplete_matches.is_empty() {
                let log_bg_slot = ui.painter().add(egui::Shape::Noop);
                let hist_resp = egui::Frame::NONE
                    .inner_margin(egui::Margin::symmetric(14, 10))
                    .show(ui, |ui| {
                        ui.set_width(panel_w - 28.0);

                        if !visible.is_empty() {
                            egui::ScrollArea::vertical()
                                .id_salt("tessera_chat_log_scroll")
                                .max_height(228.0)
                                .stick_to_bottom(true)
                                .show(ui, |ui| {
                                    ui.set_width(panel_w - 34.0);
                                    ui.spacing_mut().item_spacing.y = 3.0;
                                    for (text, tone, _) in &visible {
                                        let font = if text.starts_with('/') {
                                            ui_theme::font_mono(12.0)
                                        } else {
                                            ui_theme::font_regular(13.0)
                                        };
                                        ui.label(
                                            egui::RichText::new(text)
                                                .font(font)
                                                .color(tone_color(*tone)),
                                        );
                                    }
                                });
                        }

                        // Compact slash-command autocomplete bar
                        if !autocomplete_matches.is_empty() {
                            if !visible.is_empty() {
                                ui.add_space(6.0);
                            }
                            let (hint_rect, _) = ui.allocate_exact_size(
                                egui::vec2(panel_w - 28.0, 22.0),
                                egui::Sense::hover(),
                            );
                            let p = ui.painter();
                            p.rect_filled(
                                hint_rect,
                                egui::CornerRadius::same(4),
                                ui_theme::with_alpha(ui_theme::BASALTO_DEEP, 200),
                            );
                            let mut cursor_x = hint_rect.min.x + 8.0;
                            let cy = hint_rect.center().y;
                            for (i, cmd) in autocomplete_matches.iter().enumerate() {
                                let col = if i == 0 {
                                    ui_theme::PATINA
                                } else {
                                    ui_theme::HUESO_DIM
                                };
                                let g = p.layout_no_wrap(
                                    (*cmd).to_string(),
                                    ui_theme::font_mono(10.5),
                                    col,
                                );
                                let gw = g.size().x;
                                if cursor_x + gw > hint_rect.max.x - 40.0 {
                                    break;
                                }
                                p.galley(
                                    egui::pos2(cursor_x, cy - g.size().y * 0.5),
                                    g,
                                    col,
                                );
                                cursor_x += gw + 10.0;
                            }
                            p.text(
                                egui::pos2(hint_rect.max.x - 8.0, cy),
                                egui::Align2::RIGHT_CENTER,
                                "TAB",
                                ui_theme::font_mono(9.5),
                                ui_theme::HUESO_DIM,
                            );
                        }
                    });

                let lrect = hist_resp.response.rect;
                ui.painter().set(
                    log_bg_slot,
                    egui::Shape::Vec(vec![
                        egui::Shape::rect_filled(
                            lrect.expand(3.0).translate(egui::vec2(0.0, 1.5)),
                            egui::CornerRadius::same(7),
                            ui_theme::with_alpha(ui_theme::BASALTO_DEEP, 28),
                        ),
                        egui::Shape::rect_filled(
                            lrect,
                            egui::CornerRadius::same(6),
                            ui_theme::with_alpha(ui_theme::BASALTO, 218),
                        ),
                        egui::Shape::rect_stroke(
                            lrect,
                            egui::CornerRadius::same(6),
                            egui::Stroke::new(
                                1.0_f32,
                                egui::Color32::from_rgba_unmultiplied(255, 255, 255, 20),
                            ),
                            egui::StrokeKind::Inside,
                        ),
                    ]),
                );
                ui.add_space(6.0);
            }

            // 2. Clean 6px-rounded smoked-obsidian input bar
            let input_bg_slot = ui.painter().add(egui::Shape::Noop);
            let input_resp = egui::Frame::NONE
                .inner_margin(egui::Margin::symmetric(12, 8))
                .show(ui, |ui| {
                    ui.set_width(panel_w - 24.0);
                    ui.horizontal(|ui| {
                        let (chev_rect, _) =
                            ui.allocate_exact_size(egui::vec2(10.0, 18.0), egui::Sense::hover());
                        ui_theme::paint_chevron_right(
                            ui.painter(),
                            chev_rect.center(),
                            8.5,
                            ui_theme::PATINA,
                        );
                        ui.add_space(4.0);

                        let is_cmd = chat.input.trim_start().starts_with('/');
                        let edit = egui::TextEdit::singleline(&mut chat.input)
                            .desired_width(panel_w - 54.0)
                            .font(if is_cmd {
                                ui_theme::font_mono(13.0)
                            } else {
                                ui_theme::font_regular(13.5)
                            })
                            .text_color(ui_theme::HUESO)
                            .frame(false)
                            .hint_text("Message or /help...");
                        let resp = ui.add(edit);
                        if chat.focus_requested {
                            resp.request_focus();
                            chat.focus_requested = false;
                        }
                        if ui.input(|i| i.key_pressed(egui::Key::ArrowUp)) {
                            chat.history_prev();
                        } else if ui.input(|i| i.key_pressed(egui::Key::ArrowDown)) {
                            chat.history_next();
                        } else if ui.input(|i| i.key_pressed(egui::Key::Tab)) {
                            chat.autocomplete();
                        }
                        if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                            submitted = Some(chat.input.clone());
                        }
                    });
                });

            let in_rect = input_resp.response.rect;
            ui.painter().set(
                input_bg_slot,
                egui::Shape::Vec(vec![
                    egui::Shape::rect_filled(
                        in_rect.expand(2.5).translate(egui::vec2(0.0, 1.0)),
                        egui::CornerRadius::same(7),
                        ui_theme::with_alpha(ui_theme::BASALTO_DEEP, 36),
                    ),
                    egui::Shape::rect_filled(
                        in_rect,
                        egui::CornerRadius::same(6),
                        ui_theme::with_alpha(ui_theme::BASALTO_DEEP, 236),
                    ),
                    egui::Shape::rect_stroke(
                        in_rect,
                        egui::CornerRadius::same(6),
                        egui::Stroke::new(
                            1.1_f32,
                            ui_theme::with_alpha(ui_theme::PATINA, 160),
                        ),
                        egui::StrokeKind::Inside,
                    ),
                ]),
            );
        });

    submitted
}

#[cfg(test)]
mod tests {
    use super::*;
    use devand_core::world_meta::WorldMeta;

    #[test]
    fn chat_commands_tp_time_gamemode_and_cloud_shadow_work() {
        let tmp = std::env::temp_dir().join("tessera_chat_test_world");
        let _ = std::fs::remove_dir_all(&tmp);
        let meta = WorldMeta::default();
        let mut sim = TesseraSim::new(tmp.clone(), meta, 2);
        let mut settings = GameSettings::default();
        let mut chat = ChatState::default();

        // Teleport straight into Layer 1 cloud deck (`y = 170`)
        execute_chat_line("/tp 0 170 0", &mut chat, &mut sim, &mut settings, 0.0);
        assert!((sim.player().pos.y - 170.0).abs() < 0.01);

        // `/gamemode story` disables flight and queues Story switch
        execute_chat_line("/gamemode story", &mut chat, &mut sim, &mut settings, 0.0);
        assert!(!sim.player().flying);
        assert_eq!(chat.pending_gamemode_freeplay, Some(false));
        execute_chat_line("/gamemode freeplay", &mut chat, &mut sim, &mut settings, 0.0);
        assert_eq!(chat.pending_gamemode_freeplay, Some(true));

        // Clamp against vertical world bounds `-512..512`
        execute_chat_line("/tp 0 9999 0", &mut chat, &mut sim, &mut settings, 0.0);
        assert!(sim.player().pos.y <= WORLD_MAX_Y as f32);
        execute_chat_line("/tp 0 -9999 0", &mut chat, &mut sim, &mut settings, 0.0);
        assert!(sim.player().pos.y >= WORLD_MIN_Y as f32);

        // Time preset, `/sun`, `/daycycle` synchronization & cloud shadow tuning
        assert!(execute_chat_line(
            "/time sunset",
            &mut chat,
            &mut sim,
            &mut settings,
            0.0
        ));
        assert!(settings.sun_elevation < 15.0);
        assert!(!settings.day_cycle_enabled);
        assert_eq!(
            sim.day_cycle_state().phase,
            devand_core::day_cycle::DayPhase::Sunset
        );
        // Resuming `/daycycle on 20` continues seamlessly from sunset without jumping
        let sunset_elev = settings.sun_elevation;
        let sunset_azim = settings.sun_azimuth;
        assert!(execute_chat_line(
            "/daycycle on 20",
            &mut chat,
            &mut sim,
            &mut settings,
            0.0
        ));
        assert!(settings.day_cycle_enabled);
        assert!((settings.day_cycle_speed - 20.0).abs() < 1e-4);
        let resumed = sim.advance_world_time(0.016, settings.day_cycle_speed);
        assert!((resumed.sun_elevation_deg - sunset_elev).abs() < 0.25);
        assert!(
            devand_core::day_cycle::shortest_angle_delta_deg(resumed.sun_azimuth_deg, sunset_azim)
                .abs()
                < 0.5
        );

        // `/sun 28` syncs cycle phase to 28° and resuming does not jump
        assert!(execute_chat_line(
            "/sun 28",
            &mut chat,
            &mut sim,
            &mut settings,
            0.0
        ));
        assert!(!settings.day_cycle_enabled);
        assert!((settings.sun_elevation - 28.0).abs() < 1e-3);
        let from_sun = sim.day_cycle_state();
        assert!((from_sun.sun_elevation_deg - 28.0).abs() < 1e-3);
        assert!((from_sun.sun_azimuth_deg - settings.sun_azimuth).abs() < 1e-3);
        assert!(execute_chat_line(
            "/clouds 0.9",
            &mut chat,
            &mut sim,
            &mut settings,
            0.0
        ));
        assert!((settings.cloud_shadow_strength - 0.9).abs() < 0.001);

        // Audio volume & mute commands
        assert!(execute_chat_line(
            "/volume 45 70",
            &mut chat,
            &mut sim,
            &mut settings,
            0.0
        ));
        assert!((settings.master_volume - 0.45).abs() < 0.001);
        assert!((settings.sfx_volume - 0.70).abs() < 0.001);
        assert!(!settings.audio_muted);
        assert!(execute_chat_line(
            "/mute",
            &mut chat,
            &mut sim,
            &mut settings,
            0.0
        ));
        assert!(settings.audio_muted);
        assert!(execute_chat_line(
            "/mute off",
            &mut chat,
            &mut sim,
            &mut settings,
            0.0
        ));
        assert!(!settings.audio_muted);

        // `/give` accepts both numeric IDs (#24 / 24) and string IDs (tessera:stone / palo)
        execute_chat_line("/gamemode story", &mut chat, &mut sim, &mut settings, 0.0);
        sim.clear_all_inventory_slots();
        execute_chat_line("/give 24 5", &mut chat, &mut sim, &mut settings, 0.0);
        execute_chat_line("/give tessera:stone 12", &mut chat, &mut sim, &mut settings, 0.0);
        assert_eq!(sim.block_count(BlockId::STICK), 5);
        assert_eq!(sim.block_count(BlockId::STONE), 12);

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn floating_chat_fades_cleanly_between_six_and_nine_seconds() {
        assert_eq!(ChatState::floating_message_alpha(0.0), 1.0);
        assert_eq!(ChatState::floating_message_alpha(6.0), 1.0);
        let mid = ChatState::floating_message_alpha(7.5);
        assert!((mid - 0.5).abs() < 0.01);
        assert_eq!(ChatState::floating_message_alpha(9.0), 0.0);
        assert_eq!(ChatState::floating_message_alpha(12.0), 0.0);

        let mut chat = ChatState::default();
        // Welcome message expires cleanly within 5.1s
        chat.tick(5.1);
        let ctx = egui::Context::default();
        ui_theme::install_tessera_theme(&ctx);
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::pos2(0.0, 0.0),
                egui::vec2(1280.0, 720.0),
            )),
            ..Default::default()
        };
        let out = ctx.run(input, |ctx| {
            let _ = draw_chat_overlay(ctx, &mut chat);
        });
        assert!(
            out.shapes.is_empty(),
            "Expired closed chat must emit zero HUD shapes"
        );
    }
}
