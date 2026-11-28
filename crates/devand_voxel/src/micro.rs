use crate::block::BlockId;
use glam::{IVec3, Vec3};
use std::collections::HashMap;
use std::path::Path;

/// Resolution of the sparse micro-voxel layer per 1m block (8x8x8 = 512 cells of 0.125m).
pub const MICRO_RES: usize = 8;
pub const MICRO_RES_I32: i32 = 8;
pub const MICRO_CELL_SIZE: f32 = 1.0 / MICRO_RES as f32;
pub const MICRO_VOLUME: usize = MICRO_RES * MICRO_RES * MICRO_RES;

const MICRO_FILE_MAGIC: &[u8; 4] = b"TMIC";
const MICRO_FILE_VERSION: u16 = 1;

/// Converts a `(block_pos, local_micro)` pair (where `local_micro` may overflow `0..8`) into a
/// normalized `(block_pos, local_micro)` with `local_micro` strictly inside `0..8`.
#[inline]
pub fn normalize_micro_coord(block_pos: IVec3, local_micro: IVec3) -> (IVec3, IVec3) {
    let world_micro = block_pos * MICRO_RES_I32 + local_micro;
    world_micro_to_block_and_local(world_micro)
}

/// Converts a global 0.125m micro-grid coordinate into `(block_pos, local_micro in 0..8)`.
#[inline]
pub fn world_micro_to_block_and_local(world_micro: IVec3) -> (IVec3, IVec3) {
    let bx = world_micro.x.div_euclid(MICRO_RES_I32);
    let by = world_micro.y.div_euclid(MICRO_RES_I32);
    let bz = world_micro.z.div_euclid(MICRO_RES_I32);
    let lx = world_micro.x.rem_euclid(MICRO_RES_I32);
    let ly = world_micro.y.rem_euclid(MICRO_RES_I32);
    let lz = world_micro.z.rem_euclid(MICRO_RES_I32);
    (IVec3::new(bx, by, bz), IVec3::new(lx, ly, lz))
}

/// Computes the exact world-space AABB `(min, max)` of a single 0.125m micro-voxel cell.
#[inline]
pub fn micro_cell_aabb(block_pos: IVec3, local_micro: IVec3) -> (Vec3, Vec3) {
    let min = block_pos.as_vec3() + local_micro.as_vec3() * MICRO_CELL_SIZE;
    (min, min + Vec3::splat(MICRO_CELL_SIZE))
}

/// Sparse 8x8x8 micro-voxel grid occupying a single 1x1x1m world block coordinate.
/// Heap-boxed (1 KB) and only allocated for 1m blocks that actually contain micro-voxels.
#[derive(Debug, Clone)]
pub struct MicroBlockGrid {
    cells: Box<[BlockId; MICRO_VOLUME]>,
    filled_count: u16,
}

impl Default for MicroBlockGrid {
    fn default() -> Self {
        Self::new()
    }
}

impl MicroBlockGrid {
    pub fn new() -> Self {
        Self {
            cells: Box::new([BlockId::AIR; MICRO_VOLUME]),
            filled_count: 0,
        }
    }

    #[inline]
    pub fn index(x: usize, y: usize, z: usize) -> usize {
        x + MICRO_RES * (z + MICRO_RES * y)
    }

    #[inline]
    pub fn get(&self, x: usize, y: usize, z: usize) -> BlockId {
        if x >= MICRO_RES || y >= MICRO_RES || z >= MICRO_RES {
            return BlockId::AIR;
        }
        self.cells[Self::index(x, y, z)]
    }

    #[inline]
    pub fn get_ivec(&self, local: IVec3) -> BlockId {
        if local.x < 0
            || local.y < 0
            || local.z < 0
            || local.x >= MICRO_RES_I32
            || local.y >= MICRO_RES_I32
            || local.z >= MICRO_RES_I32
        {
            return BlockId::AIR;
        }
        self.cells[Self::index(local.x as usize, local.y as usize, local.z as usize)]
    }

    pub fn set(&mut self, x: usize, y: usize, z: usize, block: BlockId) -> bool {
        if x >= MICRO_RES || y >= MICRO_RES || z >= MICRO_RES {
            return false;
        }
        let idx = Self::index(x, y, z);
        let prev = self.cells[idx];
        if prev == block {
            return false;
        }
        if prev.is_air() && !block.is_air() {
            self.filled_count += 1;
        } else if !prev.is_air() && block.is_air() {
            self.filled_count = self.filled_count.saturating_sub(1);
        }
        self.cells[idx] = block;
        true
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.filled_count == 0
    }

    #[inline]
    pub fn filled_count(&self) -> usize {
        self.filled_count as usize
    }

    /// Iterates over every non-air `(local_ivec3, BlockId)` inside this 8x8x8 grid.
    pub fn iter_filled(&self) -> impl Iterator<Item = (IVec3, BlockId)> + '_ {
        self.cells.iter().enumerate().filter_map(|(idx, &b)| {
            if b.is_air() {
                None
            } else {
                let x = idx % MICRO_RES;
                let rem = idx / MICRO_RES;
                let z = rem % MICRO_RES;
                let y = rem / MICRO_RES;
                Some((IVec3::new(x as i32, y as i32, z as i32), b))
            }
        })
    }

    /// Tight world-space bounding box of all filled micro-voxels in this 1m block.
    pub fn bounds_world(&self, block_pos: IVec3) -> Option<(Vec3, Vec3)> {
        if self.is_empty() {
            return None;
        }
        let mut min_c = IVec3::splat(MICRO_RES_I32);
        let mut max_c = IVec3::splat(-1);
        for (c, _) in self.iter_filled() {
            min_c = min_c.min(c);
            max_c = max_c.max(c);
        }
        let base = block_pos.as_vec3();
        Some((
            base + min_c.as_vec3() * MICRO_CELL_SIZE,
            base + (max_c + IVec3::ONE).as_vec3() * MICRO_CELL_SIZE,
        ))
    }

    /// Emits snag-free, greedy-merged collision AABBs ONLY for substantial solid micro-clusters.
    ///
    /// Small decorative nubs/pebbles (fewer than 16 micro-voxels or single-layer ankle dust
    /// `height < 0.25m`) intentionally do NOT generate colliders so the walking player never
    /// snags or mini-hops when strolling past fine micro-voxel details.
    pub fn safe_colliders(&self, block_pos: IVec3, out: &mut Vec<(Vec3, Vec3)>) {
        // Ignore tiny scattered decorative micro-voxels (< 16 cells = < 3% of a 1m block)
        if self.filled_count < 16 {
            return;
        }

        // Greedy 3D box decomposition over solid micro-cells (eliminates internal micro-seams!)
        let mut visited = [false; MICRO_VOLUME];
        let base = block_pos.as_vec3();

        for y in 0..MICRO_RES {
            for z in 0..MICRO_RES {
                for x in 0..MICRO_RES {
                    let idx = Self::index(x, y, z);
                    if visited[idx] || !self.cells[idx].is_solid() {
                        continue;
                    }

                    // Grow along X
                    let mut wx = 1usize;
                    while x + wx < MICRO_RES {
                        let i = Self::index(x + wx, y, z);
                        if visited[i] || !self.cells[i].is_solid() {
                            break;
                        }
                        wx += 1;
                    }

                    // Grow along Z
                    let mut wz = 1usize;
                    'grow_z: while z + wz < MICRO_RES {
                        for dx in 0..wx {
                            let i = Self::index(x + dx, y, z + wz);
                            if visited[i] || !self.cells[i].is_solid() {
                                break 'grow_z;
                            }
                        }
                        wz += 1;
                    }

                    // Grow along Y
                    let mut wy = 1usize;
                    'grow_y: while y + wy < MICRO_RES {
                        for dz in 0..wz {
                            for dx in 0..wx {
                                let i = Self::index(x + dx, y + wy, z + dz);
                                if visited[i] || !self.cells[i].is_solid() {
                                    break 'grow_y;
                                }
                            }
                        }
                        wy += 1;
                    }

                    for dy in 0..wy {
                        for dz in 0..wz {
                            for dx in 0..wx {
                                visited[Self::index(x + dx, y + dy, z + dz)] = true;
                            }
                        }
                    }

                    // Only emit a solid collider for clusters substantial enough to genuinely block
                    // or support movement (>= 0.25m tall AND >= 0.25m wide on at least one horizontal
                    // axis, with volume >= 8 cells). Thin ankle-high 0.125m trims stay walkable without hops!
                    let vol = wx * wy * wz;
                    if wy >= 2 && (wx >= 2 || wz >= 2) && vol >= 8 {
                        let min = base
                            + Vec3::new(
                                x as f32 * MICRO_CELL_SIZE,
                                y as f32 * MICRO_CELL_SIZE,
                                z as f32 * MICRO_CELL_SIZE,
                            );
                        let max = min
                            + Vec3::new(
                                wx as f32 * MICRO_CELL_SIZE,
                                wy as f32 * MICRO_CELL_SIZE,
                                wz as f32 * MICRO_CELL_SIZE,
                            );
                        out.push((min, max));
                    }
                }
            }
        }
    }
}

/// Persists all sparse micro-voxel blocks into `<world_dir>/micro_voxels.tzst` without modifying
/// the existing v1 chunk `.tzst` file format.
pub fn save_micro_voxels_zstd(
    world_dir: &Path,
    micro_blocks: &HashMap<IVec3, MicroBlockGrid>,
) -> std::io::Result<()> {
    let path = world_dir.join("micro_voxels.tzst");
    if micro_blocks.is_empty() {
        if path.exists() {
            let _ = std::fs::remove_file(&path);
        }
        return Ok(());
    }

    std::fs::create_dir_all(world_dir)?;
    let mut raw = Vec::with_capacity(10 + micro_blocks.len() * 64);
    raw.extend_from_slice(MICRO_FILE_MAGIC);
    raw.extend_from_slice(&MICRO_FILE_VERSION.to_le_bytes());
    raw.extend_from_slice(&(micro_blocks.len() as u32).to_le_bytes());

    for (&block_pos, grid) in micro_blocks {
        if grid.is_empty() {
            continue;
        }
        raw.extend_from_slice(&block_pos.x.to_le_bytes());
        raw.extend_from_slice(&block_pos.y.to_le_bytes());
        raw.extend_from_slice(&block_pos.z.to_le_bytes());
        raw.extend_from_slice(&grid.filled_count.to_le_bytes());
        for (local, id) in grid.iter_filled() {
            let packed_xyz =
                ((local.x as u16 & 7) | ((local.z as u16 & 7) << 3) | ((local.y as u16 & 7) << 6))
                    as u16;
            raw.extend_from_slice(&packed_xyz.to_le_bytes());
            raw.extend_from_slice(&id.0.to_le_bytes());
        }
    }

    let compressed = zstd::encode_all(raw.as_slice(), 3)?;
    let tmp = path.with_extension("tzst.tmp");
    std::fs::write(&tmp, compressed)?;
    std::fs::rename(&tmp, &path)?;
    Ok(())
}

/// Loads persisted sparse micro-voxel blocks from `<world_dir>/micro_voxels.tzst` if present.
pub fn load_micro_voxels_zstd(world_dir: &Path) -> std::io::Result<HashMap<IVec3, MicroBlockGrid>> {
    let path = world_dir.join("micro_voxels.tzst");
    if !path.exists() {
        return Ok(HashMap::new());
    }
    let compressed = std::fs::read(&path)?;
    let raw = zstd::decode_all(compressed.as_slice())?;
    if raw.len() < 10 || &raw[0..4] != MICRO_FILE_MAGIC {
        return Ok(HashMap::new());
    }
    let version = u16::from_le_bytes([raw[4], raw[5]]);
    if version != MICRO_FILE_VERSION {
        return Ok(HashMap::new());
    }

    let count = u32::from_le_bytes([raw[6], raw[7], raw[8], raw[9]]) as usize;
    let mut out = HashMap::with_capacity(count);
    let mut cursor = 10usize;

    for _ in 0..count {
        if cursor + 14 > raw.len() {
            break;
        }
        let bx = i32::from_le_bytes(raw[cursor..cursor + 4].try_into().unwrap());
        let by = i32::from_le_bytes(raw[cursor + 4..cursor + 8].try_into().unwrap());
        let bz = i32::from_le_bytes(raw[cursor + 8..cursor + 12].try_into().unwrap());
        let filled = u16::from_le_bytes([raw[cursor + 12], raw[cursor + 13]]) as usize;
        cursor += 14;

        let mut grid = MicroBlockGrid::new();
        for _ in 0..filled {
            if cursor + 4 > raw.len() {
                break;
            }
            let packed = u16::from_le_bytes([raw[cursor], raw[cursor + 1]]);
            let id = BlockId(u16::from_le_bytes([raw[cursor + 2], raw[cursor + 3]]));
            cursor += 4;
            let lx = (packed & 7) as usize;
            let lz = ((packed >> 3) & 7) as usize;
            let ly = ((packed >> 6) & 7) as usize;
            grid.set(lx, ly, lz, id);
        }
        if !grid.is_empty() {
            out.insert(IVec3::new(bx, by, bz), grid);
        }
    }

    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn micro_grid_set_get_and_safe_colliders() {
        let mut grid = MicroBlockGrid::new();
        assert!(grid.is_empty());

        // Single decorative 0.125m micro-voxel produces ZERO snagging colliders
        assert!(grid.set(2, 0, 2, BlockId::MICRO_STONE));
        assert_eq!(grid.filled_count(), 1);
        let mut cols = Vec::new();
        grid.safe_colliders(IVec3::new(0, 16, 0), &mut cols);
        assert!(cols.is_empty(), "Tiny decorative micro-voxel must not snag player");

        // Build a solid 4x4x4 (0.5m cube) pedestal cluster -> merges into exactly 1 clean box!
        for y in 0..4 {
            for z in 2..6 {
                for x in 2..6 {
                    grid.set(x, y, z, BlockId::MICRO_STONE);
                }
            }
        }
        cols.clear();
        grid.safe_colliders(IVec3::new(0, 16, 0), &mut cols);
        assert_eq!(cols.len(), 1, "Solid 4x4x4 cluster should greedy-merge into 1 clean box");
        assert!((cols[0].0 - Vec3::new(0.25, 16.0, 0.25)).length() < 1e-5);
        assert!((cols[0].1 - Vec3::new(0.75, 16.5, 0.75)).length() < 1e-5);
    }

    #[test]
    fn normalize_micro_coord_wraps_block_boundaries() {
        let (b, l) = normalize_micro_coord(IVec3::new(0, 16, 0), IVec3::new(8, 3, -1));
        assert_eq!(b, IVec3::new(1, 16, -1));
        assert_eq!(l, IVec3::new(0, 3, 7));
    }

    #[test]
    fn micro_voxels_zstd_persistence_roundtrip() {
        let dir = std::env::temp_dir().join(format!("tessera_micro_io_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut map = HashMap::new();
        let mut g = MicroBlockGrid::new();
        g.set(1, 2, 3, BlockId::MICRO_STONE);
        g.set(7, 7, 7, BlockId::MICRO_AMBER);
        map.insert(IVec3::new(-2, 16, 5), g);

        save_micro_voxels_zstd(&dir, &map).expect("save micro_voxels.tzst");
        let loaded = load_micro_voxels_zstd(&dir).expect("load micro_voxels.tzst");
        assert_eq!(loaded.len(), 1);
        let lg = loaded.get(&IVec3::new(-2, 16, 5)).unwrap();
        assert_eq!(lg.filled_count(), 2);
        assert_eq!(lg.get(1, 2, 3), BlockId::MICRO_STONE);
        assert_eq!(lg.get(7, 7, 7), BlockId::MICRO_AMBER);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
