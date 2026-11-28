use crate::block::BlockId;
use crate::chunk::{Chunk, CHUNK_SIZE};
use crate::mesher::{mesh_chunk, BlockSampler, ChunkMesh};
use crate::storage::{load_chunk_zstd, save_chunk_zstd};
use glam::IVec3;
use rayon::prelude::*;
use std::collections::HashMap;
use std::path::Path;

/// Data-oriented spatial voxel world store. Voxel chunks never live in the ECS.
pub struct VoxelWorld {
    chunks: HashMap<IVec3, Chunk>,
    pub prop_colliders: Vec<(glam::Vec3, glam::Vec3)>,
    pub tree_cells: HashMap<IVec3, Vec<(glam::Vec3, glam::Vec3, u8, bool)>>,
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
            prop_colliders: Vec::new(),
            tree_cells: HashMap::new(),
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

    pub fn insert_chunk(&mut self, mut chunk: Chunk) {
        let coord = chunk.coord;
        chunk.dirty_mesh = true;
        self.chunks.insert(coord, chunk);
        // Mark immediate neighbors dirty so cross-chunk faces and AO update accurately
        for offset in [
            IVec3::X,
            IVec3::NEG_X,
            IVec3::Y,
            IVec3::NEG_Y,
            IVec3::Z,
            IVec3::NEG_Z,
        ] {
            if let Some(n) = self.chunks.get_mut(&(coord + offset)) {
                n.dirty_mesh = true;
            }
        }
    }

    pub fn has_chunk(&self, coord: IVec3) -> bool {
        self.chunks.contains_key(&coord)
    }

    pub fn chunk_count(&self) -> usize {
        self.chunks.len()
    }

    pub fn chunks(&self) -> impl Iterator<Item = (&IVec3, &Chunk)> {
        self.chunks.iter()
    }

    pub fn clear(&mut self) {
        self.chunks.clear();
        self.prop_colliders.clear();
        self.tree_cells.clear();
    }

    #[inline]
    pub fn get_block(&self, world_pos: IVec3) -> BlockId {
        let (c_coord, (lx, ly, lz)) = Self::world_to_chunk_and_local(world_pos);
        self.chunks
            .get(&c_coord)
            .map_or(BlockId::AIR, |c| c.get(lx, ly, lz))
    }

    /// Sets a block at `world_pos`, creating the chunk if needed and invalidating adjacent borders.
    pub fn set_block(&mut self, world_pos: IVec3, block: BlockId, mark_modified: bool) -> bool {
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

        // Invalidate neighboring chunks if editing on any border face/edge (for AO + face culling)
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
                    if let Some(neighbor) = self.chunks.get_mut(&(c_coord + IVec3::new(dx, dy, dz)))
                    {
                        neighbor.dirty_mesh = true;
                    }
                }
            }
        }
        true
    }

    /// Rebuilds meshes for up to `max_chunks` dirty chunks (prioritizing chunks closest to `focus_chunk`).
    pub fn rebuild_dirty_meshes(&mut self, focus_chunk: IVec3, max_chunks: usize) -> Vec<ChunkMesh> {
        let mut dirty_coords: Vec<IVec3> = self
            .chunks
            .iter()
            .filter_map(|(&coord, c)| c.dirty_mesh.then_some(coord))
            .collect();

        if dirty_coords.is_empty() {
            return Vec::new();
        }

        dirty_coords.sort_by_key(|c| (*c - focus_chunk).length_squared());
        dirty_coords.truncate(max_chunks);

        // Parallel chunk meshing across CPU cores via rayon!
        let built: Vec<ChunkMesh> = dirty_coords
            .par_iter()
            .filter_map(|coord| self.chunks.get(coord).map(|chunk| mesh_chunk(chunk, self)))
            .collect();

        for coord in dirty_coords {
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
    fn extra_colliders(&self) -> &[(glam::Vec3, glam::Vec3)] {
        &self.prop_colliders
    }

    #[inline]
    fn tree_cell_boxes(&self, block_pos: IVec3, out: &mut Vec<(glam::Vec3, glam::Vec3, u8, bool)>) {
        if let Some(boxes) = self.tree_cells.get(&block_pos) {
            out.extend_from_slice(boxes);
        }
    }
}
