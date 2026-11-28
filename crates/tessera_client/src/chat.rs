use crate::brand::colors;
use devand_core::config::GameSettings;
use devand_physics::CameraMode;
use devand_render::cloud_layer_at_pos;
use devand_voxel::BlockId;
use glam::{IVec3, Vec3};
use tessera_sim::{TesseraSim, WORLD_MAX_Y, WORLD_MIN_Y};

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
        };
        s.push(
            "Welcome to Tessera (Y: -512..=512). E = Inventory · F = Fly · T or / = Chat (/help)",
            ChatTone::System,
        );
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
            chat.push("— Tessera Controls & Command Reference —", ChatTone::System);
            chat.push(
                "Keys: F = Fly  |  E / I = Inventory  |  1–9 = Hotbar  |  C/F5 = Camera  |  F3 = HUD",
                ChatTone::System,
            );
            chat.push("/tp <x> <y> <z>   Teleport (-512..=512, supports ~ relative)", ChatTone::System);
            chat.push("/time <dawn|day|noon|sunset|dusk|night>   Set sky time", ChatTone::System);
            chat.push("/sun <elev> [azim]   Set exact sun angles", ChatTone::System);
            chat.push("/daycycle <on|off> [speed]   Toggle day/night cycle", ChatTone::System);
            chat.push("/fly [on|off]   Toggle flight mode (or press F)", ChatTone::System);
            chat.push("/clouds <0..1> | /godrays <0..1.5> | /bloom <0..1.2>", ChatTone::System);
            chat.push("/camera <fp|back|front|iso>   Switch camera view", ChatTone::System);
            chat.push("/setblock <x> <y> <z> <block>   Place/remove block", ChatTone::System);
            chat.push("/volume <0..100> [sfx] | /mute [on|off]   Audio volume & mute", ChatTone::System);
            chat.push("/pos   Show exact XYZ & cloud deck status | /clear", ChatTone::System);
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
                format!("Pos: ({:.2}, {:.2}, {:.2}) · Zone: {zone}", pos.x, pos.y, pos.z),
                ChatTone::Success,
            );
        }
        "/tp" => {
            if args.len() != 3 {
                chat.push("Usage: /tp <x> <y> <z>  (example: /tp ~ 170 ~)", ChatTone::Warning);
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
                _ => chat.push("Invalid coordinates. Use numbers or ~ / ~10.", ChatTone::Error),
            }
        }
        "/time" => {
            let Some(&preset) = args.first() else {
                chat.push("Usage: /time <dawn|morning|day|noon|sunset|dusk|night>", ChatTone::Warning);
                return false;
            };
            let matched = match preset.to_lowercase().as_str() {
                "dawn" => Some((6.5, 224.0)),
                "morning" | "golden" => Some((18.5, 232.0)),
                "day" => Some((42.0, 210.0)),
                "noon" => Some((72.0, 180.0)),
                "sunset" => Some((5.0, 255.0)),
                "dusk" | "twilight" => Some((-2.5, 240.0)),
                "night" | "midnight" => Some((-14.0, 220.0)),
                _ => None,
            };
            if let Some((elev, azim)) = matched {
                settings.sun_elevation = elev;
                settings.sun_azimuth = azim;
                settings.day_cycle_enabled = false;
                settings_changed = true;
                chat.push(
                    format!("Time set to '{preset}' (sun {elev:.1}°, azim {azim:.0}°)"),
                    ChatTone::Success,
                );
            } else {
                chat.push("Unknown time preset. Try: dawn, morning, day, noon, sunset, dusk, night.", ChatTone::Error);
            }
        }
        "/sun" => {
            if let Some(elev) = args.first().and_then(|s| s.parse::<f32>().ok()) {
                settings.sun_elevation = elev.clamp(-25.0, 88.0);
                if let Some(azim) = args.get(1).and_then(|s| s.parse::<f32>().ok()) {
                    settings.sun_azimuth = azim.rem_euclid(360.0);
                }
                settings.day_cycle_enabled = false;
                settings_changed = true;
                chat.push(
                    format!(
                        "Sun set to elev {:.1}°, azim {:.1}°",
                        settings.sun_elevation, settings.sun_azimuth
                    ),
                    ChatTone::Success,
                );
            } else {
                chat.push("Usage: /sun <elevation_deg> [azimuth_deg]", ChatTone::Warning);
            }
        }
        "/daycycle" => {
            let Some(&mode) = args.first() else {
                settings.day_cycle_enabled = !settings.day_cycle_enabled;
                chat.push(
                    format!(
                        "Day/Night cycle: {}",
                        if settings.day_cycle_enabled { "ON" } else { "OFF" }
                    ),
                    ChatTone::Success,
                );
                return true;
            };
            match mode.to_lowercase().as_str() {
                "on" | "true" | "1" => settings.day_cycle_enabled = true,
                "off" | "false" | "0" => settings.day_cycle_enabled = false,
                _ => {
                    chat.push("Usage: /daycycle <on|off> [speed]", ChatTone::Warning);
                    return false;
                }
            }
            if let Some(spd) = args.get(1).and_then(|s| s.parse::<f32>().ok()) {
                settings.day_cycle_speed = spd.clamp(0.1, 8.0);
            }
            settings_changed = true;
            chat.push(
                format!(
                    "Day/Night cycle {} (speed {:.1}x)",
                    if settings.day_cycle_enabled { "ON" } else { "OFF" },
                    settings.day_cycle_speed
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
                    format!("Cloud shadow strength set to {:.2}", settings.cloud_shadow_strength),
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
                    format!("Volumetric God Rays set to {:.2}", settings.god_rays_strength),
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
                chat.push(format!("Camera switched to {}", m.label()), ChatTone::Success);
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
        "/setblock" => {
            if args.len() != 4 {
                chat.push(
                    "Usage: /setblock <x> <y> <z> <grass|dirt|stone|mossy|wood|lantern|branch|water|path|air>",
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
            let key = args[3].to_lowercase();
            let block = match key.as_str() {
                "mossy" => Some(BlockId::MOSSY_STONE),
                "lantern" => Some(BlockId::AMBER_LANTERN),
                "branch" => Some(BlockId::BRANCH_CLUSTER),
                "path" => Some(BlockId::FOREST_PATH),
                "pillar" => Some(BlockId::CARVED_PILLAR),
                "post" => Some(BlockId::LANTERN_POST),
                "beam" => Some(BlockId::TIMBER_BEAM),
                "slab" => Some(BlockId::STONE_SLAB),
                "plinth" => Some(BlockId::MOSSY_PLINTH),
                other => BlockId::from_key(other),
            };
            if let Some(b) = block {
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
                        "Placed {} at ({}, {}, {})",
                        b.def().display_name,
                        pos.x,
                        pos.y,
                        pos.z
                    ),
                    ChatTone::Success,
                );
            } else {
                chat.push("Unknown block name.", ChatTone::Error);
            }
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

/// Renders the Tessera v2 styled bottom-left Chat & Command Console.
/// Returns `Some(submitted_line)` when the player presses Enter inside the input field.
pub fn draw_chat_overlay(ctx: &egui::Context, chat: &mut ChatState) -> Option<String> {
    let mut submitted: Option<String> = None;

    // Snapshot visible messages so `chat` can be mutated inside the egui closure cleanly.
    let visible: Vec<(String, ChatTone, f32)> = chat
        .messages
        .iter()
        .rev()
        .filter(|m| chat.open || m.age_secs < 9.5)
        .take(if chat.open { 14 } else { 6 })
        .map(|m| (m.text.clone(), m.tone, m.age_secs))
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();

    if !chat.open && visible.is_empty() {
        return None;
    }

    egui::Area::new(egui::Id::new("tessera_chat_console"))
        .movable(false)
        .anchor(egui::Align2::LEFT_BOTTOM, egui::vec2(16.0, -118.0))
        .show(ctx, |ui| {
            ui.set_width(470.0);

            if !visible.is_empty() {
                let bg_alpha = if chat.open { 218 } else { 155 };
                egui::Frame::NONE
                    .fill(egui::Color32::from_rgba_unmultiplied(
                        colors::BASALTO.r(),
                        colors::BASALTO.g(),
                        colors::BASALTO.b(),
                        bg_alpha,
                    ))
                    .stroke(egui::Stroke::new(
                        1.0_f32,
                        egui::Color32::from_rgba_unmultiplied(
                            colors::PIZARRA_LIGHT.r(),
                            colors::PIZARRA_LIGHT.g(),
                            colors::PIZARRA_LIGHT.b(),
                            if chat.open { 220 } else { 120 },
                        ),
                    ))
                    .corner_radius(4.0)
                    .inner_margin(egui::Margin::symmetric(12, 8))
                    .show(ui, |ui| {
                        ui.set_width(446.0);
                        for (text, tone, age_secs) in &visible {
                            let fade = if chat.open {
                                1.0
                            } else {
                                ((9.5 - *age_secs) / 1.5).clamp(0.0, 1.0)
                            };
                            let base_col = match tone {
                                ChatTone::Player => colors::HUESO,
                                ChatTone::System => colors::HUESO_MUTED,
                                ChatTone::Success => colors::PATINA,
                                ChatTone::Warning => colors::BRONCE,
                                ChatTone::Error => colors::BRASA,
                            };
                            let col = egui::Color32::from_rgba_unmultiplied(
                                base_col.r(),
                                base_col.g(),
                                base_col.b(),
                                (fade * 255.0) as u8,
                            );
                            ui.label(
                                egui::RichText::new(text)
                                    .size(12.5)
                                    .monospace()
                                    .color(col),
                            );
                        }
                    });
            }

            if chat.open {
                ui.add_space(6.0);
                egui::Frame::NONE
                    .fill(egui::Color32::from_rgba_unmultiplied(
                        colors::BASALTO_DEEP.r(),
                        colors::BASALTO_DEEP.g(),
                        colors::BASALTO_DEEP.b(),
                        242,
                    ))
                    .stroke(egui::Stroke::new(1.5_f32, colors::PATINA))
                    .corner_radius(4.0)
                    .inner_margin(egui::Margin::symmetric(10, 6))
                    .show(ui, |ui| {
                        ui.set_width(450.0);
                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new(">")
                                    .monospace()
                                    .strong()
                                    .size(14.0)
                                    .color(colors::PATINA),
                            );
                            let edit = egui::TextEdit::singleline(&mut chat.input)
                                .desired_width(416.0)
                                .font(egui::TextStyle::Monospace)
                                .text_color(colors::HUESO)
                                .frame(false)
                                .hint_text("Type a message or /help (Tab completes, Up/Down history)...");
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
                            if resp.lost_focus()
                                && ui.input(|i| i.key_pressed(egui::Key::Enter))
                            {
                                submitted = Some(chat.input.clone());
                            }
                        });
                    });
            }
        });

    submitted
}

#[cfg(test)]
mod tests {
    use super::*;
    use devand_core::world_meta::WorldMeta;

    #[test]
    fn chat_commands_tp_time_and_cloud_shadow_work() {
        let tmp = std::env::temp_dir().join("tessera_chat_test_world");
        let _ = std::fs::remove_dir_all(&tmp);
        let meta = WorldMeta::default();
        let mut sim = TesseraSim::new(tmp.clone(), meta, 2);
        let mut settings = GameSettings::default();
        let mut chat = ChatState::default();

        // Teleport straight into Layer 1 cloud deck (`y = 170`)
        execute_chat_line("/tp 0 170 0", &mut chat, &mut sim, &mut settings, 0.0);
        assert!((sim.player().pos.y - 170.0).abs() < 0.01);

        // Clamp against vertical world bounds `-512..512`
        execute_chat_line("/tp 0 9999 0", &mut chat, &mut sim, &mut settings, 0.0);
        assert!(sim.player().pos.y <= WORLD_MAX_Y as f32);
        execute_chat_line("/tp 0 -9999 0", &mut chat, &mut sim, &mut settings, 0.0);
        assert!(sim.player().pos.y >= WORLD_MIN_Y as f32);

        // Time preset & cloud shadow tuning
        assert!(execute_chat_line("/time sunset", &mut chat, &mut sim, &mut settings, 0.0));
        assert!(settings.sun_elevation < 15.0);
        assert!(execute_chat_line("/clouds 0.9", &mut chat, &mut sim, &mut settings, 0.0));
        assert!((settings.cloud_shadow_strength - 0.9).abs() < 0.001);

        // Audio volume & mute commands
        assert!(execute_chat_line("/volume 45 70", &mut chat, &mut sim, &mut settings, 0.0));
        assert!((settings.master_volume - 0.45).abs() < 0.001);
        assert!((settings.sfx_volume - 0.70).abs() < 0.001);
        assert!(!settings.audio_muted);
        assert!(execute_chat_line("/mute", &mut chat, &mut sim, &mut settings, 0.0));
        assert!(settings.audio_muted);
        assert!(execute_chat_line("/mute off", &mut chat, &mut sim, &mut settings, 0.0));
        assert!(!settings.audio_muted);

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
