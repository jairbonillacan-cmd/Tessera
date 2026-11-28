use crate::flat_world::{
    build_woodland_grove, generate_flat_chunk, stamp_playground_structures, FLAT_SURFACE_Y,
    WORLD_MAX_CHUNK_Y, WORLD_MAX_Y, WORLD_MIN_CHUNK_Y, WORLD_MIN_Y,
};
use devand_core::world_meta::{save_world_meta, unix_now, world_dir, WorldMeta};
use devand_physics::{CameraMode, MoveInput, PlayerController};
use devand_voxel::{
    raycast_world, BlockId, ChunkMesh, RaycastHit, VoxelWorld, WoodlandPropMesh, CHUNK_SIZE,
};
use glam::{IVec3, Vec3};
use std::path::{Path, PathBuf};
use tracing::info;

/// Marker component for the local player entity in `hecs::World`.
#[derive(Debug, Clone, Copy)]
pub struct PlayerTag;

/// Authoritative 60 Hz simulation state cleanly separated from rendering & OS windowing.
/// Entities live in `hecs::World`; voxel terrain lives in data-oriented `VoxelWorld`.
pub struct TesseraSim {
    pub ecs: hecs::World,
    pub player_entity: hecs::Entity,
    pub voxel_world: VoxelWorld,
    pub prop_mesh: WoodlandPropMesh,
    pub props_dirty: bool,
    pub world_meta: WorldMeta,
    pub worlds_root: PathBuf,
    pub selected_slot: usize,
    pub aimed_hit: Option<RaycastHit>,
    pub render_distance: i32,
    pub playground_stamped: bool,
    pub unloaded_chunks: Vec<IVec3>,
}

impl TesseraSim {
    pub fn new(worlds_root: PathBuf, meta: WorldMeta, render_distance: u32) -> Self {
        let mut ecs = hecs::World::new();
        let spawn = Vec3::from_array(meta.player_pos);
        let controller = PlayerController::new(spawn, meta.player_yaw, meta.player_pitch);
        let player_entity = ecs.spawn((PlayerTag, controller));

        let prop_mesh = build_woodland_grove(meta.seed);
        let mut voxel_world = VoxelWorld::new();
        voxel_world.prop_colliders = prop_mesh.colliders.clone();
        voxel_world.tree_cells = prop_mesh.build_raycast_cell_map();

        let mut sim = Self {
            ecs,
            player_entity,
            voxel_world,
            prop_mesh,
            props_dirty: true,
            world_meta: meta,
            worlds_root,
            selected_slot: 0,
            aimed_hit: None,
            render_distance: render_distance.clamp(2, 20) as i32,
            playground_stamped: false,
            unloaded_chunks: Vec::new(),
        };
        sim.stream_chunks_around_player(64);
        sim
    }

    pub fn world_path(&self) -> PathBuf {
        world_dir(&self.worlds_root, &self.world_meta.id)
    }

    pub fn player(&self) -> hecs::Ref<'_, PlayerController> {
        self.ecs
            .get::<&PlayerController>(self.player_entity)
            .expect("Player entity missing PlayerController")
    }

    pub fn player_mut(&mut self) -> hecs::RefMut<'_, PlayerController> {
        self.ecs
            .get::<&mut PlayerController>(self.player_entity)
            .expect("Player entity missing PlayerController")
    }

    pub fn switch_world(&mut self, meta: WorldMeta) {
        let _ = self.save_world();
        self.voxel_world.clear();
        let spawn = Vec3::from_array(meta.player_pos);
        let yaw = meta.player_yaw;
        let pitch = meta.player_pitch;
        self.prop_mesh = build_woodland_grove(meta.seed);
        self.voxel_world.prop_colliders = self.prop_mesh.colliders.clone();
        self.voxel_world.tree_cells = self.prop_mesh.build_raycast_cell_map();
        self.props_dirty = true;
        self.world_meta = meta;
        self.playground_stamped = false;
        self.aimed_hit = None;
        {
            let mut p = self.player_mut();
            *p = PlayerController::new(spawn, yaw, pitch);
        }
        self.stream_chunks_around_player(64);
    }

    pub fn reset_current_world(&mut self) {
        let _ = devand_core::world_meta::reset_world_chunks(&self.worlds_root, &self.world_meta.id);
        self.voxel_world.clear();
        self.prop_mesh = build_woodland_grove(self.world_meta.seed);
        self.voxel_world.prop_colliders = self.prop_mesh.colliders.clone();
        self.voxel_world.tree_cells = self.prop_mesh.build_raycast_cell_map();
        self.props_dirty = true;
        self.playground_stamped = false;
        let spawn = Vec3::new(0.5, (FLAT_SURFACE_Y + 1) as f32, 10.5);
        let yaw = -std::f32::consts::FRAC_PI_2;
        let pitch = -0.12;
        self.world_meta.player_pos = spawn.to_array();
        self.world_meta.player_yaw = yaw;
        self.world_meta.player_pitch = pitch;
        {
            let mut p = self.player_mut();
            *p = PlayerController::new(spawn, yaw, pitch);
        }
        self.stream_chunks_around_player(64);
        let _ = self.save_world();
    }

    pub fn set_render_distance(&mut self, dist: u32) {
        self.render_distance = dist.clamp(2, 20) as i32;
    }

    /// Fixed 60 Hz simulation step.
    pub fn tick(&mut self, input: MoveInput, dt: f32, is_playing: bool) {
        if is_playing {
            let mut controller = self
                .ecs
                .get::<&mut PlayerController>(self.player_entity)
                .unwrap();
            controller.step(&self.voxel_world, input, dt);

            // Safety catch if player somehow falls below the -512 bedrock abyss
            if controller.pos.y < (WORLD_MIN_Y as f32 - 32.0) {
                controller.pos = Vec3::new(0.5, (FLAT_SURFACE_Y + 2) as f32, 10.5);
                controller.vel = Vec3::ZERO;
            }
        }

        // Update aimed block via exact 3D DDA raycast (handles both 1m voxels and 0.25m sub-voxels)
        let (eye, look_dir) = {
            let p = self.player();
            let eye = p.pos + Vec3::Y * (p.eye_height + p.step_visual_offset);
            (eye, p.look_direction())
        };
        self.aimed_hit = raycast_world(&self.voxel_world, eye, look_dir, 6.5);

        // Stream nearby chunks gradually without frame hitches
        self.stream_chunks_around_player(8);
    }

    pub fn break_aimed_block(&mut self) -> bool {
        let Some(hit) = self.aimed_hit else {
            return false;
        };
        if hit.is_tree {
            if self.prop_mesh.break_tree_cell(hit.block_pos) {
                self.voxel_world.prop_colliders = self.prop_mesh.colliders.clone();
                self.voxel_world.tree_cells = self.prop_mesh.build_raycast_cell_map();
                self.props_dirty = true;
                return true;
            }
            return false;
        }
        if hit.block_pos.y <= WORLD_MIN_Y {
            return false; // Keep -512 bedrock floor intact
        }
        self.voxel_world
            .set_block(hit.block_pos, BlockId::AIR, true)
    }

    pub fn place_block_at_aim(&mut self, block: BlockId) -> bool {
        let Some(hit) = self.aimed_hit else {
            return false;
        };
        if hit.normal == IVec3::ZERO {
            return false;
        }
        let target = hit.place_pos;
        if target.y < WORLD_MIN_Y || target.y >= WORLD_MAX_Y {
            return false;
        }

        // Prevent placing a solid full block overlapping the player's body AABB
        if !block.is_subvoxel() {
            let player_aabb = self.player().aabb();
            let bmin = target.as_vec3();
            let block_aabb = devand_physics::Aabb {
                min: bmin,
                max: bmin + Vec3::ONE,
            };
            if player_aabb.intersects(&block_aabb) {
                return false;
            }
        }

        self.voxel_world.set_block(target, block, true)
    }

    pub fn cycle_camera(&mut self) -> CameraMode {
        let mut p = self.player_mut();
        p.camera_mode = p.camera_mode.next();
        p.camera_mode
    }

    /// Streams chunks across the full `y = -512..+512` vertical world (`cy = -16..=15`):
    /// always keeps surface (`cy = 0`) + sub-surface (`cy = -1`) in horizontal view while streaming
    /// the player's local vertical band `(center_cy - 1 ..= center_cy + 1)` cleanly at any altitude!
    pub fn stream_chunks_around_player(&mut self, max_new: usize) {
        let player_pos = self.player().pos;
        let center_cx = (player_pos.x.floor() as i32).div_euclid(CHUNK_SIZE as i32);
        let center_cy = (player_pos.y.floor() as i32)
            .div_euclid(CHUNK_SIZE as i32)
            .clamp(WORLD_MIN_CHUNK_Y, WORLD_MAX_CHUNK_Y);
        let center_cz = (player_pos.z.floor() as i32).div_euclid(CHUNK_SIZE as i32);
        let r = self.render_distance;
        let wpath = self.world_path();

        let mut needed: Vec<IVec3> = Vec::new();
        for dz in -r..=r {
            for dx in -r..=r {
                if dx * dx + dz * dz > r * r + 1 {
                    continue;
                }
                let local_r = dx.abs().max(dz.abs());
                // Always keep surface (cy=0) & sub-surface (cy=-1) visible even when soaring above clouds
                for cy in [-1, 0, 1] {
                    if cy == 1 && local_r > 3 {
                        continue;
                    }
                    let coord = IVec3::new(center_cx + dx, cy, center_cz + dz);
                    if !self.voxel_world.has_chunk(coord) {
                        needed.push(coord);
                    }
                }
                // Stream local vertical neighborhood around player when digging deep (-512) or flying high (+512)
                if local_r <= 3 {
                    let y_lo = (center_cy - 1).max(WORLD_MIN_CHUNK_Y);
                    let y_hi = (center_cy + 1).min(WORLD_MAX_CHUNK_Y);
                    for cy in y_lo..=y_hi {
                        if cy >= -1 && cy <= 1 {
                            continue;
                        }
                        let coord = IVec3::new(center_cx + dx, cy, center_cz + dz);
                        if !self.voxel_world.has_chunk(coord) {
                            needed.push(coord);
                        }
                    }
                }
            }
        }

        // Sort closest-first, prioritizing the sunlit surface layer (`cy = 0`) so terrain stays
        // immediately visible beneath you even when flying high above the cloud decks!
        needed.sort_by_key(|c| {
            let dx = c.x - center_cx;
            let dy = c.y - center_cy;
            let dz = c.z - center_cz;
            let horiz = dx * dx + dz * dz;
            if c.y == 0 {
                horiz
            } else {
                horiz + dy * dy + 6
            }
        });

        let mut loaded_any_saved = false;
        for coord in needed.into_iter().take(max_new) {
            if let Ok(true) = self.voxel_world.try_load_chunk(&wpath, coord) {
                loaded_any_saved = true;
            } else {
                let chunk = generate_flat_chunk(coord);
                self.voxel_world.insert_chunk(chunk);
            }
        }

        // Stamp playground structures cleanly if origin chunks exist and weren't loaded from prior disk edits
        if !self.playground_stamped
            && self.voxel_world.has_chunk(IVec3::new(0, 0, 0))
            && self.voxel_world.has_chunk(IVec3::new(-1, 0, 0))
            && self.voxel_world.has_chunk(IVec3::new(0, 0, -1))
            && self.voxel_world.has_chunk(IVec3::new(-1, 0, -1))
        {
            let chunks_dir = wpath.join("chunks");
            let has_saved_chunks = loaded_any_saved
                || chunks_dir
                    .read_dir()
                    .map(|mut d| d.next().is_some())
                    .unwrap_or(false);
            if !has_saved_chunks {
                stamp_playground_structures(&mut self.voxel_world);
                info!("Stamped Milestone 1 flat playground structures around spawn");
            }
            self.playground_stamped = true;
        }

        // Unload chunks safely outside (render_distance + 2) to bound RAM/VRAM during long exploration
        let unloaded = self
            .voxel_world
            .unload_far_chunks(&wpath, center_cx, center_cz, r + 2);
        if !unloaded.is_empty() {
            self.unloaded_chunks.extend(unloaded);
        }
    }

    pub fn take_unloaded_chunks(&mut self) -> Vec<IVec3> {
        std::mem::take(&mut self.unloaded_chunks)
    }

    pub fn build_dirty_meshes(&mut self, max_per_frame: usize) -> Vec<ChunkMesh> {
        let p = self.player().pos;
        let focus = IVec3::new(
            (p.x.floor() as i32).div_euclid(CHUNK_SIZE as i32),
            (p.y.floor() as i32).div_euclid(CHUNK_SIZE as i32),
            (p.z.floor() as i32).div_euclid(CHUNK_SIZE as i32),
        );
        self.voxel_world.rebuild_dirty_meshes(focus, max_per_frame)
    }

    pub fn save_world(&mut self) -> std::io::Result<usize> {
        let (pos, yaw, pitch) = {
            let p = self.player();
            (p.pos.to_array(), p.yaw, p.pitch)
        };
        self.world_meta.player_pos = pos;
        self.world_meta.player_yaw = yaw;
        self.world_meta.player_pitch = pitch;
        self.world_meta.last_played_unix = unix_now();

        save_world_meta(&self.worlds_root, &self.world_meta)?;
        let wpath = self.world_path();
        let count = self.voxel_world.save_modified_chunks(&wpath)?;
        if count > 0 {
            info!(world = %self.world_meta.id, chunks_saved = count, "Saved modified chunks with Zstd");
        }
        Ok(count)
    }

    pub fn list_available_worlds(&self) -> Vec<WorldMeta> {
        devand_core::world_meta::list_worlds(&self.worlds_root)
    }

    pub fn worlds_dir(&self) -> &Path {
        &self.worlds_root
    }
}
