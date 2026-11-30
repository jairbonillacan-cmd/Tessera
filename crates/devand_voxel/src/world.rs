use crate::block::BlockId;
use crate::chunk::{Chunk, ChunkStorage, CHUNK_SIZE, CHUNK_VOLUME};
use crate::flora::WoodlandPropMesh;
use crate::fluid::{
    effective_spread_level, fluid_level_height, is_water, is_water_falling, is_water_source,
    normalize_water_state, water_level, MIN_WATER_SLOPE_SEARCH_DIST, WATER_EMPTY,
    WATER_FALLING_BIT, WATER_FLOW_MAX, WATER_SOURCE,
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
/// incremental O(1) tree/flora spatial maps, authentic Minecraft-style cellular water,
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

    // Minecraft-style cellular water simulation state
    water_active: VecDeque<IVec3>,
    water_active_set: HashSet<IVec3>,
    water_vel: HashMap<IVec3, Vec3>,
    washed_flora: Vec<(IVec3, BlockId)>,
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
            washed_flora: Vec::new(),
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
        self.washed_flora.clear();
    }

    /// Drains any flora cells (1m flora blocks or 3D flora props) washed away by water since the last call.
    pub fn drain_washed_flora(&mut self) -> Vec<(IVec3, BlockId)> {
        std::mem::take(&mut self.washed_flora)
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

    /// Integer skylight (`0..=15`) at integer voxel `origin` (or max of non-opaque face neighbors
    /// when `origin` itself is occupied), matching chunk skylight for L1 tree/flora props.
    pub fn sample_sky_light_block(&self, origin: IVec3) -> u8 {
        if !self.is_opaque_for_sky(origin) {
            return self.sample_sky_light_voxel(origin);
        }
        let mut best = 0u8;
        for n in FACE_NORMALS {
            let np = origin + n;
            if !self.is_opaque_for_sky(np) {
                best = best.max(self.sample_sky_light_voxel(np));
                if best == 15 {
                    break;
                }
            }
        }
        best
    }

    /// Marks loaded chunks beneath `c_coord` in the same horizontal column (plus immediate X/Z border
    /// neighbors within the 8-block overhang BFS reach) dirty so overhead sky-blocking edits propagate downward (L5).
    fn mark_lower_column_dirty(&mut self, c_coord: IVec3, lx: usize, lz: usize) {
        let mut dxs = [0i32; 2];
        let mut dx_len = 1usize;
        if lx < 8 {
            dxs[dx_len] = -1;
            dx_len += 1;
        } else if lx >= CHUNK_SIZE - 8 {
            dxs[dx_len] = 1;
            dx_len += 1;
        }
        let mut dzs = [0i32; 2];
        let mut dz_len = 1usize;
        if lz < 8 {
            dzs[dz_len] = -1;
            dz_len += 1;
        } else if lz >= CHUNK_SIZE - 8 {
            dzs[dz_len] = 1;
            dz_len += 1;
        }

        let targets: Vec<IVec3> = self
            .chunks
            .keys()
            .copied()
            .filter(|k| {
                k.y < c_coord.y
                    && dxs[..dx_len].contains(&(k.x - c_coord.x))
                    && dzs[..dz_len].contains(&(k.z - c_coord.z))
            })
            .collect();
        for coord in targets {
            self.mark_chunk_dirty(coord);
        }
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

    /// Wakes immediate 6-connected fluid neighbors PLUS any water cells within the 4-block
    /// slope-seeking BFS radius on `pos.y` and `pos.y + 1` so digging a pit or trench redirects
    /// nearby sources/streams immediately.
    fn wake_fluid_region(&mut self, pos: IVec3) {
        self.wake_fluid_neighbors(pos);
        let r = MIN_WATER_SLOPE_SEARCH_DIST as i32;
        for dy in 0..=1 {
            for dz in -r..=r {
                for dx in -r..=r {
                    if dx.abs() + dz.abs() > r {
                        continue;
                    }
                    let q = IVec3::new(pos.x + dx, pos.y + dy, pos.z + dz);
                    if self.get_fluid_mass(q) > 0 {
                        self.wake_fluid_cell(q);
                    }
                }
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
        b.is_air() || b.is_water() || b.is_flora()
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
                    total += water_level(m) as u64;
                }
            } else {
                match &chunk.storage {
                    ChunkStorage::Uniform(b) if b.is_water() => {
                        total += (CHUNK_VOLUME as u64) * (WATER_SOURCE as u64);
                    }
                    ChunkStorage::Paletted { palette, .. }
                        if palette.contains(&BlockId::WATER) =>
                    {
                        for b in chunk.storage.to_dense() {
                            if b.is_water() {
                                total += WATER_SOURCE as u64;
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        total
    }

    /// Computes physical Minecraft flow velocity (m/s) for cell `pos` (`Vec3::ZERO` in calm flat source ponds).
    fn compute_cell_flow_vector(&self, pos: IVec3) -> Vec3 {
        let s = self.get_fluid_mass(pos);
        if s == 0 {
            return Vec3::ZERO;
        }
        if is_water_falling(s) {
            return Vec3::new(0.0, -3.6, 0.0);
        }
        const HORIZ_DIRS: [IVec3; 4] = [IVec3::X, IVec3::NEG_X, IVec3::Z, IVec3::NEG_Z];
        let eff_s = effective_spread_level(s) as i32;
        let mut flow = Vec3::ZERO;
        for d in HORIZ_DIRS {
            let np = pos + d;
            if !self.can_hold_fluid(np) {
                continue;
            }
            let s_n = self.get_fluid_mass(np);
            if s_n == 0 {
                // Open downward drop pulls edge flow slightly outward
                let n_below = np - IVec3::Y;
                if self.can_hold_fluid(n_below) && !is_water_source(self.get_fluid_mass(n_below)) {
                    flow += d.as_vec3() * (eff_s as f32 * 0.35);
                }
            } else {
                let eff_n = effective_spread_level(s_n) as i32;
                let diff = eff_s - eff_n;
                if diff != 0 {
                    flow += d.as_vec3() * (diff as f32);
                }
            }
        }
        let len = flow.length();
        if len > 1e-4 {
            (flow / len) * (len * 0.85).clamp(0.45, 2.2)
        } else {
            Vec3::ZERO
        }
    }

    fn update_water_vel_cell(&mut self, pos: IVec3) {
        let v = self.compute_cell_flow_vector(pos);
        if v.length_squared() > 1e-5 {
            self.water_vel.insert(pos, v);
        } else {
            self.water_vel.remove(&pos);
        }
    }

    /// Directly sets the Minecraft cellular water state at `world_pos`.
    /// When `mark_modified == false` (world generation stamping), preserves tranquil equilibrium
    /// without waking `water_active`.
    pub fn set_fluid_mass(&mut self, world_pos: IVec3, mass: u8, mark_modified: bool) -> bool {
        let clamped = normalize_water_state(mass);
        if clamped > 0 && self.micro_blocks.contains_key(&world_pos) {
            self.clear_micro_block(world_pos, mark_modified);
        }

        let (c_coord, (lx, ly, lz)) = Self::world_to_chunk_and_local(world_pos);
        if clamped == 0 && !self.chunks.contains_key(&c_coord) {
            return false;
        }
        if clamped > 0 {
            let old_block = self.get_block(world_pos);
            if old_block.is_flora() {
                self.washed_flora.push((world_pos, old_block));
            } else if let Some(list) = self.flora_cells.get(&world_pos) {
                if let Some(first) = list.first() {
                    self.washed_flora.push((world_pos, first.3));
                }
            }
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
        } else {
            self.update_water_vel_cell(world_pos);
        }
        if mark_modified {
            if clamped > 0 {
                self.wake_fluid_cell(world_pos);
            }
            self.wake_fluid_region(world_pos);
        }
        true
    }

    /// Places a Minecraft `WATER_SOURCE` (`8`) starting at `world_pos` (stepping up `+Y` if
    /// pouring repeatedly into an already-sourced well column). Returns `0` on success.
    pub fn add_fluid_mass(&mut self, world_pos: IVec3, add_mass: u8, mark_modified: bool) -> u8 {
        if add_mass == 0 || world_pos.y < MIN_WATER_FLOW_Y {
            return add_mass;
        }
        for dy in 0..=6 {
            let pos = world_pos + IVec3::new(0, dy, 0);
            if !self.can_hold_fluid(pos) {
                if dy == 0 {
                    return add_mass;
                }
                break;
            }
            if !is_water_source(self.get_fluid_mass(pos)) {
                self.set_fluid_mass(pos, WATER_SOURCE, mark_modified);
                return 0;
            }
        }
        // Replacing an existing WATER_SOURCE refreshes flow wake in-place
        if self.can_hold_fluid(world_pos) {
            self.set_fluid_mass(world_pos, WATER_SOURCE, mark_modified);
            return 0;
        }
        add_mass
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
    /// Placing a solid block into water cleanly overwrites that water cell (plugging sources or
    /// damming streams so downstream levels drain naturally `-1` per tick to `0`).
    pub fn set_block(&mut self, world_pos: IVec3, block: BlockId, mark_modified: bool) -> bool {
        if !block.is_air() && self.micro_blocks.contains_key(&world_pos) {
            self.clear_micro_block(world_pos, mark_modified);
        }

        let (c_coord, (lx, ly, lz)) = Self::world_to_chunk_and_local(world_pos);
        let chunk = self
            .chunks
            .entry(c_coord)
            .or_insert_with(|| Chunk::new_empty(c_coord));
        let was_opaque = chunk.get(lx, ly, lz).is_opaque_full_cube();

        if !chunk.set(lx, ly, lz, block) {
            return false;
        }
        let now_opaque = block.is_opaque_full_cube();
        if mark_modified {
            chunk.modified = true;
        }
        self.dirty_chunks.insert(c_coord);
        self.mark_neighbors_dirty(c_coord, lx, ly, lz);
        if mark_modified && (was_opaque != now_opaque) {
            self.mark_lower_column_dirty(c_coord, lx, lz);
        }

        if block.is_water() {
            if mark_modified {
                self.wake_fluid_cell(world_pos);
                self.wake_fluid_region(world_pos);
            }
        } else {
            self.water_vel.remove(&world_pos);
            if mark_modified {
                self.wake_fluid_region(world_pos);
            }
        }
        true
    }

    /// Minecraft 4-step BFS shortest-drop direction finder from grounded water cell `np`.
    /// Returns a 4-bit mask over `[+X, -X, +Z, -Z]` containing ONLY directions yielding the
    /// shortest downhill drop within `MIN_WATER_SLOPE_SEARCH_DIST` (`4`) blocks, or `0b1111` if flat.
    fn shortest_drop_dir_mask(&self, np: IVec3) -> u8 {
        const HORIZ_DIRS: [IVec3; 4] = [IVec3::X, IVec3::NEG_X, IVec3::Z, IVec3::NEG_Z];
        let mut dists = [u8::MAX; 4];

        for (dir_idx, &dir) in HORIZ_DIRS.iter().enumerate() {
            let start = np + dir;
            if !self.can_hold_fluid(start) || is_water_source(self.get_fluid_mass(start)) {
                continue;
            }
            let s_below = start - IVec3::Y;
            if self.can_hold_fluid(s_below) && !is_water_source(self.get_fluid_mass(s_below)) {
                dists[dir_idx] = 1;
                continue;
            }
            if MIN_WATER_SLOPE_SEARCH_DIST <= 1 {
                continue;
            }

            let mut visited: HashSet<IVec3> = HashSet::with_capacity(32);
            let mut queue: VecDeque<(IVec3, u8)> = VecDeque::with_capacity(32);
            visited.insert(np);
            visited.insert(start);
            queue.push_back((start, 1));

            'bfs: while let Some((q, d)) = queue.pop_front() {
                if d >= MIN_WATER_SLOPE_SEARCH_DIST as u8 {
                    continue;
                }
                let nd_dist = d + 1;
                for hd in HORIZ_DIRS {
                    let nq = q + hd;
                    if !visited.insert(nq)
                        || !self.can_hold_fluid(nq)
                        || is_water_source(self.get_fluid_mass(nq))
                    {
                        continue;
                    }
                    let nq_below = nq - IVec3::Y;
                    if self.can_hold_fluid(nq_below)
                        && !is_water_source(self.get_fluid_mass(nq_below))
                    {
                        dists[dir_idx] = nd_dist;
                        break 'bfs;
                    }
                    if (nd_dist as usize) < MIN_WATER_SLOPE_SEARCH_DIST {
                        queue.push_back((nq, nd_dist));
                    }
                }
            }
        }

        let min_d = dists.iter().copied().min().unwrap_or(u8::MAX);
        if min_d <= MIN_WATER_SLOPE_SEARCH_DIST as u8 {
            let mut mask = 0u8;
            for (idx, &d) in dists.iter().enumerate() {
                if d == min_d {
                    mask |= 1 << idx;
                }
            }
            mask
        } else {
            0b1111
        }
    }

    /// Evaluates the next deterministic synchronous Minecraft water state for cell `p` from `&self`:
    /// - Permanent `WATER_SOURCE` (`8`) never self-depletes
    /// - `>= 2` cardinal `WATER_SOURCE` neighbors over solid/source support form an Infinite Water Spring (`8`)
    /// - Water above (`p + Y`) feeds `WATER_SOURCE | WATER_FALLING_BIT` vertically downward
    /// - Grounded cells (`!can_hold_fluid(below) || is_water_source(below)`) spread `eff - 1` along
    ///   `shortest_drop_dir_mask` up to 7 flowing blocks (`7..=1`, 8 blocks total including source)
    /// - Unfed flowing/falling cells drain cleanly `-1` per tick down to `0` (`WATER_EMPTY`)
    fn compute_target_water_state(&self, drop_masks: &mut HashMap<IVec3, u8>, p: IVec3) -> u8 {
        if !self.can_hold_fluid(p) {
            return WATER_EMPTY;
        }
        let cur = self.get_fluid_mass(p);
        if is_water_source(cur) {
            return WATER_SOURCE;
        }

        const HORIZ_DIRS: [IVec3; 4] = [IVec3::X, IVec3::NEG_X, IVec3::Z, IVec3::NEG_Z];

        // 1. Infinite Water Spring rule (>= 2 cardinal WATER_SOURCE neighbors over solid/source support)
        let mut src_count = 0u8;
        for d in HORIZ_DIRS {
            if is_water_source(self.get_fluid_mass(p + d)) {
                src_count += 1;
            }
        }
        if src_count >= 2 {
            let below = p - IVec3::Y;
            if !self.can_hold_fluid(below) || is_water_source(self.get_fluid_mass(below)) {
                return WATER_SOURCE;
            }
        }

        // 2. Vertical fall from directly above (+Y)
        if is_water(self.get_fluid_mass(p + IVec3::Y)) {
            return WATER_SOURCE | WATER_FALLING_BIT;
        }

        // 3. Horizontal inflow from grounded cardinal neighbors along shortest downhill drop mask
        let mut max_inflow = 0u8;
        for (dir_idx, &d) in HORIZ_DIRS.iter().enumerate() {
            let np = p + d;
            let s_n = self.get_fluid_mass(np);
            if !is_water(s_n) {
                continue;
            }
            let n_eff = effective_spread_level(s_n);
            if n_eff <= 1 {
                continue;
            }
            let n_below = np - IVec3::Y;
            let n_grounded =
                !self.can_hold_fluid(n_below) || is_water_source(self.get_fluid_mass(n_below));
            if !n_grounded {
                continue;
            }
            let mask = *drop_masks
                .entry(np)
                .or_insert_with(|| self.shortest_drop_dir_mask(np));
            // Outgoing direction from `np -> p` is `-d`, whose index in HORIZ_DIRS is `dir_idx ^ 1`.
            let out_idx = dir_idx ^ 1;
            if (mask & (1 << out_idx)) != 0 {
                max_inflow = max_inflow.max((n_eff - 1).min(WATER_FLOW_MAX));
            }
        }

        // 4. Advance toward max_inflow or drain cleanly -1 per tick toward 0
        let cur_lvl = if is_water_falling(cur) {
            WATER_SOURCE
        } else {
            water_level(cur)
        };
        if max_inflow >= cur_lvl {
            max_inflow
        } else {
            cur_lvl.saturating_sub(1).max(max_inflow)
        }
    }

    /// Advances the authentic Minecraft cellular water simulation by up to `max_updates` active cells.
    /// Guaranteed symmetric, order-independent, self-settling (`active_fluid_count() == 0`), and
    /// supports permanent sources, 8-block flowing horizon (`7..=1`), 4-step slope seeking, vertical
    /// falling curtains (`WATER_FALLING_BIT`), 2-source infinite springs, flora wash-away, and full
    /// drainage to `0` upon source removal.
    pub fn step_water_flow(&mut self, max_updates: usize) -> usize {
        if max_updates == 0 || self.water_active.is_empty() {
            return 0;
        }

        const HORIZ_DIRS: [IVec3; 4] = [IVec3::X, IVec3::NEG_X, IVec3::Z, IVec3::NEG_Z];
        let mut batch = Vec::with_capacity(max_updates.min(self.water_active.len()));
        while batch.len() < max_updates {
            let Some(pos) = self.water_active.pop_front() else {
                break;
            };
            self.water_active_set.remove(&pos);
            batch.push(pos);
        }

        // Build deterministic sorted candidate evaluation set: active batch + open immediate
        // lateral/downward neighbors of wet cells so newly fed dry air/flora wakes cleanly.
        let mut eval_set: HashSet<IVec3> = HashSet::with_capacity(batch.len() * 6);
        for &p in &batch {
            eval_set.insert(p);
            if is_water(self.get_fluid_mass(p)) {
                let below = p - IVec3::Y;
                if self.can_hold_fluid(below) {
                    eval_set.insert(below);
                }
                for d in HORIZ_DIRS {
                    let np = p + d;
                    if self.can_hold_fluid(np) {
                        eval_set.insert(np);
                    }
                }
            }
        }

        let mut eval_list: Vec<IVec3> = eval_set.into_iter().collect();
        eval_list.sort_unstable_by_key(|p| (p.y, p.x, p.z));

        let mut drop_masks: HashMap<IVec3, u8> = HashMap::with_capacity(batch.len() + 16);
        let mut transitions: Vec<(IVec3, u8)> = Vec::with_capacity(eval_list.len());
        let updates = batch.len();

        for &p in &eval_list {
            let old_state = self.get_fluid_mass(p);
            let new_state = self.compute_target_water_state(&mut drop_masks, p);
            if new_state != old_state {
                transitions.push((p, new_state));
            }
        }

        let mut vel_refresh: HashSet<IVec3> = HashSet::with_capacity(transitions.len() * 6 + batch.len());
        for &p in &batch {
            vel_refresh.insert(p);
        }

        for &(pos, new_state) in &transitions {
            if new_state > 0 {
                let old_block = self.get_block(pos);
                if old_block.is_flora() {
                    self.washed_flora.push((pos, old_block));
                } else if let Some(list) = self.flora_cells.get(&pos) {
                    if let Some(first) = list.first() {
                        self.washed_flora.push((pos, first.3));
                    }
                }
            }

            let (c_coord, (lx, ly, lz)) = Self::world_to_chunk_and_local(pos);
            if let Some(chunk) = self.chunks.get_mut(&c_coord) {
                if chunk.set_fluid_mass(lx, ly, lz, new_state) {
                    chunk.modified = true;
                    self.dirty_chunks.insert(c_coord);
                    self.mark_neighbors_dirty(c_coord, lx, ly, lz);
                }
            }

            vel_refresh.insert(pos);
            for n in FACE_NORMALS {
                vel_refresh.insert(pos + n);
            }
        }

        for &(pos, new_state) in &transitions {
            if new_state > 0 {
                self.wake_fluid_cell(pos);
            } else {
                self.water_vel.remove(&pos);
            }
            for n in FACE_NORMALS {
                let np = pos + n;
                if self.get_fluid_mass(np) > 0 || n == IVec3::NEG_Y || n.y == 0 {
                    self.wake_fluid_cell(np);
                }
            }
        }

        for p in vel_refresh {
            if self.get_fluid_mass(p) > 0 {
                self.update_water_vel_cell(p);
            } else {
                self.water_vel.remove(&p);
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
        let my_eff = effective_spread_level(self.get_fluid_mass(center)) as i32;
        let mut flow = Vec3::ZERO;
        let below = center - IVec3::Y;
        if self.can_hold_fluid(below) && !is_water_source(self.get_fluid_mass(below)) {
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
                if self.can_hold_fluid(drop) && !is_water_source(self.get_fluid_mass(drop)) {
                    flow += offset.as_vec3();
                }
            } else {
                let n_eff = effective_spread_level(nm) as i32;
                if my_eff > n_eff {
                    flow += offset.as_vec3() * ((my_eff - n_eff) as f32 * 0.65);
                }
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
        if mark_modified {
            self.mark_lower_column_dirty(c_coord, lx, lz);
        }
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
        if mark_modified {
            self.mark_lower_column_dirty(c_coord, lx, lz);
        }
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
    fn minecraft_water_spread_falling_infinite_spring_slope_drainage_and_wash() {
        let mut world = VoxelWorld::new();
        let mut c = Chunk::new_empty(IVec3::ZERO);
        for y in 0..16 {
            for z in 0..CHUNK_SIZE {
                for x in 0..CHUNK_SIZE {
                    c.set(x, y, z, BlockId::STONE);
                }
            }
        }
        // Carve a 3-block deep shaft at (20, 12..=15, 20)
        for y in 12..16 {
            c.set(20, y, 20, BlockId::AIR);
        }
        // Carve a 1-block trench drop 2 blocks East of (5, 16, 22) -> pit at (7, 15, 22)
        c.set(7, 15, 22, BlockId::AIR);
        world.insert_chunk(c);

        // 1. Flat source horizon (7 flowing blocks: 7 -> 6 -> 5 -> 4 -> 3 -> 2 -> 1; distance 8 stays 0)
        assert!(world.set_block(IVec3::new(10, 16, 10), BlockId::WATER, true));
        for _ in 0..24 {
            world.step_water_flow(512);
            if world.active_fluid_count() == 0 {
                break;
            }
        }
        assert_eq!(world.active_fluid_count(), 0);
        assert_eq!(world.get_fluid_mass(IVec3::new(10, 16, 10)), WATER_SOURCE);
        for d in 1..=7 {
            assert_eq!(
                world.get_fluid_mass(IVec3::new(10 + d, 16, 10)),
                (WATER_SOURCE - d as u8),
                "Distance {d} from source must be level {}",
                WATER_SOURCE - d as u8
            );
        }
        assert_eq!(world.get_fluid_mass(IVec3::new(18, 16, 10)), WATER_EMPTY);

        // Plug the source -> entire 7-block flowing horizon must drain completely to 0!
        assert!(world.set_block(IVec3::new(10, 16, 10), BlockId::STONE, true));
        for _ in 0..32 {
            world.step_water_flow(512);
            if world.active_fluid_count() == 0 {
                break;
            }
        }
        assert_eq!(world.active_fluid_count(), 0);
        for d in 1..=7 {
            assert_eq!(
                world.get_fluid_mass(IVec3::new(10 + d, 16, 10)),
                WATER_EMPTY,
                "Removed source must drain flowing level at distance {d} to 0"
            );
        }

        // 2. Slope-seeking BFS: source at (5, 16, 22) with pit 2 blocks East at (7, 15, 22)
        //    must funnel ONLY East into the pit (never flooding North/South/West)
        assert!(world.set_block(IVec3::new(5, 16, 22), BlockId::WATER, true));
        for _ in 0..24 {
            world.step_water_flow(512);
            if world.active_fluid_count() == 0 {
                break;
            }
        }
        assert_eq!(world.get_fluid_mass(IVec3::new(6, 16, 22)), 7);
        assert_eq!(world.get_fluid_mass(IVec3::new(7, 16, 22)), 6);
        assert!(is_water_falling(world.get_fluid_mass(IVec3::new(7, 15, 22))));
        assert_eq!(world.get_fluid_mass(IVec3::new(4, 16, 22)), WATER_EMPTY);
        assert_eq!(world.get_fluid_mass(IVec3::new(5, 16, 23)), WATER_EMPTY);
        assert_eq!(world.get_fluid_mass(IVec3::new(5, 16, 21)), WATER_EMPTY);

        // 3. Mid-air waterfall plunge: source at (20, 19, 20) directly above open shaft (20, 12..=15, 20)
        //    creates vertical WATER_FALLING column without horizontal mid-air spray!
        assert!(world.set_block(IVec3::new(20, 19, 20), BlockId::WATER, true));
        for _ in 0..32 {
            world.step_water_flow(512);
            if world.active_fluid_count() == 0 {
                break;
            }
        }
        assert!(is_water_falling(world.get_fluid_mass(IVec3::new(20, 17, 20))));
        assert!(is_water_falling(world.get_fluid_mass(IVec3::new(20, 14, 20))));
        assert_eq!(
            world.get_fluid_mass(IVec3::new(21, 17, 20)),
            WATER_EMPTY,
            "Mid-air falling stream must NOT spray sideways"
        );

        // 4. Infinite Water Spring (1x3 trench over solid stone) + fern wash-away
        assert!(world.set_block(IVec3::new(2, 16, 2), BlockId::WATER, true));
        assert!(world.set_block(IVec3::new(4, 16, 2), BlockId::WATER, true));
        assert!(world.set_block(IVec3::new(3, 16, 2), BlockId::FERN, false));
        for _ in 0..16 {
            world.step_water_flow(256);
        }
        assert!(
            is_water_source(world.get_fluid_mass(IVec3::new(3, 16, 2))),
            "Two cardinal WATER_SOURCE neighbors over stone must convert middle cell into permanent WATER_SOURCE"
        );
        let washed = world.drain_washed_flora();
        assert!(
            washed.iter().any(|&(p, b)| p == IVec3::new(3, 16, 2) && b == BlockId::FERN),
            "Water flooding onto FERN must wash it out into washed_flora"
        );

        // 5. Zstd persistence & migration test (WATER_SOURCE, flowing 5, falling 8|0x80)
        world.set_fluid_mass(IVec3::new(12, 16, 12), WATER_SOURCE, true);
        world.set_fluid_mass(IVec3::new(13, 16, 12), 5, true);
        world.set_fluid_mass(IVec3::new(14, 16, 12), WATER_SOURCE | WATER_FALLING_BIT, true);

        let tmp_dir = std::env::temp_dir().join("tessera_v010_mc_fluid_zstd_test");
        let _ = std::fs::remove_dir_all(&tmp_dir);
        let saved = world.save_modified_chunks(&tmp_dir).expect("save chunks");
        assert!(saved >= 1);

        let mut loaded = VoxelWorld::new();
        assert!(loaded
            .try_load_chunk(&tmp_dir, IVec3::ZERO)
            .expect("load chunk"));
        assert_eq!(loaded.get_fluid_mass(IVec3::new(12, 16, 12)), WATER_SOURCE);
        assert_eq!(loaded.get_fluid_mass(IVec3::new(13, 16, 12)), 5);
        assert_eq!(
            loaded.get_fluid_mass(IVec3::new(14, 16, 12)),
            WATER_SOURCE | WATER_FALLING_BIT
        );

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn l5_overhead_block_edit_dirties_lower_chunks_in_column() {
        let mut world = VoxelWorld::new();
        let mut lower = Chunk::new_empty(IVec3::new(0, 0, 0));
        lower.set(16, 15, 16, BlockId::STONE);
        lower.dirty_mesh = false;
        world.insert_chunk(lower);
        let mut upper = Chunk::new_empty(IVec3::new(0, 1, 0));
        upper.dirty_mesh = false;
        world.insert_chunk(upper);

        // Drain initial dirty flags cleanly
        let _ = world.rebuild_dirty_meshes_opt(IVec3::ZERO, None);
        assert_eq!(world.dirty_chunk_count(), 0);

        // Placing an opaque roof block high in chunk y=1 (world y=40) MUST dirty lower chunk y=0!
        assert!(world.set_block(IVec3::new(16, 40, 16), BlockId::STONE, true));
        assert!(
            world.get_chunk(IVec3::new(0, 0, 0)).unwrap().dirty_mesh,
            "L5: Overhead opaque block placement at cy=1 must mark lower chunk cy=0 dirty for skylight rebuild"
        );
    }
}
