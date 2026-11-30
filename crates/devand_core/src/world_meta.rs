use crate::day_cycle::{normalize_phase, DEFAULT_WORLD_PHASE};
use crate::ENGINE_VERSION;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum WorldKind {
    FlatPlayground,
}

impl Default for WorldKind {
    fn default() -> Self {
        Self::FlatPlayground
    }
}

/// Play mode persisted per world (`Story` survival rules vs `Freeplay` creative sandbox).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum GameMode {
    Story,
    #[default]
    Freeplay,
}

impl GameMode {
    pub const ALL: &'static [Self] = &[Self::Story, Self::Freeplay];

    pub fn label(self) -> &'static str {
        match self {
            Self::Story => "Story",
            Self::Freeplay => "Freeplay",
        }
    }

    #[inline]
    pub fn is_story(self) -> bool {
        self == Self::Story
    }

    #[inline]
    pub fn is_freeplay(self) -> bool {
        self == Self::Freeplay
    }
}

fn default_health() -> f32 {
    20.0
}

fn default_air() -> f32 {
    10.0
}

fn default_world_time_phase() -> f64 {
    DEFAULT_WORLD_PHASE
}

pub const HOTBAR_SLOTS: usize = 9;
pub const BACKPACK_SLOTS: usize = 27;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct WorldMeta {
    pub id: String,
    pub name: String,
    pub seed: u64,
    pub kind: WorldKind,
    #[serde(default)]
    pub game_mode: GameMode,
    #[serde(default = "default_health")]
    pub player_health: f32,
    #[serde(default = "default_air")]
    pub player_air: f32,
    #[serde(default)]
    pub survival_counts: Vec<(String, u32)>,
    #[serde(default)]
    pub hotbar_slots: Vec<Option<(String, u32)>>,
    #[serde(default)]
    pub backpack_slots: Vec<Option<(String, u32)>>,
    #[serde(default)]
    pub inventory_initialized: bool,
    #[serde(default = "default_world_time_phase")]
    pub world_time_phase: f64,
    pub created_unix: u64,
    pub last_played_unix: u64,
    pub player_pos: [f32; 3],
    pub player_yaw: f32,
    pub player_pitch: f32,
    pub engine_version: String,
}

impl Default for WorldMeta {
    fn default() -> Self {
        let now = unix_now();
        Self {
            id: "flat-playground".to_string(),
            name: "Flat Playground".to_string(),
            seed: 20261127,
            kind: WorldKind::FlatPlayground,
            game_mode: GameMode::Freeplay,
            player_health: default_health(),
            player_air: default_air(),
            survival_counts: Vec::new(),
            hotbar_slots: Vec::new(),
            backpack_slots: Vec::new(),
            inventory_initialized: false,
            world_time_phase: default_world_time_phase(),
            created_unix: now,
            last_played_unix: now,
            player_pos: [0.5, 18.0, 10.5],
            player_yaw: -std::f32::consts::FRAC_PI_2,
            player_pitch: -0.12,
            engine_version: ENGINE_VERSION.to_string(),
        }
    }
}

pub fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn sanitize_world_id(name: &str) -> String {
    let mut id = String::with_capacity(name.len());
    let mut prev_dash = false;
    for ch in name.trim().chars() {
        if ch.is_ascii_alphanumeric() {
            id.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash && !id.is_empty() {
            id.push('-');
            prev_dash = true;
        }
    }
    let trimmed = id.trim_matches('-').to_string();
    if trimmed.is_empty() {
        format!("world-{}", unix_now())
    } else {
        trimmed
    }
}

pub fn world_dir(worlds_dir: &Path, id: &str) -> PathBuf {
    worlds_dir.join(id)
}

pub fn meta_path(worlds_dir: &Path, id: &str) -> PathBuf {
    world_dir(worlds_dir, id).join("world.ron")
}

pub fn list_worlds(worlds_dir: &Path) -> Vec<WorldMeta> {
    let mut worlds = Vec::new();
    let Ok(entries) = std::fs::read_dir(worlds_dir) else {
        return worlds;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let meta_file = path.join("world.ron");
        if let Ok(raw) = std::fs::read_to_string(&meta_file) {
            if let Ok(mut meta) = ron::from_str::<WorldMeta>(&raw) {
                meta.world_time_phase = normalize_phase(meta.world_time_phase);
                worlds.push(meta);
            }
        }
    }
    worlds.sort_by(|a, b| b.last_played_unix.cmp(&a.last_played_unix));
    worlds
}

pub fn ensure_default_world(worlds_dir: &Path) -> std::io::Result<WorldMeta> {
    std::fs::create_dir_all(worlds_dir)?;
    let existing = list_worlds(worlds_dir);
    if let Some(first) = existing.into_iter().next() {
        return Ok(first);
    }
    create_world(worlds_dir, "Flat Playground", 20261127)
}

pub fn create_world(worlds_dir: &Path, name: &str, seed: u64) -> std::io::Result<WorldMeta> {
    create_world_with_mode(worlds_dir, name, seed, GameMode::Freeplay)
}

pub fn create_world_with_mode(
    worlds_dir: &Path,
    name: &str,
    seed: u64,
    game_mode: GameMode,
) -> std::io::Result<WorldMeta> {
    std::fs::create_dir_all(worlds_dir)?;
    let base_id = sanitize_world_id(name);
    let mut id = base_id.clone();
    let mut suffix = 2u32;
    while world_dir(worlds_dir, &id).exists() {
        id = format!("{base_id}-{suffix}");
        suffix += 1;
    }

    let now = unix_now();
    let meta = WorldMeta {
        id: id.clone(),
        name: if name.trim().is_empty() {
            "New Flat World".to_string()
        } else {
            name.trim().to_string()
        },
        seed,
        kind: WorldKind::FlatPlayground,
        game_mode,
        player_health: default_health(),
        player_air: default_air(),
        survival_counts: Vec::new(),
        hotbar_slots: Vec::new(),
        backpack_slots: Vec::new(),
        inventory_initialized: false,
        world_time_phase: default_world_time_phase(),
        created_unix: now,
        last_played_unix: now,
        player_pos: [0.5, 18.0, 10.5],
        player_yaw: -std::f32::consts::FRAC_PI_2,
        player_pitch: -0.12,
        engine_version: ENGINE_VERSION.to_string(),
    };
    save_world_meta(worlds_dir, &meta)?;
    Ok(meta)
}

pub fn save_world_meta(worlds_dir: &Path, meta: &WorldMeta) -> std::io::Result<()> {
    let dir = world_dir(worlds_dir, &meta.id);
    std::fs::create_dir_all(&dir)?;
    let pretty = ron::ser::PrettyConfig::new().depth_limit(4);
    let serialized = ron::ser::to_string_pretty(meta, pretty)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e.to_string()))?;
    std::fs::write(dir.join("world.ron"), serialized)
}

pub fn reset_world_chunks(worlds_dir: &Path, id: &str) -> std::io::Result<()> {
    let chunks_dir = world_dir(worlds_dir, id).join("chunks");
    if chunks_dir.exists() {
        std::fs::remove_dir_all(&chunks_dir)?;
    }
    if let Ok(raw) = std::fs::read_to_string(meta_path(worlds_dir, id)) {
        if let Ok(mut meta) = ron::from_str::<WorldMeta>(&raw) {
            meta.player_pos = [0.5, 18.0, 10.5];
            meta.player_yaw = -std::f32::consts::FRAC_PI_2;
            meta.player_pitch = -0.12;
            meta.player_health = default_health();
            meta.player_air = default_air();
            meta.survival_counts.clear();
            meta.hotbar_slots.clear();
            meta.backpack_slots.clear();
            meta.inventory_initialized = false;
            meta.world_time_phase = default_world_time_phase();
            meta.last_played_unix = unix_now();
            save_world_meta(worlds_dir, &meta)?;
        }
    }
    Ok(())
}

pub fn delete_world(worlds_dir: &Path, id: &str) -> std::io::Result<()> {
    let dir = world_dir(worlds_dir, id);
    if dir.exists() {
        std::fs::remove_dir_all(dir)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn game_mode_ron_roundtrip_and_legacy_world_meta_compat() {
        assert_eq!(GameMode::ALL, &[GameMode::Story, GameMode::Freeplay]);
        assert_eq!(GameMode::Story.label(), "Story");
        assert_eq!(GameMode::Freeplay.label(), "Freeplay");
        assert!(GameMode::Story.is_story() && !GameMode::Story.is_freeplay());
        assert!(GameMode::Freeplay.is_freeplay() && !GameMode::Freeplay.is_story());
        assert_eq!(GameMode::default(), GameMode::Freeplay);

        // Legacy world.ron without game_mode / survival fields must load cleanly with defaults
        let legacy_ron = r#"(
            id: "legacy-valley",
            name: "Legacy Valley",
            seed: 12345,
            kind: FlatPlayground,
            created_unix: 1700000000,
            last_played_unix: 1700000100,
            player_pos: (1.0, 17.0, 2.0),
            player_yaw: 0.0,
            player_pitch: 0.0,
            engine_version: "0.8.0-alpha",
        )"#;
        let parsed: WorldMeta = ron::from_str(legacy_ron).expect("legacy world.ron should parse");
        assert_eq!(parsed.id, "legacy-valley");
        assert_eq!(parsed.game_mode, GameMode::Freeplay);
        assert!((parsed.player_health - 20.0).abs() < 1e-6);
        assert!((parsed.player_air - 10.0).abs() < 1e-6);
        assert!(parsed.survival_counts.is_empty());
        assert!((parsed.world_time_phase - DEFAULT_WORLD_PHASE).abs() < 1e-9);

        // Story mode WorldMeta roundtrip preserves health, air, survival_counts, and world_time_phase
        let mut story = WorldMeta::default();
        story.id = "story-realm".to_string();
        story.name = "Story Realm".to_string();
        story.game_mode = GameMode::Story;
        story.player_health = 14.5;
        story.player_air = 6.25;
        story.survival_counts = vec![("wood".to_string(), 12), ("stone".to_string(), 48)];
        story.world_time_phase = 0.655;

        let raw = ron::to_string(&story).expect("WorldMeta should serialize");
        let rt: WorldMeta = ron::from_str(&raw).expect("WorldMeta should deserialize");
        assert_eq!(rt.game_mode, GameMode::Story);
        assert!((rt.player_health - 14.5).abs() < 1e-6);
        assert!((rt.player_air - 6.25).abs() < 1e-6);
        assert_eq!(rt.survival_counts, story.survival_counts);
        assert!((rt.world_time_phase - 0.655).abs() < 1e-9);

        // create_world_with_mode persists Story mode and initial 07:30 world_time_phase to disk cleanly
        let tmp_dir = std::env::temp_dir().join(format!(
            "tessera_world_meta_test_{}_{}",
            std::process::id(),
            unix_now()
        ));
        let created = create_world_with_mode(&tmp_dir, "Survival Test", 77, GameMode::Story)
            .expect("create_world_with_mode should succeed");
        assert_eq!(created.game_mode, GameMode::Story);
        assert!((created.world_time_phase - DEFAULT_WORLD_PHASE).abs() < 1e-9);
        let listed = list_worlds(&tmp_dir);
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].game_mode, GameMode::Story);
        assert!((listed[0].world_time_phase - DEFAULT_WORLD_PHASE).abs() < 1e-9);
        let _ = std::fs::remove_dir_all(&tmp_dir);
    }
}
