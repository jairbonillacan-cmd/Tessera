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
    pub inventory: String,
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
            inventory: "KeyE".to_string(),
            cycle_camera: "KeyC".to_string(),
            toggle_debug_hud: "F3".to_string(),
            toggle_hide_hud: "F1".to_string(),
            toggle_fullscreen: "F11".to_string(),
        }
    }
}

pub const MIN_RENDER_DISTANCE: u32 = 2;
pub const MAX_RENDER_DISTANCE: u32 = 20;

/// High-level graphics quality preset selectable in Launcher & in-game Video settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum QualityPreset {
    Low,
    Medium,
    High,
    Ultra,
    Custom,
}

impl Default for QualityPreset {
    fn default() -> Self {
        Self::High
    }
}

impl QualityPreset {
    pub const ALL: &'static [Self] = &[
        Self::Low,
        Self::Medium,
        Self::High,
        Self::Ultra,
        Self::Custom,
    ];

    pub const SELECTABLE: &'static [Self] = &[Self::Low, Self::Medium, Self::High, Self::Ultra];

    pub fn label(self) -> &'static str {
        match self {
            Self::Low => "Low",
            Self::Medium => "Medium",
            Self::High => "High",
            Self::Ultra => "Ultra",
            Self::Custom => "Custom",
        }
    }
}

/// Shader visual-effect fidelity tier (`0 = Fast`, `1 = Standard`, `2 = Cinematic`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ShaderQuality {
    Fast,
    Standard,
    Cinematic,
}

impl Default for ShaderQuality {
    fn default() -> Self {
        Self::Cinematic
    }
}

impl ShaderQuality {
    pub const ALL: &'static [Self] = &[Self::Fast, Self::Standard, Self::Cinematic];

    pub fn label(self) -> &'static str {
        match self {
            Self::Fast => "Fast",
            Self::Standard => "Standard",
            Self::Cinematic => "Cinematic",
        }
    }

    #[inline]
    pub fn as_tier_u32(self) -> u32 {
        match self {
            Self::Fast => 0,
            Self::Standard => 1,
            Self::Cinematic => 2,
        }
    }
}

/// Cascaded shadow map fidelity tier (`0 = Off` .. `4 = Ultra`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ShadowQuality {
    Off,
    Low,
    Medium,
    High,
    Ultra,
}

impl Default for ShadowQuality {
    fn default() -> Self {
        Self::High
    }
}

impl ShadowQuality {
    pub const ALL: &'static [Self] = &[
        Self::Off,
        Self::Low,
        Self::Medium,
        Self::High,
        Self::Ultra,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Low => "Low",
            Self::Medium => "Medium",
            Self::High => "High",
            Self::Ultra => "Ultra",
        }
    }

    #[inline]
    pub fn as_tier_u32(self) -> u32 {
        match self {
            Self::Off => 0,
            Self::Low => 1,
            Self::Medium => 2,
            Self::High => 3,
            Self::Ultra => 4,
        }
    }
}

/// Volumetric cloud deck tier (`0 = Off`, `1 = Low`, `2 = Medium`, `3 = High`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CloudQuality {
    Off,
    Low,
    Medium,
    High,
}

impl Default for CloudQuality {
    fn default() -> Self {
        Self::High
    }
}

impl CloudQuality {
    pub const ALL: &'static [Self] = &[Self::Off, Self::Low, Self::Medium, Self::High];

    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Low => "Low",
            Self::Medium => "Medium",
            Self::High => "High",
        }
    }

    #[inline]
    pub fn as_tier_u32(self) -> u32 {
        match self {
            Self::Off => 0,
            Self::Low => 1,
            Self::Medium => 2,
            Self::High => 3,
        }
    }
}

fn default_master_volume() -> f32 {
    0.80
}

fn default_sfx_volume() -> f32 {
    0.85
}

fn default_audio_muted() -> bool {
    false
}

fn default_quality_preset() -> QualityPreset {
    QualityPreset::High
}

fn default_shader_quality() -> ShaderQuality {
    ShaderQuality::Cinematic
}

fn default_shadow_quality() -> ShadowQuality {
    ShadowQuality::High
}

fn default_cloud_quality() -> CloudQuality {
    CloudQuality::High
}

fn default_bloom_enabled() -> bool {
    true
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
    #[serde(default = "default_quality_preset")]
    pub quality_preset: QualityPreset,
    #[serde(default = "default_shader_quality")]
    pub shader_quality: ShaderQuality,
    #[serde(default = "default_shadow_quality")]
    pub shadow_quality: ShadowQuality,
    #[serde(default = "default_cloud_quality")]
    pub cloud_quality: CloudQuality,
    #[serde(default = "default_bloom_enabled")]
    pub bloom_enabled: bool,
    #[serde(default = "default_master_volume")]
    pub master_volume: f32,
    #[serde(default = "default_sfx_volume")]
    pub sfx_volume: f32,
    #[serde(default = "default_audio_muted")]
    pub audio_muted: bool,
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
            render_distance: 10,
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
            quality_preset: default_quality_preset(),
            shader_quality: default_shader_quality(),
            shadow_quality: default_shadow_quality(),
            cloud_quality: default_cloud_quality(),
            bloom_enabled: default_bloom_enabled(),
            master_volume: default_master_volume(),
            sfx_volume: default_sfx_volume(),
            audio_muted: default_audio_muted(),
            keybindings: KeyBindings::default(),
            last_world_id: None,
        }
    }
}

impl GameSettings {
    /// Applies a bundled graphics quality preset across shaders, shadows, clouds, bloom,
    /// god rays, cloud shadows, and render distance. `QualityPreset::Custom` leaves individual
    /// overrides untouched while tagging the preset as custom.
    pub fn apply_quality_preset(&mut self, preset: QualityPreset) {
        self.quality_preset = preset;
        match preset {
            QualityPreset::Low => {
                self.shader_quality = ShaderQuality::Fast;
                self.shadow_quality = ShadowQuality::Off;
                self.cloud_quality = CloudQuality::Low;
                self.bloom_enabled = false;
                self.bloom_strength = 0.0;
                self.god_rays_strength = 0.0;
                self.cloud_shadow_strength = 0.25;
                self.render_distance = 6;
            }
            QualityPreset::Medium => {
                self.shader_quality = ShaderQuality::Standard;
                self.shadow_quality = ShadowQuality::Medium;
                self.cloud_quality = CloudQuality::Medium;
                self.bloom_enabled = true;
                self.bloom_strength = 0.28;
                self.god_rays_strength = 0.45;
                self.cloud_shadow_strength = 0.50;
                self.render_distance = 8;
            }
            QualityPreset::High => {
                self.shader_quality = ShaderQuality::Cinematic;
                self.shadow_quality = ShadowQuality::High;
                self.cloud_quality = CloudQuality::High;
                self.bloom_enabled = true;
                self.bloom_strength = 0.42;
                self.god_rays_strength = 0.85;
                self.cloud_shadow_strength = 0.68;
                self.render_distance = 10;
            }
            QualityPreset::Ultra => {
                self.shader_quality = ShaderQuality::Cinematic;
                self.shadow_quality = ShadowQuality::Ultra;
                self.cloud_quality = CloudQuality::High;
                self.bloom_enabled = true;
                self.bloom_strength = 0.48;
                self.god_rays_strength = 1.05;
                self.cloud_shadow_strength = 0.78;
                self.render_distance = 14;
            }
            QualityPreset::Custom => {}
        }
    }

    /// Sets render distance clamped safely to `MIN_RENDER_DISTANCE..=MAX_RENDER_DISTANCE` (`2..=20`).
    pub fn set_render_distance(&mut self, chunks: u32) {
        self.render_distance = chunks.clamp(MIN_RENDER_DISTANCE, MAX_RENDER_DISTANCE);
    }

    pub fn load_or_default(path: &Path) -> Self {
        let mut settings = match std::fs::read_to_string(path) {
            Ok(content) => ron::from_str::<Self>(&content).unwrap_or_default(),
            Err(_) => Self::default(),
        };
        settings.render_distance = settings
            .render_distance
            .clamp(MIN_RENDER_DISTANCE, MAX_RENDER_DISTANCE);
        settings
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_settings_without_audio_or_quality_fields_use_defaults() {
        let legacy_ron = r#"(
            player_name: "LegacyTester",
            render_distance: 10,
            fov_degrees: 82.0,
        )"#;
        let parsed: GameSettings = ron::from_str(legacy_ron).expect("legacy RON should parse");
        assert_eq!(parsed.player_name, "LegacyTester");
        assert_eq!(parsed.render_distance, 10);
        assert!((parsed.master_volume - 0.80).abs() < 1e-6);
        assert!((parsed.sfx_volume - 0.85).abs() < 1e-6);
        assert!(!parsed.audio_muted);
        assert_eq!(parsed.quality_preset, QualityPreset::High);
        assert_eq!(parsed.shader_quality, ShaderQuality::Cinematic);
        assert_eq!(parsed.shadow_quality, ShadowQuality::High);
        assert_eq!(parsed.cloud_quality, CloudQuality::High);
        assert!(parsed.bloom_enabled);
    }

    #[test]
    fn quality_presets_apply_expected_tiers_and_render_distance_range() {
        let mut s = GameSettings::default();

        s.apply_quality_preset(QualityPreset::Low);
        assert_eq!(s.quality_preset, QualityPreset::Low);
        assert_eq!(s.shader_quality, ShaderQuality::Fast);
        assert_eq!(s.shader_quality.as_tier_u32(), 0);
        assert_eq!(s.shadow_quality, ShadowQuality::Off);
        assert_eq!(s.shadow_quality.as_tier_u32(), 0);
        assert_eq!(s.cloud_quality, CloudQuality::Low);
        assert_eq!(s.cloud_quality.as_tier_u32(), 1);
        assert!(!s.bloom_enabled);
        assert_eq!(s.bloom_strength, 0.0);
        assert_eq!(s.god_rays_strength, 0.0);
        assert!((s.cloud_shadow_strength - 0.25).abs() < 1e-6);
        assert_eq!(s.render_distance, 6);

        s.apply_quality_preset(QualityPreset::Medium);
        assert_eq!(s.shader_quality, ShaderQuality::Standard);
        assert_eq!(s.shadow_quality, ShadowQuality::Medium);
        assert_eq!(s.cloud_quality, CloudQuality::Medium);
        assert!(s.bloom_enabled);
        assert!((s.bloom_strength - 0.28).abs() < 1e-6);
        assert!((s.god_rays_strength - 0.45).abs() < 1e-6);
        assert!((s.cloud_shadow_strength - 0.50).abs() < 1e-6);
        assert_eq!(s.render_distance, 8);

        s.apply_quality_preset(QualityPreset::High);
        assert_eq!(s.shader_quality, ShaderQuality::Cinematic);
        assert_eq!(s.shadow_quality, ShadowQuality::High);
        assert_eq!(s.cloud_quality, CloudQuality::High);
        assert!(s.bloom_enabled);
        assert!((s.bloom_strength - 0.42).abs() < 1e-6);
        assert!((s.god_rays_strength - 0.85).abs() < 1e-6);
        assert!((s.cloud_shadow_strength - 0.68).abs() < 1e-6);
        assert_eq!(s.render_distance, 10);

        s.apply_quality_preset(QualityPreset::Ultra);
        assert_eq!(s.shader_quality, ShaderQuality::Cinematic);
        assert_eq!(s.shadow_quality, ShadowQuality::Ultra);
        assert_eq!(s.shadow_quality.as_tier_u32(), 4);
        assert_eq!(s.cloud_quality, CloudQuality::High);
        assert!(s.bloom_enabled);
        assert!((s.bloom_strength - 0.48).abs() < 1e-6);
        assert!((s.god_rays_strength - 1.05).abs() < 1e-6);
        assert!((s.cloud_shadow_strength - 0.78).abs() < 1e-6);
        assert_eq!(s.render_distance, 14);

        // Render distance supports up to 20 chunks cleanly and Custom preserves manual tweaks
        s.set_render_distance(20);
        s.apply_quality_preset(QualityPreset::Custom);
        assert_eq!(s.quality_preset, QualityPreset::Custom);
        assert_eq!(s.render_distance, 20);
        s.set_render_distance(99);
        assert_eq!(s.render_distance, MAX_RENDER_DISTANCE);
    }
}
