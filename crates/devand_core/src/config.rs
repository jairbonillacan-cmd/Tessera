use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Language {
    En,
    Es,
}

impl Default for Language {
    fn default() -> Self {
        Self::En
    }
}

/// Frame rate ceiling mode. `Unlimited` runs completely uncapped (maximum FPS on GPU).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FpsLimit {
    Unlimited,
    Cap(u32),
}

impl Default for FpsLimit {
    fn default() -> Self {
        Self::Unlimited
    }
}

impl FpsLimit {
    pub const PRESETS: &'static [Self] = &[
        Self::Unlimited,
        Self::Cap(60),
        Self::Cap(120),
        Self::Cap(144),
        Self::Cap(240),
        Self::Cap(360),
    ];

    pub fn label(self) -> String {
        match self {
            Self::Unlimited => "Unlimited (Max FPS)".to_string(),
            Self::Cap(v) => format!("{v} FPS"),
        }
    }

    pub fn from_label(s: &str) -> Self {
        if s.starts_with("Unlimited") {
            Self::Unlimited
        } else {
            s.split_whitespace()
                .next()
                .and_then(|n| n.parse::<u32>().ok())
                .map(Self::Cap)
                .unwrap_or(Self::Unlimited)
        }
    }
}

/// Fully configurable key bindings stored as canonical winit KeyCode names (e.g. "KeyW", "Space").
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct KeyBindings {
    pub move_forward: String,
    pub move_backward: String,
    pub move_left: String,
    pub move_right: String,
    pub jump: String,
    pub sneak: String,
    pub sprint: String,
    pub toggle_fly: String,
    pub cycle_camera: String,
    pub toggle_debug_hud: String,
    pub toggle_hide_hud: String,
    pub toggle_fullscreen: String,
}

impl Default for KeyBindings {
    fn default() -> Self {
        Self {
            move_forward: "KeyW".to_string(),
            move_backward: "KeyS".to_string(),
            move_left: "KeyA".to_string(),
            move_right: "KeyD".to_string(),
            jump: "Space".to_string(),
            sneak: "ShiftLeft".to_string(),
            sprint: "ControlLeft".to_string(),
            toggle_fly: "KeyF".to_string(),
            cycle_camera: "KeyC".to_string(),
            toggle_debug_hud: "F3".to_string(),
            toggle_hide_hud: "F1".to_string(),
            toggle_fullscreen: "F11".to_string(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct GameSettings {
    pub player_name: String,
    pub language: Language,
    pub resolution: [u32; 2],
    pub fullscreen: bool,
    pub vsync: bool,
    pub fps_limit: FpsLimit,
    pub render_distance: u32,
    pub fov_degrees: f32,
    pub mouse_sensitivity: f32,
    pub head_bob: bool,
    pub show_debug_hud: bool,
    pub sun_elevation: f32,
    pub sun_azimuth: f32,
    pub day_cycle_enabled: bool,
    pub day_cycle_speed: f32,
    pub god_rays_strength: f32,
    pub cloud_shadow_strength: f32,
    pub bloom_strength: f32,
    pub keybindings: KeyBindings,
    pub last_world_id: Option<String>,
}

impl Default for GameSettings {
    fn default() -> Self {
        Self {
            player_name: "Explorer".to_string(),
            language: Language::En,
            resolution: [1600, 900],
            fullscreen: false,
            vsync: false, // Unlocked FPS by default; toggleable in Launcher, Options, and F3
            fps_limit: FpsLimit::Unlimited,
            render_distance: 8,
            fov_degrees: 78.0,
            mouse_sensitivity: 0.14,
            head_bob: true,
            show_debug_hud: false,
            sun_elevation: 18.5, // Rich golden-hour sunlight, long woodland shadows & dramatic shafts
            sun_azimuth: 232.0,  // Backlights the Hero Oak & White Birch grove from spawn for Image-2 god rays!
            day_cycle_enabled: false,
            day_cycle_speed: 1.0,
            god_rays_strength: 0.85,
            cloud_shadow_strength: 0.68,
            bloom_strength: 0.42,
            keybindings: KeyBindings::default(),
            last_world_id: None,
        }
    }
}

impl GameSettings {
    pub fn load_or_default(path: &Path) -> Self {
        match std::fs::read_to_string(path) {
            Ok(content) => ron::from_str::<Self>(&content).unwrap_or_default(),
            Err(_) => Self::default(),
        }
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let pretty = ron::ser::PrettyConfig::new()
            .depth_limit(4)
            .separate_tuple_members(true);
        let serialized = ron::ser::to_string_pretty(self, pretty)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e.to_string()))?;
        std::fs::write(path, serialized)
    }
}
