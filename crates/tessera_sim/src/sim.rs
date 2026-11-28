use crate::flat_world::{
    build_woodland_grove, generate_flat_chunk, stamp_composite_showcase,
    stamp_playground_structures, FLAT_SURFACE_Y, WORLD_MAX_CHUNK_Y, WORLD_MAX_Y,
    WORLD_MIN_CHUNK_Y, WORLD_MIN_Y,
};
use devand_core::world_meta::{save_world_meta, unix_now, world_dir, WorldMeta};
use devand_physics::{CameraMode, MoveInput, PlayerController};
use devand_voxel::{
    micro_cell_aabb, raycast_world, storage::load_chunk_zstd, BlockId, Chunk, ChunkMesh, FloraKind,
    RaycastHit, VoxelWorld, WoodlandPropMesh, CHUNK_SIZE,
};
use glam::{IVec3, Vec3};
use rayon::prelude::*;
use std::path::{Path, PathBuf};
use tracing::info;

/// Marker component for the local player entity in `hecs::World`.
#[derive(Debug, Clone, Copy)]
pub struct PlayerTag;

/// Pure data-only simulation sound events consumed by the audio engine (`devand_audio`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SimSoundEvent {
    BlockBreak {
        pos: Vec3,
        block: BlockId,
        is_micro: bool,
    },
    BlockPlace {
        pos: Vec3,
        block: BlockId,
        is_micro: bool,
    },
    FloraBreak {
        pos: Vec3,
        block: BlockId,
    },
    Footstep {
        pos: Vec3,
        block: BlockId,
        sprinting: bool,
    },
    Jump {
        pos: Vec3,
    },
    Land {
        pos: Vec3,
        block: BlockId,
        impact_speed: f32,
    },
    WaterSplash {
        pos: Vec3,
        intensity: f32,
    },
    SwimStroke {
        pos: Vec3,
    },
}

/// Pure data-only tactile 3D block-break chip burst event consumed by `devand_render`.
/// Carries both the broken block's exact PBR `tile_idx` texture layer and real-world `sky_light` (`0.0..=1.0`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BreakChipEvent {
    pub pos: Vec3,
    /// Normalized 0.0..=1.0 RGB fallback color derived from `block.def().hud_rgb`.
    pub color_rgb: [f32; 3],
    pub is_micro: bool,
    /// Texture2DArray layer index (`block.def().tile_side as u32`) for textured break particles.
    pub tile_idx: u32,
    /// Real-world skylight (`0.0..=1.0`) sampled at `pos` (`0.0` in sealed caves, `1.0` outdoors).
    pub sky_light: f32,
}

#[inline]
fn block_chip_rgb(block: BlockId) -> [f32; 3] {
    let [r, g, b] = block.def().hud_rgb;
    [r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0]
}

/// Authoritative 60 Hz simulation state cleanly separated from rendering, audio & OS windowing.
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

    sound_events: Vec<SimSoundEvent>,
    break_chip_events: Vec<BreakChipEvent>,
    footstep_dist_acc: f32,
    swim_dist_acc: f32,
}

impl TesseraSim {
    pub fn new(worlds_root: PathBuf, meta: WorldMeta, render_distance: u32) -> Self {
        let mut ecs = hecs::World::new();
        let spawn = Vec3::from_array(meta.player_pos);
        let controller = PlayerController::new(spawn, meta.player_yaw, meta.player_pitch);
        let player_entity = ecs.spawn((PlayerTag, controller));

        let prop_mesh = build_woodland_grove(meta.seed);
        let mut voxel_world = VoxelWorld::new();
        voxel_world.sync_from_prop_mesh(&prop_mesh);
        let wpath = world_dir(&worlds_root, &meta.id);
        let _ = voxel_world.load_micro_voxels(&wpath);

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
            sound_events: Vec::with_capacity(32),
            break_chip_events: Vec::with_capacity(16),
            footstep_dist_acc: 0.0,
            swim_dist_acc: 0.0,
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

    /// Samples exact real-world sky visibility (`0.0..=1.0`) at the player's eye position:
    /// `0.0` in sealed underground caves (e.g. `Y = -287`), `1.0` outdoors, smooth falloff at cave entrances.
    pub fn player_sky_light(&self) -> f32 {
        let p = self.player();
        let eye = p.pos + Vec3::Y * (p.eye_height + p.step_visual_offset);
        self.voxel_world.sample_sky_light_at(eye)
    }

    /// Drains all simulation audio events queued since the previous frame.
    pub fn drain_sound_events(&mut self) -> Vec<SimSoundEvent> {
        std::mem::take(&mut self.sound_events)
    }

    /// Drains all textured & real-world-lit 3D block-break chip burst events queued since the previous frame.
    pub fn drain_break_chips(&mut self) -> Vec<BreakChipEvent> {
        std::mem::take(&mut self.break_chip_events)
    }

    pub fn switch_world(&mut self, meta: WorldMeta) {
        let _ = self.save_world();
        self.voxel_world.clear();
        let spawn = Vec3::from_array(meta.player_pos);
        let yaw = meta.player_yaw;
        let pitch = meta.player_pitch;
        self.prop_mesh = build_woodland_grove(meta.seed);
        self.voxel_world.sync_from_prop_mesh(&self.prop_mesh);
        let wpath = world_dir(&self.worlds_root, &meta.id);
        let _ = self.voxel_world.load_micro_voxels(&wpath);
        self.props_dirty = true;
        self.world_meta = meta;
        self.playground_stamped = false;
        self.aimed_hit = None;
        self.sound_events.clear();
        self.break_chip_events.clear();
        self.footstep_dist_acc = 0.0;
        self.swim_dist_acc = 0.0;
        {
            let mut p = self.player_mut();
            *p = PlayerController::new(spawn, yaw, pitch);
        }
        self.stream_chunks_around_player(64);
    }

    pub fn reset_current_world(&mut self) {
        let _ = devand_core::world_meta::reset_world_chunks(&self.worlds_root, &self.world_meta.id);
        let micro_file = self.world_path().join("micro_voxels.tzst");
        if micro_file.exists() {
            let _ = std::fs::remove_file(&micro_file);
        }
        self.voxel_world.clear();
        self.prop_mesh = build_woodland_grove(self.world_meta.seed);
        self.voxel_world.sync_from_prop_mesh(&self.prop_mesh);
        self.props_dirty = true;
        self.playground_stamped = false;
        self.sound_events.clear();
        self.break_chip_events.clear();
        self.footstep_dist_acc = 0.0;
        self.swim_dist_acc = 0.0;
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

    /// Samples the solid block directly beneath the player's feet (`feet - 0.15m`) for footsteps & landings.
    fn sample_block_under_feet(&self, feet_pos: Vec3) -> BlockId {
        let probe = (feet_pos - Vec3::Y * 0.15).floor().as_ivec3();
        let b = self.voxel_world.get_block(probe);
        if !b.is_air() {
            return b;
        }
        if let Some(micro) = self.voxel_world.get_micro_block(probe) {
            if let Some((_, first)) = micro.iter_filled().next() {
                return first;
            }
        }
        let deeper = (feet_pos - Vec3::Y * 0.30).floor().as_ivec3();
        let bd = self.voxel_world.get_block(deeper);
        if !bd.is_air() {
            bd
        } else {
            BlockId::STONE
        }
    }

    /// Alias for the fixed 60 Hz simulation step (`tick`).
    #[inline]
    pub fn step_fixed(&mut self, input: MoveInput, dt: f32, is_playing: bool) {
        self.tick(input, dt, is_playing);
    }

    /// Fixed 60 Hz simulation step + movement audio event detection (footsteps, jump, land, water splash, swim strokes).
    pub fn tick(&mut self, input: MoveInput, dt: f32, is_playing: bool) {
        if is_playing {
            let (
                prev_pos,
                was_on_ground,
                was_in_water,
                prev_vel_y,
                was_flying,
                pos,
                on_ground,
                in_water,
                eyes_underwater,
                vel,
                flying,
                sprinting,
                sneaking,
            ) = {
                let mut controller = self
                    .ecs
                    .get::<&mut PlayerController>(self.player_entity)
                    .unwrap();
                let prev_pos = controller.pos;
                let was_on_ground = controller.on_ground;
                let was_in_water = controller.in_water;
                let prev_vel_y = controller.vel.y;
                let was_flying = controller.flying;

                controller.step(&self.voxel_world, input, dt);

                // Safety catch if player somehow falls below the -512 bedrock abyss
                if controller.pos.y < (WORLD_MIN_Y as f32 - 32.0) {
                    controller.pos = Vec3::new(0.5, (FLAT_SURFACE_Y + 2) as f32, 10.5);
                    controller.vel = Vec3::ZERO;
                }

                (
                    prev_pos,
                    was_on_ground,
                    was_in_water,
                    prev_vel_y,
                    was_flying,
                    controller.pos,
                    controller.on_ground,
                    controller.in_water,
                    controller.eyes_underwater,
                    controller.vel,
                    controller.flying,
                    controller.sprinting,
                    controller.sneaking,
                )
            };

            if !was_in_water && in_water {
                let intensity = (prev_vel_y.abs() / 10.0).clamp(0.25, 1.0);
                self.sound_events
                    .push(SimSoundEvent::WaterSplash { pos, intensity });
                self.swim_dist_acc = 0.0;
            } else if was_in_water && !in_water && vel.y > 1.5 {
                self.sound_events.push(SimSoundEvent::WaterSplash {
                    pos,
                    intensity: 0.40,
                });
            }

            if !flying && !was_flying && was_on_ground && !on_ground && vel.y > 2.0 {
                self.sound_events.push(SimSoundEvent::Jump { pos });
                self.footstep_dist_acc = 0.0;
            }

            if !flying && !was_on_ground && on_ground && prev_vel_y < -2.2 {
                let block = if in_water {
                    BlockId::WATER
                } else {
                    self.sample_block_under_feet(pos)
                };
                self.sound_events.push(SimSoundEvent::Land {
                    pos,
                    block,
                    impact_speed: prev_vel_y.abs(),
                });
                self.footstep_dist_acc = 0.0;
            }

            if !flying && on_ground && (!in_water || !eyes_underwater) {
                let horiz_step = Vec3::new(pos.x - prev_pos.x, 0.0, pos.z - prev_pos.z).length();
                if horiz_step > 1e-4 && horiz_step < 2.0 {
                    self.footstep_dist_acc += horiz_step;
                    let step_stride = if sprinting {
                        2.55
                    } else if sneaking {
                        1.85
                    } else {
                        2.15
                    };
                    while self.footstep_dist_acc >= step_stride {
                        self.footstep_dist_acc -= step_stride;
                        let block = if in_water {
                            BlockId::WATER
                        } else {
                            self.sample_block_under_feet(pos)
                        };
                        self.sound_events.push(SimSoundEvent::Footstep {
                            pos,
                            block,
                            sprinting,
                        });
                    }
                }
            } else if !in_water {
                self.footstep_dist_acc = 0.0;
            }

            if !flying && in_water && (!on_ground || eyes_underwater) {
                let swim_step = (pos - prev_pos).length();
                if swim_step > 1e-4 && swim_step < 2.0 {
                    self.swim_dist_acc += swim_step;
                    while self.swim_dist_acc >= 2.4 {
                        self.swim_dist_acc -= 2.4;
                        self.sound_events.push(SimSoundEvent::SwimStroke { pos });
                    }
                }
            } else {
                self.swim_dist_acc = 0.0;
            }
        }

        // Update aimed target via 3D DDA raycast (1m blocks, sculpted composites, 0.25m trees, and ground flora)
        let (eye, look_dir) = {
            let p = self.player();
            let eye = p.pos + Vec3::Y * (p.eye_height + p.step_visual_offset);
            (eye, p.look_direction())
        };
        self.aimed_hit = raycast_world(&self.voxel_world, eye, look_dir, 6.5);

        // Stream nearby chunks gradually without frame hitches
        self.stream_chunks_around_player(8);
    }

    #[inline]
    fn push_break_chip(&mut self, pos: Vec3, block: BlockId, is_micro: bool) {
        let sky_light = self.voxel_world.sample_sky_light_at(pos);
        self.break_chip_events.push(BreakChipEvent {
            pos,
            color_rgb: block_chip_rgb(block),
            is_micro,
            tile_idx: block.def().tile_side as u32,
            sky_light,
        });
    }

    /// Instantly breaks the aimed target: ground flora plant, tree cell (O(1) bucket update!),
    /// legacy micro-voxel, or whole 1m / sculpted composite block — emitting sound + textured lit chip events.
    pub fn break_aimed_block(&mut self) -> bool {
        let Some(hit) = self.aimed_hit else {
            return false;
        };

        // 1. Instant zero-lag breaking of ground flora (grass tufts, ferns, bluebells, red mushrooms)
        if let Some(flora_id) = hit.flora_id {
            if let Some(removed) = self.prop_mesh.break_flora(flora_id) {
                self.voxel_world
                    .remove_flora_entry(removed.id, removed.aabb_min, removed.aabb_max);
                self.props_dirty = true;
                let center = (removed.aabb_min + removed.aabb_max) * 0.5;
                let block = removed.block_id();
                self.sound_events
                    .push(SimSoundEvent::FloraBreak { pos: center, block });
                self.push_break_chip(center, block, true);
                return true;
            }
            return false;
        }

        // 2. Instant zero-lag breaking of sculpted tree branch/leaf/trunk cells (re-meshes ONLY 1 bucket!)
        if hit.is_tree {
            if self.prop_mesh.break_tree_cell(hit.block_pos) {
                self.voxel_world.remove_tree_cell(hit.block_pos);
                self.voxel_world
                    .update_tree_colliders(&self.prop_mesh.colliders);
                self.props_dirty = true;
                let center = (hit.selection_min + hit.selection_max) * 0.5;
                self.sound_events.push(SimSoundEvent::BlockBreak {
                    pos: center,
                    block: hit.block_id,
                    is_micro: false,
                });
                self.push_break_chip(center, hit.block_id, false);
                return true;
            }
            return false;
        }

        // 3. Legacy single 0.125m micro-voxel breaking (for any older worlds)
        if let Some(micro_cell) = hit.micro_cell {
            if self
                .voxel_world
                .set_micro_voxel(hit.block_pos, micro_cell, BlockId::AIR, true)
            {
                let center = (hit.selection_min + hit.selection_max) * 0.5;
                self.sound_events.push(SimSoundEvent::BlockBreak {
                    pos: center,
                    block: hit.block_id,
                    is_micro: true,
                });
                self.push_break_chip(center, hit.block_id, true);
                return true;
            }
            return false;
        }

        // 4. Standard 1m block & sculpted composite block breaking (breaks as ONE whole unit; bedrock at -512 protected)
        if hit.block_pos.y <= WORLD_MIN_Y {
            return false;
        }
        if self
            .voxel_world
            .set_block(hit.block_pos, BlockId::AIR, true)
        {
            let center = if hit.block_id.is_subvoxel() {
                (hit.selection_min + hit.selection_max) * 0.5
            } else {
                hit.block_pos.as_vec3() + Vec3::splat(0.5)
            };
            self.sound_events.push(SimSoundEvent::BlockBreak {
                pos: center,
                block: hit.block_id,
                is_micro: false,
            });
            self.push_break_chip(center, hit.block_id, false);
            true
        } else {
            false
        }
    }

    /// Places a sculpted composite block, ground flora plant, or standard 1m block at the aimed face
    /// across the full inclusive vertical build range `-512..=512`.
    pub fn place_block_at_aim(&mut self, block: BlockId) -> bool {
        let Some(hit) = self.aimed_hit else {
            return false;
        };
        if hit.normal == IVec3::ZERO {
            return false;
        }

        // 1. Legacy 0.125m micro-voxel placement (kept for backwards compatibility)
        if block.is_micro_voxel() {
            let Some(micro_local) = hit.micro_place_cell else {
                return false;
            };
            let target_block = hit.place_pos;
            if target_block.y < WORLD_MIN_Y || target_block.y > WORLD_MAX_Y {
                return false;
            }
            if self
                .voxel_world
                .set_micro_voxel(target_block, micro_local, block, true)
            {
                let (bmin, bmax) = micro_cell_aabb(target_block, micro_local);
                self.sound_events.push(SimSoundEvent::BlockPlace {
                    pos: (bmin + bmax) * 0.5,
                    block,
                    is_micro: true,
                });
                return true;
            }
            return false;
        }

        // 2. Place breakable ground flora (grass tuft, fern, bluebell, red mushroom)
        if let Some(kind) = FloraKind::from_block_id(block) {
            let base = if hit.normal == IVec3::Y {
                Vec3::new(hit.hit_point.x, hit.selection_max.y, hit.hit_point.z)
            } else {
                Vec3::new(
                    hit.place_pos.x as f32 + 0.5,
                    hit.place_pos.y as f32,
                    hit.place_pos.z as f32 + 0.5,
                )
            };
            if base.y < WORLD_MIN_Y as f32 || base.y > WORLD_MAX_Y as f32 {
                return false;
            }
            let seed = ((base.x.to_bits() as u64).wrapping_mul(73856093))
                ^ ((base.z.to_bits() as u64).wrapping_mul(83492791))
                ^ (self.prop_mesh.flora_count() as u64).wrapping_mul(2654435761);
            let inst = self.prop_mesh.add_flora_exact(base, kind, seed);
            self.voxel_world
                .insert_flora_entry(inst.id, inst.aabb_min, inst.aabb_max, block);
            self.props_dirty = true;
            self.sound_events.push(SimSoundEvent::BlockPlace {
                pos: (inst.aabb_min + inst.aabb_max) * 0.5,
                block,
                is_micro: false,
            });
            return true;
        }

        // 3. Place standard 1m block or sculpted architectural composite block (`y` in `-512..=512` inclusive!)
        let target = if hit.micro_cell.is_some() {
            hit.block_pos + hit.normal
        } else {
            hit.place_pos
        };
        if target.y < WORLD_MIN_Y || target.y > WORLD_MAX_Y {
            return false;
        }

        // Prevent placing a solid full block overlapping the player's body AABB
        if block.is_solid() && !block.is_subvoxel() {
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

        if self.voxel_world.set_block(target, block, true) {
            self.sound_events.push(SimSoundEvent::BlockPlace {
                pos: target.as_vec3() + Vec3::splat(0.5),
                block,
                is_micro: false,
            });
            true
        } else {
            false
        }
    }

    pub fn cycle_camera(&mut self) -> CameraMode {
        let mut p = self.player_mut();
        p.camera_mode = p.camera_mode.next();
        p.camera_mode
    }

    /// Streams chunks across the full inclusive `y = -512..=512` vertical world (`cy = -16..=16`) using
    /// Rayon parallel batch loading & generation when streaming multiple chunks.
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
                for cy in [-1, 0, 1] {
                    if cy == 1 && local_r > 3 {
                        continue;
                    }
                    let coord = IVec3::new(center_cx + dx, cy, center_cz + dz);
                    if !self.voxel_world.has_chunk(coord) {
                        needed.push(coord);
                    }
                }
                if local_r <= 3 {
                    let y_lo = (center_cy - 1).max(WORLD_MIN_CHUNK_Y);
                    let y_hi = (center_cy + 1).min(WORLD_MAX_CHUNK_Y);
                    for cy in y_lo..=y_hi {
                        if (-1..=1).contains(&cy) {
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

        let batch: Vec<IVec3> = needed.into_iter().take(max_new).collect();
        let mut loaded_any_saved = false;

        if batch.len() >= 4 {
            let generated: Vec<(Chunk, bool)> = batch
                .into_par_iter()
                .map(|coord| match load_chunk_zstd(&wpath, coord) {
                    Ok(Some(chunk)) => (chunk, true),
                    _ => (generate_flat_chunk(coord), false),
                })
                .collect();
            let mut chunks = Vec::with_capacity(generated.len());
            for (chunk, was_saved) in generated {
                loaded_any_saved |= was_saved;
                chunks.push(chunk);
            }
            self.voxel_world.insert_chunks_batch(chunks);
        } else if !batch.is_empty() {
            let mut chunks = Vec::with_capacity(batch.len());
            for coord in batch {
                if let Ok(Some(chunk)) = load_chunk_zstd(&wpath, coord) {
                    loaded_any_saved = true;
                    chunks.push(chunk);
                } else {
                    chunks.push(generate_flat_chunk(coord));
                }
            }
            self.voxel_world.insert_chunks_batch(chunks);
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
                info!("Stamped flat playground structures + sculpted architectural composite showcase around spawn");
            } else if self
                .voxel_world
                .get_block(IVec3::new(-2, FLAT_SURFACE_Y, 5))
                .is_air()
                && self
                    .voxel_world
                    .get_block(IVec3::new(-2, FLAT_SURFACE_Y + 1, 5))
                    .is_air()
            {
                // Upgrade older saved worlds seamlessly to the bold composite showcase (clears old tiny micro-blocks!)
                stamp_composite_showcase(&mut self.voxel_world);
                info!("Stamped sculpted composite pillar & lantern post showcase beside spawn plaza");
            }
            self.playground_stamped = true;
        }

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

    /// Parallel Rayon dirty chunk meshing with optional per-frame budget (`Some(12..=16)` during
    /// gameplay to eliminate frame hitches while flying, or `None` for unlimited initial spawn meshing).
    pub fn take_dirty_meshes(&mut self, max_meshes_per_frame: Option<usize>) -> Vec<ChunkMesh> {
        let p = self.player().pos;
        let focus = IVec3::new(
            (p.x.floor() as i32).div_euclid(CHUNK_SIZE as i32),
            (p.y.floor() as i32).div_euclid(CHUNK_SIZE as i32),
            (p.z.floor() as i32).div_euclid(CHUNK_SIZE as i32),
        );
        self.voxel_world
            .rebuild_dirty_meshes_opt(focus, max_meshes_per_frame)
    }

    /// Rebuilds up to `max_per_frame` dirty chunk meshes in parallel (backwards-compatible wrapper).
    pub fn build_dirty_meshes(&mut self, max_per_frame: usize) -> Vec<ChunkMesh> {
        self.take_dirty_meshes(Some(max_per_frame))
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

#[cfg(test)]
mod tests {
    use super::*;
    use devand_voxel::block::tiles;
    use std::time::Instant;

    fn test_sim(name: &str) -> TesseraSim {
        let dir = std::env::temp_dir().join(format!(
            "tessera_sim_test_{name}_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let meta = WorldMeta {
            id: format!("test_{name}"),
            name: "Test World".to_string(),
            seed: 20261127,
            player_pos: [0.5, FLAT_SURFACE_Y as f32, 10.5],
            player_yaw: -std::f32::consts::FRAC_PI_2,
            player_pitch: -0.12,
            ..WorldMeta::default()
        };
        TesseraSim::new(dir, meta, 3)
    }

    #[test]
    fn composite_blocks_showcase_meshes_lights_and_breaks_as_one_unit() {
        let mut sim = test_sim("composite_showcase");
        assert_eq!(
            sim.voxel_world.get_block(IVec3::new(-2, FLAT_SURFACE_Y, 5)),
            BlockId::CARVED_PILLAR
        );
        assert_eq!(
            sim.voxel_world
                .get_block(IVec3::new(-2, FLAT_SURFACE_Y + 1, 5)),
            BlockId::LANTERN_POST
        );
        assert_eq!(
            sim.voxel_world.get_block(IVec3::new(-3, FLAT_SURFACE_Y, 5)),
            BlockId::MOSSY_PLINTH
        );
        assert_eq!(
            sim.voxel_world.get_block(IVec3::new(-3, FLAT_SURFACE_Y, 4)),
            BlockId::STONE_SLAB
        );
        assert!(!sim.voxel_world.has_any_micro_blocks());

        // Verify chunk (-1, 0, 0) meshes sculpted composites + emits warm Lantern Post light
        let meshes = sim.build_dirty_meshes(64);
        let c = meshes
            .iter()
            .find(|m| m.chunk_coord == IVec3::new(-1, 0, 0))
            .expect("Origin-west chunk containing composite showcase should mesh");
        assert!(!c.vertices.is_empty());
        assert!(
            c.emitters
                .iter()
                .any(|e| (e.world_pos - Vec3::new(-1.5, 17.625, 5.5)).length() < 0.25),
            "LANTERN_POST should emit real dynamic EmitterLight at its elevated glowing chamber"
        );

        // Place a STONE_SLAB on open grass, aim at it, and break the ENTIRE sculpted slab in ONE click!
        sim.aimed_hit = raycast_world(
            &sim.voxel_world,
            Vec3::new(0.5, 18.0, 8.5),
            Vec3::NEG_Y,
            5.0,
        );
        assert!(sim.place_block_at_aim(BlockId::STONE_SLAB));
        assert_eq!(
            sim.voxel_world.get_block(IVec3::new(0, 16, 8)),
            BlockId::STONE_SLAB
        );

        sim.aimed_hit = raycast_world(
            &sim.voxel_world,
            Vec3::new(0.5, 18.0, 8.5),
            Vec3::NEG_Y,
            5.0,
        );
        let slab_hit = sim.aimed_hit.expect("Should hit placed STONE_SLAB");
        assert_eq!(slab_hit.block_id, BlockId::STONE_SLAB);
        assert!((slab_hit.selection_max.y - 16.5).abs() < 1e-4);

        let _ = sim.drain_break_chips();
        assert!(sim.break_aimed_block());
        assert_eq!(
            sim.voxel_world.get_block(IVec3::new(0, 16, 8)),
            BlockId::AIR,
            "Sculpted composite block must break completely as ONE unit on a single left-click"
        );
        let chips = sim.drain_break_chips();
        assert_eq!(chips.len(), 1);
        assert_eq!(chips[0].tile_idx, tiles::STONE as u32);
        assert!((chips[0].sky_light - 1.0).abs() < 1e-4);

        let _ = std::fs::remove_dir_all(sim.worlds_dir());
    }

    #[test]
    fn world_height_limit_allows_placing_and_breaking_at_y_512_inclusive() {
        let mut sim = test_sim("height_512");
        assert_eq!(WORLD_MIN_Y, -512);
        assert_eq!(WORLD_MAX_Y, 512);
        assert_eq!(WORLD_MAX_CHUNK_Y, 16);

        // Place a support block at y = 511, then place via place_block_at_aim onto y = 512!
        assert!(sim.voxel_world.set_block(IVec3::new(0, 511, 0), BlockId::STONE, true));
        sim.aimed_hit = raycast_world(
            &sim.voxel_world,
            Vec3::new(0.5, 514.0, 0.5),
            Vec3::NEG_Y,
            5.0,
        );
        assert_eq!(sim.aimed_hit.unwrap().place_pos, IVec3::new(0, 512, 0));
        assert!(
            sim.place_block_at_aim(BlockId::CARVED_PILLAR),
            "Placing at y == 512 (inclusive upper limit) MUST succeed"
        );
        assert_eq!(
            sim.voxel_world.get_block(IVec3::new(0, 512, 0)),
            BlockId::CARVED_PILLAR
        );

        // Attempting to place above y = 512 (at y = 513) MUST be rejected
        sim.aimed_hit = raycast_world(
            &sim.voxel_world,
            Vec3::new(0.5, 515.0, 0.5),
            Vec3::NEG_Y,
            5.0,
        );
        assert_eq!(sim.aimed_hit.unwrap().block_pos, IVec3::new(0, 512, 0));
        assert_eq!(sim.aimed_hit.unwrap().place_pos, IVec3::new(0, 513, 0));
        assert!(
            !sim.place_block_at_aim(BlockId::STONE),
            "Placing above y == 512 (y == 513) must be blocked"
        );

        // Breaking the block at y == 512 MUST succeed
        assert!(sim.break_aimed_block());
        assert_eq!(sim.voxel_world.get_block(IVec3::new(0, 512, 0)), BlockId::AIR);

        // Bedrock floor at y == -512 stays protected
        assert!(sim.voxel_world.set_block(IVec3::new(0, -512, 0), BlockId::STONE, false));
        sim.aimed_hit = Some(RaycastHit {
            block_pos: IVec3::new(0, -512, 0),
            place_pos: IVec3::new(0, -511, 0),
            normal: IVec3::Y,
            block_id: BlockId::STONE,
            is_tree: false,
            distance: 2.0,
            hit_point: Vec3::new(0.5, -511.0, 0.5),
            selection_min: Vec3::new(0.0, -512.0, 0.0),
            selection_max: Vec3::new(1.0, -511.0, 1.0),
            flora_id: None,
            micro_cell: None,
            micro_place_cell: None,
        });
        assert!(!sim.break_aimed_block(), "Bedrock at y == -512 must not break");

        let _ = std::fs::remove_dir_all(sim.worlds_dir());
    }

    #[test]
    fn deep_sealed_cave_at_y_minus_287_dims_player_sky_light_and_break_chips_to_zero() {
        let mut sim = test_sim("cave_y287");
        // Verify outdoors skylight is 1.0 first
        assert!((sim.player_sky_light() - 1.0).abs() < 1e-4);

        // Move player deep underground to Y = -287 (chunk cy = -9; cy = -8..-2 remain unloaded!)
        {
            let mut p = sim.player_mut();
            p.pos = Vec3::new(4.5, -287.0, 4.5);
            p.prev_pos = p.pos;
            p.vel = Vec3::ZERO;
        }
        sim.stream_chunks_around_player(64);

        // Carve a sealed 3x3x3 cave chamber at x=3..6, y=-287..-284, z=3..6
        for y in -287..-284 {
            for z in 3..6 {
                for x in 3..6 {
                    sim.voxel_world.set_block(IVec3::new(x, y, z), BlockId::AIR, true);
                }
            }
        }

        // Player inside sealed cave must see exact 0.0 skylight!
        assert_eq!(
            sim.player_sky_light(),
            0.0,
            "Player in sealed cave at Y=-287 must have exact sky_light == 0.0"
        );

        // Break a stone wall block at (6, -286, 4) and verify chip carries STONE tile + 0.0 skylight!
        let _ = sim.drain_break_chips();
        sim.aimed_hit = raycast_world(
            &sim.voxel_world,
            Vec3::new(4.5, -285.5, 4.5),
            Vec3::X,
            4.0,
        );
        assert_eq!(sim.aimed_hit.unwrap().block_pos, IVec3::new(6, -286, 4));
        assert!(sim.break_aimed_block());
        let chips = sim.drain_break_chips();
        assert_eq!(chips.len(), 1);
        assert_eq!(chips[0].tile_idx, tiles::STONE as u32);
        assert_eq!(
            chips[0].sky_light, 0.0,
            "Break particles inside pitch-black sealed cave must have sky_light == 0.0"
        );

        let _ = std::fs::remove_dir_all(sim.worlds_dir());
    }

    #[test]
    fn sim_breaks_full_forest_tree_and_flora_in_under_2ms() {
        let mut sim = test_sim("fast_break");

        sim.aimed_hit = raycast_world(
            &sim.voxel_world,
            Vec3::new(1.5, 18.0, 8.5),
            Vec3::NEG_Y,
            5.0,
        );
        assert!(sim.place_block_at_aim(BlockId::FERN));

        sim.aimed_hit = raycast_world(
            &sim.voxel_world,
            Vec3::new(1.5, 16.3, 10.0),
            Vec3::NEG_Z,
            4.0,
        );
        assert!(
            sim.aimed_hit.and_then(|h| h.flora_id).is_some(),
            "Placed fern should be directly raycastable"
        );
        let t_flora = Instant::now();
        assert!(sim.break_aimed_block());
        let flora_ms = t_flora.elapsed().as_secs_f64() * 1000.0;
        println!("measured sim_flora_break_ms = {flora_ms:.3} ms");
        assert!(
            flora_ms < 2.0,
            "Sim ground flora break took {flora_ms:.3} ms (must be < 2 ms)"
        );

        let tree_cell = *sim
            .prop_mesh
            .tree_cell_index
            .keys()
            .find(|c| c.y == FLAT_SURFACE_Y + 1)
            .expect("Forest grove should contain trunk cells");
        sim.aimed_hit = Some(RaycastHit {
            block_pos: tree_cell,
            place_pos: tree_cell + IVec3::Z,
            normal: IVec3::Z,
            block_id: BlockId::WOOD,
            is_tree: true,
            distance: 2.0,
            hit_point: tree_cell.as_vec3() + Vec3::splat(0.5),
            selection_min: tree_cell.as_vec3(),
            selection_max: tree_cell.as_vec3() + Vec3::ONE,
            flora_id: None,
            micro_cell: None,
            micro_place_cell: None,
        });
        let t_tree = Instant::now();
        assert!(sim.break_aimed_block());
        let tree_ms = t_tree.elapsed().as_secs_f64() * 1000.0;
        println!("measured sim_tree_break_ms = {tree_ms:.3} ms");
        assert!(
            tree_ms < 2.0,
            "Sim full-forest tree cell break took {tree_ms:.3} ms (must be < 2 ms)"
        );

        let _ = std::fs::remove_dir_all(sim.worlds_dir());
    }

    #[test]
    fn parallel_streaming_and_take_dirty_meshes_respects_budget_and_drains_all() {
        let mut sim = test_sim("parallel_stream");
        let total_dirty = sim.voxel_world.dirty_chunk_count();
        assert!(
            total_dirty >= 24,
            "Initial parallel stream should generate >= 24 chunks, got {total_dirty}"
        );

        let batch1 = sim.take_dirty_meshes(Some(12));
        assert_eq!(batch1.len(), 12);
        assert_eq!(sim.voxel_world.dirty_chunk_count(), total_dirty - 12);

        let t0 = Instant::now();
        let rest = sim.take_dirty_meshes(None);
        let rest_ms = t0.elapsed().as_secs_f64() * 1000.0;
        println!(
            "measured sim_parallel_take_dirty_meshes ({} chunks) = {rest_ms:.2} ms",
            rest.len()
        );
        assert_eq!(rest.len(), total_dirty - 12);
        assert_eq!(sim.voxel_world.dirty_chunk_count(), 0);

        let _ = std::fs::remove_dir_all(sim.worlds_dir());
    }

    #[test]
    fn sound_and_break_chip_events_cover_break_place_footsteps_jump_land_and_water() {
        let mut sim = test_sim("event_bus");
        let dt = 1.0 / 60.0;

        assert!(sim.drain_sound_events().is_empty());
        assert!(sim.drain_break_chips().is_empty());

        // 1. Place & Break a 1m Stone block + a sculpted LANTERN_POST + a Fern
        sim.aimed_hit = raycast_world(
            &sim.voxel_world,
            Vec3::new(0.5, 18.0, 12.5),
            Vec3::NEG_Y,
            5.0,
        );
        assert!(sim.place_block_at_aim(BlockId::STONE));
        sim.aimed_hit = raycast_world(
            &sim.voxel_world,
            Vec3::new(0.5, 19.0, 12.5),
            Vec3::NEG_Y,
            5.0,
        );
        assert!(sim.break_aimed_block());

        sim.aimed_hit = raycast_world(
            &sim.voxel_world,
            Vec3::new(1.5, 18.0, 12.5),
            Vec3::NEG_Y,
            5.0,
        );
        assert!(sim.place_block_at_aim(BlockId::LANTERN_POST));
        sim.aimed_hit = raycast_world(
            &sim.voxel_world,
            Vec3::new(1.5, 19.0, 12.5),
            Vec3::NEG_Y,
            5.0,
        );
        assert!(sim.break_aimed_block());

        sim.aimed_hit = raycast_world(
            &sim.voxel_world,
            Vec3::new(-1.5, 18.0, 12.5),
            Vec3::NEG_Y,
            5.0,
        );
        assert!(sim.place_block_at_aim(BlockId::FERN));
        sim.aimed_hit = raycast_world(
            &sim.voxel_world,
            Vec3::new(-1.5, 16.3, 14.0),
            Vec3::NEG_Z,
            4.0,
        );
        assert!(sim.break_aimed_block());

        let sounds = sim.drain_sound_events();
        let chips = sim.drain_break_chips();
        assert!(sounds.iter().any(|e| matches!(
            e,
            SimSoundEvent::BlockPlace {
                block: BlockId::STONE,
                is_micro: false,
                ..
            }
        )));
        assert!(sounds.iter().any(|e| matches!(
            e,
            SimSoundEvent::BlockBreak {
                block: BlockId::STONE,
                is_micro: false,
                ..
            }
        )));
        assert!(sounds.iter().any(|e| matches!(
            e,
            SimSoundEvent::BlockPlace {
                block: BlockId::LANTERN_POST,
                is_micro: false,
                ..
            }
        )));
        assert!(sounds.iter().any(|e| matches!(
            e,
            SimSoundEvent::BlockBreak {
                block: BlockId::LANTERN_POST,
                is_micro: false,
                ..
            }
        )));
        assert!(sounds.iter().any(|e| matches!(
            e,
            SimSoundEvent::FloraBreak {
                block: BlockId::FERN,
                ..
            }
        )));
        assert_eq!(chips.len(), 3);
        assert_eq!(chips[0].tile_idx, tiles::STONE as u32);
        assert_eq!(chips[1].tile_idx, tiles::AMBER_LANTERN as u32);
        assert_eq!(chips[2].tile_idx, tiles::FLORA_FERN as u32);
        assert!(chips.iter().all(|c| c.sky_light > 0.9));

        // 2. Grounded walking footsteps + Jump + Land
        {
            let mut p = sim.player_mut();
            p.pos = Vec3::new(0.5, FLAT_SURFACE_Y as f32, 16.5);
            p.prev_pos = p.pos;
            p.vel = Vec3::ZERO;
            p.yaw = 0.0;
            p.pitch = 0.0;
        }
        for _ in 0..5 {
            sim.step_fixed(MoveInput::default(), dt, true);
        }
        let _ = sim.drain_sound_events();

        for _ in 0..72 {
            sim.step_fixed(
                MoveInput {
                    forward: 1.0,
                    ..Default::default()
                },
                dt,
                true,
            );
        }
        let walk_sounds = sim.drain_sound_events();
        let footstep_count = walk_sounds
            .iter()
            .filter(|e| matches!(e, SimSoundEvent::Footstep { .. }))
            .count();
        assert!(
            footstep_count >= 2,
            "Expected >= 2 footsteps while walking ~6.5m, got {footstep_count}"
        );

        sim.step_fixed(
            MoveInput {
                jump_held: true,
                jump_just_pressed: true,
                ..Default::default()
            },
            dt,
            true,
        );
        for _ in 0..60 {
            sim.step_fixed(MoveInput::default(), dt, true);
        }
        let air_sounds = sim.drain_sound_events();
        assert!(air_sounds
            .iter()
            .any(|e| matches!(e, SimSoundEvent::Jump { .. })));
        assert!(air_sounds.iter().any(|e| matches!(
            e,
            SimSoundEvent::Land { impact_speed, .. } if *impact_speed > 2.2
        )));

        // 3. Water splash + swimming strokes in the woodland pond
        {
            let mut p = sim.player_mut();
            p.pos = Vec3::new(7.5, FLAT_SURFACE_Y as f32 + 1.5, 9.0);
            p.prev_pos = p.pos;
            p.vel = Vec3::ZERO;
            p.on_ground = false;
            p.in_water = false;
            p.yaw = 0.0;
            p.pitch = -0.25;
        }
        let _ = sim.drain_sound_events();

        for i in 0..120 {
            let inp = if i > 30 {
                MoveInput {
                    forward: 1.0,
                    jump_held: true,
                    ..Default::default()
                }
            } else {
                MoveInput::default()
            };
            sim.step_fixed(inp, dt, true);
        }
        let water_sounds = sim.drain_sound_events();
        assert!(water_sounds.iter().any(|e| matches!(
            e,
            SimSoundEvent::WaterSplash { intensity, .. } if *intensity >= 0.25
        )));
        assert!(water_sounds
            .iter()
            .any(|e| matches!(e, SimSoundEvent::SwimStroke { .. })));

        let _ = std::fs::remove_dir_all(sim.worlds_dir());
    }
}
