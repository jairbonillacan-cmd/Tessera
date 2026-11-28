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

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct WorldMeta {
    pub id: String,
    pub name: String,
    pub seed: u64,
    pub kind: WorldKind,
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
            if let Ok(meta) = ron::from_str::<WorldMeta>(&raw) {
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
