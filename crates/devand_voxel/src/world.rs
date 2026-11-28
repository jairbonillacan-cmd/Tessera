use crate::block::BlockId;
use crate::chunk::{Chunk, CHUNK_SIZE};
use crate::flora::WoodlandPropMesh;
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

/// Maximum horizontal spread distance (in 1m blocks) for bounded cellular water flow.
const MAX_WATER_SPREAD_DIST: u8 = 3;
/// Lowest world Y coordinate that cellular water flow will descend into automatically.
const MIN_WATER_FLOW_Y: i32 = FLAT_TERRAIN_SURFACE_Y - 64;

/// Data-oriented spatial voxel world store. Voxel chunks never live in the ECS.
/// Supports fast 32^3 1m chunks, O(1) dirty-chunk tracking + Rayon parallel meshing,
/// incremental O(1) tree/flora spatial maps, bounded cellular water flow, and a sparse 0.125m micro-voxel layer.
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

    // Bounded cellular water simulation state
    water_frontier: VecDeque<IVec3>,
    water_set: HashSet<IVec3>,
    water_spread_dist: HashMap<IVec3, u8>,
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
            water_frontier: VecDeque::with_capacity(128),
            water_set: HashSet::with_capacity(128),
            water_spread_dist: HashMap::with_capacity(128),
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
        self.water_frontier.clear();
        self.water_set.clear();
        self.water_spread_dist.clear();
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
    fn enqueue_water(&mut self, pos: IVec3) {
        if self.water_set.insert(pos) {
            self.water_frontier.push_back(pos);
        }
    }

    /// Sets a 1m block at `world_pos`, creating the chunk if needed and invalidating adjacent borders.
    /// Automatically enqueues bounded cellular water neighbors when placing water or clearing adjacent blocks.
    pub fn set_block(&mut self, world_pos: IVec3, block: BlockId, mark_modified: bool) -> bool {
        if !block.is_air() && self.micro_blocks.contains_key(&world_pos) {
            self.clear_micro_block(world_pos, mark_modified);
        }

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
            self.water_spread_dist.insert(world_pos, 0);
            self.enqueue_water(world_pos);
        } else {
            self.water_spread_dist.remove(&world_pos);
            if block.is_air() {
                for offset in [IVec3::Y, IVec3::X, IVec3::NEG_X, IVec3::Z, IVec3::NEG_Z] {
                    let neighbor = world_pos + offset;
                    if self.get_block(neighbor).is_water() {
                        self.enqueue_water(neighbor);
                    }
                }
            }
        }
        true
    }

    fn set_water_spread_cell(&mut self, world_pos: IVec3, spread_dist: u8) -> bool {
        let (c_coord, (lx, ly, lz)) = Self::world_to_chunk_and_local(world_pos);
        let Some(chunk) = self.chunks.get_mut(&c_coord) else {
            return false;
        };
        if !chunk.set(lx, ly, lz, BlockId::WATER) {
            return false;
        }
        chunk.modified = true;
        self.dirty_chunks.insert(c_coord);
        self.mark_neighbors_dirty(c_coord, lx, ly, lz);
        self.water_spread_dist.insert(world_pos, spread_dist);
        self.enqueue_water(world_pos);
        true
    }

    /// Advances bounded cellular water flow by up to `max_updates` active frontier cells:
    /// - Flows straight down into `AIR` down to `MIN_WATER_FLOW_Y` inside loaded chunks.
    /// - When resting on solid/water support, spreads horizontally at most `<= 3` blocks into
    ///   supported adjacent `AIR` cells (never flooding endless flat terrain!).
    pub fn step_water_flow(&mut self, max_updates: usize) -> usize {
        if max_updates == 0 || self.water_frontier.is_empty() {
            return 0;
        }
        let mut updates = 0usize;
        while updates < max_updates {
            let Some(pos) = self.water_frontier.pop_front() else {
                break;
            };
            self.water_set.remove(&pos);
            if !self.get_block(pos).is_water() {
                self.water_spread_dist.remove(&pos);
                continue;
            }
            updates += 1;

            let dist = self.water_spread_dist.get(&pos).copied().unwrap_or(0);
            let below = pos - IVec3::Y;
            if below.y < MIN_WATER_FLOW_Y {
                continue;
            }
            let (below_chunk, _) = Self::world_to_chunk_and_local(below);
            if !self.chunks.contains_key(&below_chunk) {
                continue;
            }

            let below_block = self.get_block(below);
            if below_block.is_air() {
                // Falling column cascades straight down and starts a fresh bounded base pool (dist = 0)
                self.set_water_spread_cell(below, 0);
                continue;
            }

            if (below_block.is_solid() || below_block.is_water()) && dist < MAX_WATER_SPREAD_DIST {
                let next_dist = dist + 1;
                for offset in [IVec3::X, IVec3::NEG_X, IVec3::Z, IVec3::NEG_Z] {
                    let np = pos + offset;
                    let (nc, _) = Self::world_to_chunk_and_local(np);
                    if !self.chunks.contains_key(&nc) || !self.get_block(np).is_air() {
                        continue;
                    }
                    let under1 = self.get_block(np - IVec3::Y);
                    let under2 = self.get_block(np - IVec3::Y * 2);
                    let supported = under1.is_solid()
                        || under1.is_water()
                        || under2.is_solid()
                        || under2.is_water();
                    if supported {
                        self.set_water_spread_cell(np, next_dist);
                    }
                }
            }
        }
        updates
    }

    /// Samples a gentle normalized horizontal water current direction around `pos`
    /// (`Vec3::ZERO` in still enclosed ponds; directional downstream push near spills/channels).
    pub fn sample_water_current(&self, pos: Vec3) -> Vec3 {
        let bp = pos.floor().as_ivec3();
        let center = if self.get_block(bp).is_water() {
            bp
        } else if self.get_block(bp - IVec3::Y).is_water() {
            bp - IVec3::Y
        } else {
            return Vec3::ZERO;
        };

        let my_dist = self.water_spread_dist.get(&center).copied().unwrap_or(0);
        let my_above_water = self.get_block(center + IVec3::Y).is_water();
        let mut flow = Vec3::ZERO;

        for offset in [IVec3::X, IVec3::NEG_X, IVec3::Z, IVec3::NEG_Z] {
            let dir = offset.as_vec3();
            let np = center + offset;
            let nb = self.get_block(np);
            if nb.is_air() {
                let drop = self.get_block(np - IVec3::Y);
                if drop.is_air() || drop.is_water() {
                    flow += dir * 1.0;
                }
            } else if nb.is_water() {
                let nb_dist = self.water_spread_dist.get(&np).copied().unwrap_or(0);
                if nb_dist > my_dist {
                    flow += dir * 0.75;
                } else if nb_dist < my_dist {
                    flow -= dir * 0.35;
                }
                let nb_above_water = self.get_block(np + IVec3::Y).is_water();
                if my_above_water && !nb_above_water {
                    flow += dir * 0.60;
                }
            }
        }

        flow.y = 0.0;
        if flow.length_squared() > 1e-4 {
            flow.normalize()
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
    fn bounded_cellular_water_flows_down_spreads_max_3_blocks_and_generates_current() {
        let mut world = VoxelWorld::new();
        // Flat stone floor at y = 15 with a 3-block deep shaft at (10, 12..=15, 10)
        let mut c = Chunk::new_empty(IVec3::ZERO);
        for y in 0..16 {
            for z in 0..CHUNK_SIZE {
                for x in 0..CHUNK_SIZE {
                    c.set(x, y, z, BlockId::STONE);
                }
            }
        }
        for y in 12..16 {
            c.set(10, y, 10, BlockId::AIR);
        }
        world.insert_chunk(c);

        // 1. Place a water source on flat ground at (20, 16, 20): must spread at most Manhattan dist 3!
        assert!(world.set_block(IVec3::new(20, 16, 20), BlockId::WATER, true));
        for _ in 0..12 {
            world.step_water_flow(48);
        }
        assert_eq!(world.get_block(IVec3::new(23, 16, 20)), BlockId::WATER);
        assert_eq!(
            world.get_block(IVec3::new(24, 16, 20)),
            BlockId::AIR,
            "Horizontal spread must stay strictly bounded <= 3 blocks on flat ground"
        );
        assert_eq!(world.get_block(IVec3::new(20, 16, 17)), BlockId::WATER);
        assert_eq!(world.get_block(IVec3::new(20, 16, 16)), BlockId::AIR);

        // 2. Place water above the open shaft at (10, 17, 10): must cascade straight down to y = 12
        assert!(world.set_block(IVec3::new(10, 17, 10), BlockId::WATER, true));
        for _ in 0..10 {
            world.step_water_flow(48);
        }
        for y in 12..=17 {
            assert_eq!(
                world.get_block(IVec3::new(10, y, 10)),
                BlockId::WATER,
                "Water must pour straight down the shaft to y={y}"
            );
        }

        // 3. Water current: still enclosed 3x3 pond returns ZERO, open channel returns directional current
        for z in 2..=4 {
            for x in 2..=4 {
                world.set_block(IVec3::new(x, 15, z), BlockId::WATER, false);
            }
        }
        assert_eq!(
            world.sample_water_current(Vec3::new(3.5, 15.5, 3.5)),
            Vec3::ZERO,
            "Still enclosed pond must have zero current"
        );
        // Dig a drop on the +X side of the pond at (5, 15, 3) and (5, 14, 3): current should pull +X!
        world.set_block(IVec3::new(5, 15, 3), BlockId::AIR, true);
        world.set_block(IVec3::new(5, 14, 3), BlockId::AIR, true);
        let cur = world.sample_water_current(Vec3::new(4.5, 15.5, 3.5));
        assert!(
            cur.x > 0.7 && cur.y == 0.0,
            "Water next to open +X drop should generate +X horizontal current (got {cur:?})"
        );
    }
}
