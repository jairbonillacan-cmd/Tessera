use crate::day_cycle::{
    clamp_cycle_speed, eval_sun_azimuth, eval_sun_elevation, DEFAULT_WORLD_PHASE,
};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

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

fn default_drop_item_key() -> String {
    "KeyQ".to_string()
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
    #[serde(default = "default_drop_item_key")]
    pub drop_item: String,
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
            drop_item: default_drop_item_key(),
        }
    }
}

pub const MIN_RENDER_DISTANCE: u32 = 2;
pub const MAX_RENDER_DISTANCE: u32 = 20;
pub const MIN_RENDER_SCALE: f32 = 0.45;
pub const MAX_RENDER_SCALE: f32 = 1.00;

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

fn default_music_volume() -> f32 {
    0.72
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

fn default_render_scale() -> f32 {
    if cfg!(target_os = "macos") {
        0.65
    } else {
        1.0
    }
}

fn default_show_backpack() -> bool {
    true
}

fn default_show_scarf() -> bool {
    true
}

fn default_skin_rgb() -> [u8; 3] {
    SkinTone::WarmFair.rgb()
}

fn default_hair_rgb() -> [u8; 3] {
    HairColor::Chestnut.rgb()
}

fn default_eye_rgb() -> [u8; 3] {
    EyeColor::BasaltTeal.rgb()
}

fn default_shirt_rgb() -> [u8; 3] {
    OutfitColor::PizarraSlate.rgb()
}

fn default_trim_rgb() -> [u8; 3] {
    [165, 217, 194]
}

fn default_pants_rgb() -> [u8; 3] {
    [30, 38, 44]
}

fn default_boots_rgb() -> [u8; 3] {
    [114, 76, 48]
}

fn default_scarf_rgb() -> [u8; 3] {
    ScarfColor::Patina.rgb()
}

/// Curated Tessera v2 Explorer skin presets selectable in Character Customization.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SkinPreset {
    TesseraExplorer,
    BasaltRanger,
    BirchBotanist,
    EmberForger,
    NightNomad,
    IronKnight,
    ArcaneMage,
    BlankCanvas,
    Custom,
}

impl Default for SkinPreset {
    fn default() -> Self {
        Self::TesseraExplorer
    }
}

impl SkinPreset {
    pub const ALL: &'static [Self] = &[
        Self::TesseraExplorer,
        Self::BasaltRanger,
        Self::BirchBotanist,
        Self::EmberForger,
        Self::NightNomad,
        Self::IronKnight,
        Self::ArcaneMage,
        Self::BlankCanvas,
        Self::Custom,
    ];

    pub const SELECTABLE: &'static [Self] = &[
        Self::TesseraExplorer,
        Self::BasaltRanger,
        Self::BirchBotanist,
        Self::EmberForger,
        Self::NightNomad,
        Self::IronKnight,
        Self::ArcaneMage,
        Self::BlankCanvas,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::TesseraExplorer => "Tessera Explorer",
            Self::BasaltRanger => "Basalt Ranger",
            Self::BirchBotanist => "Birch Botanist",
            Self::EmberForger => "Ember Forger",
            Self::NightNomad => "Night Nomad",
            Self::IronKnight => "Iron Knight",
            Self::ArcaneMage => "Arcane Mage",
            Self::BlankCanvas => "Blank Canvas",
            Self::Custom => "Custom",
        }
    }

    #[inline]
    pub fn rgb(self) -> [u8; 3] {
        match self {
            Self::TesseraExplorer => [140, 200, 174],
            Self::BasaltRanger => [42, 55, 56],
            Self::BirchBotanist => [78, 118, 82],
            Self::EmberForger => [224, 128, 78],
            Self::NightNomad => [58, 92, 134],
            Self::IronKnight => [156, 166, 178],
            Self::ArcaneMage => [118, 92, 172],
            Self::BlankCanvas => [220, 224, 222],
            Self::Custom => [234, 225, 206],
        }
    }

    /// Resolves a CLI preset slug (`--skin-preset`) case-insensitively.
    pub fn from_cli_slug(slug: &str) -> Option<Self> {
        let norm = slug.trim().to_ascii_lowercase().replace('_', "-");
        match norm.as_str() {
            "tessera-explorer" | "explorer" | "default" => Some(Self::TesseraExplorer),
            "basalt-ranger" | "ranger" => Some(Self::BasaltRanger),
            "birch-botanist" | "botanist" => Some(Self::BirchBotanist),
            "ember-forger" | "forger" | "hypixel" | "bearded-goggles" => Some(Self::EmberForger),
            "night-nomad" | "nomad" => Some(Self::NightNomad),
            "iron-knight" | "knight" => Some(Self::IronKnight),
            "arcane-mage" | "mage" => Some(Self::ArcaneMage),
            "blank-canvas" | "blank" => Some(Self::BlankCanvas),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SkinTone {
    Porcelain,
    WarmFair,
    GoldenTan,
    Olive,
    WarmBrown,
    DeepEspresso,
}

impl Default for SkinTone {
    fn default() -> Self {
        Self::WarmFair
    }
}

impl SkinTone {
    pub const ALL: &'static [Self] = &[
        Self::Porcelain,
        Self::WarmFair,
        Self::GoldenTan,
        Self::Olive,
        Self::WarmBrown,
        Self::DeepEspresso,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Porcelain => "Porcelain",
            Self::WarmFair => "Warm Fair",
            Self::GoldenTan => "Golden Tan",
            Self::Olive => "Olive",
            Self::WarmBrown => "Warm Brown",
            Self::DeepEspresso => "Deep Espresso",
        }
    }

    #[inline]
    pub fn rgb(self) -> [u8; 3] {
        match self {
            Self::Porcelain => [246, 224, 206],
            Self::WarmFair => [235, 198, 168],
            Self::GoldenTan => [212, 166, 126],
            Self::Olive => [188, 152, 114],
            Self::WarmBrown => [146, 98, 66],
            Self::DeepEspresso => [92, 60, 42],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum HairStyle {
    Windswept,
    ShortCrop,
    LongCloak,
    Braided,
    Hooded,
    Spiky,
    None,
}

impl Default for HairStyle {
    fn default() -> Self {
        Self::Windswept
    }
}

impl HairStyle {
    pub const ALL: &'static [Self] = &[
        Self::Windswept,
        Self::ShortCrop,
        Self::LongCloak,
        Self::Braided,
        Self::Hooded,
        Self::Spiky,
        Self::None,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Windswept => "Windswept",
            Self::ShortCrop => "Short Crop",
            Self::LongCloak => "Long Cloak",
            Self::Braided => "Braided",
            Self::Hooded => "Hooded",
            Self::Spiky => "Spiky",
            Self::None => "None",
        }
    }

    #[inline]
    pub fn rgb(self) -> [u8; 3] {
        match self {
            Self::Windswept => [146, 112, 86],
            Self::ShortCrop => [124, 96, 74],
            Self::LongCloak => [98, 86, 78],
            Self::Braided => [164, 134, 98],
            Self::Hooded => [56, 70, 72],
            Self::Spiky => [138, 92, 62],
            Self::None => [200, 186, 170],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum OutfitStyle {
    #[default]
    ExplorerTunic,
    RangerCloak,
    StripedJersey,
    PlateArmor,
    BotanistApron,
    MinimalSolid,
}

impl OutfitStyle {
    pub const ALL: &'static [Self] = &[
        Self::ExplorerTunic,
        Self::RangerCloak,
        Self::StripedJersey,
        Self::PlateArmor,
        Self::BotanistApron,
        Self::MinimalSolid,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::ExplorerTunic => "Explorer Tunic",
            Self::RangerCloak => "Ranger Cloak",
            Self::StripedJersey => "Striped Jersey",
            Self::PlateArmor => "Plate Armor",
            Self::BotanistApron => "Botanist Apron",
            Self::MinimalSolid => "Minimal Solid",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum EyeStyle {
    #[default]
    Classic,
    Wide,
    Determined,
    Visor,
}

impl EyeStyle {
    pub const ALL: &'static [Self] = &[Self::Classic, Self::Wide, Self::Determined, Self::Visor];

    pub fn label(self) -> &'static str {
        match self {
            Self::Classic => "Classic",
            Self::Wide => "Wide",
            Self::Determined => "Determined",
            Self::Visor => "Visor",
        }
    }
}

/// Sculpted 3D facial hair styles for the Hypixel/Hytale-inspired Explorer model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum FacialHairStyle {
    #[default]
    None,
    Stubble,
    Mustache,
    Handlebar,
    AdventurerBeard,
}

impl FacialHairStyle {
    pub const ALL: &'static [Self] = &[
        Self::None,
        Self::Stubble,
        Self::Mustache,
        Self::Handlebar,
        Self::AdventurerBeard,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::None => "None",
            Self::Stubble => "Stubble",
            Self::Mustache => "Mustache",
            Self::Handlebar => "Handlebar",
            Self::AdventurerBeard => "Adventurer Beard",
        }
    }

    pub fn label_es(self) -> &'static str {
        match self {
            Self::None => "Sin Barba",
            Self::Stubble => "Sombra",
            Self::Mustache => "Bigote",
            Self::Handlebar => "Bigote Curvo",
            Self::AdventurerBeard => "Barba Completa",
        }
    }
}

/// Sculpted 3D headgear / eyewear accessories worn on the Explorer's head.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum HeadgearStyle {
    #[default]
    None,
    ForeheadGoggles,
    Eyeglasses,
    BrassMonocle,
    GogglesAndMonocle,
    ExplorerBandana,
}

impl HeadgearStyle {
    pub const ALL: &'static [Self] = &[
        Self::None,
        Self::ForeheadGoggles,
        Self::Eyeglasses,
        Self::BrassMonocle,
        Self::GogglesAndMonocle,
        Self::ExplorerBandana,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::None => "None",
            Self::ForeheadGoggles => "Forehead Goggles",
            Self::Eyeglasses => "Eyeglasses",
            Self::BrassMonocle => "Brass Monocle",
            Self::GogglesAndMonocle => "Goggles & Monocle",
            Self::ExplorerBandana => "Explorer Bandana",
        }
    }

    pub fn label_es(self) -> &'static str {
        match self {
            Self::None => "Ninguno",
            Self::ForeheadGoggles => "Antiparras",
            Self::Eyeglasses => "Gafas",
            Self::BrassMonocle => "Monóculo",
            Self::GogglesAndMonocle => "Antiparras + Monóculo",
            Self::ExplorerBandana => "Pañoleta",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum HairColor {
    Chestnut,
    Obsidian,
    Copper,
    AshBlonde,
    BirchSilver,
    MossTeal,
}

impl Default for HairColor {
    fn default() -> Self {
        Self::Chestnut
    }
}

impl HairColor {
    pub const ALL: &'static [Self] = &[
        Self::Chestnut,
        Self::Obsidian,
        Self::Copper,
        Self::AshBlonde,
        Self::BirchSilver,
        Self::MossTeal,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Chestnut => "Chestnut",
            Self::Obsidian => "Obsidian",
            Self::Copper => "Copper",
            Self::AshBlonde => "Ash Blonde",
            Self::BirchSilver => "Birch Silver",
            Self::MossTeal => "Moss Teal",
        }
    }

    #[inline]
    pub fn rgb(self) -> [u8; 3] {
        match self {
            Self::Chestnut => [104, 66, 44],
            Self::Obsidian => [32, 34, 38],
            Self::Copper => [176, 88, 48],
            Self::AshBlonde => [206, 184, 134],
            Self::BirchSilver => [198, 206, 210],
            Self::MossTeal => [64, 118, 108],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum EyeColor {
    BasaltTeal,
    AmberGold,
    ForestGreen,
    DeepSlate,
    Cobalt,
    WarmHazel,
}

impl Default for EyeColor {
    fn default() -> Self {
        Self::BasaltTeal
    }
}

impl EyeColor {
    pub const ALL: &'static [Self] = &[
        Self::BasaltTeal,
        Self::AmberGold,
        Self::ForestGreen,
        Self::DeepSlate,
        Self::Cobalt,
        Self::WarmHazel,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::BasaltTeal => "Basalt Teal",
            Self::AmberGold => "Amber Gold",
            Self::ForestGreen => "Forest Green",
            Self::DeepSlate => "Deep Slate",
            Self::Cobalt => "Cobalt",
            Self::WarmHazel => "Warm Hazel",
        }
    }

    #[inline]
    pub fn rgb(self) -> [u8; 3] {
        match self {
            Self::BasaltTeal => [54, 132, 126],
            Self::AmberGold => [214, 148, 48],
            Self::ForestGreen => [72, 136, 78],
            Self::DeepSlate => [64, 78, 92],
            Self::Cobalt => [58, 112, 188],
            Self::WarmHazel => [142, 98, 56],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum OutfitColor {
    PizarraSlate,
    ForestMoss,
    BasaltNight,
    BronceLeather,
    HuesoLinen,
    BrasaRust,
}

impl Default for OutfitColor {
    fn default() -> Self {
        Self::PizarraSlate
    }
}

impl OutfitColor {
    pub const ALL: &'static [Self] = &[
        Self::PizarraSlate,
        Self::ForestMoss,
        Self::BasaltNight,
        Self::BronceLeather,
        Self::HuesoLinen,
        Self::BrasaRust,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::PizarraSlate => "Pizarra Slate",
            Self::ForestMoss => "Forest Moss",
            Self::BasaltNight => "Basalt Night",
            Self::BronceLeather => "Bronce Leather",
            Self::HuesoLinen => "Hueso Linen",
            Self::BrasaRust => "Brasa Rust",
        }
    }

    #[inline]
    pub fn rgb(self) -> [u8; 3] {
        match self {
            Self::PizarraSlate => [42, 55, 56],
            Self::ForestMoss => [62, 92, 66],
            Self::BasaltNight => [29, 38, 39],
            Self::BronceLeather => [156, 118, 82],
            Self::HuesoLinen => [218, 208, 188],
            Self::BrasaRust => [168, 82, 56],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ScarfColor {
    Patina,
    Bronce,
    Brasa,
    Hueso,
    Obsidian,
    None,
}

impl Default for ScarfColor {
    fn default() -> Self {
        Self::Patina
    }
}

impl ScarfColor {
    pub const ALL: &'static [Self] = &[
        Self::Patina,
        Self::Bronce,
        Self::Brasa,
        Self::Hueso,
        Self::Obsidian,
        Self::None,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Patina => "Patina",
            Self::Bronce => "Bronce",
            Self::Brasa => "Brasa",
            Self::Hueso => "Hueso",
            Self::Obsidian => "Obsidian",
            Self::None => "None",
        }
    }

    #[inline]
    pub fn rgb(self) -> [u8; 3] {
        match self {
            Self::Patina => [140, 200, 174],
            Self::Bronce => [186, 156, 119],
            Self::Brasa => [239, 150, 111],
            Self::Hueso => [241, 233, 214],
            Self::Obsidian => [34, 42, 44],
            Self::None => [0, 0, 0],
        }
    }

    #[inline]
    pub fn is_visible(self) -> bool {
        self != Self::None
    }
}

/// Complete player appearance configuration driving the procedural `64×64` skin texture,
/// free-form RGB color customization, outfit/eye/hair styles, and custom `.png` skin library.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PlayerSkinConfig {
    pub preset: SkinPreset,
    pub skin_tone: SkinTone,
    pub hair_style: HairStyle,
    pub hair_color: HairColor,
    pub eye_color: EyeColor,
    pub outfit_color: OutfitColor,
    pub scarf_color: ScarfColor,
    #[serde(default = "default_skin_rgb")]
    pub skin_rgb: [u8; 3],
    #[serde(default = "default_hair_rgb")]
    pub hair_rgb: [u8; 3],
    #[serde(default = "default_eye_rgb")]
    pub eye_rgb: [u8; 3],
    #[serde(default = "default_shirt_rgb")]
    pub shirt_rgb: [u8; 3],
    #[serde(default = "default_trim_rgb")]
    pub trim_rgb: [u8; 3],
    #[serde(default = "default_pants_rgb")]
    pub pants_rgb: [u8; 3],
    #[serde(default = "default_boots_rgb")]
    pub boots_rgb: [u8; 3],
    #[serde(default = "default_scarf_rgb")]
    pub scarf_rgb: [u8; 3],
    #[serde(default)]
    pub outfit_style: OutfitStyle,
    #[serde(default)]
    pub eye_style: EyeStyle,
    #[serde(default)]
    pub facial_hair: FacialHairStyle,
    #[serde(default)]
    pub headgear: HeadgearStyle,
    #[serde(default = "default_show_scarf")]
    pub show_scarf: bool,
    #[serde(default = "default_show_backpack")]
    pub show_backpack: bool,
    #[serde(default)]
    pub show_glasses: bool,
    #[serde(default)]
    pub slim_arms: bool,
    #[serde(default)]
    pub active_skin_name: String,
    #[serde(default)]
    pub custom_skin_path: String,
}

impl Default for PlayerSkinConfig {
    fn default() -> Self {
        Self {
            preset: SkinPreset::TesseraExplorer,
            skin_tone: SkinTone::WarmFair,
            hair_style: HairStyle::Windswept,
            hair_color: HairColor::Chestnut,
            eye_color: EyeColor::BasaltTeal,
            outfit_color: OutfitColor::PizarraSlate,
            scarf_color: ScarfColor::Patina,
            skin_rgb: default_skin_rgb(),
            hair_rgb: default_hair_rgb(),
            eye_rgb: default_eye_rgb(),
            shirt_rgb: default_shirt_rgb(),
            trim_rgb: default_trim_rgb(),
            pants_rgb: default_pants_rgb(),
            boots_rgb: default_boots_rgb(),
            scarf_rgb: default_scarf_rgb(),
            outfit_style: OutfitStyle::ExplorerTunic,
            eye_style: EyeStyle::Classic,
            facial_hair: FacialHairStyle::None,
            headgear: HeadgearStyle::None,
            show_scarf: default_show_scarf(),
            show_backpack: default_show_backpack(),
            show_glasses: false,
            slim_arms: false,
            active_skin_name: String::new(),
            custom_skin_path: String::new(),
        }
    }
}

impl PlayerSkinConfig {
    /// Directory where user-saved & imported `64×64` PNG skins are stored.
    #[inline]
    pub fn skins_dir() -> PathBuf {
        PathBuf::from("config/skins")
    }

    /// Applies a quick-palette skin tone while syncing `skin_rgb`.
    pub fn apply_skin_tone(&mut self, tone: SkinTone) {
        self.skin_tone = tone;
        self.skin_rgb = tone.rgb();
        self.preset = SkinPreset::Custom;
    }

    /// Applies a quick-palette hair color while syncing `hair_rgb`.
    pub fn apply_hair_color(&mut self, color: HairColor) {
        self.hair_color = color;
        self.hair_rgb = color.rgb();
        self.preset = SkinPreset::Custom;
    }

    /// Applies a quick-palette eye color while syncing `eye_rgb`.
    pub fn apply_eye_color(&mut self, color: EyeColor) {
        self.eye_color = color;
        self.eye_rgb = color.rgb();
        self.preset = SkinPreset::Custom;
    }

    /// Applies a quick-palette outfit color while syncing `shirt_rgb`.
    pub fn apply_outfit_color(&mut self, color: OutfitColor) {
        self.outfit_color = color;
        self.shirt_rgb = color.rgb();
        self.preset = SkinPreset::Custom;
    }

    /// Applies a quick-palette scarf color while syncing `scarf_rgb` and `show_scarf`.
    pub fn apply_scarf_color(&mut self, color: ScarfColor) {
        self.scarf_color = color;
        self.show_scarf = color.is_visible();
        if color.is_visible() {
            self.scarf_rgb = color.rgb();
        }
        self.preset = SkinPreset::Custom;
    }

    /// Applies one of the 8 curated skin templates (clearing any external PNG override so the
    /// template renders immediately). `SkinPreset::Custom` preserves manual fields untouched.
    pub fn apply_preset(&mut self, preset: SkinPreset) {
        self.preset = preset;
        match preset {
            SkinPreset::TesseraExplorer => {
                self.skin_tone = SkinTone::WarmFair;
                self.hair_style = HairStyle::Windswept;
                self.hair_color = HairColor::Chestnut;
                self.eye_color = EyeColor::BasaltTeal;
                self.outfit_color = OutfitColor::PizarraSlate;
                self.scarf_color = ScarfColor::Patina;
                self.skin_rgb = SkinTone::WarmFair.rgb();
                self.hair_rgb = HairColor::Chestnut.rgb();
                self.eye_rgb = EyeColor::BasaltTeal.rgb();
                self.shirt_rgb = OutfitColor::PizarraSlate.rgb();
                self.trim_rgb = default_trim_rgb();
                self.pants_rgb = default_pants_rgb();
                self.boots_rgb = default_boots_rgb();
                self.scarf_rgb = ScarfColor::Patina.rgb();
                self.outfit_style = OutfitStyle::ExplorerTunic;
                self.eye_style = EyeStyle::Classic;
                self.facial_hair = FacialHairStyle::None;
                self.headgear = HeadgearStyle::None;
                self.show_scarf = true;
                self.show_backpack = true;
                self.show_glasses = false;
                self.slim_arms = false;
                self.active_skin_name.clear();
                self.custom_skin_path.clear();
            }
            SkinPreset::BasaltRanger => {
                self.skin_tone = SkinTone::Olive;
                self.hair_style = HairStyle::Hooded;
                self.hair_color = HairColor::Obsidian;
                self.eye_color = EyeColor::DeepSlate;
                self.outfit_color = OutfitColor::BasaltNight;
                self.scarf_color = ScarfColor::Bronce;
                self.skin_rgb = SkinTone::Olive.rgb();
                self.hair_rgb = HairColor::Obsidian.rgb();
                self.eye_rgb = EyeColor::DeepSlate.rgb();
                self.shirt_rgb = OutfitColor::BasaltNight.rgb();
                self.trim_rgb = [186, 156, 119];
                self.pants_rgb = [24, 30, 32];
                self.boots_rgb = [78, 56, 42];
                self.scarf_rgb = ScarfColor::Bronce.rgb();
                self.outfit_style = OutfitStyle::RangerCloak;
                self.eye_style = EyeStyle::Determined;
                self.facial_hair = FacialHairStyle::Stubble;
                self.headgear = HeadgearStyle::ForeheadGoggles;
                self.show_scarf = true;
                self.show_backpack = true;
                self.show_glasses = false;
                self.slim_arms = false;
                self.active_skin_name.clear();
                self.custom_skin_path.clear();
            }
            SkinPreset::BirchBotanist => {
                self.skin_tone = SkinTone::GoldenTan;
                self.hair_style = HairStyle::Braided;
                self.hair_color = HairColor::BirchSilver;
                self.eye_color = EyeColor::ForestGreen;
                self.outfit_color = OutfitColor::ForestMoss;
                self.scarf_color = ScarfColor::Hueso;
                self.skin_rgb = SkinTone::GoldenTan.rgb();
                self.hair_rgb = HairColor::BirchSilver.rgb();
                self.eye_rgb = EyeColor::ForestGreen.rgb();
                self.shirt_rgb = OutfitColor::ForestMoss.rgb();
                self.trim_rgb = [228, 218, 194];
                self.pants_rgb = [58, 52, 44];
                self.boots_rgb = [104, 74, 48];
                self.scarf_rgb = ScarfColor::Hueso.rgb();
                self.outfit_style = OutfitStyle::BotanistApron;
                self.eye_style = EyeStyle::Wide;
                self.facial_hair = FacialHairStyle::None;
                self.headgear = HeadgearStyle::Eyeglasses;
                self.show_scarf = true;
                self.show_backpack = true;
                self.show_glasses = true;
                self.slim_arms = true;
                self.active_skin_name.clear();
                self.custom_skin_path.clear();
            }
            SkinPreset::EmberForger => {
                // Iconic Hytale-inspired Explorer: windswept chestnut/raven hair, brass forehead
                // goggles, cyan monocle, sculpted beard, emerald mantle & kneepads!
                self.skin_tone = SkinTone::WarmFair;
                self.hair_style = HairStyle::Windswept;
                self.hair_color = HairColor::Obsidian;
                self.eye_color = EyeColor::ForestGreen;
                self.outfit_color = OutfitColor::BronceLeather;
                self.scarf_color = ScarfColor::Patina;
                self.skin_rgb = SkinTone::WarmFair.rgb();
                self.hair_rgb = [34, 34, 40];
                self.eye_rgb = [76, 178, 86];
                self.shirt_rgb = [72, 46, 34];
                self.trim_rgb = [132, 168, 56];
                self.pants_rgb = [38, 32, 34];
                self.boots_rgb = [94, 76, 128];
                self.scarf_rgb = [132, 168, 52];
                self.outfit_style = OutfitStyle::ExplorerTunic;
                self.eye_style = EyeStyle::Determined;
                self.facial_hair = FacialHairStyle::AdventurerBeard;
                self.headgear = HeadgearStyle::GogglesAndMonocle;
                self.show_scarf = true;
                self.show_backpack = true;
                self.show_glasses = true;
                self.slim_arms = false;
                self.active_skin_name.clear();
                self.custom_skin_path.clear();
            }
            SkinPreset::NightNomad => {
                self.skin_tone = SkinTone::DeepEspresso;
                self.hair_style = HairStyle::LongCloak;
                self.hair_color = HairColor::MossTeal;
                self.eye_color = EyeColor::Cobalt;
                self.outfit_color = OutfitColor::HuesoLinen;
                self.scarf_color = ScarfColor::Obsidian;
                self.skin_rgb = SkinTone::DeepEspresso.rgb();
                self.hair_rgb = HairColor::MossTeal.rgb();
                self.eye_rgb = EyeColor::Cobalt.rgb();
                self.shirt_rgb = OutfitColor::HuesoLinen.rgb();
                self.trim_rgb = [94, 162, 152];
                self.pants_rgb = [26, 32, 42];
                self.boots_rgb = [44, 48, 58];
                self.scarf_rgb = ScarfColor::Obsidian.rgb();
                self.outfit_style = OutfitStyle::RangerCloak;
                self.eye_style = EyeStyle::Classic;
                self.facial_hair = FacialHairStyle::Mustache;
                self.headgear = HeadgearStyle::ExplorerBandana;
                self.show_scarf = true;
                self.show_backpack = false;
                self.show_glasses = false;
                self.slim_arms = true;
                self.active_skin_name.clear();
                self.custom_skin_path.clear();
            }
            SkinPreset::IronKnight => {
                self.skin_tone = SkinTone::Porcelain;
                self.hair_style = HairStyle::Spiky;
                self.hair_color = HairColor::BirchSilver;
                self.eye_color = EyeColor::Cobalt;
                self.outfit_color = OutfitColor::BasaltNight;
                self.scarf_color = ScarfColor::Brasa;
                self.skin_rgb = SkinTone::Porcelain.rgb();
                self.hair_rgb = HairColor::BirchSilver.rgb();
                self.eye_rgb = EyeColor::Cobalt.rgb();
                self.shirt_rgb = [142, 152, 164];
                self.trim_rgb = [216, 184, 116];
                self.pants_rgb = [88, 96, 108];
                self.boots_rgb = [72, 78, 88];
                self.scarf_rgb = [192, 68, 58];
                self.outfit_style = OutfitStyle::PlateArmor;
                self.eye_style = EyeStyle::Visor;
                self.facial_hair = FacialHairStyle::None;
                self.headgear = HeadgearStyle::None;
                self.show_scarf = true;
                self.show_backpack = false;
                self.show_glasses = false;
                self.slim_arms = false;
                self.active_skin_name.clear();
                self.custom_skin_path.clear();
            }
            SkinPreset::ArcaneMage => {
                self.skin_tone = SkinTone::WarmFair;
                self.hair_style = HairStyle::LongCloak;
                self.hair_color = HairColor::AshBlonde;
                self.eye_color = EyeColor::AmberGold;
                self.outfit_color = OutfitColor::BasaltNight;
                self.scarf_color = ScarfColor::Patina;
                self.skin_rgb = SkinTone::WarmFair.rgb();
                self.hair_rgb = HairColor::AshBlonde.rgb();
                self.eye_rgb = EyeColor::AmberGold.rgb();
                self.shirt_rgb = [66, 52, 108];
                self.trim_rgb = [228, 194, 112];
                self.pants_rgb = [42, 34, 68];
                self.boots_rgb = [76, 56, 88];
                self.scarf_rgb = [128, 214, 196];
                self.outfit_style = OutfitStyle::RangerCloak;
                self.eye_style = EyeStyle::Wide;
                self.facial_hair = FacialHairStyle::Handlebar;
                self.headgear = HeadgearStyle::BrassMonocle;
                self.show_scarf = true;
                self.show_backpack = false;
                self.show_glasses = true;
                self.slim_arms = true;
                self.active_skin_name.clear();
                self.custom_skin_path.clear();
            }
            SkinPreset::BlankCanvas => {
                self.skin_tone = SkinTone::WarmFair;
                self.hair_style = HairStyle::None;
                self.hair_color = HairColor::AshBlonde;
                self.eye_color = EyeColor::DeepSlate;
                self.outfit_color = OutfitColor::HuesoLinen;
                self.scarf_color = ScarfColor::None;
                self.skin_rgb = [232, 208, 186];
                self.hair_rgb = [212, 206, 196];
                self.eye_rgb = [72, 82, 92];
                self.shirt_rgb = [228, 230, 228];
                self.trim_rgb = [188, 194, 194];
                self.pants_rgb = [168, 174, 178];
                self.boots_rgb = [122, 126, 130];
                self.scarf_rgb = [200, 204, 204];
                self.outfit_style = OutfitStyle::MinimalSolid;
                self.eye_style = EyeStyle::Classic;
                self.facial_hair = FacialHairStyle::None;
                self.headgear = HeadgearStyle::None;
                self.show_scarf = false;
                self.show_backpack = false;
                self.show_glasses = false;
                self.slim_arms = false;
                self.active_skin_name.clear();
                self.custom_skin_path.clear();
            }
            SkinPreset::Custom => {}
        }
    }

    /// Generates a visually harmonious randomized skin from `seed` (`preset = Custom`,
    /// clears `custom_skin_path` so the newly generated skin previews immediately).
    pub fn randomize(&mut self, seed: u64) {
        struct SplitMix64(u64);
        impl SplitMix64 {
            fn next_u64(&mut self) -> u64 {
                self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
                let mut z = self.0;
                z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
                z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
                z ^ (z >> 31)
            }
            fn next_f32(&mut self) -> f32 {
                ((self.next_u64() >> 40) as f32) / ((1u32 << 24) as f32)
            }
        }
        let mut rng = SplitMix64(seed.wrapping_add(0x9E37_79B9_7F4A_7C15));

        let tone = SkinTone::ALL[(rng.next_u64() as usize) % SkinTone::ALL.len()];
        let hair_style = HairStyle::ALL[(rng.next_u64() as usize) % HairStyle::ALL.len()];
        let hair_color = HairColor::ALL[(rng.next_u64() as usize) % HairColor::ALL.len()];
        let eye_color = EyeColor::ALL[(rng.next_u64() as usize) % EyeColor::ALL.len()];
        let outfit_color = OutfitColor::ALL[(rng.next_u64() as usize) % OutfitColor::ALL.len()];
        let outfit_style = OutfitStyle::ALL[(rng.next_u64() as usize) % OutfitStyle::ALL.len()];
        let eye_style = EyeStyle::ALL[(rng.next_u64() as usize) % EyeStyle::ALL.len()];
        let scarf_choices = &ScarfColor::ALL[..ScarfColor::ALL.len() - 1];
        let scarf_color = scarf_choices[(rng.next_u64() as usize) % scarf_choices.len()];

        // Harmonious HSV base hue for outfit + coordinated accent trim & scarf
        let base_hue = rng.next_f32() * 360.0;
        let shirt_sat = 0.22 + rng.next_f32() * 0.42;
        let shirt_val = 0.28 + rng.next_f32() * 0.44;
        let accent_hue =
            (base_hue + if (rng.next_u64() & 1) == 0 { 150.0 } else { 35.0 }) % 360.0;
        let trim_rgb =
            hsv_to_rgb_u8(accent_hue, 0.36 + rng.next_f32() * 0.34, 0.68 + rng.next_f32() * 0.22);
        let scarf_rgb = hsv_to_rgb_u8(
            (accent_hue + 18.0) % 360.0,
            0.34 + rng.next_f32() * 0.36,
            0.55 + rng.next_f32() * 0.30,
        );
        let pants_rgb = hsv_to_rgb_u8(
            (base_hue + 15.0) % 360.0,
            0.14 + rng.next_f32() * 0.22,
            0.16 + rng.next_f32() * 0.18,
        );
        let boots_rgb = hsv_to_rgb_u8(
            22.0 + rng.next_f32() * 18.0,
            0.32 + rng.next_f32() * 0.28,
            0.26 + rng.next_f32() * 0.22,
        );
        let shirt_rgb = hsv_to_rgb_u8(base_hue, shirt_sat, shirt_val);

        // Allow either natural hair palette or playful dyed hue (~33% chance)
        let hair_rgb = if rng.next_u64() % 3 == 0 {
            hsv_to_rgb_u8(
                (base_hue + 210.0) % 360.0,
                0.35 + rng.next_f32() * 0.40,
                0.32 + rng.next_f32() * 0.48,
            )
        } else {
            hair_color.rgb()
        };

        let facial_hair =
            FacialHairStyle::ALL[(rng.next_u64() as usize) % FacialHairStyle::ALL.len()];
        let headgear = HeadgearStyle::ALL[(rng.next_u64() as usize) % HeadgearStyle::ALL.len()];
        let show_scarf = (rng.next_u64() % 4) != 0;
        self.preset = SkinPreset::Custom;
        self.skin_tone = tone;
        self.hair_style = hair_style;
        self.hair_color = hair_color;
        self.eye_color = eye_color;
        self.outfit_color = outfit_color;
        self.scarf_color = if show_scarf {
            scarf_color
        } else {
            ScarfColor::None
        };
        self.skin_rgb = tone.rgb();
        self.hair_rgb = hair_rgb;
        self.eye_rgb = eye_color.rgb();
        self.shirt_rgb = shirt_rgb;
        self.trim_rgb = trim_rgb;
        self.pants_rgb = pants_rgb;
        self.boots_rgb = boots_rgb;
        self.scarf_rgb = scarf_rgb;
        self.outfit_style = outfit_style;
        self.eye_style = eye_style;
        self.facial_hair = facial_hair;
        self.headgear = headgear;
        self.show_scarf = show_scarf;
        self.show_backpack = (rng.next_u64() % 3) != 0;
        self.show_glasses =
            matches!(headgear, HeadgearStyle::Eyeglasses | HeadgearStyle::GogglesAndMonocle)
                || (headgear == HeadgearStyle::None && (rng.next_u64() % 4) == 0);
        self.slim_arms = (rng.next_u64() & 1) == 0;
        self.active_skin_name.clear();
        self.custom_skin_path.clear();
    }
}

fn hsv_to_rgb_u8(h_deg: f32, s: f32, v: f32) -> [u8; 3] {
    let h = h_deg.rem_euclid(360.0) / 60.0;
    let c = v * s;
    let x = c * (1.0 - ((h % 2.0) - 1.0).abs());
    let m = v - c;
    let (r, g, b) = match h as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    [
        ((r + m).clamp(0.0, 1.0) * 255.0).round() as u8,
        ((g + m).clamp(0.0, 1.0) * 255.0).round() as u8,
        ((b + m).clamp(0.0, 1.0) * 255.0).round() as u8,
    ]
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
    #[serde(default = "default_render_scale")]
    pub render_scale: f32,
    #[serde(default = "default_master_volume")]
    pub master_volume: f32,
    #[serde(default = "default_music_volume")]
    pub music_volume: f32,
    #[serde(default = "default_sfx_volume")]
    pub sfx_volume: f32,
    #[serde(default = "default_audio_muted")]
    pub audio_muted: bool,
    #[serde(default)]
    pub player_skin: PlayerSkinConfig,
    #[serde(default)]
    pub preferred_game_mode: crate::world_meta::GameMode,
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
            sun_elevation: eval_sun_elevation(DEFAULT_WORLD_PHASE), // ~18.5° morning golden-hour sunlight (~07:30)
            sun_azimuth: eval_sun_azimuth(DEFAULT_WORLD_PHASE),     // 232.0° backlighting Hero Oak & White Birch grove
            day_cycle_enabled: true,
            day_cycle_speed: 1.0,
            god_rays_strength: 0.85,
            cloud_shadow_strength: 0.68,
            bloom_strength: 0.42,
            quality_preset: default_quality_preset(),
            shader_quality: default_shader_quality(),
            shadow_quality: default_shadow_quality(),
            cloud_quality: default_cloud_quality(),
            bloom_enabled: default_bloom_enabled(),
            render_scale: default_render_scale(),
            master_volume: default_master_volume(),
            music_volume: default_music_volume(),
            sfx_volume: default_sfx_volume(),
            audio_muted: default_audio_muted(),
            player_skin: PlayerSkinConfig::default(),
            preferred_game_mode: crate::world_meta::GameMode::default(),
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
                self.render_scale = if cfg!(target_os = "macos") { 0.55 } else { 0.75 };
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
                self.render_scale = if cfg!(target_os = "macos") { 0.65 } else { 0.90 };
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
                self.render_scale = if cfg!(target_os = "macos") { 0.75 } else { 1.0 };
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
                self.render_scale = 1.0;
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
        settings.render_scale = if settings.render_scale.is_finite() {
            settings.render_scale.clamp(MIN_RENDER_SCALE, MAX_RENDER_SCALE)
        } else {
            default_render_scale()
        };
        settings.master_volume = settings.master_volume.clamp(0.0, 1.5);
        settings.music_volume = settings.music_volume.clamp(0.0, 1.5);
        settings.sfx_volume = settings.sfx_volume.clamp(0.0, 1.5);
        settings.day_cycle_speed = clamp_cycle_speed(settings.day_cycle_speed);
        if !settings.sun_elevation.is_finite() {
            settings.sun_elevation = eval_sun_elevation(DEFAULT_WORLD_PHASE);
        }
        settings.sun_azimuth = if settings.sun_azimuth.is_finite() {
            settings.sun_azimuth.rem_euclid(360.0)
        } else {
            eval_sun_azimuth(DEFAULT_WORLD_PHASE)
        };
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
        assert!((parsed.music_volume - 0.72).abs() < 1e-6);
        assert!((parsed.sfx_volume - 0.85).abs() < 1e-6);
        assert!(!parsed.audio_muted);
        assert_eq!(parsed.quality_preset, QualityPreset::High);
        assert_eq!(parsed.shader_quality, ShaderQuality::Cinematic);
        assert_eq!(parsed.shadow_quality, ShadowQuality::High);
        assert_eq!(parsed.cloud_quality, CloudQuality::High);
        assert!(parsed.bloom_enabled);
        assert_eq!(parsed.player_skin, PlayerSkinConfig::default());
        assert_eq!(parsed.preferred_game_mode, crate::world_meta::GameMode::Freeplay);
        assert!(parsed.day_cycle_enabled);
        assert!((parsed.day_cycle_speed - 1.0).abs() < 1e-6);
        assert!((parsed.sun_elevation - 18.5).abs() < 0.15);
        assert!((parsed.sun_azimuth - 232.0).abs() < 0.15);
    }

    #[test]
    fn legacy_ron_without_music_volume_defaults_to_0_72() {
        let legacy_audio_ron = r#"(
            player_name: "SoundTester",
            master_volume: 0.90,
            sfx_volume: 0.65,
            audio_muted: false,
        )"#;
        let parsed: GameSettings =
            ron::from_str(legacy_audio_ron).expect("RON without music_volume should parse");
        assert!((parsed.master_volume - 0.90).abs() < 1e-6);
        assert!((parsed.sfx_volume - 0.65).abs() < 1e-6);
        assert!((parsed.music_volume - 0.72).abs() < 1e-6);
        assert!((GameSettings::default().music_volume - 0.72).abs() < 1e-6);
    }

    #[test]
    fn player_skin_presets_custom_path_and_legacy_ron_work_cleanly() {
        // Verify all 8 selectable templates yield 8 distinct configurations and valid swatches/labels
        assert_eq!(SkinPreset::SELECTABLE.len(), 8);
        assert_eq!(HairStyle::ALL.len(), 7);
        assert_eq!(OutfitStyle::ALL.len(), 6);
        assert_eq!(EyeStyle::ALL.len(), 4);
        assert_eq!(PlayerSkinConfig::skins_dir(), PathBuf::from("config/skins"));

        let mut seen = Vec::new();
        for &preset in SkinPreset::SELECTABLE {
            assert!(!preset.label().is_empty());
            let mut cfg = PlayerSkinConfig::default();
            cfg.custom_skin_path = "custom/ignored.png".to_string();
            cfg.active_skin_name = "old_skin".to_string();
            cfg.apply_preset(preset);
            assert_eq!(cfg.preset, preset);
            assert!(
                cfg.custom_skin_path.is_empty(),
                "Built-in preset {preset:?} should clear custom_skin_path"
            );
            assert!(
                cfg.active_skin_name.is_empty(),
                "Built-in preset {preset:?} should clear active_skin_name"
            );
            assert!(
                !seen.contains(&cfg),
                "Preset {preset:?} duplicated another preset's configuration"
            );
            seen.push(cfg);
        }
        assert_eq!(seen[0], PlayerSkinConfig::default());

        // Verify all enum variants have non-empty labels & valid rgb() calls
        for &v in SkinTone::ALL {
            assert!(!v.label().is_empty());
            let _ = v.rgb();
        }
        for &v in HairStyle::ALL {
            assert!(!v.label().is_empty());
            let _ = v.rgb();
        }
        for &v in OutfitStyle::ALL {
            assert!(!v.label().is_empty());
        }
        for &v in EyeStyle::ALL {
            assert!(!v.label().is_empty());
        }
        for &v in HairColor::ALL {
            assert!(!v.label().is_empty());
            let _ = v.rgb();
        }
        for &v in EyeColor::ALL {
            assert!(!v.label().is_empty());
            let _ = v.rgb();
        }
        for &v in OutfitColor::ALL {
            assert!(!v.label().is_empty());
            let _ = v.rgb();
        }
        for &v in ScarfColor::ALL {
            assert!(!v.label().is_empty());
            let _ = v.rgb();
        }
        for &v in FacialHairStyle::ALL {
            assert!(!v.label().is_empty());
            assert!(!v.label_es().is_empty());
        }
        for &v in HeadgearStyle::ALL {
            assert!(!v.label().is_empty());
            assert!(!v.label_es().is_empty());
        }
        assert_eq!(SkinPreset::from_cli_slug("ember-forger"), Some(SkinPreset::EmberForger));
        assert_eq!(SkinPreset::from_cli_slug("bearded-goggles"), Some(SkinPreset::EmberForger));
        assert_eq!(SkinPreset::from_cli_slug("tessera-explorer"), Some(SkinPreset::TesseraExplorer));
        assert!(!ScarfColor::None.is_visible());
        assert!(ScarfColor::Patina.is_visible());

        // Quick-palette sync helpers keep enum & RGB fields aligned
        let mut synced = PlayerSkinConfig::default();
        synced.apply_skin_tone(SkinTone::GoldenTan);
        assert_eq!(synced.skin_rgb, SkinTone::GoldenTan.rgb());
        synced.apply_hair_color(HairColor::Copper);
        assert_eq!(synced.hair_rgb, HairColor::Copper.rgb());
        synced.apply_eye_color(EyeColor::Cobalt);
        assert_eq!(synced.eye_rgb, EyeColor::Cobalt.rgb());
        synced.apply_outfit_color(OutfitColor::ForestMoss);
        assert_eq!(synced.shirt_rgb, OutfitColor::ForestMoss.rgb());
        synced.apply_scarf_color(ScarfColor::Brasa);
        assert_eq!(synced.scarf_rgb, ScarfColor::Brasa.rgb());
        assert!(synced.show_scarf);
        synced.apply_scarf_color(ScarfColor::None);
        assert!(!synced.show_scarf);
        assert_eq!(synced.preset, SkinPreset::Custom);

        // Arbitrary custom RGBs, creative toggles, active skin name, and external PNG survive RON roundtrip
        let mut custom = PlayerSkinConfig::default();
        custom.skin_rgb = [250, 210, 175];
        custom.hair_rgb = [148, 42, 196];
        custom.eye_rgb = [24, 224, 210];
        custom.shirt_rgb = [18, 92, 148];
        custom.trim_rgb = [244, 198, 64];
        custom.pants_rgb = [22, 26, 36];
        custom.boots_rgb = [94, 58, 34];
        custom.scarf_rgb = [232, 76, 98];
        custom.hair_style = HairStyle::Spiky;
        custom.outfit_style = OutfitStyle::StripedJersey;
        custom.eye_style = EyeStyle::Visor;
        custom.show_scarf = true;
        custom.show_backpack = false;
        custom.show_glasses = true;
        custom.slim_arms = true;
        custom.active_skin_name = "cyber_explorer".to_string();
        custom.custom_skin_path = "config/skins/cyber_explorer.png".to_string();
        custom.apply_preset(SkinPreset::Custom);
        assert_eq!(custom.preset, SkinPreset::Custom);
        assert_eq!(custom.custom_skin_path, "config/skins/cyber_explorer.png");

        let mut settings = GameSettings::default();
        settings.player_skin = custom.clone();
        let serialized = ron::to_string(&settings).expect("settings should serialize");
        let roundtrip: GameSettings = ron::from_str(&serialized).expect("settings should parse");
        assert_eq!(roundtrip.player_skin, custom);

        // Randomize produces deterministic, distinct harmonious custom skins and clears custom_skin_path
        let mut r1 = custom.clone();
        r1.randomize(42);
        assert_eq!(r1.preset, SkinPreset::Custom);
        assert!(r1.custom_skin_path.is_empty());
        let mut r1_again = PlayerSkinConfig::default();
        r1_again.randomize(42);
        assert_eq!(r1, r1_again);
        let mut r2 = PlayerSkinConfig::default();
        r2.randomize(999);
        assert_ne!(r1, r2);

        // Legacy v0.7.0 partial player_skin block missing new RGB/style fields fills defaults cleanly
        let partial_ron = r#"(
            player_skin: (
                skin_tone: GoldenTan,
            ),
        )"#;
        let partial: GameSettings = ron::from_str(partial_ron).expect("partial RON should parse");
        assert_eq!(partial.player_skin.skin_tone, SkinTone::GoldenTan);
        assert_eq!(partial.player_skin.preset, SkinPreset::TesseraExplorer);
        assert_eq!(partial.player_skin.scarf_color, ScarfColor::Patina);
        assert_eq!(partial.player_skin.skin_rgb, SkinTone::WarmFair.rgb());
        assert_eq!(partial.player_skin.trim_rgb, [165, 217, 194]);
        assert_eq!(partial.player_skin.pants_rgb, [30, 38, 44]);
        assert_eq!(partial.player_skin.boots_rgb, [114, 76, 48]);
        assert_eq!(partial.player_skin.outfit_style, OutfitStyle::ExplorerTunic);
        assert_eq!(partial.player_skin.eye_style, EyeStyle::Classic);
        assert!(partial.player_skin.show_scarf);
        assert!(partial.player_skin.show_backpack);
        assert!(!partial.player_skin.show_glasses);
        assert!(!partial.player_skin.slim_arms);
        assert!(partial.player_skin.active_skin_name.is_empty());
        assert!(partial.player_skin.custom_skin_path.is_empty());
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
