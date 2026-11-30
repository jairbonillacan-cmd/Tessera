use crate::flat_world::{
    build_woodland_grove, generate_flat_chunk, stamp_composite_showcase,
    stamp_playground_structures, FLAT_SURFACE_Y, WORLD_MAX_CHUNK_Y, WORLD_MAX_Y,
    WORLD_MIN_CHUNK_Y, WORLD_MIN_Y,
};
use devand_core::day_cycle::{
    advance_phase, eval_day_cycle, normalize_phase, DayCycleState, DEFAULT_WORLD_PHASE,
};
use devand_core::world_meta::{save_world_meta, unix_now, world_dir, GameMode, WorldMeta};
use devand_physics::{
    aabb::{collect_world_colliders, sweep_axis, Aabb},
    CameraMode, MoveInput, PlayerController,
};
use devand_voxel::{
    block::tiles,
    fluid::{water_level, WATER_FALLING_BIT, WATER_FLOW_MAX, WATER_SOURCE},
    micro_cell_aabb, raycast_world, storage::load_chunk_zstd, BlockId, BlockSampler, Chunk,
    ChunkMesh, FloraKind, RaycastHit, TreePart, VoxelWorld, WoodlandPropMesh, CHUNK_SIZE,
    DEFAULT_HOTBAR_9,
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
    BlockHit {
        pos: Vec3,
        block: BlockId,
        progress: f32,
    },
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
    ItemPickup {
        pos: Vec3,
        stack_count: u32,
    },
    ItemDrop {
        pos: Vec3,
    },
}

/// Maximum count per merged item stack (matches classic 64-item stacks).
pub const MAX_ITEM_STACK: u32 = 64;
/// Number of active slots on the player hotbar (`1..=9`).
pub const HOTBAR_SLOTS: usize = devand_core::world_meta::HOTBAR_SLOTS;
/// Number of backpack inventory slots (`3 rows x 9 columns = 27`).
pub const BACKPACK_SLOTS: usize = devand_core::world_meta::BACKPACK_SLOTS;

/// An item stack held in an inventory or hotbar slot (`count >= 1 && count <= MAX_ITEM_STACK`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ItemStack {
    pub item: BlockId,
    pub count: u32,
}

impl ItemStack {
    #[inline]
    pub fn sanitized(item: BlockId, count: u32) -> Option<Self> {
        if item.is_air() || count == 0 {
            None
        } else {
            Some(Self {
                item,
                count: count.min(MAX_ITEM_STACK),
            })
        }
    }
}
/// Delay before a freshly mined block drop can be collected (lets it visibly pop onto the ground).
pub const BLOCK_DROP_PICKUP_DELAY: f32 = 0.45;
/// Delay before a player-tossed (`Q` / `Ctrl+Q`) drop can be re-collected.
pub const THROWN_DROP_PICKUP_DELAY: f32 = 1.60;
/// Lifetime in seconds before an uncollected dropped item despawns (5 minutes).
pub const ITEM_DESPAWN_SECS: f32 = 300.0;
/// Half-extent of the physical dropped-item collision cube (`0.28 m` total width/height).
pub const ITEM_HALF_EXTENT: f32 = 0.14;
/// Radius within which ready dropped items gently accelerate toward the player.
pub const ITEM_MAGNET_RADIUS: f32 = 2.35;
/// Radius within which a ready dropped item is collected into the player's inventory.
pub const ITEM_PICKUP_RADIUS: f32 = 0.85;
/// Radius within which nearby same-block dropped items automatically merge into one stack.
pub const ITEM_MERGE_RADIUS: f32 = 1.35;
/// Safety cap on concurrent ground item entities.
pub const MAX_DROPPED_ITEMS: usize = 256;

/// Physical Minecraft-inspired dropped item entity resting, bouncing, merging, or floating in the world.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DroppedItem {
    pub id: u64,
    pub block: BlockId,
    pub count: u32,
    pub pos: Vec3,
    pub prev_pos: Vec3,
    pub vel: Vec3,
    pub age: f32,
    pub pickup_delay: f32,
    pub on_ground: bool,
    pub in_water: bool,
    pub bob_phase: f32,
}

/// Transient visual zip-to-player animation event emitted when a [`DroppedItem`] is collected.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ItemPickupAnimEvent {
    pub block: BlockId,
    pub count: u32,
    pub from_pos: Vec3,
    pub bob_phase: f32,
}

/// Tactile micro-chip burst event emitted on each mining strike against a block face in Story mode.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MiningHitSparkEvent {
    pub pos: Vec3,
    pub normal: Vec3,
    pub block: BlockId,
    pub face_tiles: [u8; 6],
    pub sky_light: f32,
}

/// Fluttering falling-leaf visual burst emitted when breaking foliage/branches, chopping trunks,
/// or during calm woodland canopy wind drift.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FallingLeafEvent {
    pub pos: Vec3,
    pub tile: u8,
    pub sky_light: f32,
    pub floor_y: f32,
    pub water_surface_y: f32,
    pub count: u8,
}

#[inline]
fn hash_drop_signed(id: u64, salt: u64) -> f32 {
    let mut x = id.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ salt.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^= x >> 30;
    x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^= x >> 27;
    x = x.wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^= x >> 31;
    let unit = ((x >> 40) as f32) / ((1u32 << 24) as f32);
    unit * 2.0 - 1.0
}

/// Pure data-only tactile 3D block-break chip burst event consumed by `devand_render`.
/// Carries the broken block identity/origin, per-face PBR `face_tiles`, real-world `sky_light` (`0.0..=1.0`),
/// landing `floor_y`, shatter resolution, material restitution, physical `density`, and local `water_surface_y`
/// (`f32::NEG_INFINITY` when dry) for Archimedes buoyancy vs sinking of shattered micro-voxels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BreakChipEvent {
    pub pos: Vec3,
    pub block: BlockId,
    pub block_origin: IVec3,
    pub color_rgb: [f32; 3],
    pub is_micro: bool,
    pub tile_idx: u32,
    pub face_tiles: [u8; 6],
    pub sky_light: f32,
    pub floor_y: f32,
    pub shatter_res: u8,
    pub restitution: f32,
    pub density: f32,
    pub water_surface_y: f32,
}

type MiningTargetKey = (IVec3, Option<u32>, Option<IVec3>);

#[inline]
fn mining_target_key(hit: &RaycastHit) -> MiningTargetKey {
    (hit.block_pos, hit.flora_id, hit.micro_cell)
}

#[inline]
fn block_chip_rgb(block: BlockId) -> [f32; 3] {
    let [r, g, b] = block.def().hud_rgb;
    [r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0]
}

#[inline]
fn block_face_tiles(block: BlockId) -> [u8; 6] {
    let d = block.def();
    [
        d.tile_side,
        d.tile_side,
        d.tile_top,
        d.tile_bottom,
        d.tile_side,
        d.tile_side,
    ]
}

#[inline]
fn hit_base_hardness_secs(hit: &RaycastHit) -> Option<f32> {
    if !hit.is_tree
        && hit.flora_id.is_none()
        && hit.micro_cell.is_none()
        && hit.block_pos.y <= WORLD_MIN_Y
    {
        return None;
    }
    if hit.is_tree || hit.flora_id.is_some() {
        return Some(hit.block_id.hardness_secs());
    }
    if !hit.block_id.breakable() {
        return None;
    }
    if hit.micro_cell.is_some() {
        return Some(hit.block_id.hardness_secs().clamp(0.10, 0.26));
    }
    Some(hit.block_id.hardness_secs())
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
    pub hotbar: [Option<ItemStack>; HOTBAR_SLOTS],
    pub backpack: [Option<ItemStack>; BACKPACK_SLOTS],
    pub aimed_hit: Option<RaycastHit>,
    pub render_distance: i32,
    pub playground_stamped: bool,
    pub unloaded_chunks: Vec<IVec3>,

    sound_events: Vec<SimSoundEvent>,
    break_chip_events: Vec<BreakChipEvent>,
    pickup_anim_events: Vec<ItemPickupAnimEvent>,
    hit_spark_events: Vec<MiningHitSparkEvent>,
    falling_leaf_events: Vec<FallingLeafEvent>,
    dropped_items: Vec<DroppedItem>,
    next_drop_id: u64,
    drop_merge_accum: f32,
    leaf_breeze_accum: f32,
    leaf_breeze_seed: u32,
    footstep_dist_acc: f32,
    swim_dist_acc: f32,
    survival_counts: [u32; 32],
    freeplay_kit_seeded: bool,
    player_health: f32,
    player_air: f32,
    mining_target: Option<MiningTargetKey>,
    mining_progress: f32,
    mining_hit_accum: f32,
    mining_hit_pulse: f32,
    water_tick_accum: f32,
    last_stream_center: Option<IVec3>,
    last_stream_rd: i32,
    stream_settled: bool,
}

impl TesseraSim {
    pub fn new(worlds_root: PathBuf, mut meta: WorldMeta, render_distance: u32) -> Self {
        meta.world_time_phase = normalize_phase(meta.world_time_phase);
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
            hotbar: [None; HOTBAR_SLOTS],
            backpack: [None; BACKPACK_SLOTS],
            aimed_hit: None,
            render_distance: render_distance.clamp(2, 20) as i32,
            playground_stamped: false,
            unloaded_chunks: Vec::new(),
            sound_events: Vec::with_capacity(32),
            break_chip_events: Vec::with_capacity(16),
            pickup_anim_events: Vec::with_capacity(16),
            hit_spark_events: Vec::with_capacity(16),
            falling_leaf_events: Vec::with_capacity(16),
            dropped_items: Vec::with_capacity(64),
            next_drop_id: 1,
            drop_merge_accum: 0.0,
            leaf_breeze_accum: 0.0,
            leaf_breeze_seed: 1,
            footstep_dist_acc: 0.0,
            swim_dist_acc: 0.0,
            survival_counts: [0; 32],
            freeplay_kit_seeded: false,
            player_health: 20.0,
            player_air: 10.0,
            mining_target: None,
            mining_progress: 0.0,
            mining_hit_accum: 0.0,
            mining_hit_pulse: 0.0,
            water_tick_accum: 0.0,
            last_stream_center: None,
            last_stream_rd: 0,
            stream_settled: false,
        };
        sim.load_survival_state_from_meta();
        sim.stream_chunks_around_player(64);
        let vw = &sim.voxel_world;
        sim.prop_mesh.refresh_all_sky(&|p| vw.sample_sky_light_block(p));
        sim.props_dirty = true;
        sim
    }

    #[inline]
    pub fn game_mode(&self) -> GameMode {
        self.world_meta.game_mode
    }

    #[inline]
    pub fn world_time_phase(&self) -> f64 {
        normalize_phase(self.world_meta.world_time_phase)
    }

    #[inline]
    pub fn set_world_time_phase(&mut self, phase: f64) {
        self.world_meta.world_time_phase = normalize_phase(phase);
    }

    #[inline]
    pub fn advance_world_time(&mut self, dt_secs: f64, speed: f32) -> DayCycleState {
        let next = advance_phase(self.world_meta.world_time_phase, dt_secs, speed);
        self.world_meta.world_time_phase = next;
        eval_day_cycle(next)
    }

    #[inline]
    pub fn day_cycle_state(&self) -> DayCycleState {
        eval_day_cycle(self.world_meta.world_time_phase)
    }

    /// Switches between `GameMode::Story` (survival) and `GameMode::Freeplay` (creative).
    /// Entering `Story` immediately disengages flight and strips any uncollected starter Freeplay kit.
    pub fn set_game_mode(&mut self, mode: GameMode) {
        let prev = self.world_meta.game_mode;
        self.world_meta.game_mode = mode;
        if mode.is_story() {
            self.player_mut().flying = false;
            if self.freeplay_kit_seeded {
                self.freeplay_kit_seeded = false;
                self.clear_all_inventory_slots();
            }
        } else {
            self.player_health = 20.0;
            self.player_air = 10.0;
            self.cancel_mining();
            if prev.is_story() && self.is_inventory_completely_empty() {
                self.populate_freeplay_hotbar_defaults();
            }
        }
    }

    #[inline]
    pub fn is_inventory_completely_empty(&self) -> bool {
        self.hotbar.iter().all(|s| s.is_none()) && self.backpack.iter().all(|s| s.is_none())
    }

    #[inline]
    pub fn hotbar_slot(&self, slot: usize) -> Option<ItemStack> {
        self.hotbar.get(slot).copied().flatten().filter(|s| s.count > 0 && !s.item.is_air())
    }

    #[inline]
    pub fn backpack_slot(&self, slot: usize) -> Option<ItemStack> {
        self.backpack.get(slot).copied().flatten().filter(|s| s.count > 0 && !s.item.is_air())
    }

    pub fn set_hotbar_slot(&mut self, slot: usize, stack: Option<ItemStack>) {
        if let Some(cell) = self.hotbar.get_mut(slot) {
            *cell = stack.and_then(|s| ItemStack::sanitized(s.item, s.count));
            self.freeplay_kit_seeded = false;
            self.refresh_survival_counts();
        }
    }

    pub fn set_backpack_slot(&mut self, slot: usize, stack: Option<ItemStack>) {
        if let Some(cell) = self.backpack.get_mut(slot) {
            *cell = stack.and_then(|s| ItemStack::sanitized(s.item, s.count));
            self.freeplay_kit_seeded = false;
            self.refresh_survival_counts();
        }
    }

    pub fn clear_all_inventory_slots(&mut self) {
        self.hotbar = [None; HOTBAR_SLOTS];
        self.backpack = [None; BACKPACK_SLOTS];
        self.freeplay_kit_seeded = false;
        self.refresh_survival_counts();
    }

    #[inline]
    pub fn selected_stack(&self) -> Option<ItemStack> {
        self.hotbar_slot(self.selected_slot.min(HOTBAR_SLOTS - 1))
    }

    #[inline]
    pub fn selected_held_block(&self) -> BlockId {
        self.selected_stack()
            .map(|s| s.item)
            .unwrap_or(BlockId::AIR)
    }

    fn refresh_survival_counts(&mut self) {
        self.survival_counts = [0; 32];
        for s in self.hotbar.iter().chain(self.backpack.iter()).flatten() {
            if !s.item.is_air() && s.count > 0 {
                if let Some(total) = self.survival_counts.get_mut(s.item.0 as usize) {
                    *total = total.saturating_add(s.count);
                }
            }
        }
    }

    pub fn populate_freeplay_hotbar_defaults(&mut self) {
        for (i, &block) in DEFAULT_HOTBAR_9.iter().enumerate() {
            if i < HOTBAR_SLOTS {
                self.hotbar[i] = ItemStack::sanitized(block, 1);
            }
        }
        self.freeplay_kit_seeded = true;
        self.refresh_survival_counts();
    }

    /// Adds `amount` of `item` into existing matching stacks (`< MAX_ITEM_STACK`), then empty
    /// slots across `hotbar` (`0..9`) followed by `backpack` (`0..27`). Returns any unplaced remainder.
    pub fn add_item_to_inventory(&mut self, item: BlockId, mut amount: u32) -> u32 {
        if item.is_air() || amount == 0 {
            return amount;
        }
        self.freeplay_kit_seeded = false;
        for slot in self.hotbar.iter_mut().chain(self.backpack.iter_mut()) {
            if amount == 0 {
                break;
            }
            if let Some(stack) = slot.as_mut() {
                if stack.item == item && stack.count < MAX_ITEM_STACK {
                    let space = MAX_ITEM_STACK - stack.count;
                    let take = space.min(amount);
                    stack.count += take;
                    amount -= take;
                }
            }
        }
        for slot in self.hotbar.iter_mut().chain(self.backpack.iter_mut()) {
            if amount == 0 {
                break;
            }
            if slot.is_none() {
                let take = amount.min(MAX_ITEM_STACK);
                *slot = Some(ItemStack { item, count: take });
                amount -= take;
            }
        }
        self.refresh_survival_counts();
        amount
    }

    /// Grants `amount` of `item` directly into inventory (or drops overflow near the player if full).
    /// Returns the number of items that fit into inventory slots.
    pub fn give_item(&mut self, item: BlockId, amount: u32) -> u32 {
        if item.is_air() || amount == 0 {
            return 0;
        }
        let rem = self.add_item_to_inventory(item, amount);
        let added = amount.saturating_sub(rem);
        if rem > 0 {
            let (spawn_pos, vel) = {
                let p = self.player();
                let look = p.look_direction().normalize_or_zero();
                (
                    p.pos + Vec3::Y * 0.9 + look * 0.55,
                    look * 2.2 + Vec3::Y * 1.4,
                )
            };
            self.spawn_dropped_item_at(item, rem, spawn_pos, vel, 0.25);
        }
        added
    }

    #[inline]
    pub fn player_health(&self) -> f32 {
        self.player_health
    }

    #[inline]
    pub fn player_air(&self) -> f32 {
        self.player_air
    }

    #[inline]
    pub fn block_count(&self, block: BlockId) -> u32 {
        self.survival_counts
            .get(block.0 as usize)
            .copied()
            .unwrap_or(0)
    }

    #[inline]
    pub fn all_survival_counts(&self) -> [u32; 32] {
        self.survival_counts
    }

    #[inline]
    pub fn mining_progress(&self) -> f32 {
        self.mining_progress
    }

    #[inline]
    pub fn mining_hit_pulse(&self) -> f32 {
        self.mining_hit_pulse
    }

    #[inline]
    pub fn dropped_items(&self) -> &[DroppedItem] {
        &self.dropped_items
    }

    /// Base break duration in seconds (`Story` mode `1.0×`) for the currently aimed target,
    /// or `None` if nothing breakable is targeted (e.g. air, water, or `-512` bedrock).
    #[inline]
    pub fn aimed_hardness_secs(&self) -> Option<f32> {
        self.aimed_hit.as_ref().and_then(hit_base_hardness_secs)
    }

    /// Sets a deterministic mining progress ring preview (`0.0..=0.99`) while keeping
    /// `mining_target` synchronized with `aimed_hit` for HUD & screenshot verification.
    pub fn set_mining_progress_preview(&mut self, progress: f32) {
        self.mining_progress = if progress.is_finite() {
            progress.clamp(0.0, 0.99)
        } else {
            0.0
        };
        self.mining_target = self.aimed_hit.as_ref().map(mining_target_key);
    }

    #[inline]
    pub fn add_survival_block(&mut self, block: BlockId, amount: u32) {
        let _ = self.add_item_to_inventory(block, amount);
    }

    fn load_survival_state_from_meta(&mut self) {
        self.hotbar = [None; HOTBAR_SLOTS];
        self.backpack = [None; BACKPACK_SLOTS];
        self.freeplay_kit_seeded = false;

        if self.world_meta.inventory_initialized {
            for (idx, entry) in self.world_meta.hotbar_slots.iter().enumerate().take(HOTBAR_SLOTS) {
                if let Some((key, count)) = entry {
                    if let Some(block) = BlockId::parse_id_or_name(key) {
                        self.hotbar[idx] = ItemStack::sanitized(block, *count);
                    }
                }
            }
            for (idx, entry) in self
                .world_meta
                .backpack_slots
                .iter()
                .enumerate()
                .take(BACKPACK_SLOTS)
            {
                if let Some((key, count)) = entry {
                    if let Some(block) = BlockId::parse_id_or_name(key) {
                        self.backpack[idx] = ItemStack::sanitized(block, *count);
                    }
                }
            }
            self.refresh_survival_counts();
        } else {
            // Migrate legacy survival_counts if present; otherwise Story starts 100% empty and Freeplay gets default palette.
            let mut had_legacy = false;
            for (key, count) in self.world_meta.survival_counts.clone() {
                if count > 0 {
                    if let Some(block) = BlockId::parse_id_or_name(&key) {
                        if !block.is_air() {
                            let _ = self.add_item_to_inventory(block, count);
                            had_legacy = true;
                        }
                    }
                }
            }
            if !had_legacy && self.world_meta.game_mode.is_freeplay() {
                self.populate_freeplay_hotbar_defaults();
            } else {
                self.refresh_survival_counts();
            }
            self.world_meta.inventory_initialized = true;
        }

        let h = self.world_meta.player_health;
        self.player_health = if h.is_finite() && h > 0.0 {
            h.clamp(0.0, 20.0)
        } else {
            20.0
        };
        let a = self.world_meta.player_air;
        self.player_air = if a.is_finite() {
            a.clamp(0.0, 10.0)
        } else {
            10.0
        };
        if self.world_meta.game_mode.is_story() {
            self.player_mut().flying = false;
        } else {
            self.player_health = 20.0;
            self.player_air = 10.0;
        }
    }

    fn sync_survival_state_to_meta(&mut self) {
        self.refresh_survival_counts();
        self.world_meta.player_health = self.player_health;
        self.world_meta.player_air = self.player_air;
        self.world_meta.inventory_initialized = true;
        self.world_meta.hotbar_slots = self
            .hotbar
            .iter()
            .map(|opt| opt.map(|s| (s.item.def().key.to_string(), s.count)))
            .collect();
        self.world_meta.backpack_slots = self
            .backpack
            .iter()
            .map(|opt| opt.map(|s| (s.item.def().key.to_string(), s.count)))
            .collect();
        self.world_meta.survival_counts.clear();
        self.world_meta.hotbar_slots.clear();
        self.world_meta.backpack_slots.clear();
        self.world_meta.inventory_initialized = false;
        for (idx, &count) in self.survival_counts.iter().enumerate() {
            if count > 0 {
                let b = BlockId(idx as u16);
                if !b.is_air() {
                    self.world_meta
                        .survival_counts
                        .push((b.def().key.to_string(), count));
                }
            }
        }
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

    /// Drains transient visual zip-to-player pickup events queued since the previous frame.
    pub fn drain_pickup_anims(&mut self) -> Vec<ItemPickupAnimEvent> {
        std::mem::take(&mut self.pickup_anim_events)
    }

    /// Drains tactile mining strike spark events queued since the previous frame.
    pub fn drain_hit_sparks(&mut self) -> Vec<MiningHitSparkEvent> {
        std::mem::take(&mut self.hit_spark_events)
    }

    /// Drains fluttering falling-leaf animation bursts queued since the previous frame.
    pub fn drain_falling_leaves(&mut self) -> Vec<FallingLeafEvent> {
        std::mem::take(&mut self.falling_leaf_events)
    }

    pub fn switch_world(&mut self, mut meta: WorldMeta) {
        let _ = self.save_world();
        meta.world_time_phase = normalize_phase(meta.world_time_phase);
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
        self.pickup_anim_events.clear();
        self.hit_spark_events.clear();
        self.falling_leaf_events.clear();
        self.dropped_items.clear();
        self.drop_merge_accum = 0.0;
        self.leaf_breeze_accum = 0.0;
        self.footstep_dist_acc = 0.0;
        self.swim_dist_acc = 0.0;
        self.cancel_mining();
        self.water_tick_accum = 0.0;
        self.stream_settled = false;
        self.last_stream_center = None;
        {
            let mut p = self.player_mut();
            *p = PlayerController::new(spawn, yaw, pitch);
        }
        self.load_survival_state_from_meta();
        self.stream_chunks_around_player(64);
        let vw = &self.voxel_world;
        self.prop_mesh.refresh_all_sky(&|p| vw.sample_sky_light_block(p));
        self.props_dirty = true;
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
        self.pickup_anim_events.clear();
        self.hit_spark_events.clear();
        self.falling_leaf_events.clear();
        self.dropped_items.clear();
        self.drop_merge_accum = 0.0;
        self.leaf_breeze_accum = 0.0;
        self.footstep_dist_acc = 0.0;
        self.swim_dist_acc = 0.0;
        self.cancel_mining();
        self.water_tick_accum = 0.0;
        self.stream_settled = false;
        self.last_stream_center = None;
        let spawn = Vec3::new(0.5, (FLAT_SURFACE_Y + 1) as f32, 10.5);
        let yaw = -std::f32::consts::FRAC_PI_2;
        let pitch = -0.12;
        self.world_meta.player_pos = spawn.to_array();
        self.world_meta.player_yaw = yaw;
        self.world_meta.player_pitch = pitch;
        self.world_meta.player_health = 20.0;
        self.world_meta.player_air = 10.0;
        self.world_meta.survival_counts.clear();
        self.world_meta.hotbar_slots.clear();
        self.world_meta.backpack_slots.clear();
        self.world_meta.inventory_initialized = false;
        self.world_meta.world_time_phase = DEFAULT_WORLD_PHASE;
        {
            let mut p = self.player_mut();
            *p = PlayerController::new(spawn, yaw, pitch);
        }
        self.load_survival_state_from_meta();
        self.stream_chunks_around_player(64);
        let vw = &self.voxel_world;
        self.prop_mesh.refresh_all_sky(&|p| vw.sample_sky_light_block(p));
        self.props_dirty = true;
        let _ = self.save_world();
    }

    pub fn set_render_distance(&mut self, dist: u32) {
        let clamped = dist.clamp(2, 20) as i32;
        if clamped != self.render_distance {
            self.render_distance = clamped;
            self.stream_settled = false;
            self.last_stream_center = None;
        }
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

    /// Fixed 60 Hz simulation step + bounded cellular water flow + Story survival health/air + movement audio events.
    pub fn tick(&mut self, mut input: MoveInput, dt: f32, is_playing: bool) {
        if is_playing {
            // Authentic Minecraft-style cellular water simulation (~5.5 Hz tick; washes flora into drops)
            self.water_tick_accum += dt;
            if self.water_tick_accum >= 0.18 {
                self.water_tick_accum %= 0.18;
                self.voxel_world.step_water_flow(512);
                let washed = self.voxel_world.drain_washed_flora();
                if !washed.is_empty() {
                    let is_story = self.world_meta.game_mode.is_story();
                    for (wpos, wblock) in washed {
                        let prop_ids: Vec<u32> = self
                            .voxel_world
                            .flora_cells
                            .get(&wpos)
                            .map(|list| list.iter().map(|e| e.0).collect())
                            .unwrap_or_default();
                        if !prop_ids.is_empty() {
                            for fid in prop_ids {
                                if let Some(removed) = self.prop_mesh.break_flora(fid) {
                                    self.voxel_world.remove_flora_entry(
                                        removed.id,
                                        removed.aabb_min,
                                        removed.aabb_max,
                                    );
                                    self.props_dirty = true;
                                    let center = (removed.aabb_min + removed.aabb_max) * 0.5;
                                    let fb = removed.block_id();
                                    if is_story {
                                        self.spawn_block_drop(center, fb, 1, IVec3::Y);
                                    }
                                    self.sound_events
                                        .push(SimSoundEvent::FloraBreak { pos: center, block: fb });
                                }
                            }
                        } else if wblock.is_flora() {
                            let center = wpos.as_vec3() + Vec3::splat(0.5);
                            if is_story {
                                self.spawn_block_drop(center, wblock, 1, IVec3::Y);
                            }
                            self.sound_events
                                .push(SimSoundEvent::FloraBreak { pos: center, block: wblock });
                        }
                    }
                }
            }

            let is_story = self.world_meta.game_mode.is_story();
            if is_story {
                input.allow_fly = false;
                input.double_tap_fly = false;
            }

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

                if input.water_current.length_squared() < 1e-6 {
                    input.water_current = self.voxel_world.sample_water_current(prev_pos);
                }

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

            // Subtle ambient canopy leaf drift every ~0.85s around trees
            self.leaf_breeze_accum += dt;
            if self.leaf_breeze_accum >= 0.85 {
                self.leaf_breeze_accum %= 0.85;
                self.leaf_breeze_seed = self.leaf_breeze_seed.wrapping_add(1);
                if let Some((leaf_pos, leaf_tile)) =
                    self.prop_mesh.sample_canopy_leaf(self.leaf_breeze_seed, pos, 20)
                {
                    self.push_falling_leaves(leaf_pos, leaf_tile, 1);
                }
            }

            // Survival health, fall damage, drowning breath, regeneration, and respawn
            if is_story {
                if !flying && !in_water && !was_on_ground && on_ground && prev_vel_y < -12.0 {
                    let impact = prev_vel_y.abs();
                    let damage = (impact - 12.0) * 1.35;
                    self.player_health = (self.player_health - damage).max(0.0);
                }

                if eyes_underwater {
                    self.player_air = (self.player_air - (10.0 / 12.0) * dt).max(0.0);
                    if self.player_air <= 0.0 {
                        self.player_health = (self.player_health - 2.0 * dt).max(0.0);
                    }
                } else {
                    self.player_air = (self.player_air + 4.0 * dt).min(10.0);
                    if self.player_air > 5.0 && self.player_health > 0.0 && self.player_health < 20.0
                    {
                        self.player_health = (self.player_health + 0.6 * dt).min(20.0);
                    }
                }

                if self.player_health <= 0.0 {
                    let respawn = Vec3::new(0.5, (FLAT_SURFACE_Y + 1) as f32, 10.5);
                    {
                        let mut controller = self
                            .ecs
                            .get::<&mut PlayerController>(self.player_entity)
                            .unwrap();
                        controller.pos = respawn;
                        controller.prev_pos = respawn;
                        controller.vel = Vec3::ZERO;
                        controller.flying = false;
                    }
                    self.player_health = 20.0;
                    self.player_air = 10.0;
                    self.cancel_mining();
                }
            } else {
                self.player_health = 20.0;
                self.player_air = 10.0;
            }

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

            // Decay 3D block-break hit pulse and advance physical dropped item entities
            self.mining_hit_pulse = (self.mining_hit_pulse - dt * 6.5).max(0.0);
            self.step_dropped_items(dt);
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

    fn sample_chip_floor_y(&self, pos: Vec3) -> f32 {
        let base = pos.floor().as_ivec3();
        for dy in 0..=8 {
            let p = IVec3::new(base.x, base.y - dy, base.z);
            let b = self.voxel_world.get_block(p);
            if b.is_solid() {
                let top_offset = if b == BlockId::STONE_SLAB { 0.5 } else { 1.0 };
                let surface = p.y as f32 + top_offset;
                if surface <= pos.y + 0.05 {
                    return surface;
                }
            }
        }
        if pos.y >= FLAT_SURFACE_Y as f32 {
            FLAT_SURFACE_Y as f32
        } else {
            pos.y - 0.5
        }
    }

    #[inline]
    fn push_break_chip(&mut self, pos: Vec3, block: BlockId, block_origin: IVec3, is_micro: bool) {
        let sky_light = self.voxel_world.sample_sky_light_at(pos);
        let floor_y = self.sample_chip_floor_y(pos);
        let water_surface_y = self
            .voxel_world
            .sample_fluid_surface_at(pos)
            .unwrap_or(f32::NEG_INFINITY);
        self.break_chip_events.push(BreakChipEvent {
            pos,
            block,
            block_origin,
            color_rgb: block_chip_rgb(block),
            is_micro,
            tile_idx: block.def().tile_side as u32,
            face_tiles: block_face_tiles(block),
            sky_light,
            floor_y,
            shatter_res: block.shatter_res(),
            restitution: block.restitution(),
            density: block.density(),
            water_surface_y,
        });
    }

    #[inline]
    fn push_falling_leaves(&mut self, pos: Vec3, tile: u8, count: u8) {
        if count == 0 {
            return;
        }
        let sky_light = self.voxel_world.sample_sky_light_at(pos);
        let floor_y = self.sample_chip_floor_y(pos);
        let water_surface_y = self
            .voxel_world
            .sample_fluid_surface_at(pos)
            .unwrap_or(f32::NEG_INFINITY);
        self.falling_leaf_events.push(FallingLeafEvent {
            pos,
            tile,
            sky_light,
            floor_y,
            water_surface_y,
            count,
        });
    }

    /// Resets any active progressive mining progress.
    pub fn cancel_mining(&mut self) {
        self.mining_target = None;
        self.mining_progress = 0.0;
        self.mining_hit_accum = 0.0;
        self.mining_hit_pulse = 0.0;
    }

    /// Advances data-driven mining (returns `true` on the tick the target breaks).
    /// - `GameMode::Freeplay`: breaks every breakable block/flora/tree **instantly** (0 ms).
    /// - `GameMode::Story`: uses `1.0×` base `BlockDef::hardness_secs`, resets automatically whenever
    ///   aim switches targets, and emits tactile `BlockHit` audio + `MiningHitSparkEvent` chips +
    ///   `mining_hit_pulse` every `0.22s` (plus initial contact on blocks with `hardness > 0.14s`).
    pub fn step_mining(&mut self, dt: f32) -> bool {
        let Some(hit) = self.aimed_hit else {
            self.cancel_mining();
            return false;
        };
        let Some(base_hardness) = hit_base_hardness_secs(&hit) else {
            self.cancel_mining();
            return false;
        };
        if !self.world_meta.game_mode.is_story() {
            self.cancel_mining();
            return self.break_aimed_block();
        }
        let key = mining_target_key(&hit);
        if self.mining_target != Some(key) {
            self.mining_target = Some(key);
            self.mining_progress = 0.0;
            self.mining_hit_accum = 0.0;
        }
        let prev_progress = self.mining_progress;
        let hardness = base_hardness.max(0.02);
        let dt_clamped = dt.max(0.0);
        self.mining_progress = (self.mining_progress + dt_clamped / hardness).clamp(0.0, 1.0);
        if self.mining_progress >= 1.0 {
            self.cancel_mining();
            return self.break_aimed_block();
        }
        let hit_pos = (hit.selection_min + hit.selection_max) * 0.5;
        let strike_normal = if hit.normal == IVec3::ZERO {
            Vec3::Y
        } else {
            hit.normal.as_vec3().normalize_or_zero()
        };
        let spark_pos = hit.hit_point + strike_normal * 0.03;
        let emit_strike = |sim: &mut Self| {
            sim.sound_events.push(SimSoundEvent::BlockHit {
                pos: hit_pos,
                block: hit.block_id,
                progress: sim.mining_progress,
            });
            sim.mining_hit_pulse = 1.0;
            let sky_light = sim
                .voxel_world
                .sample_sky_light_at(spark_pos + strike_normal * 0.06);
            sim.hit_spark_events.push(MiningHitSparkEvent {
                pos: spark_pos,
                normal: strike_normal,
                block: hit.block_id,
                face_tiles: block_face_tiles(hit.block_id),
                sky_light,
            });
        };
        if prev_progress == 0.0 && hardness > 0.14 {
            emit_strike(self);
            self.mining_hit_accum = 0.0;
        } else {
            self.mining_hit_accum += dt_clamped;
            if self.mining_hit_accum >= 0.22 {
                self.mining_hit_accum %= 0.22;
                emit_strike(self);
            }
        }
        false
    }

    /// Instantly breaks the aimed target: ground flora plant, tree cell (O(1) bucket update!),
    /// legacy micro-voxel, or whole 1m / sculpted composite block — emitting sound + enriched chip events,
    /// and spawning a physical ground [`DroppedItem`] in `Story` mode (zero ground clutter in `Freeplay`).
    pub fn break_aimed_block(&mut self) -> bool {
        let Some(hit) = self.aimed_hit else {
            return false;
        };
        let is_story = self.world_meta.game_mode.is_story();

        // 1. Instant zero-lag breaking of ground flora (grass tufts, ferns, bluebells, red mushrooms)
        if let Some(flora_id) = hit.flora_id {
            if let Some(removed) = self.prop_mesh.break_flora(flora_id) {
                self.voxel_world
                    .remove_flora_entry(removed.id, removed.aabb_min, removed.aabb_max);
                self.props_dirty = true;
                let center = (removed.aabb_min + removed.aabb_max) * 0.5;
                let block = removed.block_id();
                if is_story {
                    self.spawn_block_drop(center, block, 1, hit.normal);
                }
                self.sound_events
                    .push(SimSoundEvent::FloraBreak { pos: center, block });
                self.push_break_chip(center, block, hit.block_pos, true);
                return true;
            }
            return false;
        }

        // 2. Instant zero-lag breaking of sculpted tree branch/leaf/trunk cells (re-meshes ONLY 1 bucket!)
        // - Trunk -> WOOD + shakes canopy leaves
        // - Branch -> 1..=2 STICKs + shakes canopy leaves
        // - Foliage -> fluttering falling leaves + 30% chance of 1 STICK
        if hit.is_tree {
            if let Some(info) = self.prop_mesh.break_tree_cell_detailed(hit.block_pos) {
                self.voxel_world.remove_tree_cell(hit.block_pos);
                self.voxel_world
                    .update_tree_colliders(&self.prop_mesh.colliders);
                self.props_dirty = true;
                let center = (hit.selection_min + hit.selection_max) * 0.5;
                let cell_hash = (hit.block_pos.x.wrapping_mul(73_856_093)
                    ^ hit.block_pos.y.wrapping_mul(19_349_663)
                    ^ hit.block_pos.z.wrapping_mul(83_492_791)) as u32;
                let drop_block = match info.dominant_part {
                    TreePart::Trunk => {
                        if is_story {
                            self.spawn_block_drop(center, BlockId::WOOD, 1, hit.normal);
                        }
                        BlockId::WOOD
                    }
                    TreePart::Branch => {
                        if is_story {
                            let stick_count = 1 + (cell_hash & 1);
                            self.spawn_block_drop(center, BlockId::STICK, stick_count, hit.normal);
                        }
                        BlockId::BRANCH_CLUSTER
                    }
                    TreePart::Foliage => {
                        if is_story && (cell_hash % 10) < 3 {
                            self.spawn_block_drop(center, BlockId::STICK, 1, hit.normal);
                        }
                        self.push_falling_leaves(center, info.leaf_tile, 10);
                        BlockId::BRANCH_CLUSTER
                    }
                };
                if !info.shaken_leaves.is_empty() {
                    let sky_light = self.voxel_world.sample_sky_light_at(center);
                    let floor_y = self.sample_chip_floor_y(center);
                    let water_surface_y = self
                        .voxel_world
                        .sample_fluid_surface_at(center)
                        .unwrap_or(f32::NEG_INFINITY);
                    for &(leaf_pos, leaf_tile) in &info.shaken_leaves {
                        self.falling_leaf_events.push(FallingLeafEvent {
                            pos: leaf_pos,
                            tile: leaf_tile,
                            sky_light,
                            floor_y,
                            water_surface_y,
                            count: 1,
                        });
                    }
                }
                self.sound_events.push(SimSoundEvent::BlockBreak {
                    pos: center,
                    block: drop_block,
                    is_micro: false,
                });
                self.push_break_chip(center, drop_block, hit.block_pos, false);
                return true;
            }
            return false;
        }

        // 3. Legacy single 0.125m micro-voxel breaking (for any older worlds)
        if let Some(micro_cell) = hit.micro_cell {
            if !hit.block_id.breakable() {
                return false;
            }
            if self
                .voxel_world
                .set_micro_voxel(hit.block_pos, micro_cell, BlockId::AIR, true)
            {
                let vw = &self.voxel_world;
                if self.prop_mesh.refresh_sky_around(hit.block_pos, 3, &|p| vw.sample_sky_light_block(p)) {
                    self.props_dirty = true;
                }
                let center = (hit.selection_min + hit.selection_max) * 0.5;
                if is_story {
                    self.spawn_block_drop(center, hit.block_id, 1, hit.normal);
                }
                self.sound_events.push(SimSoundEvent::BlockBreak {
                    pos: center,
                    block: hit.block_id,
                    is_micro: true,
                });
                self.push_break_chip(center, hit.block_id, hit.block_pos, true);
                return true;
            }
            return false;
        }

        // 4. Standard 1m block & sculpted composite block breaking (breaks as ONE whole unit; bedrock at -512 protected)
        if hit.block_pos.y <= WORLD_MIN_Y || !hit.block_id.breakable() {
            return false;
        }
        if self
            .voxel_world
            .set_block(hit.block_pos, BlockId::AIR, true)
        {
            let vw = &self.voxel_world;
            if self.prop_mesh.refresh_sky_around(hit.block_pos, 3, &|p| vw.sample_sky_light_block(p)) {
                self.props_dirty = true;
            }
            let center = if hit.block_id.is_subvoxel() {
                (hit.selection_min + hit.selection_max) * 0.5
            } else {
                hit.block_pos.as_vec3() + Vec3::splat(0.5)
            };
            if is_story {
                if hit.block_id == BlockId::BRANCH_CLUSTER {
                    let h = (hit.block_pos.x.wrapping_mul(73_856_093)
                        ^ hit.block_pos.y.wrapping_mul(19_349_663)
                        ^ hit.block_pos.z.wrapping_mul(83_492_791)) as u32;
                    self.spawn_block_drop(center, BlockId::STICK, 1 + (h & 1), hit.normal);
                } else {
                    self.spawn_block_drop(center, hit.block_id, 1, hit.normal);
                }
            }
            if hit.block_id == BlockId::BRANCH_CLUSTER {
                self.push_falling_leaves(center, tiles::LEAF_EMERALD, 10);
            }
            self.sound_events.push(SimSoundEvent::BlockBreak {
                pos: center,
                block: hit.block_id,
                is_micro: false,
            });
            self.push_break_chip(center, hit.block_id, hit.block_pos, false);
            true
        } else {
            false
        }
    }

    /// Spawns one or more physical [`DroppedItem`] entities (chunked at [`MAX_ITEM_STACK`]).
    pub fn spawn_dropped_item_at(
        &mut self,
        block: BlockId,
        mut count: u32,
        pos: Vec3,
        vel: Vec3,
        pickup_delay: f32,
    ) -> u64 {
        if block.is_air() || count == 0 {
            return 0;
        }
        let mut last_id = 0;
        while count > 0 {
            let chunk = count.min(MAX_ITEM_STACK);
            count -= chunk;
            if self.dropped_items.len() >= MAX_DROPPED_ITEMS {
                self.dropped_items.remove(0);
            }
            let id = self.next_drop_id;
            self.next_drop_id = self.next_drop_id.wrapping_add(1).max(1);
            let bob_phase = (id as f32 * 1.618_034) % std::f32::consts::TAU;
            self.dropped_items.push(DroppedItem {
                id,
                block,
                count: chunk,
                pos,
                prev_pos: pos,
                vel,
                age: 0.0,
                pickup_delay: pickup_delay.max(0.0),
                on_ground: false,
                in_water: false,
                bob_phase,
            });
            last_id = id;
        }
        last_id
    }

    fn spawn_block_drop(&mut self, center: Vec3, block: BlockId, count: u32, hit_normal: IVec3) {
        let id_hint = self.next_drop_id;
        let normal = hit_normal.as_vec3();
        let jx = hash_drop_signed(id_hint, 1) * 0.92;
        let jz = hash_drop_signed(id_hint, 2) * 0.92;
        let jy = 2.55 + hash_drop_signed(id_hint, 3) * 0.35;
        let spawn_pos = center + normal * 0.12;
        let vel = Vec3::new(jx, jy, jz) + normal * 0.60;
        self.spawn_dropped_item_at(block, count, spawn_pos, vel, BLOCK_DROP_PICKUP_DELAY);
    }

    /// Consumes up to `amount` of `item`, preferring `selected_slot` first before scanning `hotbar`
    /// and `backpack`. Clears depleted slots to `None`. Returns how many items were actually consumed.
    fn consume_from_inventory(&mut self, item: BlockId, mut amount: u32) -> u32 {
        if item.is_air() || amount == 0 {
            return 0;
        }
        let target_need = amount;
        let sel = self.selected_slot.min(HOTBAR_SLOTS - 1);
        if let Some(stack) = self.hotbar[sel].as_mut() {
            if stack.item == item {
                let take = stack.count.min(amount);
                stack.count -= take;
                amount -= take;
                if stack.count == 0 {
                    self.hotbar[sel] = None;
                }
            }
        }
        for slot in self.hotbar.iter_mut().chain(self.backpack.iter_mut()) {
            if amount == 0 {
                break;
            }
            if let Some(stack) = slot.as_mut() {
                if stack.item == item {
                    let take = stack.count.min(amount);
                    stack.count -= take;
                    amount -= take;
                    if stack.count == 0 {
                        *slot = None;
                    }
                }
            }
        }
        self.refresh_survival_counts();
        target_need - amount
    }

    /// Drops 1 item (`Q`) or up to a full stack (`Ctrl+Q`) of `block` forward from the player's hands.
    /// In `Story` mode consumes from the active/matching slot (clearing depleted slots to `None`, returning
    /// `false` if unavailable); in `Freeplay` spawns a physical throw without depleting creative slots.
    pub fn drop_held_item(&mut self, block: BlockId, entire_stack: bool) -> bool {
        if block.is_air() {
            return false;
        }
        let drop_count = if self.world_meta.game_mode.is_story() {
            let sel = self.selected_slot.min(HOTBAR_SLOTS - 1);
            let max_qty = if entire_stack {
                self.hotbar_slot(sel)
                    .filter(|s| s.item == block)
                    .map(|s| s.count)
                    .unwrap_or_else(|| self.block_count(block))
                    .min(MAX_ITEM_STACK)
            } else {
                1
            };
            let taken = self.consume_from_inventory(block, max_qty);
            if taken == 0 {
                return false;
            }
            taken
        } else if entire_stack {
            MAX_ITEM_STACK
        } else {
            1
        };

        self.spawn_thrown_drop(block, drop_count);
        true
    }

    pub fn spawn_thrown_drop(&mut self, block: BlockId, count: u32) {
        if block.is_air() || count == 0 {
            return;
        }
        let (spawn_pos, throw_vel) = {
            let p = self.player();
            let eye = p.pos + Vec3::Y * (p.eye_height + p.step_visual_offset);
            let look = p.look_direction().normalize_or_zero();
            let origin = eye - Vec3::Y * 0.22 + look * 0.48;
            let vel = look * 5.6 + Vec3::Y * 1.35 + p.vel * 0.35;
            (origin, vel)
        };
        self.spawn_dropped_item_at(block, count, spawn_pos, throw_vel, THROWN_DROP_PICKUP_DELAY);
        self.sound_events
            .push(SimSoundEvent::ItemDrop { pos: spawn_pos });
    }

    /// Returns the closest physical [`DroppedItem`] intersecting the player's aim ray within `max_dist`
    /// (occluded by any closer solid voxel hit in `self.aimed_hit`), for subtle ground-drop HUD labels.
    pub fn aimed_dropped_item(
        &self,
        eye: Vec3,
        look_dir: Vec3,
        max_dist: f32,
    ) -> Option<&DroppedItem> {
        if self.dropped_items.is_empty() {
            return None;
        }
        let dir = look_dir.normalize_or_zero();
        if dir.length_squared() < 1e-6 {
            return None;
        }
        let mut best_t = self
            .aimed_hit
            .map(|h| (h.distance + 0.15).min(max_dist))
            .unwrap_or(max_dist);
        let radius = 0.32_f32;
        let r2 = radius * radius;
        let mut best: Option<&DroppedItem> = None;
        for item in &self.dropped_items {
            let center = item.pos + Vec3::Y * 0.08;
            let oc = center - eye;
            let proj = oc.dot(dir);
            if proj < 0.25 || proj > best_t {
                continue;
            }
            let perp_sq = oc.length_squared() - proj * proj;
            if perp_sq <= r2 {
                best_t = proj;
                best = Some(item);
            }
        }
        best
    }

    fn push_item_out_of_solid(pos: &mut Vec3, colliders: &[Aabb]) {
        let half = Vec3::splat(ITEM_HALF_EXTENT);
        let inner = Aabb {
            min: *pos - half,
            max: *pos + half,
        }
        .inset(0.01);
        if !colliders.iter().any(|c| inner.intersects(c)) {
            return;
        }
        let dirs = [
            Vec3::Y,
            Vec3::X,
            Vec3::NEG_X,
            Vec3::Z,
            Vec3::NEG_Z,
            Vec3::NEG_Y,
        ];
        for step in 1..=6 {
            let dist = step as f32 * 0.095;
            for dir in dirs {
                let cand = *pos + dir * dist;
                let test = Aabb {
                    min: cand - half,
                    max: cand + half,
                }
                .inset(0.005);
                if !colliders.iter().any(|c| test.intersects(c)) {
                    *pos = cand;
                    return;
                }
            }
        }
    }

    /// Advances 60 Hz physics, water buoyancy/drift, solid AABB collision, magnetic pickup,
    /// despawn, and nearby stack merging for all physical [`DroppedItem`] entities.
    fn step_dropped_items(&mut self, dt: f32) {
        if self.dropped_items.is_empty() || dt <= 0.0 {
            return;
        }
        let pickup_target = {
            let p = self.player();
            p.pos + Vec3::Y * 0.85
        };
        let is_story = self.world_meta.game_mode.is_story();
        let half = Vec3::splat(ITEM_HALF_EXTENT);
        let mut colliders: Vec<Aabb> = Vec::with_capacity(24);

        let mut idx = 0usize;
        while idx < self.dropped_items.len() {
            let mut item = self.dropped_items[idx];
            item.prev_pos = item.pos;
            item.age += dt;
            item.pickup_delay = (item.pickup_delay - dt).max(0.0);

            // 1. Water buoyancy & current drift vs air gravity
            let water_surface = self.voxel_world.sample_fluid_surface_at(item.pos);
            if let Some(sy) = water_surface {
                if item.pos.y - ITEM_HALF_EXTENT < sy {
                    item.in_water = true;
                    let float_target = sy - 0.04;
                    if item.pos.y < float_target {
                        item.vel.y = (item.vel.y + 11.5 * dt).min(1.75);
                    } else {
                        item.vel.y *= (-6.5 * dt).exp();
                    }
                    let current = self.voxel_world.sample_water_current(item.pos);
                    item.vel.x += current.x * 3.2 * dt;
                    item.vel.z += current.z * 3.2 * dt;
                    let drag = (-3.6 * dt).exp();
                    item.vel.x *= drag;
                    item.vel.z *= drag;
                } else {
                    item.in_water = false;
                }
            } else {
                item.in_water = false;
            }
            if !item.in_water {
                item.vel.y = (item.vel.y - 16.0 * dt).max(-22.0);
                let drag = (-0.8 * dt).exp();
                item.vel.x *= drag;
                item.vel.z *= drag;
            }

            // 2. Magnetic pull toward player when pickup_delay has elapsed
            if item.pickup_delay <= 0.0 {
                let to_player = pickup_target - item.pos;
                let dist_sq = to_player.length_squared();
                if dist_sq < ITEM_MAGNET_RADIUS * ITEM_MAGNET_RADIUS && dist_sq > 1e-6 {
                    let dist = dist_sq.sqrt();
                    let t = (1.0 - dist / ITEM_MAGNET_RADIUS).clamp(0.0, 1.0);
                    let pull_speed = 3.2 + 8.0 * t * t;
                    let target_vel = (to_player / dist) * pull_speed;
                    let blend = (10.5 * dt).min(1.0);
                    item.vel = item.vel.lerp(target_vel, blend);
                }
            }

            // 3. Axis-separated 0.28m AABB collision against blocks, composites & sculpted tree colliders
            let delta = item.vel * dt;
            let cur_aabb = Aabb {
                min: item.pos - half,
                max: item.pos + half,
            };
            let expanded = cur_aabb.expanded(delta);
            let search = Aabb {
                min: expanded.min - Vec3::splat(0.18),
                max: expanded.max + Vec3::splat(0.18),
            };
            collect_world_colliders(&self.voxel_world, search, &mut colliders);
            Self::push_item_out_of_solid(&mut item.pos, &colliders);

            let aabb0 = Aabb {
                min: item.pos - half,
                max: item.pos + half,
            };
            let dy = sweep_axis(aabb0, &colliders, 1, delta.y);
            item.pos.y += dy;
            if delta.y < 0.0 && (dy - delta.y).abs() > 1e-4 {
                if item.vel.y < -2.6 && !item.in_water {
                    item.vel.y = -item.vel.y * 0.28;
                    item.on_ground = false;
                } else {
                    item.vel.y = 0.0;
                    item.on_ground = true;
                }
            } else if delta.y > 0.0 && (dy - delta.y).abs() > 1e-4 {
                item.vel.y = 0.0;
                item.on_ground = false;
            } else {
                item.on_ground = false;
            }

            let aabb_y = Aabb {
                min: item.pos - half,
                max: item.pos + half,
            };
            let dx = sweep_axis(aabb_y, &colliders, 0, delta.x);
            item.pos.x += dx;
            if delta.x.abs() > 1e-6 && (dx - delta.x).abs() > 1e-4 {
                item.vel.x *= -0.25;
            }

            let aabb_yx = Aabb {
                min: item.pos - half,
                max: item.pos + half,
            };
            let dz = sweep_axis(aabb_yx, &colliders, 2, delta.z);
            item.pos.z += dz;
            if delta.z.abs() > 1e-6 && (dz - delta.z).abs() > 1e-4 {
                item.vel.z *= -0.25;
            }

            if item.on_ground && !item.in_water {
                let friction = (-11.0 * dt).exp();
                item.vel.x *= friction;
                item.vel.z *= friction;
                if item.vel.x.abs() < 0.015 {
                    item.vel.x = 0.0;
                }
                if item.vel.z.abs() < 0.015 {
                    item.vel.z = 0.0;
                }
            }

            // 4. Collection check (merges into matching hotbar/backpack slots up to 64 or first empty slot)
            let dist_sq_after = (pickup_target - item.pos).length_squared();
            if item.pickup_delay <= 0.0 && dist_sq_after <= ITEM_PICKUP_RADIUS * ITEM_PICKUP_RADIUS {
                let remaining = if is_story {
                    self.add_item_to_inventory(item.block, item.count)
                } else {
                    0
                };
                let picked = item.count.saturating_sub(remaining);
                if picked > 0 {
                    self.pickup_anim_events.push(ItemPickupAnimEvent {
                        block: item.block,
                        count: picked,
                        from_pos: item.pos,
                        bob_phase: item.bob_phase,
                    });
                    self.sound_events.push(SimSoundEvent::ItemPickup {
                        pos: item.pos,
                        stack_count: picked,
                    });
                    if remaining == 0 {
                        self.dropped_items.remove(idx);
                        continue;
                    }
                    item.count = remaining;
                }
            }

            // 5. Despawn timeout or abyss fall safety
            if item.age >= ITEM_DESPAWN_SECS || item.pos.y < (WORLD_MIN_Y as f32 - 16.0) {
                self.dropped_items.remove(idx);
                continue;
            }

            self.dropped_items[idx] = item;
            idx += 1;
        }

        // 6. Periodic nearby stack merging (same BlockId within 1.35 m, up to 64 per stack)
        self.drop_merge_accum += dt;
        if self.drop_merge_accum >= 0.12 {
            self.drop_merge_accum %= 0.12;
            let merge_r2 = ITEM_MERGE_RADIUS * ITEM_MERGE_RADIUS;
            let mut i = 0usize;
            while i < self.dropped_items.len() {
                if self.dropped_items[i].count >= MAX_ITEM_STACK {
                    i += 1;
                    continue;
                }
                let mut j = i + 1;
                while j < self.dropped_items.len() {
                    if self.dropped_items[i].count >= MAX_ITEM_STACK {
                        break;
                    }
                    let same_block = self.dropped_items[i].block == self.dropped_items[j].block;
                    let both_open = self.dropped_items[j].count < MAX_ITEM_STACK;
                    if same_block
                        && both_open
                        && (self.dropped_items[i].pos - self.dropped_items[j].pos).length_squared()
                            <= merge_r2
                    {
                        let space = MAX_ITEM_STACK - self.dropped_items[i].count;
                        let transfer = space.min(self.dropped_items[j].count);
                        self.dropped_items[i].count += transfer;
                        self.dropped_items[i].age =
                            self.dropped_items[i].age.min(self.dropped_items[j].age);
                        self.dropped_items[i].pickup_delay = self.dropped_items[i]
                            .pickup_delay
                            .min(self.dropped_items[j].pickup_delay);
                        self.dropped_items[j].count -= transfer;
                        if self.dropped_items[j].count == 0 {
                            self.dropped_items.remove(j);
                            continue;
                        }
                    }
                    j += 1;
                }
                i += 1;
            }
        }
    }

    fn consume_survival_block(&mut self, block: BlockId) {
        if self.world_meta.game_mode.is_story() {
            let _ = self.consume_from_inventory(block, 1);
        }
    }

    /// Places a sculpted composite block, ground flora plant, fluid, or standard 1m block at the aimed face
    /// across the full inclusive vertical build range `-512..=512`.
    /// Enforces strict anti-overlap against the player's body (for cubes, sculpted composites, and micro-voxels),
    /// blocks overwriting non-replaceable cells, rejects item-only non-placeables (like `BlockId::STICK`),
    /// and prevents embedding blocks into sculpted tree trunks.
    /// In `Story` mode, requires `block_count(block) > 0` and consumes 1 item from slots on success.
    pub fn place_block_at_aim(&mut self, block: BlockId) -> bool {
        let Some(hit) = self.aimed_hit else {
            return false;
        };
        if hit.normal == IVec3::ZERO {
            return false;
        }
        if !block.is_placeable() || (!block.breakable() && !block.is_flora() && !block.is_water()) {
            return false;
        }
        if self.world_meta.game_mode.is_story() && self.block_count(block) == 0 {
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
            if !self.voxel_world.get_block(target_block).replaceable() {
                return false;
            }
            let (bmin, bmax) = micro_cell_aabb(target_block, micro_local);
            if !self.player().can_place_colliders(&[(bmin, bmax)]) {
                return false;
            }
            if self
                .voxel_world
                .set_micro_voxel(target_block, micro_local, block, true)
            {
                self.consume_survival_block(block);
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
            let occupying = self.voxel_world.get_block(hit.place_pos);
            if occupying.is_water() || !occupying.replaceable() {
                return false;
            }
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
            if self
                .voxel_world
                .get_block(base.floor().as_ivec3())
                .is_water()
            {
                return false;
            }
            let seed = ((base.x.to_bits() as u64).wrapping_mul(73856093))
                ^ ((base.z.to_bits() as u64).wrapping_mul(83492791))
                ^ (self.prop_mesh.flora_count() as u64).wrapping_mul(2654435761);
            let inst = self.prop_mesh.add_flora_exact(base, kind, seed);
            self.voxel_world
                .insert_flora_entry(inst.id, inst.aabb_min, inst.aabb_max, block);
            self.props_dirty = true;
            self.consume_survival_block(block);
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

        // Only AIR or WATER may be replaced; never overwrite existing solid blocks or sparse micro-voxel cells
        if !self.voxel_world.get_block(target).replaceable() {
            return false;
        }
        if self.voxel_world.has_micro_block(target) {
            return false;
        }

        // Pouring water places a Minecraft WATER_SOURCE into AIR/flora or steps up inside sealed wells
        if block.is_water() {
            let leftover = self
                .voxel_world
                .add_fluid_mass(target, WATER_SOURCE, true);
            if leftover < WATER_SOURCE {
                self.consume_survival_block(block);
                self.sound_events.push(SimSoundEvent::WaterSplash {
                    pos: target.as_vec3() + Vec3::splat(0.5),
                    intensity: 0.28,
                });
                return true;
            }
            return false;
        }

        // Prevent placing any solid block (full cube OR sculpted composite/subvoxel) overlapping the player
        // or intersecting an existing sculpted tree trunk
        if block.is_solid() {
            let mut boxes = Vec::with_capacity(16);
            block.collect_world_colliders(target, &mut boxes);
            if !self.player().can_place_colliders(&boxes) {
                return false;
            }

            let mut tree_boxes = Vec::with_capacity(16);
            self.voxel_world.tree_cell_boxes(target, &mut tree_boxes);
            if tree_boxes.iter().any(|&(tmin, tmax, _, is_foliage)| {
                !is_foliage
                    && boxes.iter().any(|&(bmin, bmax)| {
                        bmin.x < tmax.x - 1e-3
                            && bmax.x > tmin.x + 1e-3
                            && bmin.y < tmax.y - 1e-3
                            && bmax.y > tmin.y + 1e-3
                            && bmin.z < tmax.z - 1e-3
                            && bmax.z > tmin.z + 1e-3
                    })
            }) {
                return false;
            }
        }

        if self.voxel_world.set_block(target, block, true) {
            if block.is_opaque_full_cube() {
                let vw = &self.voxel_world;
                if self.prop_mesh.refresh_sky_around(target, 3, &|p| vw.sample_sky_light_block(p)) {
                    self.props_dirty = true;
                }
            }
            self.consume_survival_block(block);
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
        let center = IVec3::new(center_cx, center_cy, center_cz);
        if self.stream_settled
            && self.last_stream_center == Some(center)
            && self.last_stream_rd == r
            && self.playground_stamped
        {
            return;
        }
        let wpath = self.world_path();

        let mut needed: Vec<IVec3> = Vec::new();
        for dz in -r..=r {
            for dx in -r..=r {
                if dx * dx + dz * dz > r * r + 1 {
                    continue;
                }
                let local_r = dx.abs().max(dz.abs());
                for cy in [-1, 0, 1] {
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

        let settled = needed.len() <= max_new;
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
        if settled && self.playground_stamped {
            self.last_stream_center = Some(center);
            self.last_stream_rd = r;
            self.stream_settled = true;
        } else {
            self.stream_settled = false;
        }
    }

    pub fn take_unloaded_chunks(&mut self) -> Vec<IVec3> {
        std::mem::take(&mut self.unloaded_chunks)
    }

    /// Scans a coarse local fluid neighborhood around `eye` (`dx, dz in (-12..=12).step_by(2)`,
    /// `dy in -4..=4`) and returns `(proximity: 0.0..=1.0, flow_intensity: 0.0..=1.0, stereo_pan: -1.0..=1.0)`
    /// driven by fluid mass (`get_fluid_mass`) and local current speed (`sample_water_current`).
    pub fn sample_water_ambience(&self, eye: Vec3, right: Vec3) -> (f32, f32, f32) {
        let origin = eye.floor().as_ivec3();
        let right_dir = right.normalize_or_zero();
        let max_dist = 13.5_f32;
        let mut prox_accum = 0.0_f32;
        let mut weight_sum = 0.0_f32;
        let mut pan_accum = 0.0_f32;
        let mut flow_weighted_sum = 0.0_f32;
        let mut max_flow = 0.0_f32;

        for dy in -4..=4 {
            for dz in (-12..=12).step_by(2) {
                for dx in (-12..=12).step_by(2) {
                    let p = origin + IVec3::new(dx, dy, dz);
                    let mass = self.voxel_world.get_fluid_mass(p);
                    if mass == 0 {
                        continue;
                    }
                    let center = p.as_vec3() + Vec3::splat(0.5);
                    let delta = center - eye;
                    let dist = delta.length().max(0.5);
                    if dist > max_dist {
                        continue;
                    }
                    let falloff = (1.0 - dist / max_dist).clamp(0.0, 1.0);
                    let fill = (water_level(mass) as f32 / WATER_SOURCE as f32).clamp(0.25, 1.0);
                    let w = falloff * falloff * fill;
                    prox_accum += w;
                    weight_sum += w;

                    let dir = delta / dist;
                    pan_accum += dir.dot(right_dir) * w;

                    let speed = self.voxel_world.sample_water_current(center).length();
                    let local_flow = (speed / 2.2).clamp(0.0, 1.0);
                    flow_weighted_sum += local_flow * w;
                    max_flow = max_flow.max(local_flow * falloff);
                }
            }
        }

        if weight_sum <= 1e-6 {
            return (0.0, 0.0, 0.0);
        }

        let proximity = (1.0 - (-prox_accum * 0.28).exp()).clamp(0.0, 1.0);
        let flow_intensity =
            (0.55 * (flow_weighted_sum / weight_sum) + 0.45 * max_flow).clamp(0.0, 1.0);
        let stereo_pan = (pan_accum / weight_sum).clamp(-1.0, 1.0);
        (proximity, flow_intensity, stereo_pan)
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
        self.sync_survival_state_to_meta();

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

    /// Number of currently active (non-equilibrium) fluid cells being simulated.
    #[inline]
    pub fn active_fluid_cells(&self) -> usize {
        self.voxel_world.active_fluid_count()
    }

    /// Stamps one of 5 deterministic hydrodynamic showcase scenes near the spawn plaza/pond,
    /// advances the cellular solver to its optimal visual frame, and returns the recommended
    /// camera `(player_feet_pos, yaw_deg, pitch_deg)`.
    ///
    /// Supported demos: `"waterfall"`, `"dam-break"`, `"u-tube"`, `"puddle"`, `"buoyant-wood"`.
    pub fn setup_fluid_demo(&mut self, demo_name: &str) -> Option<([f32; 3], f32, f32)> {
        let base_y = FLAT_SURFACE_Y;
        let aim_camera = |feet: [f32; 3], target: Vec3| -> ([f32; 3], f32, f32) {
            let eye = Vec3::from_array(feet) + Vec3::Y * 1.62;
            let d = target - eye;
            let yaw_deg = d.z.atan2(d.x).to_degrees();
            let horiz = (d.x * d.x + d.z * d.z).sqrt().max(1e-4);
            let pitch_deg = d.y.atan2(horiz).to_degrees().clamp(-80.0, 80.0);
            (feet, yaw_deg, pitch_deg)
        };

        match demo_name.trim().to_ascii_lowercase().as_str() {
            "waterfall" => {
                // Sunlit carved stone aqueduct on the east bank of the woodland pond pouring WEST (-X)
                // across a wide 3-block spillway (`z = 8..=10`) straight down into the deep basin (`x = 10`).
                // Pouring in -X aligns with bottom-up (y, x, z) solver ordering so the spillway lip
                // refills on the exact same tick it falls — zero midair pulsing gaps across 25+ frames!
                for y in base_y..=(base_y + 7) {
                    for z in 6..=12 {
                        for x in 10..=16 {
                            self.voxel_world
                                .set_block(IVec3::new(x, y, z), BlockId::AIR, false);
                        }
                    }
                }
                // Carved stone support pillars anchoring the aqueduct onto the east pond rim
                for dy in 0..=3 {
                    self.voxel_world
                        .set_block(IVec3::new(12, base_y + dy, 7), BlockId::CARVED_PILLAR, false);
                    self.voxel_world
                        .set_block(IVec3::new(12, base_y + dy, 11), BlockId::CARVED_PILLAR, false);
                    self.voxel_world
                        .set_block(IVec3::new(15, base_y + dy, 7), BlockId::CARVED_PILLAR, false);
                    self.voxel_world
                        .set_block(IVec3::new(15, base_y + dy, 11), BlockId::CARVED_PILLAR, false);
                }
                // Sealed back wall (`x = 16`, `z = 7..=11`, `dy = 3..=6`) & elevated reservoir floor (`y = base_y + 3`, `x = 11..=15`)
                for dy in 3..=6 {
                    for z in 7..=11 {
                        let b = if (z + dy) % 2 == 0 {
                            BlockId::MOSSY_STONE
                        } else {
                            BlockId::STONE
                        };
                        self.voxel_world
                            .set_block(IVec3::new(16, base_y + dy, z), b, false);
                    }
                }
                for x in 11..=15 {
                    for z in 7..=11 {
                        self.voxel_world
                            .set_block(IVec3::new(x, base_y + 3, z), BlockId::STONE, false);
                    }
                }
                // Side guide parapets (`z = 7` and `z = 11`, `x = 10..=15`, `dy = 4..=6`) framing the 3-block spillway mouth
                for x in 10..=15 {
                    for dy in 4..=6 {
                        let b = if dy == 6 {
                            BlockId::MOSSY_STONE
                        } else {
                            BlockId::STONE
                        };
                        self.voxel_world
                            .set_block(IVec3::new(x, base_y + dy, 7), b, false);
                        self.voxel_world
                            .set_block(IVec3::new(x, base_y + dy, 11), b, false);
                    }
                }
                // Warm Lantern Posts crowning the spillway shoulders
                self.voxel_world
                    .set_block(IVec3::new(11, base_y + 7, 7), BlockId::LANTERN_POST, false);
                self.voxel_world
                    .set_block(IVec3::new(11, base_y + 7, 11), BlockId::LANTERN_POST, false);

                // Upper aqueduct reservoir (`x = 11..=15`, `z = 8..=10`, `y = base_y + 4..=5`)
                // feeding a continuous Minecraft waterfall curtain down `x = 10` into the deep pond.
                for x in 11..=15 {
                    for z in 8..=10 {
                        self.voxel_world.set_fluid_mass(
                            IVec3::new(x, base_y + 4, z),
                            WATER_SOURCE,
                            true,
                        );
                        self.voxel_world.set_fluid_mass(
                            IVec3::new(x, base_y + 5, z),
                            WATER_SOURCE,
                            true,
                        );
                    }
                }
                for z in 8..=10 {
                    self.voxel_world.set_fluid_mass(
                        IVec3::new(10, base_y + 5, z),
                        WATER_FLOW_MAX,
                        true,
                    );
                    for y in base_y..=(base_y + 4) {
                        self.voxel_world.set_fluid_mass(
                            IVec3::new(10, y, z),
                            WATER_SOURCE | WATER_FALLING_BIT,
                            true,
                        );
                    }
                }
                for _ in 0..4 {
                    self.voxel_world.step_water_flow(512);
                }
                // Stand near the timber pier looking east across the emerald pond straight at the sunlit waterfall
                Some(aim_camera(
                    [3.8, (base_y + 1) as f32 + 0.5, 11.4],
                    Vec3::new(10.5, base_y as f32 + 2.1, 9.2),
                ))
            }

            "dam-break" => {
                // Elevated stone reservoir + open gate + stepped flume discharging a sloped surge wave east
                // with 100% watertight containment walls (zero spill onto surrounding grass!)
                for y in base_y..=(base_y + 6) {
                    for z in 14..=19 {
                        for x in -4..=8 {
                            self.voxel_world.set_block(IVec3::new(x, y, z), BlockId::AIR, false);
                        }
                    }
                }
                // Solid stone bed beneath the entire flume & catch basin
                for z in 15..=18 {
                    for x in -4..=7 {
                        self.voxel_world
                            .set_block(IVec3::new(x, base_y - 1, z), BlockId::STONE, false);
                    }
                }
                // Back reservoir bulkhead (`x = -4`) & downstream catch dam (`x = 7`)
                for z in 15..=18 {
                    for dy in 0..=4 {
                        self.voxel_world
                            .set_block(IVec3::new(-4, base_y + dy, z), BlockId::MOSSY_STONE, false);
                    }
                    for dy in 0..=2 {
                        self.voxel_world
                            .set_block(IVec3::new(7, base_y + dy, z), BlockId::STONE, false);
                    }
                }
                // Elevated reservoir floor (`x = -3..=-1`) & stepped ramp (`x = 0`, `x = 1`)
                for z in 16..=17 {
                    for x in -3..=-1 {
                        self.voxel_world
                            .set_block(IVec3::new(x, base_y, z), BlockId::STONE, false);
                        self.voxel_world
                            .set_block(IVec3::new(x, base_y + 1, z), BlockId::STONE, false);
                    }
                    self.voxel_world
                        .set_block(IVec3::new(0, base_y, z), BlockId::MOSSY_STONE, false);
                    self.voxel_world
                        .set_block(IVec3::new(0, base_y + 1, z), BlockId::STONE, false);
                    self.voxel_world
                        .set_block(IVec3::new(1, base_y, z), BlockId::MOSSY_STONE, false);
                }
                // Rear wall (`z = 15`) & stepped front cutaway wall (`z = 18`) raised >= 1 block above channel floor
                for x in -3..=6 {
                    let rear_h = if x <= 0 { 4 } else { 2 };
                    for dy in 0..=rear_h {
                        self.voxel_world
                            .set_block(IVec3::new(x, base_y + dy, 15), BlockId::STONE, false);
                    }
                    let front_h = if x <= -1 {
                        4
                    } else if x == 0 {
                        3
                    } else if x == 1 {
                        2
                    } else {
                        1
                    };
                    for dy in 0..=front_h {
                        self.voxel_world
                            .set_block(IVec3::new(x, base_y + dy, 18), BlockId::MOSSY_STONE, false);
                    }
                }
                // Fill elevated reservoir (`x = -3..=-1, y = base_y + 2..=3`) with gate open at `x = 0`
                for z in 16..=17 {
                    for x in -3..=-1 {
                        for dy in 2..=3 {
                            self.voxel_world.set_fluid_mass(
                                IVec3::new(x, base_y + dy, z),
                                WATER_SOURCE,
                                true,
                            );
                        }
                    }
                }
                // Advance solver mid-surge so the stepped Minecraft cascade races down the stone flume
                for _ in 0..7 {
                    self.voxel_world.step_water_flow(512);
                }
                Some(aim_camera(
                    [2.2, 21.0, 22.8],
                    Vec3::new(0.8, base_y as f32 + 1.4, 16.5),
                ))
            }

            "u-tube" => {
                // Communicating vessels: twin vertical stone wells (`x = -2..=-1` left head shaft,
                // `x = 1` right rising basin, `z = 15..=16`) separated by a 1-block-thick stone
                // divider (`x = 0`) over a sealed underwater connecting tunnel (`y = base_y`).
                // Left shaft starts filled (`dy = 1..=3`) while the right well starts empty above
                // `base_y`; hydrostatic compression drives water under `x = 0` and raises a bright
                // sunlit turquoise surface cleanly inside the right well with zero grass overflow!
                for y in base_y..=(base_y + 6) {
                    for z in 13..=19 {
                        for x in -4..=4 {
                            self.voxel_world
                                .set_block(IVec3::new(x, y, z), BlockId::AIR, false);
                        }
                    }
                }
                // Watertight stone floor + 2 warm submerged Amber Lanterns illuminating both wells from below
                for z in 14..=17 {
                    for x in -3..=2 {
                        self.voxel_world
                            .set_block(IVec3::new(x, base_y - 1, z), BlockId::STONE, false);
                    }
                }
                self.voxel_world
                    .set_block(IVec3::new(-1, base_y - 1, 15), BlockId::AMBER_LANTERN, false);
                self.voxel_world
                    .set_block(IVec3::new(1, base_y - 1, 16), BlockId::AMBER_LANTERN, false);

                // Perimeter walls & 1-block center divider (`x = 0`):
                // Left head tower rises to `dy = 4` (high hydrostatic head, zero overflow);
                // center divider seals `dy = 1..=4`; right basin outer walls sit at `dy = 2`
                // so bright sunlight shines directly onto the raised turquoise water surface!
                for z in 14..=17 {
                    for x in -3..=2 {
                        let is_left_shaft = (-2..=-1).contains(&x) && (15..=16).contains(&z);
                        let is_right_shaft = x == 1 && (15..=16).contains(&z);
                        if is_left_shaft || is_right_shaft {
                            continue;
                        }
                        let is_center_divider = x == 0 && (15..=16).contains(&z);
                        if is_center_divider {
                            // Low stone weir at `dy = 1` with open spillway sluice at `dy = 2..=3`
                            self.voxel_world
                                .set_block(IVec3::new(x, base_y + 1, z), BlockId::MOSSY_STONE, false);
                        } else {
                            let max_dy = if x <= 0 { 4 } else { 2 };
                            for dy in 0..=max_dy {
                                let b = if dy == max_dy {
                                    BlockId::MOSSY_STONE
                                } else {
                                    BlockId::STONE
                                };
                                self.voxel_world
                                    .set_block(IVec3::new(x, base_y + dy, z), b, false);
                            }
                        }
                    }
                }
                // Seed left reservoir head + infinite spring pair feeding under & through the right lock basin
                for z in 15..=16 {
                    for x in -2..=1 {
                        self.voxel_world.set_fluid_mass(
                            IVec3::new(x, base_y, z),
                            WATER_SOURCE,
                            true,
                        );
                    }
                    for x in -2..=-1 {
                        for dy in 1..=3 {
                            self.voxel_world.set_fluid_mass(
                                IVec3::new(x, base_y + dy, z),
                                WATER_SOURCE,
                                true,
                            );
                        }
                    }
                    // Twin opposite sources flanking the right well bed create a permanent Infinite Spring
                    self.voxel_world.set_fluid_mass(
                        IVec3::new(1, base_y + 1, z),
                        WATER_FLOW_MAX,
                        true,
                    );
                }
                for _ in 0..16 {
                    self.voxel_world.step_water_flow(512);
                }
                Some(aim_camera(
                    [0.0, 21.8, 18.6],
                    Vec3::new(-0.2, base_y as f32 + 1.6, 15.6),
                ))
            }

            "puddle" => {
                // Smooth carved stone pad on the sunlit plaza with a permanent WATER_SOURCE radiating 7..=1 rings
                for z in -1..=3 {
                    for x in -2..=2 {
                        self.voxel_world
                            .set_block(IVec3::new(x, base_y - 1, z), BlockId::STONE, false);
                        self.voxel_world
                            .set_block(IVec3::new(x, base_y, z), BlockId::AIR, false);
                    }
                }
                self.voxel_world
                    .add_fluid_mass(IVec3::new(0, base_y, 1), WATER_SOURCE, true);
                for _ in 0..10 {
                    self.voxel_world.step_water_flow(512);
                }
                Some(aim_camera(
                    [0.5, base_y as f32, 4.6],
                    Vec3::new(0.5, base_y as f32 + 0.08, 1.0),
                ))
            }

            "buoyant-wood" => {
                // Place and shatter WOOD (density 0.72 -> floats!) at (7, base_y, 9) and STONE
                // (density 2.60 -> sinks!) at (9, base_y, 8) centrally over the deep sunlit pond
                let wood_pos = IVec3::new(7, base_y, 9);
                let stone_pos = IVec3::new(9, base_y, 8);
                self.voxel_world.set_block(wood_pos, BlockId::WOOD, false);
                self.voxel_world.set_block(stone_pos, BlockId::STONE, false);
                // Grounded shore stepping stone beneath the vantage camera so view stays rock-steady during settle
                self.voxel_world
                    .set_block(IVec3::new(4, base_y, 12), BlockId::MOSSY_STONE, false);
                self.break_chip_events.clear();

                self.voxel_world.set_block(wood_pos, BlockId::AIR, false);
                self.push_break_chip(
                    Vec3::new(wood_pos.x as f32 + 0.5, base_y as f32 + 0.12, wood_pos.z as f32 + 0.5),
                    BlockId::WOOD,
                    wood_pos,
                    false,
                );
                self.voxel_world.set_block(stone_pos, BlockId::AIR, false);
                self.push_break_chip(
                    Vec3::new(
                        stone_pos.x as f32 + 0.5,
                        base_y as f32 + 0.12,
                        stone_pos.z as f32 + 0.5,
                    ),
                    BlockId::STONE,
                    stone_pos,
                    false,
                );

                Some(aim_camera(
                    [4.5, 17.2, 12.2],
                    Vec3::new(7.9, 15.8, 8.6),
                ))
            }

            _ => None,
        }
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

    #[test]
    fn polished_clearing_has_deep_pond_grounded_bridge_silky_overhang_sky_and_18_items() {
        let sim = test_sim("clearing_polish");

        // Strict catalog size check including Wooden Stick (#24)
        assert_eq!(devand_voxel::ALL_INVENTORY_ITEMS.len(), 19);

        // Pond center is a clean 3-block-deep swimming basin (y = 13..=15) with glowing floor lantern
        for y in (FLAT_SURFACE_Y - 3)..FLAT_SURFACE_Y {
            assert_eq!(
                sim.voxel_world.get_block(IVec3::new(7, y, 9)),
                BlockId::WATER,
                "Pond center at y={y} must be navigable water"
            );
        }
        assert_eq!(
            sim.voxel_world.get_block(IVec3::new(7, FLAT_SURFACE_Y - 4, 8)),
            BlockId::AMBER_LANTERN
        );

        // Old awkward floating mid-air test platforms are gone; grounded ruin bridge arch stands cleanly
        assert_eq!(
            sim.voxel_world.get_block(IVec3::new(-11, FLAT_SURFACE_Y + 4, 19)),
            BlockId::AIR
        );
        assert_eq!(
            sim.voxel_world.get_block(IVec3::new(-11, FLAT_SURFACE_Y + 4, 26)),
            BlockId::AIR
        );
        assert_eq!(
            sim.voxel_world.get_block(IVec3::new(-11, FLAT_SURFACE_Y, 9)),
            BlockId::CARVED_PILLAR
        );

        // Silky overhang skylight under the grounded bridge arch (y = 16, z = 11): smooth partial shade, not pitch black!
        let arch_sky = sim
            .voxel_world
            .sample_sky_light_at(Vec3::new(-8.5, FLAT_SURFACE_Y as f32 + 0.5, 11.5));
        assert!(
            arch_sky >= 0.75 && arch_sky < 1.0,
            "Open-air ruin bridge arch should have silky soft overhang skylight (0.75..1.0), got {arch_sky}"
        );

        // Meanwhile dark enclosed sanctuary back corner remains authentically dim
        let sanctuary_sky = sim
            .voxel_world
            .sample_sky_light_at(Vec3::new(15.5, FLAT_SURFACE_Y as f32 + 3.5, -4.5));
        assert!(
            sanctuary_sky < 0.35,
            "Enclosed sanctuary back corner should stay deeply moody (< 0.35), got {sanctuary_sky}"
        );

        let _ = std::fs::remove_dir_all(sim.worlds_dir());
    }

    #[test]
    fn story_mode_mining_harvesting_finite_stacks_fall_damage_drowning_and_freeplay_rules() {
        let mut sim = test_sim("story_vs_freeplay");
        let dt = 1.0 / 60.0;

        // 1. Default Freeplay: unlimited placement, instant break, full health & air
        assert_eq!(sim.game_mode(), GameMode::Freeplay);
        assert_eq!(sim.player_health(), 20.0);
        assert_eq!(sim.player_air(), 10.0);
        sim.player_mut().flying = true;

        // 2. Switch to Story mode: disables flight immediately & starts with EMPTY hotbar/backpack!
        sim.set_game_mode(GameMode::Story);
        assert_eq!(sim.game_mode(), GameMode::Story);
        assert!(!sim.player().flying, "Switching to Story mode must disable flight");
        assert!(sim.is_inventory_completely_empty());
        assert_eq!(sim.selected_held_block(), BlockId::AIR);
        assert_eq!(sim.block_count(BlockId::WOOD), 0);
        assert_eq!(sim.block_count(BlockId::STONE), 0);

        // Give test materials via slot inventory API (populate slots sequentially from 0)
        sim.give_item(BlockId::WOOD, 6);
        sim.give_item(BlockId::STONE, 8);
        sim.give_item(BlockId::AMBER_LANTERN, 2);
        assert_eq!(sim.block_count(BlockId::WOOD), 6);
        assert_eq!(sim.block_count(BlockId::STONE), 8);
        assert_eq!(sim.block_count(BlockId::AMBER_LANTERN), 2);
        assert_eq!(sim.block_count(BlockId::GRASS), 0);

        // Finite placement rejects blocks with count == 0 and decrements count on placement
        sim.aimed_hit = raycast_world(
            &sim.voxel_world,
            Vec3::new(0.5, 18.0, 12.5),
            Vec3::NEG_Y,
            5.0,
        );
        assert!(
            !sim.place_block_at_aim(BlockId::GRASS),
            "Story mode must reject placing a block with 0 count"
        );
        assert!(sim.place_block_at_aim(BlockId::STONE));
        assert_eq!(sim.block_count(BlockId::STONE), 7);

        // 3. Progressive mining (`step_mining`): Stone takes 1.12s in Story, emits hit sparks + drops item on ground
        let _ = sim.drain_break_chips();
        let _ = sim.drain_hit_sparks();
        let _ = sim.drain_pickup_anims();
        sim.aimed_hit = raycast_world(
            &sim.voxel_world,
            Vec3::new(0.5, 19.0, 12.5),
            Vec3::NEG_Y,
            5.0,
        );
        assert_eq!(sim.aimed_hit.unwrap().block_id, BlockId::STONE);
        assert_eq!(sim.aimed_hardness_secs(), Some(1.12));
        assert!(!sim.step_mining(0.35));
        assert!(
            sim.mining_progress() > 0.28 && sim.mining_progress() < 0.35,
            "0.35 / 1.12 should be ~0.3125, got {}",
            sim.mining_progress()
        );
        assert!(
            sim.mining_hit_pulse() > 0.5,
            "Initial mining strike should trigger hit pulse"
        );
        assert!(
            !sim.drain_hit_sparks().is_empty(),
            "Mining strike should emit tactile MiningHitSparkEvent"
        );
        assert!(!sim.step_mining(0.35));
        assert!(
            sim.mining_progress() > 0.60 && sim.mining_progress() < 0.65,
            "0.70 / 1.12 should be ~0.625, got {}",
            sim.mining_progress()
        );
        assert!(sim.step_mining(0.45), "Stone should finish breaking once >= 1.12s");
        assert_eq!(sim.mining_progress(), 0.0);
        // Breaking in Story spawns a physical ground drop first instead of teleporting into inventory
        assert_eq!(
            sim.block_count(BlockId::STONE),
            7,
            "Stone should sit on the ground during pickup_delay before collection"
        );
        assert_eq!(sim.dropped_items().len(), 1);
        assert_eq!(sim.dropped_items()[0].block, BlockId::STONE);
        assert!(sim.dropped_items()[0].pickup_delay > 0.0);
        // Stand close and tick simulation so pickup_delay expires and magnet collects the drop
        {
            let mut p = sim.player_mut();
            p.pos = Vec3::new(0.5, FLAT_SURFACE_Y as f32, 11.8);
            p.prev_pos = p.pos;
            p.vel = Vec3::ZERO;
        }
        for _ in 0..75 {
            sim.tick(MoveInput::default(), dt, true);
        }
        assert_eq!(
            sim.block_count(BlockId::STONE),
            8,
            "Walking near dropped stone collects it into Story inventory"
        );
        assert!(sim.dropped_items().is_empty());
        let pickup_anims = sim.drain_pickup_anims();
        assert_eq!(pickup_anims.len(), 1);
        assert_eq!(pickup_anims[0].block, BlockId::STONE);
        let chips = sim.drain_break_chips();
        assert_eq!(chips.len(), 1);
        assert_eq!(chips[0].block, BlockId::STONE);
        assert_eq!(chips[0].block_origin, IVec3::new(0, FLAT_SURFACE_Y, 12));
        assert_eq!(chips[0].shatter_res, 4);
        assert!((chips[0].restitution - 0.44).abs() < 1e-4);
        assert_eq!(chips[0].face_tiles, [tiles::STONE; 6]);
        assert!((chips[0].floor_y - FLAT_SURFACE_Y as f32).abs() < 1e-4);

        // Multi-face GRASS chip check (`GRASS_TOP`, `GRASS_SIDE`, `DIRT`) + ground drop pickup
        sim.voxel_world
            .set_block(IVec3::new(0, FLAT_SURFACE_Y - 1, 12), BlockId::GRASS, false);
        sim.aimed_hit = raycast_world(
            &sim.voxel_world,
            Vec3::new(0.5, 18.0, 12.5),
            Vec3::NEG_Y,
            5.0,
        );
        assert_eq!(sim.aimed_hit.unwrap().block_id, BlockId::GRASS);
        assert!(sim.break_aimed_block());
        assert_eq!(sim.block_count(BlockId::GRASS), 0);
        assert_eq!(sim.dropped_items().len(), 1);
        for _ in 0..75 {
            sim.tick(MoveInput::default(), dt, true);
        }
        assert_eq!(sim.block_count(BlockId::GRASS), 1);
        let grass_chips = sim.drain_break_chips();
        assert_eq!(
            grass_chips[0].face_tiles,
            [
                tiles::GRASS_SIDE,
                tiles::GRASS_SIDE,
                tiles::GRASS_TOP,
                tiles::DIRT,
                tiles::GRASS_SIDE,
                tiles::GRASS_SIDE,
            ]
        );

        // 4. Fall damage in Story mode: high drop (>12 m/s impact) reduces player_health
        {
            let mut p = sim.player_mut();
            p.pos = Vec3::new(0.5, FLAT_SURFACE_Y as f32 + 8.0, 16.5);
            p.prev_pos = p.pos;
            p.vel = Vec3::ZERO;
            p.on_ground = false;
        }
        for _ in 0..70 {
            sim.tick(MoveInput::default().with_fly_toggle(true), dt, true);
            assert!(!sim.player().flying, "Story tick must strictly prevent flight");
        }
        let health_after_fall = sim.player_health();
        assert!(
            health_after_fall < 20.0 && health_after_fall > 0.0,
            "High fall in Story mode must deal fall damage (health={health_after_fall})"
        );

        // 5. Underwater air drain & gentle surface refill + regeneration
        {
            let mut p = sim.player_mut();
            p.pos = Vec3::new(7.5, FLAT_SURFACE_Y as f32 - 3.0, 9.0);
            p.prev_pos = p.pos;
            p.vel = Vec3::ZERO;
        }
        for _ in 0..180 {
            sim.tick(MoveInput::default(), dt, true);
        }
        assert!(
            sim.player_air() < 8.0,
            "Staying submerged in Story mode must drain breath (air={})",
            sim.player_air()
        );

        // Persist survival counts via save_world and verify world_meta sync
        let _ = sim.save_world();
        assert!(sim
            .world_meta
            .survival_counts
            .iter()
            .any(|(k, c)| k == "stone" && *c == 8));

        // Switching back to Freeplay restores full health & air
        sim.set_game_mode(GameMode::Freeplay);
        assert_eq!(sim.player_health(), 20.0);
        assert_eq!(sim.player_air(), 10.0);

        let _ = std::fs::remove_dir_all(sim.worlds_dir());
    }

    #[test]
    fn block_hardness_progression_in_story_and_freeplay_and_preview() {
        let mut sim = test_sim("hardness_modes");

        // Place blocks with distinct BlockDef hardness values side-by-side
        let dirt_pos = IVec3::new(2, FLAT_SURFACE_Y, 12);
        let wood_pos = IVec3::new(3, FLAT_SURFACE_Y, 12);
        let stone_pos = IVec3::new(4, FLAT_SURFACE_Y, 12);
        let post_pos = IVec3::new(5, FLAT_SURFACE_Y, 12);
        sim.voxel_world.set_block(dirt_pos, BlockId::DIRT, false);
        sim.voxel_world.set_block(wood_pos, BlockId::WOOD, false);
        sim.voxel_world.set_block(stone_pos, BlockId::STONE, false);
        sim.voxel_world.set_block(post_pos, BlockId::LANTERN_POST, false);

        let aim_top = |sim: &mut TesseraSim, p: IVec3| {
            sim.aimed_hit = raycast_world(
                &sim.voxel_world,
                Vec3::new(p.x as f32 + 0.5, p.y as f32 + 2.5, p.z as f32 + 0.5),
                Vec3::NEG_Y,
                5.0,
            );
        };

        // 1. Freeplay breaks Dirt, Stone, Wood, and Composites INSTANTLY (1 tick, 0 ground drops)
        assert_eq!(sim.game_mode(), GameMode::Freeplay);
        aim_top(&mut sim, dirt_pos);
        assert_eq!(sim.aimed_hardness_secs(), Some(0.34));
        assert!(
            sim.step_mining(1.0 / 60.0),
            "Dirt must break instantaneously in Freeplay"
        );
        assert_eq!(sim.voxel_world.get_block(dirt_pos), BlockId::AIR);
        assert!(
            sim.dropped_items().is_empty(),
            "Freeplay break must not clutter the ground with dropped items"
        );

        aim_top(&mut sim, stone_pos);
        assert_eq!(sim.aimed_hardness_secs(), Some(1.12));
        assert!(
            sim.step_mining(1.0 / 60.0),
            "Stone must break instantaneously in Freeplay"
        );
        assert_eq!(sim.voxel_world.get_block(stone_pos), BlockId::AIR);
        assert!(sim.dropped_items().is_empty());

        // Preview clamp check (0.0..=0.99)
        sim.set_mining_progress_preview(1.5);
        assert!((sim.mining_progress() - 0.99).abs() < 1e-6);
        sim.set_mining_progress_preview(0.42);
        assert!((sim.mining_progress() - 0.42).abs() < 1e-6);

        // 2. Story mode uses 1.0x full BlockDef hardness (LANTERN_POST = 1.30s > WOOD = 0.65s)
        sim.set_game_mode(GameMode::Story);
        aim_top(&mut sim, wood_pos);
        assert_eq!(sim.aimed_hardness_secs(), Some(0.65));
        assert!(!sim.step_mining(0.35));
        // Switching aim to LANTERN_POST resets mining progress immediately
        aim_top(&mut sim, post_pos);
        assert!(!sim.step_mining(0.10));
        assert!(
            sim.mining_progress() < 0.15,
            "Switching target in Story must reset mining progress (got {})",
            sim.mining_progress()
        );
        aim_top(&mut sim, wood_pos);
        assert!(!sim.step_mining(0.35));
        assert!(sim.step_mining(0.35), "Wood breaks in 0.65s in Story mode");
        assert_eq!(sim.voxel_world.get_block(wood_pos), BlockId::AIR);
        assert_eq!(sim.dropped_items().len(), 1);
        assert_eq!(sim.dropped_items()[0].block, BlockId::WOOD);

        aim_top(&mut sim, post_pos);
        assert_eq!(sim.aimed_hardness_secs(), Some(1.30));
        assert!(!sim.step_mining(0.65));
        assert!(
            sim.mining_progress() > 0.48 && sim.mining_progress() < 0.52,
            "LANTERN_POST at 0.65s / 1.30s should be ~0.50, got {}",
            sim.mining_progress()
        );
        assert!(!sim.step_mining(0.55));
        assert!(sim.step_mining(0.15), "LANTERN_POST breaks once >= 1.30s");
        let chips = sim.drain_break_chips();
        let last_chip = chips.last().expect("LANTERN_POST should emit enriched chip");
        assert_eq!(last_chip.block, BlockId::LANTERN_POST);
        assert_eq!(last_chip.block_origin, post_pos);
        assert_eq!(last_chip.shatter_res, 3);
        assert!((last_chip.restitution - 0.40).abs() < 1e-4);

        // Bedrock returns None for aimed_hardness_secs (cannot break even in Freeplay)
        sim.set_game_mode(GameMode::Freeplay);
        sim.aimed_hit = Some(RaycastHit {
            block_pos: IVec3::new(0, WORLD_MIN_Y, 0),
            place_pos: IVec3::new(0, WORLD_MIN_Y + 1, 0),
            normal: IVec3::Y,
            block_id: BlockId::STONE,
            is_tree: false,
            distance: 2.0,
            hit_point: Vec3::new(0.5, WORLD_MIN_Y as f32 + 1.0, 0.5),
            selection_min: Vec3::new(0.0, WORLD_MIN_Y as f32, 0.0),
            selection_max: Vec3::new(1.0, WORLD_MIN_Y as f32 + 1.0, 1.0),
            flora_id: None,
            micro_cell: None,
            micro_place_cell: None,
        });
        assert_eq!(sim.aimed_hardness_secs(), None);
        assert!(!sim.step_mining(5.0));

        let _ = std::fs::remove_dir_all(sim.worlds_dir());
    }

    #[test]
    fn dropped_items_physics_pickup_delay_stack_merging_buoyancy_and_q_toss() {
        let mut sim = test_sim("dropped_items_full");
        let dt = 1.0 / 60.0;
        sim.set_game_mode(GameMode::Story);

        // Park player away from test drop zone so magnet does not interfere with resting/merging checks
        {
            let mut p = sim.player_mut();
            p.pos = Vec3::new(-10.0, FLAT_SURFACE_Y as f32, 10.5);
            p.prev_pos = p.pos;
            p.vel = Vec3::ZERO;
        }

        // 1. Gravity + AABB ground collision + nearby stack merging (same block merges, different stays separate)
        let drop_zone = Vec3::new(2.5, FLAT_SURFACE_Y as f32 + 1.8, 14.5);
        sim.spawn_dropped_item_at(BlockId::WOOD, 5, drop_zone, Vec3::ZERO, 0.45);
        sim.spawn_dropped_item_at(
            BlockId::WOOD,
            4,
            drop_zone + Vec3::new(0.6, 0.0, 0.2),
            Vec3::ZERO,
            0.45,
        );
        sim.spawn_dropped_item_at(
            BlockId::STONE,
            3,
            drop_zone + Vec3::new(0.3, 0.0, -0.2),
            Vec3::ZERO,
            0.45,
        );
        // Also test MAX_ITEM_STACK (64) split cap: 50 + 30 -> 64 + 16
        let cap_zone = Vec3::new(-4.5, FLAT_SURFACE_Y as f32 + 1.2, 18.5);
        sim.spawn_dropped_item_at(BlockId::DIRT, 50, cap_zone, Vec3::ZERO, 0.45);
        sim.spawn_dropped_item_at(
            BlockId::DIRT,
            30,
            cap_zone + Vec3::new(0.4, 0.0, 0.0),
            Vec3::ZERO,
            0.45,
        );

        for _ in 0..90 {
            sim.tick(MoveInput::default(), dt, true);
        }

        let wood_drops: Vec<&DroppedItem> = sim
            .dropped_items()
            .iter()
            .filter(|d| d.block == BlockId::WOOD)
            .collect();
        assert_eq!(wood_drops.len(), 1, "Two nearby WOOD drops must merge into one stack");
        assert_eq!(wood_drops[0].count, 9);
        assert!(
            wood_drops[0].on_ground,
            "Dropped item must settle on flat ground"
        );
        assert!(
            (wood_drops[0].pos.y - (FLAT_SURFACE_Y as f32 + ITEM_HALF_EXTENT)).abs() < 0.05,
            "Resting height should match ground + half_extent, got {}",
            wood_drops[0].pos.y
        );

        let stone_drops: Vec<&DroppedItem> = sim
            .dropped_items()
            .iter()
            .filter(|d| d.block == BlockId::STONE)
            .collect();
        assert_eq!(stone_drops.len(), 1);
        assert_eq!(stone_drops[0].count, 3);

        let mut dirt_counts: Vec<u32> = sim
            .dropped_items()
            .iter()
            .filter(|d| d.block == BlockId::DIRT)
            .map(|d| d.count)
            .collect();
        dirt_counts.sort();
        assert_eq!(
            dirt_counts,
            vec![16, 64],
            "Merging 50 + 30 must cap at MAX_ITEM_STACK (64) with 16 remaining"
        );

        // 2. Water buoyancy in the woodland pond
        let pond_pos = Vec3::new(7.5, FLAT_SURFACE_Y as f32 - 2.6, 9.0);
        let water_id = sim.spawn_dropped_item_at(BlockId::AMBER_LANTERN, 1, pond_pos, Vec3::ZERO, 0.45);
        for _ in 0..90 {
            sim.tick(MoveInput::default(), dt, true);
        }
        let floating = sim
            .dropped_items()
            .iter()
            .find(|d| d.id == water_id)
            .expect("Pond drop should still exist");
        assert!(floating.in_water, "Drop in pond should detect water");
        assert!(
            floating.pos.y > pond_pos.y + 0.8,
            "Buoyancy must lift submerged drop toward water surface (start={}, now={})",
            pond_pos.y,
            floating.pos.y
        );

        // 3. Q single-item toss and Ctrl+Q full-stack toss + aimed_dropped_item label lookup
        sim.give_item(BlockId::STONE, 8);
        let _ = sim.drain_sound_events();
        assert_eq!(sim.block_count(BlockId::STONE), 8);
        assert!(sim.drop_held_item(BlockId::STONE, false));
        assert_eq!(sim.block_count(BlockId::STONE), 7);
        let last = sim.dropped_items().last().unwrap();
        assert_eq!(last.block, BlockId::STONE);
        assert_eq!(last.count, 1);
        assert!((last.pickup_delay - THROWN_DROP_PICKUP_DELAY).abs() < 1e-4);
        assert!(sim
            .drain_sound_events()
            .iter()
            .any(|e| matches!(e, SimSoundEvent::ItemDrop { .. })));

        assert!(sim.drop_held_item(BlockId::STONE, true));
        assert_eq!(sim.block_count(BlockId::STONE), 0);
        assert_eq!(sim.dropped_items().last().unwrap().count, 7);
        assert!(
            !sim.drop_held_item(BlockId::STONE, false),
            "Cannot drop Stone when count == 0 in Story mode"
        );

        // Aiming directly at the resting WOOD stack from -X (unobstructed by STONE) finds it via aimed_dropped_item
        let target_pos = sim
            .dropped_items()
            .iter()
            .find(|d| d.block == BlockId::WOOD)
            .unwrap()
            .pos;
        let eye = target_pos + Vec3::new(-1.8, 1.2, 0.0);
        let dir = ((target_pos + Vec3::Y * 0.08) - eye).normalize();
        sim.aimed_hit = None;
        let aimed = sim.aimed_dropped_item(eye, dir, 5.0);
        assert_eq!(aimed.map(|d| (d.block, d.count)), Some((BlockId::WOOD, 9)));

        let _ = std::fs::remove_dir_all(sim.worlds_dir());
    }

    #[test]
    fn strict_placement_anti_overlap_composites_micro_water_and_overhead_slab() {
        let mut sim = test_sim("strict_placement");

        // Stand player solidly at (4.5, 16.0, 12.5) -> occupies cells (4, 16, 12) and (4, 17, 12), head at 17.80
        {
            let mut p = sim.player_mut();
            p.pos = Vec3::new(4.5, FLAT_SURFACE_Y as f32, 12.5);
            p.prev_pos = p.pos;
            p.vel = Vec3::ZERO;
        }

        let make_place_hit = |target: IVec3, normal: IVec3| RaycastHit {
            block_pos: target - normal,
            place_pos: target,
            normal,
            block_id: BlockId::GRASS,
            is_tree: false,
            distance: 2.0,
            hit_point: target.as_vec3() + Vec3::splat(0.5),
            selection_min: (target - normal).as_vec3(),
            selection_max: (target - normal).as_vec3() + Vec3::ONE,
            flora_id: None,
            micro_cell: None,
            micro_place_cell: Some(IVec3::new(4, 2, 4)),
        };

        // 1. Reject placing full cube AND every sculpted composite/subvoxel overlapping player's feet/body
        let feet_cell = IVec3::new(4, FLAT_SURFACE_Y, 12);
        sim.aimed_hit = Some(make_place_hit(feet_cell, IVec3::Y));
        for block in [
            BlockId::STONE,
            BlockId::STONE_SLAB,
            BlockId::CARVED_PILLAR,
            BlockId::LANTERN_POST,
            BlockId::BRANCH_CLUSTER,
        ] {
            assert!(
                !sim.place_block_at_aim(block),
                "Placing {:?} inside player's feet cell MUST be rejected",
                block
            );
            assert_eq!(sim.voxel_world.get_block(feet_cell), BlockId::AIR);
        }

        // Also reject overlapping legacy 0.125m micro-voxel inside player's legs
        assert!(
            !sim.place_block_at_aim(BlockId::MICRO_STONE),
            "Placing MICRO_STONE overlapping player legs MUST be rejected"
        );
        assert!(!sim.voxel_world.has_micro_block(feet_cell));

        // Reject torso/head cell overlap too
        let head_cell = IVec3::new(4, FLAT_SURFACE_Y + 1, 12);
        sim.aimed_hit = Some(make_place_hit(head_cell, IVec3::X));
        for block in [
            BlockId::STONE,
            BlockId::CARVED_PILLAR,
            BlockId::LANTERN_POST,
            BlockId::BRANCH_CLUSTER,
        ] {
            assert!(
                !sim.place_block_at_aim(block),
                "Placing {:?} inside player's head cell MUST be rejected",
                block
            );
        }

        // Reject invalid AIR placement & overwriting an existing non-replaceable block
        let solid_ground = IVec3::new(4, FLAT_SURFACE_Y - 1, 12);
        sim.aimed_hit = Some(make_place_hit(solid_ground, IVec3::Y));
        assert!(
            !sim.place_block_at_aim(BlockId::STONE),
            "Must never overwrite an existing non-replaceable block"
        );
        sim.aimed_hit = Some(make_place_hit(IVec3::new(6, FLAT_SURFACE_Y, 12), IVec3::Y));
        assert!(!sim.place_block_at_aim(BlockId::AIR), "AIR cannot be placed");

        // 2. Allow placing a non-overlapping micro-voxel beside the player
        assert!(
            sim.place_block_at_aim(BlockId::MICRO_STONE),
            "Non-overlapping micro-voxel placement should succeed"
        );
        assert!(sim.voxel_world.has_micro_block(IVec3::new(6, FLAT_SURFACE_Y, 12)));

        // Reject placing a full block on top of an occupied micro-voxel cell
        assert!(
            !sim.place_block_at_aim(BlockId::STONE),
            "Must not place a 1m block over an occupied micro-voxel cell"
        );

        // 3. Allow placing STONE_SLAB directly above the player's head (y = 18 > head 17.80)
        let above_head = IVec3::new(4, FLAT_SURFACE_Y + 2, 12);
        sim.aimed_hit = Some(make_place_hit(above_head, IVec3::X));
        assert!(
            sim.place_block_at_aim(BlockId::STONE_SLAB),
            "Placing STONE_SLAB above player's head (y=18) MUST be allowed"
        );
        assert_eq!(sim.voxel_world.get_block(above_head), BlockId::STONE_SLAB);

        // 4. Allow replacing WATER in the pond with a solid block, while rejecting flora inside WATER
        let pond_water = IVec3::new(7, FLAT_SURFACE_Y - 1, 9);
        assert_eq!(sim.voxel_world.get_block(pond_water), BlockId::WATER);
        sim.aimed_hit = Some(make_place_hit(pond_water, IVec3::Y));
        assert!(
            !sim.place_block_at_aim(BlockId::FERN),
            "Ground flora must not be placed inside WATER"
        );
        assert!(
            sim.place_block_at_aim(BlockId::STONE),
            "Solid blocks MUST be allowed to replace WATER"
        );
        assert_eq!(sim.voxel_world.get_block(pond_water), BlockId::STONE);

        // 5. Reject embedding a solid block inside a sculpted tree trunk cell
        let trunk_cell = *sim
            .voxel_world
            .tree_cells
            .iter()
            .find_map(|(pos, boxes)| {
                if pos.y == FLAT_SURFACE_Y && boxes.iter().any(|&(_, _, _, is_foliage)| !is_foliage)
                {
                    Some(pos)
                } else {
                    None
                }
            })
            .expect("Woodland grove should have a trunk cell at surface Y");
        sim.aimed_hit = Some(make_place_hit(trunk_cell, IVec3::Y));
        assert!(
            !sim.place_block_at_aim(BlockId::STONE),
            "Solid block placement inside an existing tree trunk cell MUST be rejected"
        );

        let _ = std::fs::remove_dir_all(sim.worlds_dir());
    }

    #[test]
    fn minecraft_water_pond_sources_well_pouring_dam_flow_drainage_and_chips() {
        let mut sim = test_sim("mc_water");
        let base_y = FLAT_SURFACE_Y;

        // 1. Stamped woodland pond starts at tranquil WATER_SOURCE with 0 active cells
        assert_eq!(
            sim.active_fluid_cells(),
            0,
            "Initial woodland pond should start at rest with 0 active fluid cells"
        );
        for d in 1..=3 {
            assert_eq!(
                sim.voxel_world.get_fluid_mass(IVec3::new(7, base_y - d, 9)),
                WATER_SOURCE
            );
        }

        // 2. Continuous RMB water pouring into a watertight 1x1x4 stone well fills permanent sources
        let well_x = 0;
        let well_z = 19;
        sim.voxel_world
            .set_block(IVec3::new(well_x, base_y - 1, well_z), BlockId::STONE, false);
        for dy in 0..4 {
            for (dx, dz) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
                sim.voxel_world.set_block(
                    IVec3::new(well_x + dx, base_y + dy, well_z + dz),
                    BlockId::STONE,
                    false,
                );
            }
            sim.voxel_world
                .set_block(IVec3::new(well_x, base_y + dy, well_z), BlockId::AIR, false);
        }

        let well_target = IVec3::new(well_x, base_y, well_z);
        sim.set_game_mode(GameMode::Story);
        sim.add_survival_block(BlockId::WATER, 3);
        let mass_before_pour = sim.voxel_world.total_fluid_mass();
        let _ = sim.drain_sound_events();

        sim.aimed_hit = Some(RaycastHit {
            block_pos: IVec3::new(well_x, base_y - 1, well_z),
            place_pos: well_target,
            normal: IVec3::Y,
            block_id: BlockId::STONE,
            is_tree: false,
            distance: 2.0,
            hit_point: Vec3::new(well_x as f32 + 0.5, base_y as f32, well_z as f32 + 0.5),
            selection_min: IVec3::new(well_x, base_y - 1, well_z).as_vec3(),
            selection_max: IVec3::new(well_x, base_y - 1, well_z).as_vec3() + Vec3::ONE,
            flora_id: None,
            micro_cell: None,
            micro_place_cell: None,
        });
        assert!(sim.place_block_at_aim(BlockId::WATER));
        assert!(
            sim.place_block_at_aim(BlockId::WATER),
            "Pouring a 2nd WATER source onto existing WATER inside a well must fill up +Y"
        );
        assert!(sim.place_block_at_aim(BlockId::WATER));
        assert_eq!(sim.block_count(BlockId::WATER), 0);
        assert_eq!(
            sim.voxel_world.total_fluid_mass() - mass_before_pour,
            (WATER_SOURCE as u64) * 3,
            "Three poured sources must add 3 * WATER_SOURCE levels inside sealed 1x1 well"
        );
        let pour_sounds = sim.drain_sound_events();
        let splash_count = pour_sounds
            .iter()
            .filter(|e| matches!(e, SimSoundEvent::WaterSplash { intensity, .. } if (*intensity - 0.28).abs() < 1e-4))
            .count();
        assert_eq!(splash_count, 3);

        // 3. Channel dam release & full drainage on re-plugging source
        sim.set_game_mode(GameMode::Freeplay);
        let ch_z = 24;
        for x in -1..=9 {
            for z in (ch_z - 1)..=(ch_z + 1) {
                sim.voxel_world
                    .set_block(IVec3::new(x, base_y - 1, z), BlockId::STONE, false);
                for dy in 0..=2 {
                    let is_wall = x == -1 || x == 9 || z == ch_z - 1 || z == ch_z + 1;
                    let b = if is_wall { BlockId::STONE } else { BlockId::AIR };
                    sim.voxel_world.set_block(IVec3::new(x, base_y + dy, z), b, false);
                }
            }
        }
        sim.voxel_world
            .set_block(IVec3::new(1, base_y, ch_z), BlockId::STONE, false);
        sim.voxel_world
            .set_fluid_mass(IVec3::new(0, base_y, ch_z), WATER_SOURCE, false);

        // Breach gate at x = 1: source at x = 0 flows 7 blocks downstream (x = 1..=7)
        sim.voxel_world
            .set_block(IVec3::new(1, base_y, ch_z), BlockId::AIR, true);
        for _ in 0..16 {
            sim.voxel_world.step_water_flow(512);
        }
        assert_eq!(sim.voxel_world.get_fluid_mass(IVec3::new(1, base_y, ch_z)), 7);
        assert_eq!(sim.voxel_world.get_fluid_mass(IVec3::new(7, base_y, ch_z)), 1);
        assert_eq!(sim.voxel_world.get_fluid_mass(IVec3::new(8, base_y, ch_z)), 0);

        // Plug source at (0, base_y, ch_z) with STONE -> entire downstream stream drains to 0!
        let wet_cell = IVec3::new(0, base_y, ch_z);
        assert!(devand_voxel::fluid::is_water_source(
            sim.voxel_world.get_fluid_mass(wet_cell)
        ));
        sim.aimed_hit = Some(RaycastHit {
            block_pos: IVec3::new(0, base_y - 1, ch_z),
            place_pos: wet_cell,
            normal: IVec3::Y,
            block_id: BlockId::STONE,
            is_tree: false,
            distance: 2.0,
            hit_point: Vec3::new(0.5, base_y as f32, ch_z as f32 + 0.5),
            selection_min: IVec3::new(0, base_y - 1, ch_z).as_vec3(),
            selection_max: IVec3::new(0, base_y - 1, ch_z).as_vec3() + Vec3::ONE,
            flora_id: None,
            micro_cell: None,
            micro_place_cell: None,
        });
        assert!(sim.place_block_at_aim(BlockId::STONE));
        assert_eq!(sim.voxel_world.get_block(wet_cell), BlockId::STONE);
        for _ in 0..24 {
            sim.voxel_world.step_water_flow(512);
        }
        for x in 1..=7 {
            assert_eq!(
                sim.voxel_world.get_fluid_mass(IVec3::new(x, base_y, ch_z)),
                0,
                "Plugging channel source must drain x={x} cleanly to 0"
            );
        }

        // 5. BreakChipEvent carries physical density & water_surface_y (finite over pond, -inf on dry land)
        let _ = sim.drain_break_chips();
        let over_pond = IVec3::new(7, base_y, 9);
        sim.voxel_world.set_block(over_pond, BlockId::WOOD, false);
        sim.aimed_hit = raycast_world(
            &sim.voxel_world,
            Vec3::new(7.5, base_y as f32 + 2.5, 9.5),
            Vec3::NEG_Y,
            5.0,
        );
        assert!(sim.break_aimed_block());

        let dry_pos = IVec3::new(0, base_y, 12);
        sim.voxel_world.set_block(dry_pos, BlockId::STONE, false);
        sim.aimed_hit = raycast_world(
            &sim.voxel_world,
            Vec3::new(0.5, base_y as f32 + 2.5, 12.5),
            Vec3::NEG_Y,
            5.0,
        );
        assert!(sim.break_aimed_block());

        let chips = sim.drain_break_chips();
        assert_eq!(chips.len(), 2);
        assert!((chips[0].density - BlockId::WOOD.density()).abs() < 1e-4);
        assert!(
            chips[0].water_surface_y.is_finite() && chips[0].water_surface_y > (base_y - 1) as f32,
            "WOOD broken over pond must carry finite pond water_surface_y, got {}",
            chips[0].water_surface_y
        );
        assert!((chips[1].density - BlockId::STONE.density()).abs() < 1e-4);
        assert!(
            chips[1].water_surface_y == f32::NEG_INFINITY,
            "STONE broken over dry plaza must carry f32::NEG_INFINITY water_surface_y"
        );

        let _ = std::fs::remove_dir_all(sim.worlds_dir());
    }

    #[test]
    fn fluid_demos_stamp_clean_states_and_valid_cameras() {
        let base_y = FLAT_SURFACE_Y;
        for name in ["waterfall", "dam-break", "u-tube", "puddle", "buoyant-wood"] {
            let mut sim = test_sim(&format!("demo_{}", name.replace('-', "_")));
            let cam = sim
                .setup_fluid_demo(name)
                .unwrap_or_else(|| panic!("setup_fluid_demo({name}) must return Some"));
            assert!(cam.0.iter().all(|v| v.is_finite()) && cam.1.is_finite() && cam.2.is_finite());

            match name {
                "waterfall" => {
                    for phase in 0..2 {
                        if phase == 1 {
                            for _ in 0..8 {
                                sim.voxel_world.step_water_flow(512);
                            }
                        }
                        for z in 8..=10 {
                            for dy in 1..=5 {
                                assert!(
                                    sim.voxel_world.get_fluid_mass(IVec3::new(10, base_y + dy, z)) > 0,
                                    "Waterfall curtain had midair gap at phase={phase}, z={z}, dy={dy}"
                                );
                            }
                        }
                    }
                }
                "dam-break" => {
                    assert!(
                        sim.voxel_world.get_fluid_mass(IVec3::new(1, base_y + 1, 16)) > 0
                            || sim.voxel_world.get_fluid_mass(IVec3::new(2, base_y, 16)) > 0,
                        "Dam-break demo should have a surging wave flowing down the stepped ramp"
                    );
                    for x in -4..=7 {
                        for dy in 0..=4 {
                            assert_eq!(
                                sim.voxel_world.get_fluid_mass(IVec3::new(x, base_y + dy, 19)),
                                0,
                                "Dam-break water MUST NOT spill outside front wall at x={x}, dy={dy}"
                            );
                            assert_eq!(
                                sim.voxel_world.get_fluid_mass(IVec3::new(x, base_y + dy, 14)),
                                0,
                                "Dam-break water MUST NOT spill outside rear wall at x={x}, dy={dy}"
                            );
                        }
                    }
                }
                "u-tube" => {
                    assert!(
                        sim.voxel_world.get_fluid_mass(IVec3::new(1, base_y, 15)) > 0
                            && sim.voxel_world.get_fluid_mass(IVec3::new(1, base_y + 1, 15)) > 0,
                        "Lock channel / spring demo must fill right basin smoothly"
                    );
                    for dy in 0..=5 {
                        for x in -4..=3 {
                            assert_eq!(
                                sim.voxel_world.get_fluid_mass(IVec3::new(x, base_y + dy, 18)),
                                0,
                            );
                            assert_eq!(
                                sim.voxel_world.get_fluid_mass(IVec3::new(x, base_y + dy, 13)),
                                0,
                            );
                        }
                    }
                }
                "puddle" => {
                    let spread_cells = (-2..=2)
                        .flat_map(|x| (-1..=3).map(move |z| IVec3::new(x, base_y, z)))
                        .filter(|&p| sim.voxel_world.get_fluid_mass(p) > 0)
                        .count();
                    assert!(
                        spread_cells >= 4,
                        "Puddle demo should spread into a thin multi-cell film (got {spread_cells})"
                    );
                }
                "buoyant-wood" => {
                    let chips = sim.drain_break_chips();
                    assert_eq!(chips.len(), 2);
                    assert_eq!(chips[0].block, BlockId::WOOD);
                    assert!(chips[0].density < 0.95 && chips[0].water_surface_y.is_finite());
                    assert_eq!(chips[1].block, BlockId::STONE);
                    assert!(chips[1].density >= 0.95 && chips[1].water_surface_y.is_finite());
                }
                _ => {}
            }
            let _ = std::fs::remove_dir_all(sim.worlds_dir());
        }

        let mut sim = test_sim("demo_unknown");
        assert!(sim.setup_fluid_demo("nonexistent").is_none());
        let _ = std::fs::remove_dir_all(sim.worlds_dir());
    }

    #[test]
    fn v094_mining_block_hit_water_ambience_and_valley_hills() {
        let mut sim = test_sim("v094_audio_hills");
        let base_y = FLAT_SURFACE_Y;

        // 1. Progressive BlockHit sound emission during multi-tick STONE mining (Story mode, hardness = 1.12s)
        let stone_pos = IVec3::new(3, base_y, 12);
        sim.voxel_world.set_block(stone_pos, BlockId::STONE, false);
        sim.set_game_mode(GameMode::Story);
        sim.aimed_hit = raycast_world(
            &sim.voxel_world,
            Vec3::new(
                stone_pos.x as f32 + 0.5,
                stone_pos.y as f32 + 2.5,
                stone_pos.z as f32 + 0.5,
            ),
            Vec3::NEG_Y,
            5.0,
        );
        let _ = sim.drain_sound_events();

        let mut hit_progresses = Vec::new();
        let mut broke = false;
        for _ in 0..24 {
            if sim.step_mining(0.06) {
                broke = true;
            }
            for ev in sim.drain_sound_events() {
                if let SimSoundEvent::BlockHit {
                    block, progress, ..
                } = ev
                {
                    assert_eq!(block, BlockId::STONE);
                    hit_progresses.push(progress);
                }
            }
            if broke {
                break;
            }
        }
        assert!(broke, "STONE should break after ~1.12s in Story mode");
        assert!(
            hit_progresses.len() >= 3,
            "Multi-tick STONE mining must emit initial + periodic BlockHit sounds (got {hit_progresses:?})"
        );
        assert!(
            hit_progresses.windows(2).all(|w| w[1] > w[0]),
            "BlockHit progress must increase monotonically: {hit_progresses:?}"
        );

        // Instant flora breaks (hardness <= 0.14s) must NOT spam BlockHit events
        let fern_kind = FloraKind::from_block_id(BlockId::FERN).expect("FERN must be flora");
        let flora =
            sim.prop_mesh
                .add_flora_exact(Vec3::new(3.5, base_y as f32, 11.5), fern_kind, 42);
        sim.voxel_world
            .insert_flora_entry(flora.id, flora.aabb_min, flora.aabb_max, BlockId::FERN);
        let center = (flora.aabb_min + flora.aabb_max) * 0.5;
        sim.aimed_hit = Some(RaycastHit {
            block_pos: center.floor().as_ivec3(),
            place_pos: center.floor().as_ivec3(),
            normal: IVec3::Y,
            block_id: flora.block_id(),
            is_tree: false,
            distance: 2.0,
            hit_point: center,
            selection_min: flora.aabb_min,
            selection_max: flora.aabb_max,
            flora_id: Some(flora.id),
            micro_cell: None,
            micro_place_cell: None,
        });
        let _ = sim.drain_sound_events();
        assert!(!sim.step_mining(0.04));
        assert!(sim.step_mining(0.10));
        let flora_hits = sim
            .drain_sound_events()
            .into_iter()
            .filter(|ev| matches!(ev, SimSoundEvent::BlockHit { .. }))
            .count();
        assert_eq!(flora_hits, 0, "Instant flora breaks must not emit BlockHit");

        // 2. Spatial water ambience: strong proximity & rightward pan beside woodland pond vs ~0 on dry meadow
        let (pond_prox, pond_flow, pond_pan) =
            sim.sample_water_ambience(Vec3::new(3.5, base_y as f32 + 1.6, 9.5), Vec3::X);
        assert!(
            pond_prox > 0.35,
            "Standing beside woodland pond should report strong water proximity (got {pond_prox})"
        );
        assert!(
            pond_pan > 0.15,
            "Pond located to listener's +X right should pan right (got {pond_pan})"
        );
        assert!(
            (0.0..=1.0).contains(&pond_flow),
            "Flow intensity must remain normalized in 0..=1 (got {pond_flow})"
        );

        let (dry_prox, dry_flow, dry_pan) =
            sim.sample_water_ambience(Vec3::new(-12.0, base_y as f32 + 1.6, -8.0), Vec3::X);
        assert!(
            dry_prox < 0.05 && dry_flow < 0.05 && dry_pan.abs() < 0.05,
            "Dry meadow far from water must report near-zero ambience (got prox={dry_prox}, flow={dry_flow}, pan={dry_pan})"
        );

        // Active waterfall / surging channel must report measurable flow_intensity > 0
        assert!(sim.setup_fluid_demo("waterfall").is_some());
        for _ in 0..4 {
            sim.voxel_world.step_water_flow(512);
        }
        let (rush_prox, rush_flow, _) =
            sim.sample_water_ambience(Vec3::new(8.5, base_y as f32 + 2.0, 9.5), Vec3::X);
        assert!(
            rush_prox > 0.35 && rush_flow > 0.05,
            "Active waterfall must report strong proximity & flow (got prox={rush_prox}, flow={rush_flow})"
        );

        // 3. Pure flat world everywhere (y = 0..16 solid terrain, cy >= 1 empty open air)
        for coord in [IVec3::new(0, 0, 0), IVec3::new(-4, 0, -4), IVec3::new(4, 0, 4)] {
            let chunk = crate::flat_world::generate_flat_chunk(coord);
            assert_eq!(chunk.get(15, FLAT_SURFACE_Y as usize - 1, 15), BlockId::GRASS);
            assert!(chunk.get(15, FLAT_SURFACE_Y as usize, 15).is_air());
        }
        assert!(crate::flat_world::generate_flat_chunk(IVec3::new(0, 1, -4))
            .storage
            .is_empty());

        let _ = std::fs::remove_dir_all(sim.worlds_dir());
    }

    #[test]
    fn slot_based_inventory_empty_story_start_merging_and_stick_guard() {
        let root = std::env::temp_dir().join(format!("tessera_slot_inv_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let mut meta = WorldMeta::default();
        meta.id = "story-slots".to_string();
        meta.game_mode = GameMode::Story;
        let mut sim = TesseraSim::new(root.clone(), meta, 2);

        // Fresh Story world starts with 100% empty hotbar and backpack (no ghost icons!)
        assert!(sim.is_inventory_completely_empty());
        for i in 0..HOTBAR_SLOTS {
            assert_eq!(sim.hotbar_slot(i), None);
        }
        assert_eq!(sim.selected_held_block(), BlockId::AIR);

        // Collecting items fills slots sequentially and merges stacks up to MAX_ITEM_STACK (64)
        assert_eq!(sim.add_item_to_inventory(BlockId::STICK, 30), 0);
        assert_eq!(
            sim.hotbar_slot(0),
            Some(ItemStack {
                item: BlockId::STICK,
                count: 30
            })
        );
        assert_eq!(sim.hotbar_slot(1), None);
        assert_eq!(sim.selected_held_block(), BlockId::STICK);

        // Non-placeable Stick must never place a block in world even when selected
        sim.aimed_hit = raycast_world(
            &sim.voxel_world,
            Vec3::new(0.5, 18.0, 12.5),
            Vec3::NEG_Y,
            5.0,
        );
        assert!(!sim.place_block_at_aim(BlockId::STICK));
        assert_eq!(sim.block_count(BlockId::STICK), 30);

        // Merging another 40 sticks caps slot 0 at 64 and spills 6 into slot 1
        assert_eq!(sim.add_item_to_inventory(BlockId::STICK, 40), 0);
        assert_eq!(sim.hotbar_slot(0).unwrap().count, 64);
        assert_eq!(
            sim.hotbar_slot(1),
            Some(ItemStack {
                item: BlockId::STICK,
                count: 6
            })
        );

        // Consuming exact count clears slot back to None
        sim.selected_slot = 1;
        assert!(sim.drop_held_item(BlockId::STICK, true));
        assert_eq!(sim.hotbar_slot(1), None);
        sim.selected_slot = 0;

        // WorldMeta persistence preserves exact slots across save/load
        let _ = sim.save_world();
        let reloaded = TesseraSim::new(root.clone(), sim.world_meta.clone(), 2);
        assert_eq!(
            reloaded.hotbar_slot(0),
            Some(ItemStack {
                item: BlockId::STICK,
                count: 64
            })
        );
        assert_eq!(reloaded.hotbar_slot(1), None);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn branch_break_drops_sticks_and_sheds_falling_leaves() {
        let mut sim = test_sim("branch_sticks");
        sim.set_game_mode(GameMode::Story);

        // 1. Placed 1m BRANCH_CLUSTER block breaks into 1..=2 BlockId::STICK + FallingLeafEvent!
        let branch_pos = IVec3::new(2, FLAT_SURFACE_Y, 12);
        assert!(sim.voxel_world.set_block(branch_pos, BlockId::BRANCH_CLUSTER, false));
        sim.aimed_hit = raycast_world(
            &sim.voxel_world,
            Vec3::new(2.5, FLAT_SURFACE_Y as f32 + 2.2, 12.5),
            Vec3::NEG_Y,
            4.0,
        );
        let _ = sim.drain_falling_leaves();
        assert!(sim.break_aimed_block());
        let sticks: u32 = sim
            .dropped_items()
            .iter()
            .filter(|d| d.block == BlockId::STICK)
            .map(|d| d.count)
            .sum();
        assert!(
            (1..=2).contains(&sticks),
            "Breaking BRANCH_CLUSTER in Story must drop 1..=2 sticks (got {sticks})"
        );
        assert!(
            !sim.drain_falling_leaves().is_empty(),
            "Breaking BRANCH_CLUSTER must emit fluttering FallingLeafEvent"
        );

        // 2. Natural sculpted tree foliage/branch break emits FallingLeafEvent & Trunk drops WOOD
        let tree_cells: Vec<(IVec3, bool)> = sim
            .prop_mesh
            .tree_cell_index
            .iter()
            .filter_map(|(&cell, coords)| {
                let mut trunk_n = 0usize;
                let mut branch_n = 0usize;
                let mut foliage_n = 0usize;
                for g in coords {
                    if let Some(tv) = sim.prop_mesh.tree_voxels.get(g) {
                        match tv.part {
                            TreePart::Trunk => trunk_n += 1,
                            TreePart::Branch => branch_n += 1,
                            TreePart::Foliage => foliage_n += 1,
                        }
                    }
                }
                if foliage_n > 0 && trunk_n == 0 && branch_n == 0 {
                    Some((cell, false))
                } else if trunk_n >= 6 && trunk_n > branch_n {
                    Some((cell, true))
                } else {
                    None
                }
            })
            .collect();

        let canopy_cell = tree_cells.iter().find(|&&(_, t)| !t).expect("tree foliage cell").0;
        let info = sim
            .prop_mesh
            .break_tree_cell_detailed(canopy_cell)
            .expect("detailed break info");
        assert!(matches!(info.dominant_part, TreePart::Foliage | TreePart::Branch));

        let trunk_cell = tree_cells.iter().find(|&&(_, t)| t).expect("tree trunk cell").0;
        let tinfo = sim
            .prop_mesh
            .break_tree_cell_detailed(trunk_cell)
            .expect("detailed trunk info");
        assert_eq!(tinfo.dominant_part, TreePart::Trunk);

        let _ = std::fs::remove_dir_all(sim.worlds_dir());
    }

    #[test]
    fn world_time_phase_persists_across_save_and_reload_and_resets_cleanly() {
        let root = std::env::temp_dir().join(format!("tessera_world_time_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let mut meta = WorldMeta::default();
        meta.id = "clock-realm".to_string();
        let mut sim = TesseraSim::new(root.clone(), meta, 2);

        // Fresh world starts around 07:30 (~18.5°)
        let init = sim.day_cycle_state();
        assert_eq!(init.clock_hh_mm, "07:30");
        assert!((init.sun_elevation_deg - 18.5).abs() < 0.15);

        // Advance 375 s at 1.0x (= 0.25 of 1500 s -> Noon/afternoon) and persist
        sim.advance_world_time(375.0, 1.0);
        let saved_phase = sim.world_time_phase();
        assert!((saved_phase - (DEFAULT_WORLD_PHASE + 0.25)).abs() < 1e-9);
        sim.save_world().expect("save_world should succeed");

        // Reloading from disk restores the exact persisted world_time_phase
        let listed = devand_core::world_meta::list_worlds(&root);
        let reloaded_meta = listed
            .into_iter()
            .find(|w| w.id == "clock-realm")
            .expect("saved world should appear");
        let mut reloaded = TesseraSim::new(root.clone(), reloaded_meta, 2);
        assert!((reloaded.world_time_phase() - saved_phase).abs() < 1e-9);

        // Resetting world returns clock to initial 07:30 morning golden hour
        reloaded.reset_current_world();
        assert!((reloaded.world_time_phase() - DEFAULT_WORLD_PHASE).abs() < 1e-9);

        let _ = std::fs::remove_dir_all(&root);
    }
}
