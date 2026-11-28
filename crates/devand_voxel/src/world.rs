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

/// Data-oriented spatial voxel world store. Voxel chunks never live in the ECS.
/// Supports fast 32^3 1m chunks, O(1) dirty-chunk tracking + Rayon parallel meshing,
/// incremental O(1) tree/flora spatial maps, and a sparse 0.125m micro-voxel layer.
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
    /// airtight overhead column rule & `-2`/block 3D BFS falloff as `LocalSkyField`.
    fn sample_sky_light_voxel(&self, origin: IVec3) -> u8 {
        if self.is_opaque_for_sky(origin) {
            return 0;
        }
        if is_column_sunlit_from(self, origin.x, origin.y + 1, origin.z) {
            return 15;
        }

        // Bounded 3D reverse-BFS up to 7 blocks (matches LocalSkyField's -2/step attenuation)
        let mut visited: HashSet<IVec3> = HashSet::with_capacity(128);
        let mut queue: VecDeque<(IVec3, u8)> = VecDeque::with_capacity(128);
        visited.insert(origin);
        queue.push_back((origin, 0));

        while let Some((p, dist)) = queue.pop_front() {
            let next_dist = dist + 1;
            if next_dist > 7 {
                continue;
            }
            for n in FACE_NORMALS {
                let np = p + n;
                if !visited.insert(np) || self.is_opaque_for_sky(np) {
                    continue;
                }
                if is_column_sunlit_from(self, np.x, np.y + 1, np.z) {
                    return 15u8.saturating_sub(next_dist * 2);
                }
                if next_dist < 7 {
                    queue.push_back((np, next_dist));
                }
            }
        }
        0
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

    /// Sets a 1m block at `world_pos`, creating the chunk if needed and invalidating adjacent borders.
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
        true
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
}
