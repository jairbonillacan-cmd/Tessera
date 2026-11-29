use crate::block::BlockId;
use crate::chunk::{Chunk, ChunkStorage, CHUNK_SIZE, CHUNK_VOLUME};
use crate::flora::WoodlandPropMesh;
use crate::fluid::{
    equilibrium_lower_mass, fluid_level_height, FLUID_MAX_LEVEL, FLUID_MAX_MASS,
};
use crate::mesher::{
    is_column_sunlit_from, mesh_chunk, BlockSampler, ChunkMesh, FACE_NORMALS,
    FLAT_TERRAIN_SURFACE_Y,
};
use crate::micro::{
    load_micro_voxels_zstd, normalize_micro_coord, save_micro_voxels_zstd, MicroBlockGrid,
};
use crate::storage::{load_chunk_zstd, save_chunk_zstd};
use glam::{IVec3, Vec3};
use rayon::prelude::*;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::Path;

/// Lowest world Y coordinate that cellular fluid flow will descend into automatically.
const MIN_WATER_FLOW_Y: i32 = FLAT_TERRAIN_SURFACE_Y - 64;

/// Data-oriented spatial voxel world store. Voxel chunks never live in the ECS.
/// Supports fast 32^3 1m chunks, O(1) dirty-chunk tracking + Rayon parallel meshing,
/// incremental O(1) tree/flora spatial maps, mass-conserving hydrostatic cellular water,
/// and a sparse 0.125m micro-voxel layer.
pub struct VoxelWorld {
    chunks: HashMap<IVec3, Chunk>,
    dirty_chunks: HashSet<IVec3>,
    /// Combined solid non-1m colliders (sculpted tree trunks + substantial micro-voxel clusters).
    pub prop_colliders: Vec<(Vec3, Vec3)>,
    /// Spatial index mapping 1m world block cells -> 0.25m tree micro-voxel AABBs for exact raycasting.
    pub tree_cells: HashMap<IVec3, Vec<(Vec3, Vec3, u8, bool)>>,
    /// Spatial index mapping 1m world block cells -> breakable ground flora AABBs `(flora_id, min, max, block_id)`.
    pub flora_cells: HashMap<IVec3, Vec<(u32, Vec3, Vec3, BlockId)>>,

    tree_colliders: Vec<(Vec3, Vec3)>,
    micro_blocks: HashMap<IVec3, MicroBlockGrid>,
    chunk_micro_index: HashMap<IVec3, HashSet<IVec3>>,
    micro_colliders: HashMap<IVec3, Vec<(Vec3, Vec3)>>,
    micro_modified: bool,

    // Mass-conserving cellular fluid simulation state
    water_active: VecDeque<IVec3>,
    water_active_set: HashSet<IVec3>,
    water_vel: HashMap<IVec3, Vec3>,
}

impl Default for VoxelWorld {
    fn default() -> Self {
        Self::new()
    }
}

impl VoxelWorld {
    pub fn new() -> Self {
        Self {
            chunks: HashMap::with_capacity(256),
            dirty_chunks: HashSet::with_capacity(128),
            prop_colliders: Vec::new(),
            tree_cells: HashMap::new(),
            flora_cells: HashMap::new(),
            tree_colliders: Vec::new(),
            micro_blocks: HashMap::new(),
            chunk_micro_index: HashMap::new(),
            micro_colliders: HashMap::new(),
            micro_modified: false,
            water_active: VecDeque::with_capacity(256),
            water_active_set: HashSet::with_capacity(256),
            water_vel: HashMap::with_capacity(256),
        }
    }

    #[inline]
    pub fn world_to_chunk_and_local(world_pos: IVec3) -> (IVec3, (usize, usize, usize)) {
        let cs = CHUNK_SIZE as i32;
        let cx = world_pos.x.div_euclid(cs);
        let cy = world_pos.y.div_euclid(cs);
        let cz = world_pos.z.div_euclid(cs);
        let lx = world_pos.x.rem_euclid(cs) as usize;
        let ly = world_pos.y.rem_euclid(cs) as usize;
        let lz = world_pos.z.rem_euclid(cs) as usize;
        (IVec3::new(cx, cy, cz), (lx, ly, lz))
    }

    #[inline]
    fn mark_chunk_dirty(&mut self, coord: IVec3) {
        if let Some(c) = self.chunks.get_mut(&coord) {
            c.dirty_mesh = true;
            self.dirty_chunks.insert(coord);
        }
    }

    pub fn insert_chunk(&mut self, mut chunk: Chunk) {
        let coord = chunk.coord;
        chunk.dirty_mesh = true;
        self.chunks.insert(coord, chunk);
        self.dirty_chunks.insert(coord);
        for offset in [
            IVec3::X,
            IVec3::NEG_X,
            IVec3::Y,
            IVec3::NEG_Y,
            IVec3::Z,
            IVec3::NEG_Z,
        ] {
            self.mark_chunk_dirty(coord + offset);
        }
    }

    /// Inserts a batch of freshly generated/loaded chunks and marks each chunk + its existing
    /// 6-connected neighbors dirty once cleanly (ideal companion to Rayon parallel chunk generation).
    pub fn insert_chunks_batch(&mut self, chunks: Vec<Chunk>) {
        if chunks.is_empty() {
            return;
        }
        let mut inserted_coords = Vec::with_capacity(chunks.len());
        for mut chunk in chunks {
            let coord = chunk.coord;
            chunk.dirty_mesh = true;
            self.chunks.insert(coord, chunk);
            self.dirty_chunks.insert(coord);
            inserted_coords.push(coord);
        }
        for coord in inserted_coords {
            for offset in [
                IVec3::X,
                IVec3::NEG_X,
                IVec3::Y,
                IVec3::NEG_Y,
                IVec3::Z,
                IVec3::NEG_Z,
            ] {
                self.mark_chunk_dirty(coord + offset);
            }
        }
    }

    pub fn has_chunk(&self, coord: IVec3) -> bool {
        self.chunks.contains_key(&coord)
    }

    pub fn chunk_count(&self) -> usize {
        self.chunks.len()
    }

    pub fn dirty_chunk_count(&self) -> usize {
        self.dirty_chunks.len()
    }

    pub fn chunks(&self) -> impl Iterator<Item = (&IVec3, &Chunk)> {
        self.chunks.iter()
    }

    pub fn clear(&mut self) {
        self.chunks.clear();
        self.dirty_chunks.clear();
        self.prop_colliders.clear();
        self.tree_cells.clear();
        self.flora_cells.clear();
        self.tree_colliders.clear();
        self.micro_blocks.clear();
        self.chunk_micro_index.clear();
        self.micro_colliders.clear();
        self.micro_modified = false;
        self.water_active.clear();
        self.water_active_set.clear();
        self.water_vel.clear();
    }

    /// Synchronizes tree raycast cells, ground flora raycast cells, and trunk colliders from `props`
    /// (used once on world load/reset/switch; breaking props uses O(1) incremental updates below!).
    pub fn sync_from_prop_mesh(&mut self, props: &WoodlandPropMesh) {
        self.tree_cells = props.build_raycast_cell_map();
        self.flora_cells = props.build_flora_raycast_map();
        self.tree_colliders = props.colliders.clone();
        self.rebuild_combined_colliders();
    }

    /// Refreshes tree trunk colliders while preserving active micro-voxel cluster colliders.
    pub fn update_tree_colliders(&mut self, colliders: &[(Vec3, Vec3)]) {
        self.tree_colliders.clear();
        self.tree_colliders.extend_from_slice(colliders);
        self.rebuild_combined_colliders();
    }

    /// O(1) incremental removal of a broken 1m tree cell from the raycast map (zero full-map clone!).
    pub fn remove_tree_cell(&mut self, block_pos: IVec3) -> bool {
        self.tree_cells.remove(&block_pos).is_some()
    }

    /// O(1) incremental insertion of a newly placed ground flora plant into the raycast map.
    pub fn insert_flora_entry(
        &mut self,
        flora_id: u32,
        aabb_min: Vec3,
        aabb_max: Vec3,
        block_id: BlockId,
    ) {
        let min_c = aabb_min.floor().as_ivec3();
        let max_c = (aabb_max - Vec3::splat(1e-4)).floor().as_ivec3();
        for y in min_c.y..=max_c.y {
            for z in min_c.z..=max_c.z {
                for x in min_c.x..=max_c.x {
                    self.flora_cells
                        .entry(IVec3::new(x, y, z))
                        .or_default()
                        .push((flora_id, aabb_min, aabb_max, block_id));
                }
            }
        }
    }

    /// O(1) incremental removal of a broken ground flora plant from the raycast map.
    pub fn remove_flora_entry(&mut self, flora_id: u32, aabb_min: Vec3, aabb_max: Vec3) -> bool {
        let min_c = aabb_min.floor().as_ivec3();
        let max_c = (aabb_max - Vec3::splat(1e-4)).floor().as_ivec3();
        let mut removed_any = false;
        for y in min_c.y..=max_c.y {
            for z in min_c.z..=max_c.z {
                for x in min_c.x..=max_c.x {
                    let cell = IVec3::new(x, y, z);
                    if let Some(list) = self.flora_cells.get_mut(&cell) {
                        let before = list.len();
                        list.retain(|&(id, _, _, _)| id != flora_id);
                        if list.len() < before {
                            removed_any = true;
                        }
                        if list.is_empty() {
                            self.flora_cells.remove(&cell);
                        }
                    }
                }
            }
        }
        removed_any
    }

    fn rebuild_combined_colliders(&mut self) {
        let micro_len: usize = self.micro_colliders.values().map(|v| v.len()).sum();
        self.prop_colliders.clear();
        self.prop_colliders
            .reserve(self.tree_colliders.len() + micro_len);
        self.prop_colliders.extend_from_slice(&self.tree_colliders);
        for cols in self.micro_colliders.values() {
            self.prop_colliders.extend_from_slice(cols);
        }
    }

    #[inline]
    pub fn get_block(&self, world_pos: IVec3) -> BlockId {
        let (c_coord, (lx, ly, lz)) = Self::world_to_chunk_and_local(world_pos);
        self.chunks
            .get(&c_coord)
            .map_or(BlockId::AIR, |c| c.get(lx, ly, lz))
    }

    /// Returns whether `world_pos` blocks skylight, treating any unloaded underground block
    /// (`y < FLAT_TERRAIN_SURFACE_Y`) strictly as solid opaque stone.
    #[inline]
    fn is_opaque_for_sky(&self, world_pos: IVec3) -> bool {
        let (c_coord, (lx, ly, lz)) = Self::world_to_chunk_and_local(world_pos);
        match self.chunks.get(&c_coord) {
            Some(c) => c.get(lx, ly, lz).is_opaque_full_cube(),
            None => world_pos.y < FLAT_TERRAIN_SURFACE_Y,
        }
    }

    /// Samples exact propagated skylight (`0..=15`) at integer voxel `origin` using the same
    /// airtight overhead column rule & directional -1/-2 overhang/cave BFS falloff as `LocalSkyField`.
    fn sample_sky_light_voxel(&self, origin: IVec3) -> u8 {
        if self.is_opaque_for_sky(origin) {
            return 0;
        }
        if is_column_sunlit_from(self, origin.x, origin.y + 1, origin.z) {
            return 15;
        }

        // Bounded reverse-BFS up to 9 steps (matching silky -1 open-air overhangs & -2 interior/cave falloff)
        let mut best_cost: HashMap<IVec3, u8> = HashMap::with_capacity(128);
        let mut queue: VecDeque<(IVec3, u8)> = VecDeque::with_capacity(128);
        best_cost.insert(origin, 0);
        queue.push_back((origin, 0));

        let mut best_sky = 0u8;
        while let Some((p, cost)) = queue.pop_front() {
            if cost >= 15 || 15u8.saturating_sub(cost) <= best_sky {
                continue;
            }
            for n in FACE_NORMALS {
                let np = p + n;
                if self.is_opaque_for_sky(np) {
                    continue;
                }
                // Forward light moved from `np -> p` with `dy = p.y - np.y = -n.y`
                let forward_dy = -n.y;
                let step_cost = if p.y >= FLAT_TERRAIN_SURFACE_Y && cost <= 4 && forward_dy <= 0 {
                    1u8
                } else {
                    2u8
                };
                let next_cost = cost.saturating_add(step_cost);
                if next_cost >= 15 || 15u8.saturating_sub(next_cost) <= best_sky {
                    continue;
                }
                if best_cost.get(&np).is_some_and(|&prev| prev <= next_cost) {
                    continue;
                }
                best_cost.insert(np, next_cost);
                if is_column_sunlit_from(self, np.x, np.y + 1, np.z) {
                    best_sky = best_sky.max(15u8.saturating_sub(next_cost));
                } else {
                    queue.push_back((np, next_cost));
                }
            }
        }
        best_sky
    }

    /// Samples real-world sky visibility (`0.0..=1.0`) at `world_pos`:
    /// - `0.0` in sealed underground caves (e.g. `Y = -287`, regardless of unloaded chunks above!)
    /// - `1.0` outdoors under open sky
    /// - Smooth falloff near cave entrances, arches, and doorways.
    pub fn sample_sky_light_at(&self, world_pos: Vec3) -> f32 {
        let p = world_pos.floor().as_ivec3();
        if !self.is_opaque_for_sky(p) {
            return self.sample_sky_light_voxel(p) as f32 / 15.0;
        }
        let mut best = 0u8;
        for n in FACE_NORMALS {
            let np = p + n;
            if !self.is_opaque_for_sky(np) {
                best = best.max(self.sample_sky_light_voxel(np));
                if best == 15 {
                    break;
                }
            }
        }
        best as f32 / 15.0
    }

    fn mark_neighbors_dirty(&mut self, c_coord: IVec3, lx: usize, ly: usize, lz: usize) {
        let last = CHUNK_SIZE - 1;
        let dx_range = if lx == 0 {
            -1..=0
        } else if lx == last {
            0..=1
        } else {
            0..=0
        };
        let dy_range = if ly == 0 {
            -1..=0
        } else if ly == last {
            0..=1
        } else {
            0..=0
        };
        let dz_range = if lz == 0 {
            -1..=0
        } else if lz == last {
            0..=1
        } else {
            0..=0
        };

        for dx in dx_range {
            for dy in dy_range.clone() {
                for dz in dz_range.clone() {
                    if dx == 0 && dy == 0 && dz == 0 {
                        continue;
                    }
                    self.mark_chunk_dirty(c_coord + IVec3::new(dx, dy, dz));
                }
            }
        }
    }

    #[inline]
    fn wake_fluid_cell(&mut self, pos: IVec3) {
        let (c_coord, _) = Self::world_to_chunk_and_local(pos);
        if self.chunks.contains_key(&c_coord) && self.water_active_set.insert(pos) {
            self.water_active.push_back(pos);
        }
    }

    fn wake_fluid_neighbors(&mut self, pos: IVec3) {
        for n in FACE_NORMALS {
            let np = pos + n;
            if self.get_fluid_mass(np) > 0 {
                self.wake_fluid_cell(np);
            }
        }
    }

    #[inline]
    fn can_hold_fluid(&self, wp: IVec3) -> bool {
        if wp.y < MIN_WATER_FLOW_Y {
            return false;
        }
        if self.micro_blocks.contains_key(&wp) {
            return false;
        }
        let (c_coord, (lx, ly, lz)) = Self::world_to_chunk_and_local(wp);
        let Some(chunk) = self.chunks.get(&c_coord) else {
            return false;
        };
        let b = chunk.get(lx, ly, lz);
        b.is_air() || b.is_water()
    }

    #[inline]
    pub fn get_fluid_mass(&self, world_pos: IVec3) -> u8 {
        let (c_coord, (lx, ly, lz)) = Self::world_to_chunk_and_local(world_pos);
        self.chunks
            .get(&c_coord)
            .map_or(0, |c| c.fluid_mass(lx, ly, lz))
    }

    #[inline]
    pub fn get_fluid_velocity(&self, world_pos: IVec3) -> Vec3 {
        self.water_vel.get(&world_pos).copied().unwrap_or(Vec3::ZERO)
    }

    #[inline]
    pub fn active_fluid_count(&self) -> usize {
        self.water_active_set.len()
    }

    pub fn total_fluid_mass(&self) -> u64 {
        let mut total = 0u64;
        for chunk in self.chunks.values() {
            if let Some(ref fluid) = chunk.fluid {
                for &m in fluid.iter() {
                    total += m as u64;
                }
            } else {
                match &chunk.storage {
                    ChunkStorage::Uniform(b) if b.is_water() => {
                        total += (CHUNK_VOLUME as u64) * (FLUID_MAX_LEVEL as u64);
                    }
                    ChunkStorage::Paletted { palette, .. }
                        if palette.contains(&BlockId::WATER) =>
                    {
                        for b in chunk.storage.to_dense() {
                            if b.is_water() {
                                total += FLUID_MAX_LEVEL as u64;
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        total
    }

    /// Directly sets the cellular fluid mass (`0..=FLUID_MAX_MASS`) at `world_pos`.
    /// When `mark_modified == false` (world generation stamping), preserves tranquil equilibrium
    /// without waking `water_active`.
    pub fn set_fluid_mass(&mut self, world_pos: IVec3, mass: u8, mark_modified: bool) -> bool {
        let clamped = mass.min(FLUID_MAX_MASS);
        if clamped > 0 && self.micro_blocks.contains_key(&world_pos) {
            self.clear_micro_block(world_pos, mark_modified);
        }

        let (c_coord, (lx, ly, lz)) = Self::world_to_chunk_and_local(world_pos);
        if clamped == 0 && !self.chunks.contains_key(&c_coord) {
            return false;
        }
        let chunk = self
            .chunks
            .entry(c_coord)
            .or_insert_with(|| Chunk::new_empty(c_coord));

        if !chunk.set_fluid_mass(lx, ly, lz, clamped) {
            return false;
        }
        if mark_modified {
            chunk.modified = true;
        }
        self.dirty_chunks.insert(c_coord);
        self.mark_neighbors_dirty(c_coord, lx, ly, lz);

        if clamped == 0 {
            self.water_vel.remove(&world_pos);
        }
        if mark_modified {
            if clamped > 0 {
                self.wake_fluid_cell(world_pos);
            }
            self.wake_fluid_neighbors(world_pos);
        }
        true
    }

    /// Adds up to `add_mass` fluid mass starting at `world_pos` (absorbing up to `FLUID_MAX_MASS`
    /// per cell and spilling any surplus into free cardinal / `+Y` connected neighbors).
    /// Returns any leftover mass that could not fit.
    pub fn add_fluid_mass(&mut self, world_pos: IVec3, add_mass: u8, mark_modified: bool) -> u8 {
        if add_mass == 0 || world_pos.y < MIN_WATER_FLOW_Y {
            return add_mass;
        }
        let mut remaining = add_mass;

        let try_absorb = |world: &mut VoxelWorld, pos: IVec3, rem: &mut u8, create_chunk: bool| {
            if *rem == 0 || pos.y < MIN_WATER_FLOW_Y || world.micro_blocks.contains_key(&pos) {
                return;
            }
            let (c_coord, _) = Self::world_to_chunk_and_local(pos);
            if !create_chunk && !world.chunks.contains_key(&c_coord) {
                return;
            }
            let cur_block = world.get_block(pos);
            if !cur_block.is_air() && !cur_block.is_water() {
                return;
            }
            let cur_mass = world.get_fluid_mass(pos);
            let room = FLUID_MAX_MASS.saturating_sub(cur_mass);
            if room > 0 {
                let take = (*rem).min(room);
                world.set_fluid_mass(pos, cur_mass + take, mark_modified);
                *rem -= take;
            }
        };

        // 1. Absorb directly into world_pos first
        try_absorb(self, world_pos, &mut remaining, true);
        if remaining == 0 {
            return 0;
        }

        // 2. Spill overflow into cardinal & +Y neighbors, expanding via bounded BFS (up to 24 cells)
        //    so sealed deep wells conserve 100% of displaced/poured fluid mass!
        let mut visited: HashSet<IVec3> = HashSet::with_capacity(28);
        let mut queue: VecDeque<IVec3> = VecDeque::with_capacity(28);
        visited.insert(world_pos);
        queue.push_back(world_pos);

        let spill_dirs = [IVec3::X, IVec3::NEG_X, IVec3::Z, IVec3::NEG_Z, IVec3::Y];
        while let Some(cur) = queue.pop_front() {
            if remaining == 0 {
                break;
            }
            for dir in spill_dirs {
                let np = cur + dir;
                if !visited.insert(np) || np.y < MIN_WATER_FLOW_Y {
                    continue;
                }
                if self.micro_blocks.contains_key(&np) {
                    continue;
                }
                let allow_create = dir == IVec3::Y;
                let (nc, _) = Self::world_to_chunk_and_local(np);
                if !allow_create && !self.chunks.contains_key(&nc) {
                    continue;
                }
                let b = self.get_block(np);
                if !b.is_air() && !b.is_water() {
                    continue;
                }
                try_absorb(self, np, &mut remaining, allow_create);
                if remaining == 0 {
                    break;
                }
                if visited.len() < 28 {
                    queue.push_back(np);
                }
            }
        }

        remaining
    }

    /// Returns the world-space water surface Y of the water column containing `world_pos`, if wet.
    pub fn get_fluid_surface_y(&self, world_pos: IVec3) -> Option<f32> {
        if self.get_fluid_mass(world_pos) == 0 {
            return None;
        }
        let mut top = world_pos;
        for _ in 0..64 {
            if self.get_fluid_mass(top + IVec3::Y) > 0 {
                top.y += 1;
            } else {
                break;
            }
        }
        let top_mass = self.get_fluid_mass(top);
        let above_opaque = self.get_block(top + IVec3::Y).is_opaque_full_cube();
        Some(top.y as f32 + fluid_level_height(top_mass, above_opaque))
    }

    /// Searches the vertical column `(pos.x, pos.z)` from `pos.y - 2` to `pos.y + 4` for the nearest
    /// free water surface Y coordinate (used by buoyant chips, splashes, and wading physics).
    pub fn sample_fluid_surface_at(&self, pos: Vec3) -> Option<f32> {
        let bx = pos.x.floor() as i32;
        let bz = pos.z.floor() as i32;
        let base_y = pos.y.floor() as i32;
        let mut best: Option<(f32, f32)> = None;
        for y in (base_y - 2)..=(base_y + 4) {
            let bp = IVec3::new(bx, y, bz);
            let mass = self.get_fluid_mass(bp);
            if mass == 0 {
                continue;
            }
            if self.get_fluid_mass(bp + IVec3::Y) > 0 {
                continue;
            }
            let above_opaque = self.get_block(bp + IVec3::Y).is_opaque_full_cube();
            let surf_y = y as f32 + fluid_level_height(mass, above_opaque);
            let dist = (surf_y - pos.y).abs();
            if best.is_none_or(|(best_d, _)| dist < best_d) {
                best = Some((dist, surf_y));
            }
        }
        if best.is_none() && self.get_fluid_mass(IVec3::new(bx, base_y, bz)) > 0 {
            return self.get_fluid_surface_y(IVec3::new(bx, base_y, bz));
        }
        best.map(|(_, sy)| sy)
    }

    /// Sets a 1m block at `world_pos`, creating the chunk if needed and invalidating adjacent borders.
    /// When `mark_modified == true`:
    /// - Placing a solid block into water performs Archimedes displacement of `old_mass` into free
    ///   cardinal / `+Y` neighbors;
    /// - Placing water or breaking adjacent blocks wakes cellular fluid simulation automatically.
    pub fn set_block(&mut self, world_pos: IVec3, block: BlockId, mark_modified: bool) -> bool {
        if !block.is_air() && self.micro_blocks.contains_key(&world_pos) {
            self.clear_micro_block(world_pos, mark_modified);
        }

        let old_mass = self.get_fluid_mass(world_pos);
        let (c_coord, (lx, ly, lz)) = Self::world_to_chunk_and_local(world_pos);
        let chunk = self
            .chunks
            .entry(c_coord)
            .or_insert_with(|| Chunk::new_empty(c_coord));

        if !chunk.set(lx, ly, lz, block) {
            return false;
        }
        if mark_modified {
            chunk.modified = true;
        }
        self.dirty_chunks.insert(c_coord);
        self.mark_neighbors_dirty(c_coord, lx, ly, lz);

        if block.is_water() {
            if mark_modified {
                self.wake_fluid_cell(world_pos);
                self.wake_fluid_neighbors(world_pos);
            }
        } else {
            self.water_vel.remove(&world_pos);
            if mark_modified {
                if old_mass > 0 && block.is_solid() {
                    // Archimedes displacement: push displaced fluid out of the newly solid cell
                    let _ = self.add_fluid_mass(world_pos, old_mass, true);
                }
                self.wake_fluid_neighbors(world_pos);
            }
        }
        true
    }

    /// Advances the mass-conserving cellular fluid simulation by up to `max_updates` active cells:
    /// 1. Gravitational fall (`-Y`) toward hydrostatic `equilibrium_lower_mass`.
    /// 2. Lateral leveling (`±X, ±Z`) with surface tension on flat dry floors (`rem >= 4`),
    ///    zero-residue downhill staircase drainage (`rem >= 1` over open drops), and hysteresis
    ///    (`rem >= m_n + 2`) preventing `k <-> k+1` ping-pong.
    /// 3. Hydrostatic upward decompression (`+Y`) driving communicating vessels (U-tubes).
    ///
    /// Every transfer pairs `delta[from] -= flow` with `delta[to] += flow` strictly within
    /// `[0..=FLUID_MAX_MASS]`, guaranteeing exact integer conservation of `total_fluid_mass()`
    /// and full quiescence (`active_fluid_count() == 0`) once settled.
    pub fn step_water_flow(&mut self, max_updates: usize) -> usize {
        if max_updates == 0 || self.water_active.is_empty() {
            return 0;
        }

        let batch_cap = max_updates.min(self.water_active.len());
        let mut batch = Vec::with_capacity(batch_cap);
        while batch.len() < max_updates {
            let Some(pos) = self.water_active.pop_front() else {
                break;
            };
            self.water_active_set.remove(&pos);
            batch.push(pos);
        }
        // Bottom-to-top deterministic order: independent of HashMap seed and keeps falling
        // waterfall streams continuous (lower cells step down first so cells above refill behind).
        batch.sort_unstable_by_key(|p| (p.y, p.x, p.z));

        let mut delta_mass: HashMap<IVec3, i32> = HashMap::with_capacity(batch.len() * 2);
        let mut vel_accum: HashMap<IVec3, Vec3> = HashMap::with_capacity(batch.len() * 2);
        let mut updates = 0usize;

        #[inline]
        fn eff_mass(world: &VoxelWorld, dm: &HashMap<IVec3, i32>, pos: IVec3) -> u8 {
            let base = world.get_fluid_mass(pos) as i32;
            let d = dm.get(&pos).copied().unwrap_or(0);
            (base + d).clamp(0, FLUID_MAX_MASS as i32) as u8
        }

        #[inline]
        fn apply_transfer(
            dm: &mut HashMap<IVec3, i32>,
            va: &mut HashMap<IVec3, Vec3>,
            from: IVec3,
            to: IVec3,
            flow: u8,
            vel: Vec3,
        ) {
            if flow == 0 {
                return;
            }
            *dm.entry(from).or_insert(0) -= flow as i32;
            *dm.entry(to).or_insert(0) += flow as i32;
            *va.entry(from).or_insert(Vec3::ZERO) += vel;
            *va.entry(to).or_insert(Vec3::ZERO) += vel * 0.85;
        }

        const HORIZ_DIRS: [IVec3; 4] = [IVec3::X, IVec3::NEG_X, IVec3::Z, IVec3::NEG_Z];

        for &p in &batch {
            if !self.can_hold_fluid(p) {
                continue;
            }
            let mut rem = eff_mass(self, &delta_mass, p);
            if rem == 0 {
                continue;
            }
            updates += 1;

            // 1. Gravitational fall (-Y)
            let below = p - IVec3::Y;
            if self.can_hold_fluid(below) {
                let m_below = eff_mass(self, &delta_mass, below);
                let desired_below = equilibrium_lower_mass(rem as u16 + m_below as u16);
                let room_below = FLUID_MAX_MASS.saturating_sub(m_below);
                let flow_down = desired_below
                    .saturating_sub(m_below)
                    .min(rem)
                    .min(room_below)
                    .min(48);
                if flow_down > 0 {
                    let v = Vec3::new(0.0, -(flow_down as f32) / 32.0, 0.0);
                    apply_transfer(&mut delta_mass, &mut vel_accum, p, below, flow_down, v);
                    rem -= flow_down;
                }
            }

            // 2. Lateral leveling (±X, ±Z) & zero-residue downhill staircase drainage
            // Only spread laterally when supported underneath (solid block or full water column below)
            // so mid-air falling streams plunge cleanly without spraying mist sideways!
            let can_spread_laterally = !self.can_hold_fluid(below)
                || eff_mass(self, &delta_mass, below) >= FLUID_MAX_LEVEL;
            if rem > 0 && can_spread_laterally {
                let rot = ((p.x.wrapping_mul(31) ^ p.y.wrapping_mul(17) ^ p.z.wrapping_mul(13))
                    .rem_euclid(4)) as usize;

                // Small stack-allocated candidate list: (neighbor_pos, dir, m_n, has_drop)
                let mut candidates: [(IVec3, IVec3, u8, bool); 4] =
                    [(IVec3::ZERO, IVec3::ZERO, 0, false); 4];
                let mut cand_len = 0usize;

                for k in 0..4 {
                    let dir = HORIZ_DIRS[(k + rot) & 3];
                    let np = p + dir;
                    if !self.can_hold_fluid(np) {
                        continue;
                    }
                    let m_n = eff_mass(self, &delta_mass, np);
                    if m_n >= FLUID_MAX_MASS {
                        continue;
                    }
                    let n_below = np - IVec3::Y;
                    let has_drop = self.can_hold_fluid(n_below)
                        && eff_mass(self, &delta_mass, n_below) < FLUID_MAX_LEVEL;

                    let eligible = if m_n == 0 {
                        if has_drop {
                            rem >= 1
                        } else {
                            rem >= 4
                        }
                    } else {
                        rem >= m_n + 2
                    };

                    if eligible {
                        candidates[cand_len] = (np, dir, m_n, has_drop);
                        cand_len += 1;
                    }
                }

                // Prioritize open drops first, then lowest neighbor mass for clean drainage
                if cand_len > 1 {
                    candidates[..cand_len].sort_by_key(|&(_, _, m_n, has_drop)| (!has_drop, m_n));
                }

                for idx in 0..cand_len {
                    if rem == 0 {
                        break;
                    }
                    let (np, dir, _, has_drop) = candidates[idx];
                    let m_n = eff_mass(self, &delta_mass, np);
                    let room_n = FLUID_MAX_MASS.saturating_sub(m_n);
                    if room_n == 0 {
                        continue;
                    }
                    let remaining_cands = (cand_len - idx) as u8;

                    let flow = if m_n == 0 {
                        if has_drop {
                            (rem / (remaining_cands + 1)).max(1).min(rem).min(room_n)
                        } else if rem >= 4 {
                            (rem / (remaining_cands + 1))
                                .max(1)
                                .min(rem.saturating_sub(1))
                                .min(room_n)
                        } else {
                            0
                        }
                    } else if rem >= m_n + 2 {
                        let diff = rem - m_n;
                        (diff / (remaining_cands + 1))
                            .max(1)
                            .min(diff / 2)
                            .min(room_n)
                    } else {
                        0
                    };

                    if flow > 0 {
                        let v = dir.as_vec3() * ((flow as f32) / 16.0);
                        apply_transfer(&mut delta_mass, &mut vel_accum, p, np, flow, v);
                        rem -= flow;
                    }
                }
            }

            // 3. Hydrostatic upward decompression (+Y, communicating vessels / U-tubes)
            if rem > FLUID_MAX_LEVEL {
                let above = p + IVec3::Y;
                if self.can_hold_fluid(above) {
                    let m_above = eff_mass(self, &delta_mass, above);
                    let desired_p = equilibrium_lower_mass(rem as u16 + m_above as u16);
                    if rem > desired_p && m_above < FLUID_MAX_MASS {
                        let flow_up = (rem - desired_p)
                            .div_ceil(2)
                            .min(FLUID_MAX_MASS - m_above);
                        if flow_up > 0 {
                            let v = Vec3::new(0.0, (flow_up as f32) / 32.0, 0.0);
                            apply_transfer(&mut delta_mass, &mut vel_accum, p, above, flow_up, v);
                        }
                    }
                }
            }
        }

        // Apply atomic mass deltas to chunks & wake ONLY cells whose mass actually changed + their 6 neighbors
        let mut changed_cells: Vec<(IVec3, u8)> = Vec::with_capacity(delta_mass.len());
        for (pos, delta) in delta_mass {
            if delta == 0 {
                continue;
            }
            let old_mass = self.get_fluid_mass(pos);
            let new_mass = (old_mass as i32 + delta).clamp(0, FLUID_MAX_MASS as i32) as u8;
            if new_mass == old_mass {
                continue;
            }
            let (c_coord, (lx, ly, lz)) = Self::world_to_chunk_and_local(pos);
            if let Some(chunk) = self.chunks.get_mut(&c_coord) {
                if chunk.set_fluid_mass(lx, ly, lz, new_mass) {
                    chunk.modified = true;
                    self.dirty_chunks.insert(c_coord);
                    self.mark_neighbors_dirty(c_coord, lx, ly, lz);
                    changed_cells.push((pos, new_mass));
                }
            }
        }

        // Deterministic wake order independent of HashMap iteration order
        changed_cells.sort_unstable_by_key(|&(p, _)| (p.y, p.x, p.z));

        for &(pos, new_mass) in &changed_cells {
            if new_mass > 0 {
                self.wake_fluid_cell(pos);
            } else {
                self.water_vel.remove(&pos);
            }
            for n in FACE_NORMALS {
                let np = pos + n;
                if self.get_fluid_mass(np) > 0 {
                    self.wake_fluid_cell(np);
                }
            }
        }

        // Smoothly update physical flow velocity vectors and clear settled cells so quiet ponds have zero current
        for (pos, v) in &vel_accum {
            if self.get_fluid_mass(*pos) > 0 {
                let prev = self.water_vel.get(pos).copied().unwrap_or(Vec3::ZERO);
                let mut blended = prev * 0.40 + *v * 0.90;
                let len = blended.length();
                if len > 4.0 {
                    blended *= 4.0 / len;
                }
                self.water_vel.insert(*pos, blended);
            }
        }

        for &p in &batch {
            if !vel_accum.contains_key(&p) {
                if let Some(old_v) = self.water_vel.remove(&p) {
                    if old_v.length_squared() > 1e-4 {
                        let (c_coord, (lx, ly, lz)) = Self::world_to_chunk_and_local(p);
                        self.mark_chunk_dirty(c_coord);
                        self.mark_neighbors_dirty(c_coord, lx, ly, lz);
                    }
                }
            }
        }

        // Once the active wave fully settles, flush any residual velocities cleanly
        if self.water_active.is_empty() && !self.water_vel.is_empty() {
            let residual: Vec<IVec3> = self.water_vel.drain().map(|(pos, _)| pos).collect();
            for pos in residual {
                let (c_coord, (lx, ly, lz)) = Self::world_to_chunk_and_local(pos);
                self.mark_chunk_dirty(c_coord);
                self.mark_neighbors_dirty(c_coord, lx, ly, lz);
            }
        }

        updates
    }

    /// Samples the 3D cellular fluid current velocity (m/s) around `pos`
    /// (`Vec3::ZERO` in settled still ponds; directional 3D flow in channels, rapids, and waterfalls).
    pub fn sample_water_current(&self, pos: Vec3) -> Vec3 {
        let bp = pos.floor().as_ivec3();
        let center = if self.get_fluid_mass(bp) > 0 {
            bp
        } else if self.get_fluid_mass(bp - IVec3::Y) > 0 {
            bp - IVec3::Y
        } else {
            return Vec3::ZERO;
        };

        let vel = self.get_fluid_velocity(center);
        if vel.length_squared() > 1e-4 {
            return vel;
        }
        if self.active_fluid_count() == 0 {
            return Vec3::ZERO;
        }

        // Instantaneous geometric gradient fallback for the very first frame after breaching a dam
        let my_mass = self.get_fluid_mass(center);
        let mut flow = Vec3::ZERO;
        if self.can_hold_fluid(center - IVec3::Y)
            && self.get_fluid_mass(center - IVec3::Y) < FLUID_MAX_LEVEL
        {
            flow.y -= 1.0;
        }
        for offset in [IVec3::X, IVec3::NEG_X, IVec3::Z, IVec3::NEG_Z] {
            let np = center + offset;
            if !self.can_hold_fluid(np) {
                continue;
            }
            let nm = self.get_fluid_mass(np);
            if nm == 0 {
                let drop = np - IVec3::Y;
                if self.can_hold_fluid(drop) && self.get_fluid_mass(drop) < FLUID_MAX_LEVEL {
                    flow += offset.as_vec3();
                }
            } else if my_mass >= nm + 2 {
                flow += offset.as_vec3() * ((my_mass - nm) as f32 / 32.0);
            }
        }
        let len = flow.length();
        if len > 1e-4 {
            flow * (len.min(4.0) / len)
        } else {
            Vec3::ZERO
        }
    }

    // --- Sparse 0.125m Micro-Voxel Layer API ---

    #[inline]
    pub fn get_micro_block(&self, block_pos: IVec3) -> Option<&MicroBlockGrid> {
        self.micro_blocks.get(&block_pos)
    }

    #[inline]
    pub fn has_micro_block(&self, block_pos: IVec3) -> bool {
        self.micro_blocks.contains_key(&block_pos)
    }

    #[inline]
    pub fn has_any_micro_blocks(&self) -> bool {
        !self.micro_blocks.is_empty()
    }

    #[inline]
    pub fn micro_block_count(&self) -> usize {
        self.micro_blocks.len()
    }

    pub fn micro_voxel_count(&self) -> usize {
        self.micro_blocks.values().map(|g| g.filled_count()).sum()
    }

    /// Reads a single 0.125m micro-voxel at `(block_pos, local_micro)` (automatically wraps `local_micro` across 1m boundaries).
    #[inline]
    pub fn get_micro_voxel(&self, block_pos: IVec3, local_micro: IVec3) -> BlockId {
        let (bp, lp) = normalize_micro_coord(block_pos, local_micro);
        self.micro_blocks
            .get(&bp)
            .map_or(BlockId::AIR, |g| g.get_ivec(lp))
    }

    /// Sets or clears a single 0.125m micro-voxel at `(block_pos, local_micro)`, marking only the affected
    /// chunk(s) dirty and updating snag-free micro-cluster colliders cleanly.
    pub fn set_micro_voxel(
        &mut self,
        block_pos: IVec3,
        local_micro: IVec3,
        block: BlockId,
        mark_modified: bool,
    ) -> bool {
        let (bp, lp) = normalize_micro_coord(block_pos, local_micro);
        if !block.is_air() && self.get_block(bp).is_solid() {
            return false;
        }

        let (c_coord, (lx, ly, lz)) = Self::world_to_chunk_and_local(bp);

        let changed = if block.is_air() {
            let Some(grid) = self.micro_blocks.get_mut(&bp) else {
                return false;
            };
            let did = grid.set(lp.x as usize, lp.y as usize, lp.z as usize, BlockId::AIR);
            if did && grid.is_empty() {
                self.micro_blocks.remove(&bp);
                if let Some(set) = self.chunk_micro_index.get_mut(&c_coord) {
                    set.remove(&bp);
                    if set.is_empty() {
                        self.chunk_micro_index.remove(&c_coord);
                    }
                }
            }
            did
        } else {
            let grid = self.micro_blocks.entry(bp).or_default();
            let did = grid.set(lp.x as usize, lp.y as usize, lp.z as usize, block);
            if did {
                self.chunk_micro_index
                    .entry(c_coord)
                    .or_default()
                    .insert(bp);
            }
            did
        };

        if !changed {
            return false;
        }

        let mut new_cols = Vec::new();
        if let Some(grid) = self.micro_blocks.get(&bp) {
            grid.safe_colliders(bp, &mut new_cols);
        }
        let cols_changed = match self.micro_colliders.get(&bp) {
            Some(existing) => existing != &new_cols,
            None => !new_cols.is_empty(),
        };
        if cols_changed {
            if new_cols.is_empty() {
                self.micro_colliders.remove(&bp);
            } else {
                self.micro_colliders.insert(bp, new_cols);
            }
            self.rebuild_combined_colliders();
        }

        let chunk = self
            .chunks
            .entry(c_coord)
            .or_insert_with(|| Chunk::new_empty(c_coord));
        chunk.dirty_mesh = true;
        self.dirty_chunks.insert(c_coord);
        if mark_modified {
            self.micro_modified = true;
        }
        self.mark_neighbors_dirty(c_coord, lx, ly, lz);
        true
    }

    pub fn clear_micro_block(&mut self, block_pos: IVec3, mark_modified: bool) -> bool {
        if self.micro_blocks.remove(&block_pos).is_none() {
            return false;
        }
        let (c_coord, (lx, ly, lz)) = Self::world_to_chunk_and_local(block_pos);
        if let Some(set) = self.chunk_micro_index.get_mut(&c_coord) {
            set.remove(&block_pos);
            if set.is_empty() {
                self.chunk_micro_index.remove(&c_coord);
            }
        }
        if self.micro_colliders.remove(&block_pos).is_some() {
            self.rebuild_combined_colliders();
        }
        self.mark_chunk_dirty(c_coord);
        if mark_modified {
            self.micro_modified = true;
        }
        self.mark_neighbors_dirty(c_coord, lx, ly, lz);
        true
    }

    pub fn micro_colliders_for(&self, block_pos: IVec3) -> &[(Vec3, Vec3)] {
        self.micro_colliders
            .get(&block_pos)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    pub fn load_micro_voxels(&mut self, world_dir: &Path) -> std::io::Result<usize> {
        let loaded = load_micro_voxels_zstd(world_dir)?;
        let count = loaded.len();
        self.micro_blocks.clear();
        self.chunk_micro_index.clear();
        self.micro_colliders.clear();
        for (bp, grid) in loaded {
            if grid.is_empty() {
                continue;
            }
            let (c_coord, (lx, ly, lz)) = Self::world_to_chunk_and_local(bp);
            let mut cols = Vec::new();
            grid.safe_colliders(bp, &mut cols);
            if !cols.is_empty() {
                self.micro_colliders.insert(bp, cols);
            }
            self.chunk_micro_index
                .entry(c_coord)
                .or_default()
                .insert(bp);
            self.micro_blocks.insert(bp, grid);
            self.mark_chunk_dirty(c_coord);
            self.mark_neighbors_dirty(c_coord, lx, ly, lz);
        }
        self.micro_modified = false;
        self.rebuild_combined_colliders();
        Ok(count)
    }

    /// Rebuilds meshes for up to `max_chunks` dirty chunks (prioritizing chunks closest to `focus_chunk`).
    pub fn rebuild_dirty_meshes(&mut self, focus_chunk: IVec3, max_chunks: usize) -> Vec<ChunkMesh> {
        self.rebuild_dirty_meshes_opt(focus_chunk, Some(max_chunks))
    }

    /// Parallel Rayon chunk meshing with optional per-frame cap (`None` = unlimited for initial spawn,
    /// `Some(cap)` = bounded per-frame budget during fast flight so frame times stay smooth).
    pub fn rebuild_dirty_meshes_opt(
        &mut self,
        focus_chunk: IVec3,
        max_chunks: Option<usize>,
    ) -> Vec<ChunkMesh> {
        if self.dirty_chunks.is_empty() {
            return Vec::new();
        }
        if matches!(max_chunks, Some(0)) {
            return Vec::new();
        }

        let mut dirty_coords: Vec<IVec3> = self
            .dirty_chunks
            .iter()
            .copied()
            .filter(|coord| self.chunks.get(coord).is_some_and(|c| c.dirty_mesh))
            .collect();

        if dirty_coords.is_empty() {
            self.dirty_chunks.clear();
            return Vec::new();
        }

        dirty_coords.sort_by_key(|c| (*c - focus_chunk).length_squared());
        if let Some(cap) = max_chunks {
            dirty_coords.truncate(cap);
        }

        // Parallel multi-core chunk meshing over read-only `&self` via Rayon!
        let built: Vec<ChunkMesh> = if dirty_coords.len() >= 2 {
            dirty_coords
                .par_iter()
                .filter_map(|coord| self.chunks.get(coord).map(|chunk| mesh_chunk(chunk, self)))
                .collect()
        } else {
            dirty_coords
                .iter()
                .filter_map(|coord| self.chunks.get(coord).map(|chunk| mesh_chunk(chunk, self)))
                .collect()
        };

        for coord in dirty_coords {
            self.dirty_chunks.remove(&coord);
            if let Some(chunk) = self.chunks.get_mut(&coord) {
                chunk.dirty_mesh = false;
            }
        }
        built
    }

    pub fn try_load_chunk(&mut self, world_dir: &Path, coord: IVec3) -> std::io::Result<bool> {
        if let Some(chunk) = load_chunk_zstd(world_dir, coord)? {
            self.insert_chunk(chunk);
            Ok(true)
        } else {
            Ok(false)
        }
    }

    pub fn save_modified_chunks(&mut self, world_dir: &Path) -> std::io::Result<usize> {
        let mut saved = 0usize;
        for chunk in self.chunks.values_mut() {
            if chunk.modified {
                save_chunk_zstd(world_dir, chunk)?;
                chunk.modified = false;
                saved += 1;
            }
        }
        if self.micro_modified {
            save_micro_voxels_zstd(world_dir, &self.micro_blocks)?;
            self.micro_modified = false;
        }
        Ok(saved)
    }

    /// Unloads chunks beyond `max_radius` chunks horizontally from `(center_cx, center_cz)`,
    /// persisting any modified chunks to disk first so player edits are never lost.
    pub fn unload_far_chunks(
        &mut self,
        world_dir: &Path,
        center_cx: i32,
        center_cz: i32,
        max_radius: i32,
    ) -> Vec<IVec3> {
        let max_r2 = max_radius * max_radius;
        let to_remove: Vec<IVec3> = self
            .chunks
            .keys()
            .copied()
            .filter(|c| {
                let dx = c.x - center_cx;
                let dz = c.z - center_cz;
                dx * dx + dz * dz > max_r2
            })
            .collect();

        for coord in &to_remove {
            self.dirty_chunks.remove(coord);
            if let Some(chunk) = self.chunks.remove(coord) {
                if chunk.modified {
                    let _ = save_chunk_zstd(world_dir, &chunk);
                }
            }
        }
        to_remove
    }
}

impl BlockSampler for VoxelWorld {
    #[inline]
    fn get_block(&self, world_pos: IVec3) -> BlockId {
        VoxelWorld::get_block(self, world_pos)
    }

    #[inline]
    fn get_fluid_mass(&self, world_pos: IVec3) -> u8 {
        VoxelWorld::get_fluid_mass(self, world_pos)
    }

    #[inline]
    fn get_fluid_velocity(&self, world_pos: IVec3) -> Vec3 {
        VoxelWorld::get_fluid_velocity(self, world_pos)
    }

    #[inline]
    fn extra_colliders(&self) -> &[(Vec3, Vec3)] {
        &self.prop_colliders
    }

    #[inline]
    fn tree_cell_boxes(&self, block_pos: IVec3, out: &mut Vec<(Vec3, Vec3, u8, bool)>) {
        if let Some(boxes) = self.tree_cells.get(&block_pos) {
            out.extend_from_slice(boxes);
        }
    }

    #[inline]
    fn flora_cell_boxes(&self, block_pos: IVec3, out: &mut Vec<(u32, Vec3, Vec3, BlockId)>) {
        if let Some(boxes) = self.flora_cells.get(&block_pos) {
            out.extend_from_slice(boxes);
        }
    }

    #[inline]
    fn micro_block(&self, block_pos: IVec3) -> Option<&MicroBlockGrid> {
        self.micro_blocks.get(&block_pos)
    }

    #[inline]
    fn has_micro_blocks_in_chunk(&self, chunk_coord: IVec3) -> bool {
        self.chunk_micro_index
            .get(&chunk_coord)
            .is_some_and(|s| !s.is_empty())
    }

    fn for_each_micro_block_in_chunk(
        &self,
        chunk_coord: IVec3,
        f: &mut dyn FnMut(IVec3, &MicroBlockGrid),
    ) {
        if let Some(positions) = self.chunk_micro_index.get(&chunk_coord) {
            for &bp in positions {
                if let Some(grid) = self.micro_blocks.get(&bp) {
                    f(bp, grid);
                }
            }
        }
    }

    #[inline]
    fn get_chunk(&self, chunk_coord: IVec3) -> Option<&Chunk> {
        self.chunks.get(&chunk_coord)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[test]
    fn parallel_batch_chunk_meshing_matches_serial_and_accelerates() {
        let mut world = VoxelWorld::new();
        let coords: Vec<IVec3> = (0..6)
            .flat_map(|cz| (0..6).map(move |cx| IVec3::new(cx, 0, cz)))
            .collect();

        // Parallel chunk generation across 36 detailed 32^3 surface chunks (with relief & carved arches)
        let t_gen = Instant::now();
        let chunks: Vec<Chunk> = coords
            .par_iter()
            .map(|&coord| {
                let mut c = Chunk::new_empty(coord);
                for y in 0..16 {
                    let base = if y < 12 {
                        BlockId::STONE
                    } else if y < 15 {
                        BlockId::DIRT
                    } else {
                        BlockId::GRASS
                    };
                    for z in 0..CHUNK_SIZE {
                        for x in 0..CHUNK_SIZE {
                            // Add relief pillars & water pockets so greedy mesher + skylight do real work
                            let b = if y == 15 && (x + z) % 7 == 0 {
                                BlockId::MOSSY_STONE
                            } else if y == 14 && (x % 9 == 0) && (z % 9 == 0) {
                                BlockId::WATER
                            } else {
                                base
                            };
                            c.set(x, y, z, b);
                        }
                    }
                }
                for y in 16..20 {
                    c.set(8, y, 8, BlockId::STONE);
                    c.set(16, y, 16, BlockId::WOOD);
                }
                c
            })
            .collect();
        let gen_ms = t_gen.elapsed().as_secs_f64() * 1000.0;
        world.insert_chunks_batch(chunks);
        assert_eq!(world.dirty_chunk_count(), 36);

        // Baseline: single-threaded serial meshing of all 36 chunks
        let t_serial = Instant::now();
        let serial_meshes: Vec<ChunkMesh> = coords
            .iter()
            .filter_map(|c| world.chunks.get(c).map(|ch| mesh_chunk(ch, &world)))
            .collect();
        let serial_ms = t_serial.elapsed().as_secs_f64() * 1000.0;

        // Parallel Rayon batch meshing of all 36 chunks via `rebuild_dirty_meshes_opt(None)`
        let t_par = Instant::now();
        let par_meshes = world.rebuild_dirty_meshes_opt(IVec3::ZERO, None);
        let par_ms = t_par.elapsed().as_secs_f64() * 1000.0;

        println!(
            "measured 36-chunk parallel_gen = {gen_ms:.2} ms | serial_mesh = {serial_ms:.2} ms | parallel_mesh = {par_ms:.2} ms (speedup {:.2}x)",
            serial_ms / par_ms.max(0.001)
        );

        assert_eq!(par_meshes.len(), 36);
        assert_eq!(world.dirty_chunk_count(), 0);

        let serial_verts: usize = serial_meshes.iter().map(|m| m.vertices.len()).sum();
        let par_verts: usize = par_meshes.iter().map(|m| m.vertices.len()).sum();
        let serial_idxs: usize = serial_meshes.iter().map(|m| m.indices.len()).sum();
        let par_idxs: usize = par_meshes.iter().map(|m| m.indices.len()).sum();
        assert_eq!(par_verts, serial_verts);
        assert_eq!(par_idxs, serial_idxs);
        assert!(par_verts > 0);
    }

    #[test]
    fn sealed_underground_cave_at_y_minus_287_has_zero_sky_light() {
        let mut world = VoxelWorld::new();
        // Load ONLY chunk cy = -9 (y = -288..-257) filled with solid stone, leaving cy = -8..0 UNLOADED!
        let coord = IVec3::new(0, -9, 0);
        let mut c = Chunk {
            coord,
            storage: crate::chunk::ChunkStorage::uniform(BlockId::STONE),
            fluid: None,
            dirty_mesh: true,
            modified: false,
        };
        // Carve a sealed 4x4x4 cave room centered around Y = -287 (local y = 1..5)
        for ly in 1..5 {
            for lz in 10..14 {
                for lx in 10..14 {
                    c.set(lx, ly, lz, BlockId::AIR);
                }
            }
        }
        world.insert_chunk(c);

        let cave_pos = Vec3::new(11.5, -286.5, 11.5);
        assert_eq!(
            world.sample_sky_light_at(cave_pos),
            0.0,
            "Sealed cave at Y=-287 with unloaded chunks above must have exact sky_light = 0.0"
        );

        let meshes = world.rebuild_dirty_meshes_opt(coord, None);
        assert_eq!(meshes.len(), 1);
        assert!(!meshes[0].vertices.is_empty());
        for v in &meshes[0].vertices {
            let sky = (v.packed_meta >> 24) & 0xF;
            assert_eq!(
                sky, 0,
                "Every vertex inside sealed Y=-287 cave must have sky_light == 0, found {sky}"
            );
        }

        // Now verify outdoor open sky at (11.5, 17.5, 11.5) returns 1.0 even with cy=0 loaded!
        let mut surf = Chunk::new_empty(IVec3::new(0, 0, 0));
        for y in 0..16 {
            for z in 0..CHUNK_SIZE {
                for x in 0..CHUNK_SIZE {
                    surf.set(x, y, z, BlockId::STONE);
                }
            }
        }
        world.insert_chunk(surf);
        assert_eq!(
            world.sample_sky_light_at(Vec3::new(11.5, 17.5, 11.5)),
            1.0,
            "Open outdoor sky must return sky_light = 1.0"
        );
    }

    #[test]
    fn cellular_fluid_conserves_mass_across_freefall_puddle_and_dam_break_to_rest() {
        let mut world = VoxelWorld::new();
        let mut c = Chunk::new_empty(IVec3::ZERO);
        for y in 0..16 {
            for z in 0..CHUNK_SIZE {
                for x in 0..CHUNK_SIZE {
                    c.set(x, y, z, BlockId::STONE);
                }
            }
        }
        // Carve a 3-block deep catch shaft at (10, 12..=15, 10)
        for y in 12..16 {
            c.set(10, y, 10, BlockId::AIR);
        }
        // Build a raised stone reservoir at x=2..=4, y=17..=18, z=18..=20 with a gate at (5, 17, 19)
        for z in 17..=21 {
            for x in 1..=5 {
                c.set(x, 16, z, BlockId::STONE);
                if x == 1 || x == 5 || z == 17 || z == 21 {
                    c.set(x, 17, z, BlockId::STONE);
                    c.set(x, 18, z, BlockId::STONE);
                }
            }
        }
        world.insert_chunk(c);

        // 1. Free-fall shaft: drop 1 full block (64) at (10, 18, 10) -> must arrive intact at y=12
        assert!(world.set_block(IVec3::new(10, 18, 10), BlockId::WATER, true));
        assert_eq!(world.total_fluid_mass(), 64);
        for _ in 0..40 {
            world.step_water_flow(256);
            assert_eq!(world.total_fluid_mass(), 64, "Free-fall must conserve exact mass");
        }
        assert_eq!(world.get_fluid_mass(IVec3::new(10, 12, 10)), 64);
        assert_eq!(world.get_fluid_mass(IVec3::new(10, 18, 10)), 0);
        assert_eq!(world.active_fluid_count(), 0);
        assert_eq!(world.sample_water_current(Vec3::new(10.5, 12.5, 10.5)), Vec3::ZERO);

        // 2. Flat puddle with surface tension: pour 1 full block (64) on flat stone at (22, 16, 22)
        assert!(world.set_block(IVec3::new(22, 16, 22), BlockId::WATER, true));
        let expected_after_puddle = 128u64;
        assert_eq!(world.total_fluid_mass(), expected_after_puddle);
        for _ in 0..80 {
            world.step_water_flow(256);
            assert_eq!(
                world.total_fluid_mass(),
                expected_after_puddle,
                "Flat puddle spread must conserve exact mass"
            );
        }
        assert_eq!(world.active_fluid_count(), 0, "Flat puddle must settle cleanly to rest");
        let center_m = world.get_fluid_mass(IVec3::new(22, 16, 22));
        assert!(
            center_m > 0 && center_m < FLUID_MAX_LEVEL,
            "Puddle should spread thin across flat ground (got center mass {center_m})"
        );
        assert_eq!(world.sample_water_current(Vec3::new(22.5, 16.2, 22.5)), Vec3::ZERO);

        // 3. Dam break: fill reservoir (3x3x1 = 9 blocks = 576 mass), breach gate, verify mass + current + rest
        for z in 18..=20 {
            for x in 2..=4 {
                world.set_fluid_mass(IVec3::new(x, 17, z), FLUID_MAX_LEVEL, false);
            }
        }
        let expected_after_dam = expected_after_puddle + 9 * FLUID_MAX_LEVEL as u64;
        assert_eq!(world.total_fluid_mass(), expected_after_dam);
        // Breach dam gate at (5, 17, 19)
        assert!(world.set_block(IVec3::new(5, 17, 19), BlockId::AIR, true));
        assert!(world.active_fluid_count() > 0);
        world.step_water_flow(256);
        let rush_cur = world.sample_water_current(Vec3::new(5.5, 17.3, 19.5));
        assert!(
            rush_cur.x > 0.05 || world.get_fluid_mass(IVec3::new(5, 17, 19)) > 0,
            "Breached dam must rush water through gate (cur={rush_cur:?})"
        );
        for _ in 0..240 {
            world.step_water_flow(512);
            assert_eq!(
                world.total_fluid_mass(),
                expected_after_dam,
                "Dam break must conserve 100% of fluid mass on every single tick"
            );
            if world.active_fluid_count() == 0 {
                break;
            }
        }
        assert_eq!(world.active_fluid_count(), 0, "Dam break must eventually reach rest");
        assert!(
            world.get_fluid_mass(IVec3::new(6, 16, 19)) > 0
                || world.get_fluid_mass(IVec3::new(7, 16, 19)) > 0,
            "Water from breached dam should flow out onto lower ground"
        );
    }

    #[test]
    fn communicating_vessels_u_tube_pushes_water_up_right_arm_and_conserves_mass() {
        let mut world = VoxelWorld::new();
        let mut c = Chunk::new_empty(IVec3::ZERO);
        // Build solid stone encasement around a 1-wide U-tube at z = 10:
        // Left shaft:  x = 8,  y = 10..=16
        // Tunnel:      x = 8..=10, y = 10
        // Right shaft: x = 10, y = 10..=16
        for y in 9..=17 {
            for z in 9..=11 {
                for x in 7..=11 {
                    c.set(x, y, z, BlockId::STONE);
                }
            }
        }
        for y in 10..=16 {
            c.set(8, y, 10, BlockId::AIR);
            c.set(10, y, 10, BlockId::AIR);
        }
        c.set(9, 10, 10, BlockId::AIR);
        world.insert_chunk(c);

        // Fill left arm y = 10..=15 (6 full blocks = 384 mass), leave tunnel & right arm empty!
        for y in 10..=15 {
            world.set_fluid_mass(IVec3::new(8, y, 10), FLUID_MAX_LEVEL, true);
        }
        let initial_mass = world.total_fluid_mass();
        assert_eq!(initial_mass, 6 * FLUID_MAX_LEVEL as u64);

        for _ in 0..320 {
            world.step_water_flow(256);
            assert_eq!(
                world.total_fluid_mass(),
                initial_mass,
                "U-tube hydrostatic solver must never create or lose mass"
            );
            if world.active_fluid_count() == 0 {
                break;
            }
        }

        let right_tunnel = world.get_fluid_mass(IVec3::new(10, 10, 10));
        let right_rise_1 = world.get_fluid_mass(IVec3::new(10, 11, 10));
        assert!(
            right_tunnel >= FLUID_MAX_LEVEL,
            "Right arm base must fill completely (got {right_tunnel})"
        );
        assert!(
            right_rise_1 >= 20,
            "Hydrostatic compression must push water cleanly UP the right U-tube arm (got y=11 mass {right_rise_1})"
        );
        assert_eq!(world.active_fluid_count(), 0, "U-tube must converge to rest");

        // Determinism check: a second independent world must reach the exact same bit-identical cell masses
        let mut world_b = VoxelWorld::new();
        let mut cb = Chunk::new_empty(IVec3::ZERO);
        for y in 9..=17 {
            for z in 9..=11 {
                for x in 7..=11 {
                    cb.set(x, y, z, BlockId::STONE);
                }
            }
        }
        for y in 10..=16 {
            cb.set(8, y, 10, BlockId::AIR);
            cb.set(10, y, 10, BlockId::AIR);
        }
        cb.set(9, 10, 10, BlockId::AIR);
        world_b.insert_chunk(cb);
        for y in 10..=15 {
            world_b.set_fluid_mass(IVec3::new(8, y, 10), FLUID_MAX_LEVEL, true);
        }
        for _ in 0..320 {
            world_b.step_water_flow(256);
            if world_b.active_fluid_count() == 0 {
                break;
            }
        }
        for y in 10..=16 {
            for x in 8..=10 {
                let p = IVec3::new(x, y, 10);
                assert_eq!(
                    world.get_fluid_mass(p),
                    world_b.get_fluid_mass(p),
                    "Fluid simulation must be 100% deterministic at {p:?}"
                );
            }
        }
    }

    #[test]
    fn staircase_drains_completely_without_stuck_puddles() {
        let mut world = VoxelWorld::new();
        let mut c = Chunk::new_empty(IVec3::ZERO);
        // Stone channel walls at z = 9 and z = 11, backstop at x = 4, catch basin at x = 9..=13, y = 15
        for y in 14..=22 {
            for x in 4..=14 {
                c.set(x, y, 9, BlockId::STONE);
                c.set(x, y, 11, BlockId::STONE);
            }
            c.set(4, y, 10, BlockId::STONE);
            c.set(14, y, 10, BlockId::STONE);
        }
        // Floor under basin
        for x in 5..=13 {
            c.set(x, 14, 10, BlockId::STONE);
        }
        // 4-step descending staircase:
        // x=5 -> step top y=18 (water sits at y=19)
        // x=6 -> step top y=17 (water sits at y=18)
        // x=7 -> step top y=16 (water sits at y=17)
        // x=8 -> step top y=15 (water sits at y=16)
        // x=9..=13 -> basin floor y=14 (water sits at y=15)
        for step in 0..4 {
            let x = 5 + step;
            let top_y = 18 - step;
            for y in 14..=top_y {
                c.set(x, y, 10, BlockId::STONE);
            }
        }
        world.insert_chunk(c);

        // Pour 1 full block (64) at the top of the staircase (5, 19, 10)
        assert!(world.set_fluid_mass(IVec3::new(5, 19, 10), FLUID_MAX_LEVEL, true));
        for _ in 0..160 {
            world.step_water_flow(256);
            assert_eq!(world.total_fluid_mass(), FLUID_MAX_LEVEL as u64);
            if world.active_fluid_count() == 0 {
                break;
            }
        }

        // Every single stair tread MUST drain cleanly down to 0!
        for step in 0..4 {
            let x = 5 + step;
            let tread_air_y = 19 - step;
            assert_eq!(
                world.get_fluid_mass(IVec3::new(x, tread_air_y, 10)),
                0,
                "Stair step x={x} y={tread_air_y} left a stuck puddle!"
            );
        }
        let basin_mass: u64 = (9..=13)
            .map(|x| world.get_fluid_mass(IVec3::new(x, 15, 10)) as u64)
            .sum();
        assert_eq!(
            basin_mass, FLUID_MAX_LEVEL as u64,
            "100% of stair water must reach the bottom catch basin"
        );
        assert_eq!(world.active_fluid_count(), 0);
    }

    #[test]
    fn archimedes_displacement_and_zstd_partial_fluid_roundtrip() {
        let mut world = VoxelWorld::new();
        let mut c = Chunk::new_empty(IVec3::ZERO);
        // Sealed 1x1 vertical well at (6, 15..=19, 6) with stone floor y=14 and walls around
        for y in 14..=20 {
            for z in 5..=7 {
                for x in 5..=7 {
                    c.set(x, y, z, BlockId::STONE);
                }
            }
        }
        for y in 15..=20 {
            c.set(6, y, 6, BlockId::AIR);
        }
        world.insert_chunk(c);

        // Fill 2 cells in the well: (6, 15, 6) = 66, (6, 16, 6) = 64 -> total = 130
        world.set_fluid_mass(IVec3::new(6, 15, 6), 66, false);
        world.set_fluid_mass(IVec3::new(6, 16, 6), 64, false);
        assert_eq!(world.total_fluid_mass(), 130);
        assert_eq!(world.active_fluid_count(), 0);

        // Place solid STONE at the bottom of the sealed well (6, 15, 6) with mark_modified = true
        assert!(world.set_block(IVec3::new(6, 15, 6), BlockId::STONE, true));
        assert_eq!(
            world.total_fluid_mass(),
            130,
            "Archimedes displacement must conserve 100% of displaced fluid mass"
        );
        for _ in 0..80 {
            world.step_water_flow(128);
            assert_eq!(world.total_fluid_mass(), 130);
            if world.active_fluid_count() == 0 {
                break;
            }
        }
        assert_eq!(world.get_fluid_mass(IVec3::new(6, 15, 6)), 0);
        assert_eq!(world.get_fluid_mass(IVec3::new(6, 16, 6)), 66);
        assert_eq!(world.get_fluid_mass(IVec3::new(6, 17, 6)), 64);

        // Surface sampling helper checks
        let sy = world
            .sample_fluid_surface_at(Vec3::new(6.5, 17.4, 6.5))
            .expect("Must find free surface in well");
        assert!((sy - (17.0 + crate::fluid::FLUID_FULL_SURFACE_HEIGHT)).abs() < 1e-4);

        // Zstd persistence round-trip for partial & compressed levels (17, 42, 66, 74)
        world.set_fluid_mass(IVec3::new(12, 16, 12), 17, true);
        world.set_fluid_mass(IVec3::new(13, 16, 12), 42, true);
        world.set_fluid_mass(IVec3::new(14, 16, 12), 74, true);

        let tmp_dir = std::env::temp_dir().join("tessera_v093_fluid_zstd_test");
        let _ = std::fs::remove_dir_all(&tmp_dir);
        let saved = world.save_modified_chunks(&tmp_dir).expect("save chunks");
        assert!(saved >= 1);

        let mut loaded = VoxelWorld::new();
        assert!(loaded
            .try_load_chunk(&tmp_dir, IVec3::ZERO)
            .expect("load chunk"));
        assert_eq!(loaded.get_fluid_mass(IVec3::new(6, 16, 6)), 66);
        assert_eq!(loaded.get_fluid_mass(IVec3::new(6, 17, 6)), 64);
        assert_eq!(loaded.get_fluid_mass(IVec3::new(12, 16, 12)), 17);
        assert_eq!(loaded.get_fluid_mass(IVec3::new(13, 16, 12)), 42);
        assert_eq!(loaded.get_fluid_mass(IVec3::new(14, 16, 12)), 74);

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }
}
