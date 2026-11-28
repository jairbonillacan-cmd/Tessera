use crate::block::{BlockId, SubVoxelCell, SubVoxelGrid, SUBVOXEL_CELL_SIZE, SUBVOXEL_RES};
use crate::chunk::{Chunk, ChunkStorage, CHUNK_SIZE};
use crate::micro::{
    normalize_micro_coord, MicroBlockGrid, MICRO_CELL_SIZE, MICRO_RES, MICRO_RES_I32,
};
use bytemuck::{Pod, Zeroable};
use glam::{IVec3, Vec3};
use std::collections::VecDeque;

/// Default flat terrain surface altitude (`y < 16` is underground; unloaded underground chunks
/// MUST be treated as solid opaque stone during skylight checks so deep caves never leak sunlight!).
pub const FLAT_TERRAIN_SURFACE_Y: i32 = 16;
/// Highest buildable chunk Y index (`cy = 16` covers `y = 512` inclusive).
pub const WORLD_MAX_SKY_CHUNK_Y: i32 = 16;

/// Compact 24-byte vertex format shared by greedy-meshed blocks, composite/sub-voxels, sculpted trees, flora, and water.
///
/// `packed_meta` bit layout:
/// - bits  0..3  : face normal index (0:+X, 1:-X, 2:+Y, 3:-Y, 4:+Z, 5:-Z)
/// - bits  3..11 : PBR Texture2DArray layer index (0..255)
/// - bits 11..13 : per-vertex ambient occlusion level (0..3, where 3 = fully lit)
/// - bits 13..21 : quantized PBR roughness fallback (0..255 -> 0.0..1.0)
/// - bit  21     : emissive flag (1 = Amber Lantern / Lantern Post core)
/// - bit  22     : foliage / subsurface scattering flag (1 = backlit leaf glow + gentle breeze)
/// - bit  23     : alpha-cutout billboard flora flag (1 = alpha-tested ferns/grass/flowers)
/// - bits 24..28 : propagated 3D sky light visibility (0..15; 0 = deep dark cave/room, 15 = open sky!)
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct VoxelVertex {
    pub pos: [f32; 3],
    pub uv: [f32; 2],
    pub packed_meta: u32,
}

impl VoxelVertex {
    #[inline]
    pub fn new(
        pos: [f32; 3],
        uv: [f32; 2],
        normal_idx: u8,
        tile: u8,
        ao: u8,
        roughness: f32,
        emissive: bool,
        foliage: bool,
    ) -> Self {
        Self::with_all(
            pos,
            uv,
            normal_idx,
            tile,
            ao,
            roughness,
            emissive,
            foliage,
            false,
            15,
        )
    }

    #[inline]
    #[allow(clippy::too_many_arguments)]
    pub fn with_flags(
        pos: [f32; 3],
        uv: [f32; 2],
        normal_idx: u8,
        tile: u8,
        ao: u8,
        roughness: f32,
        emissive: bool,
        foliage: bool,
        cutout_flora: bool,
    ) -> Self {
        Self::with_all(
            pos,
            uv,
            normal_idx,
            tile,
            ao,
            roughness,
            emissive,
            foliage,
            cutout_flora,
            15,
        )
    }

    #[inline]
    #[allow(clippy::too_many_arguments)]
    pub fn with_all(
        pos: [f32; 3],
        uv: [f32; 2],
        normal_idx: u8,
        tile: u8,
        ao: u8,
        roughness: f32,
        emissive: bool,
        foliage: bool,
        cutout_flora: bool,
        sky_light: u8,
    ) -> Self {
        let rough_u8 = (roughness.clamp(0.0, 1.0) * 255.0) as u32;
        let packed_meta = (normal_idx as u32 & 0x7)
            | ((tile as u32) << 3)
            | ((ao as u32 & 0x3) << 11)
            | (rough_u8 << 13)
            | ((emissive as u32) << 21)
            | ((foliage as u32) << 22)
            | ((cutout_flora as u32) << 23)
            | ((sky_light as u32 & 0xF) << 24);
        Self {
            pos,
            uv,
            packed_meta,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct EmitterLight {
    pub world_pos: Vec3,
    pub color: Vec3,
    pub radius: f32,
}

/// CPU-built mesh for a single 32^3 chunk (opaque blocks + sculpted composites + water surface).
#[derive(Debug, Clone, Default)]
pub struct ChunkMesh {
    pub chunk_coord: IVec3,
    pub vertices: Vec<VoxelVertex>,
    pub indices: Vec<u32>,
    pub water_vertices: Vec<VoxelVertex>,
    pub water_indices: Vec<u32>,
    pub emitters: Vec<EmitterLight>,
}

/// Read-only sampler resolving blocks, sculpted composites, trees, ground flora & extra colliders across chunk boundaries.
pub trait BlockSampler: Sync {
    fn get_block(&self, world_pos: IVec3) -> BlockId;
    fn extra_colliders(&self) -> &[(Vec3, Vec3)] {
        &[]
    }
    /// Sub-meter (0.25m) tree micro-voxel AABBs inside a 1x1x1m world block cell `(min, max, tile, is_foliage)`.
    fn tree_cell_boxes(&self, _block_pos: IVec3, _out: &mut Vec<(Vec3, Vec3, u8, bool)>) {}
    /// Breakable ground flora AABBs inside a 1x1x1m world block cell `(flora_id, min, max, block_id)`.
    fn flora_cell_boxes(&self, _block_pos: IVec3, _out: &mut Vec<(u32, Vec3, Vec3, BlockId)>) {}
    /// Sparse 8x8x8 (0.125m) micro-voxel grid occupying `block_pos`, if present.
    fn micro_block(&self, _block_pos: IVec3) -> Option<&MicroBlockGrid> {
        None
    }
    /// Fast O(1) check whether `chunk_coord` contains any sparse micro-voxel blocks.
    fn has_micro_blocks_in_chunk(&self, _chunk_coord: IVec3) -> bool {
        false
    }
    /// Visits every `(world_block_pos, &MicroBlockGrid)` inside `chunk_coord`.
    fn for_each_micro_block_in_chunk(
        &self,
        _chunk_coord: IVec3,
        _f: &mut dyn FnMut(IVec3, &MicroBlockGrid),
    ) {
    }
    /// Optional fast-path direct chunk lookup for zero-HashMap 3x3x3 neighborhood caching & underground skylight checks.
    fn get_chunk(&self, _chunk_coord: IVec3) -> Option<&Chunk> {
        None
    }
}

/// Read-only 3x3x3 chunk pointer cache eliminating per-voxel HashMap lookups during parallel chunk meshing,
/// plus airtight underground skylight occlusion (unloaded chunks below `FLAT_TERRAIN_SURFACE_Y` count as SOLID!).
struct ChunkNeighborhood<'a, S: BlockSampler> {
    center_coord: IVec3,
    origin: IVec3,
    chunks: [Option<&'a Chunk>; 27],
    use_fast_chunks: bool,
    sampler: &'a S,
}

impl<'a, S: BlockSampler> ChunkNeighborhood<'a, S> {
    fn new(chunk: &'a Chunk, sampler: &'a S) -> Self {
        let mut chunks = [None; 27];
        let use_fast_chunks = sampler.get_chunk(chunk.coord).is_some();

        if use_fast_chunks {
            for dy in -1i32..=1 {
                for dz in -1i32..=1 {
                    for dx in -1i32..=1 {
                        let idx = (dx + 1) as usize
                            + 3 * ((dz + 1) as usize + 3 * (dy + 1) as usize);
                        chunks[idx] = if dx == 0 && dy == 0 && dz == 0 {
                            Some(chunk)
                        } else {
                            sampler.get_chunk(chunk.coord + IVec3::new(dx, dy, dz))
                        };
                    }
                }
            }
        }

        Self {
            center_coord: chunk.coord,
            origin: chunk.world_origin(),
            chunks,
            use_fast_chunks,
            sampler,
        }
    }

    #[inline]
    fn get_block(&self, wp: IVec3) -> BlockId {
        if !self.use_fast_chunks {
            return self.sampler.get_block(wp);
        }
        let cs = CHUNK_SIZE as i32;
        let rx = wp.x - self.origin.x;
        let ry = wp.y - self.origin.y;
        let rz = wp.z - self.origin.z;
        if rx >= -cs && rx < 2 * cs && ry >= -cs && ry < 2 * cs && rz >= -cs && rz < 2 * cs {
            let (dx, lx) = if rx < 0 {
                (0usize, (rx + cs) as usize)
            } else if rx < cs {
                (1usize, rx as usize)
            } else {
                (2usize, (rx - cs) as usize)
            };
            let (dy, ly) = if ry < 0 {
                (0usize, (ry + cs) as usize)
            } else if ry < cs {
                (1usize, ry as usize)
            } else {
                (2usize, (ry - cs) as usize)
            };
            let (dz, lz) = if rz < 0 {
                (0usize, (rz + cs) as usize)
            } else if rz < cs {
                (1usize, rz as usize)
            } else {
                (2usize, (rz - cs) as usize)
            };
            return self.chunks[dx + 3 * (dz + 3 * dy)]
                .map_or(BlockId::AIR, |c| c.get(lx, ly, lz));
        }
        self.sampler.get_block(wp)
    }

    /// Returns whether `wp` blocks skylight. Crucially, ANY unloaded block with `wp.y < FLAT_TERRAIN_SURFACE_Y`
    /// is treated as **SOLID OPAQUE STONE** (never air!) so deep sealed caves can never leak sunlight!
    #[inline]
    fn is_opaque_for_sky(&self, wp: IVec3) -> bool {
        if !self.use_fast_chunks {
            return self.sampler.get_block(wp).is_opaque_full_cube();
        }
        let cs = CHUNK_SIZE as i32;
        let rx = wp.x - self.origin.x;
        let ry = wp.y - self.origin.y;
        let rz = wp.z - self.origin.z;
        if rx >= -cs && rx < 2 * cs && ry >= -cs && ry < 2 * cs && rz >= -cs && rz < 2 * cs {
            let (dx, lx) = if rx < 0 {
                (0usize, (rx + cs) as usize)
            } else if rx < cs {
                (1usize, rx as usize)
            } else {
                (2usize, (rx - cs) as usize)
            };
            let (dy, ly) = if ry < 0 {
                (0usize, (ry + cs) as usize)
            } else if ry < cs {
                (1usize, ry as usize)
            } else {
                (2usize, (ry - cs) as usize)
            };
            let (dz, lz) = if rz < 0 {
                (0usize, (rz + cs) as usize)
            } else if rz < cs {
                (1usize, rz as usize)
            } else {
                (2usize, (rz - cs) as usize)
            };
            return match self.chunks[dx + 3 * (dz + 3 * dy)] {
                Some(c) => c.get(lx, ly, lz).is_opaque_full_cube(),
                None => wp.y < FLAT_TERRAIN_SURFACE_Y,
            };
        }

        let cx = wp.x.div_euclid(cs);
        let cy = wp.y.div_euclid(cs);
        let cz = wp.z.div_euclid(cs);
        match self.sampler.get_chunk(IVec3::new(cx, cy, cz)) {
            Some(c) => c
                .get(
                    wp.x.rem_euclid(cs) as usize,
                    wp.y.rem_euclid(cs) as usize,
                    wp.z.rem_euclid(cs) as usize,
                )
                .is_opaque_full_cube(),
            None => wp.y < FLAT_TERRAIN_SURFACE_Y,
        }
    }
}

/// Checks whether a world column `(wx, wz)` has an unbroken, loaded, non-opaque sky path starting
/// at `min_y` upward through `WORLD_MAX_SKY_CHUNK_Y`. Any unloaded underground chunk (`y < 16`)
/// counts as SOLID OPAQUE STONE so sealed caves never leak sunlight.
pub fn is_column_sunlit_from<S: BlockSampler>(
    sampler: &S,
    wx: i32,
    min_y: i32,
    wz: i32,
) -> bool {
    let cs = CHUNK_SIZE as i32;
    let cx = wx.div_euclid(cs);
    let cz = wz.div_euclid(cs);
    let lx = wx.rem_euclid(cs) as usize;
    let lz = wz.rem_euclid(cs) as usize;
    let start_cy = min_y.div_euclid(cs);

    for cy in start_cy..=WORLD_MAX_SKY_CHUNK_Y {
        let chunk_y0 = cy * cs;
        let ly_start = if cy == start_cy {
            (min_y - chunk_y0).max(0) as usize
        } else {
            0
        };
        let chunk_has_underground = chunk_y0 + (ly_start as i32) < FLAT_TERRAIN_SURFACE_Y;

        match sampler.get_chunk(IVec3::new(cx, cy, cz)) {
            None => {
                // Unloaded chunk covering underground y < 16 is solid stone!
                if chunk_has_underground {
                    return false;
                }
            }
            Some(c) => match &c.storage {
                ChunkStorage::Uniform(b) => {
                    if b.is_opaque_full_cube() {
                        return false;
                    }
                }
                ChunkStorage::Paletted { .. } => {
                    for ly in ly_start..CHUNK_SIZE {
                        if c.get(lx, ly, lz).is_opaque_full_cube() {
                            return false;
                        }
                    }
                }
            },
        }
    }
    true
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FaceKey {
    tile: u8,
    ao: [u8; 4],
    sky: [u8; 4],
    rough_u8: u8,
    emissive: bool,
}

pub const FACE_NORMALS: [IVec3; 6] = [
    IVec3::new(1, 0, 0),
    IVec3::new(-1, 0, 0),
    IVec3::new(0, 1, 0),
    IVec3::new(0, -1, 0),
    IVec3::new(0, 0, 1),
    IVec3::new(0, 0, -1),
];

/// Padded 34x34x34 local 3D skylight field (`0..=15`) computed via airtight overhead column occlusion
/// + 3D BFS flood-fill propagation. Unloaded underground chunks (`y < 16`) strictly occlude sky!
struct LocalSkyField {
    vals: Vec<u8>,
}

const PAD_DIM: usize = CHUNK_SIZE + 2;

impl LocalSkyField {
    #[inline]
    fn idx(px: usize, py: usize, pz: usize) -> usize {
        px + PAD_DIM * (pz + PAD_DIM * py)
    }

    #[inline]
    fn get_local(&self, lx: i32, ly: i32, lz: i32) -> u8 {
        let px = (lx + 1).clamp(0, (PAD_DIM - 1) as i32) as usize;
        let py = (ly + 1).clamp(0, (PAD_DIM - 1) as i32) as usize;
        let pz = (lz + 1).clamp(0, (PAD_DIM - 1) as i32) as usize;
        self.vals[Self::idx(px, py, pz)]
    }

    fn compute<S: BlockSampler>(origin: IVec3, nb: &ChunkNeighborhood<'_, S>) -> Self {
        let mut vals = vec![0u8; PAD_DIM * PAD_DIM * PAD_DIM];
        let mut opaque = vec![false; PAD_DIM * PAD_DIM * PAD_DIM];
        let mut queue: VecDeque<(usize, usize, usize)> = VecDeque::with_capacity(2048);

        let cs = CHUNK_SIZE as i32;
        let top_check_y = origin.y + cs + 1;
        let top_start_cy = top_check_y.div_euclid(cs);

        // Pre-classify overhead chunk columns for the 9 horizontal chunk columns (dx, dz in -1..=1):
        // - `col_always_blocked[h]` = true if ANY overhead chunk in `top_start_cy..=0` is unloaded or Uniform opaque!
        // - `col_always_open[h]` = true if EVERY overhead chunk in `top_start_cy..=16` is empty/air (and none below y=16 are unloaded)!
        let mut col_always_blocked = [false; 9];
        let mut col_always_open = [false; 9];

        if nb.use_fast_chunks {
            for dz in -1i32..=1 {
                for dx in -1i32..=1 {
                    let h = ((dx + 1) + 3 * (dz + 1)) as usize;
                    let cx = nb.center_coord.x + dx;
                    let cz = nb.center_coord.z + dz;
                    let mut blocked = false;
                    let mut all_open = true;

                    for cy in top_start_cy..=WORLD_MAX_SKY_CHUNK_Y {
                        let chunk_y0 = cy * cs;
                        let ly_start = if cy == top_start_cy {
                            (top_check_y - chunk_y0).max(0) as usize
                        } else {
                            0
                        };
                        let has_underground = chunk_y0 + (ly_start as i32) < FLAT_TERRAIN_SURFACE_Y;

                        match nb.sampler.get_chunk(IVec3::new(cx, cy, cz)) {
                            None => {
                                if has_underground {
                                    blocked = true;
                                    all_open = false;
                                    break;
                                }
                            }
                            Some(c) => match &c.storage {
                                ChunkStorage::Uniform(b) => {
                                    if b.is_opaque_full_cube() {
                                        blocked = true;
                                        all_open = false;
                                        break;
                                    }
                                }
                                ChunkStorage::Paletted { .. } => {
                                    all_open = false;
                                }
                            },
                        }
                    }

                    col_always_blocked[h] = blocked;
                    col_always_open[h] = !blocked && all_open;
                }
            }
        }

        // Step 1: Direct sky column check from above the padded volume downward
        for pz in 0..PAD_DIM {
            let dz = if pz == 0 {
                0usize
            } else if pz <= CHUNK_SIZE {
                1usize
            } else {
                2usize
            };
            let wz = origin.z + pz as i32 - 1;
            for px in 0..PAD_DIM {
                let dx = if px == 0 {
                    0usize
                } else if px <= CHUNK_SIZE {
                    1usize
                } else {
                    2usize
                };
                let h = dx + 3 * dz;
                let wx = origin.x + px as i32 - 1;

                let mut sunlit = if !nb.use_fast_chunks {
                    let mut ok = true;
                    for check_y in top_check_y..=(top_check_y + 24) {
                        if nb.get_block(IVec3::new(wx, check_y, wz)).is_opaque_full_cube() {
                            ok = false;
                            break;
                        }
                    }
                    ok
                } else if col_always_blocked[h] {
                    false
                } else if col_always_open[h] {
                    true
                } else {
                    is_column_sunlit_from(nb.sampler, wx, top_check_y, wz)
                };

                for py in (0..PAD_DIM).rev() {
                    let wy = origin.y + py as i32 - 1;
                    let i = Self::idx(px, py, pz);
                    if nb.is_opaque_for_sky(IVec3::new(wx, wy, wz)) {
                        opaque[i] = true;
                        sunlit = false;
                    } else if sunlit {
                        vals[i] = 15;
                    }
                }
            }
        }

        // Seed BFS from sunlit cells bordering non-sunlit transparent cells
        for py in 0..PAD_DIM {
            for pz in 0..PAD_DIM {
                for px in 0..PAD_DIM {
                    let i = Self::idx(px, py, pz);
                    if vals[i] < 15 {
                        continue;
                    }
                    let has_dark_neighbor = (px > 0
                        && !opaque[Self::idx(px - 1, py, pz)]
                        && vals[Self::idx(px - 1, py, pz)] < 14)
                        || (px + 1 < PAD_DIM
                            && !opaque[Self::idx(px + 1, py, pz)]
                            && vals[Self::idx(px + 1, py, pz)] < 14)
                        || (pz > 0
                            && !opaque[Self::idx(px, py, pz - 1)]
                            && vals[Self::idx(px, py, pz - 1)] < 14)
                        || (pz + 1 < PAD_DIM
                            && !opaque[Self::idx(px, py, pz + 1)]
                            && vals[Self::idx(px, py, pz + 1)] < 14)
                        || (py > 0
                            && !opaque[Self::idx(px, py - 1, pz)]
                            && vals[Self::idx(px, py - 1, pz)] < 14);
                    if has_dark_neighbor {
                        queue.push_back((px, py, pz));
                    }
                }
            }
        }

        // Step 2: 3D BFS sky-light diffusion into doorways, arches, and dug cave shafts (-2 per step)
        let dirs: [(isize, isize, isize); 6] = [
            (1, 0, 0),
            (-1, 0, 0),
            (0, 1, 0),
            (0, -1, 0),
            (0, 0, 1),
            (0, 0, -1),
        ];
        while let Some((x, y, z)) = queue.pop_front() {
            let cur = vals[Self::idx(x, y, z)];
            if cur <= 2 {
                continue;
            }
            let next_val = cur.saturating_sub(2);
            for (dx, dy, dz) in dirs {
                let nx = x as isize + dx;
                let ny = y as isize + dy;
                let nz = z as isize + dz;
                if nx < 0
                    || ny < 0
                    || nz < 0
                    || nx >= PAD_DIM as isize
                    || ny >= PAD_DIM as isize
                    || nz >= PAD_DIM as isize
                {
                    continue;
                }
                let (ux, uy, uz) = (nx as usize, ny as usize, nz as usize);
                let ni = Self::idx(ux, uy, uz);
                if !opaque[ni] && vals[ni] < next_val {
                    vals[ni] = next_val;
                    queue.push_back((ux, uy, uz));
                }
            }
        }

        Self { vals }
    }
}

/// Binary face culling + 2D Greedy Meshing + Airtight 3D Skylight + Sculpted Composite Meshing + Water.
pub fn mesh_chunk<S: BlockSampler>(chunk: &Chunk, sampler: &S) -> ChunkMesh {
    let mut mesh = ChunkMesh {
        chunk_coord: chunk.coord,
        vertices: Vec::with_capacity(4096),
        indices: Vec::with_capacity(6144),
        water_vertices: Vec::new(),
        water_indices: Vec::new(),
        emitters: Vec::new(),
    };

    let has_micro = sampler.has_micro_blocks_in_chunk(chunk.coord);
    if chunk.storage.is_empty() && !has_micro {
        return mesh;
    }

    let origin = chunk.world_origin();
    let nb = ChunkNeighborhood::new(chunk, sampler);
    let sky_field = LocalSkyField::compute(origin, &nb);

    if !chunk.storage.is_empty() {
        let mut opaque_x = [[0u32; CHUNK_SIZE]; CHUNK_SIZE];
        let mut subvoxel_positions: Vec<(usize, usize, usize, BlockId)> = Vec::new();
        let mut water_positions: Vec<(usize, usize, usize)> = Vec::new();

        for y in 0..CHUNK_SIZE {
            for z in 0..CHUNK_SIZE {
                let mut row_mask = 0u32;
                for x in 0..CHUNK_SIZE {
                    let b = chunk.get(x, y, z);
                    if b.is_air() {
                        continue;
                    }
                    let def = b.def();
                    if def.light_radius > 0.0 {
                        // Position LANTERN_POST light cleanly at its elevated glowing amber chamber (+0.625m Y)
                        let y_off = if b == BlockId::LANTERN_POST {
                            0.625
                        } else {
                            0.5
                        };
                        mesh.emitters.push(EmitterLight {
                            world_pos: (origin + IVec3::new(x as i32, y as i32, z as i32))
                                .as_vec3()
                                + Vec3::new(0.5, y_off, 0.5),
                            color: Vec3::from_array(def.emission),
                            radius: def.light_radius,
                        });
                    }
                    if b.is_water() {
                        water_positions.push((x, y, z));
                    } else if def.subvoxel {
                        subvoxel_positions.push((x, y, z, b));
                    } else if def.opaque {
                        row_mask |= 1u32 << x;
                    }
                }
                opaque_x[y][z] = row_mask;
            }
        }

        // Step 2: Binary-culled 2D Greedy Meshing across all 6 faces with Smooth 4-Corner AO + 4-Corner Skylight!
        let mut mask: [Option<FaceKey>; CHUNK_SIZE * CHUNK_SIZE] = [None; CHUNK_SIZE * CHUNK_SIZE];

        for face in 0..6usize {
            for slice in 0..CHUNK_SIZE {
                mask.fill(None);
                let mut any_face = false;

                for v in 0..CHUNK_SIZE {
                    for u in 0..CHUNK_SIZE {
                        let (x, y, z) = slice_to_xyz(face, slice, u, v);
                        if (opaque_x[y][z] & (1u32 << x)) == 0 {
                            continue;
                        }
                        let wp = origin + IVec3::new(x as i32, y as i32, z as i32);
                        let n_wp = wp + FACE_NORMALS[face];
                        if nb.get_block(n_wp).is_opaque_full_cube() {
                            continue;
                        }

                        let b = chunk.get(x, y, z);
                        let def = b.def();
                        let (ao, sky) = compute_face_ao_and_sky(
                            &nb,
                            &sky_field,
                            IVec3::new(x as i32, y as i32, z as i32),
                            wp,
                            face,
                        );
                        mask[u + v * CHUNK_SIZE] = Some(FaceKey {
                            tile: b.tile_for_face(face),
                            ao,
                            sky,
                            rough_u8: (def.roughness.clamp(0.0, 1.0) * 255.0) as u8,
                            emissive: def.light_radius > 0.0,
                        });
                        any_face = true;
                    }
                }

                if !any_face {
                    continue;
                }

                let mut v = 0;
                while v < CHUNK_SIZE {
                    let mut u = 0;
                    while u < CHUNK_SIZE {
                        let Some(key) = mask[u + v * CHUNK_SIZE] else {
                            u += 1;
                            continue;
                        };

                        let mut w = 1;
                        while u + w < CHUNK_SIZE && mask[(u + w) + v * CHUNK_SIZE] == Some(key) {
                            w += 1;
                        }

                        let mut h = 1;
                        'grow_h: while v + h < CHUNK_SIZE {
                            for k in 0..w {
                                if mask[(u + k) + (v + h) * CHUNK_SIZE] != Some(key) {
                                    break 'grow_h;
                                }
                            }
                            h += 1;
                        }

                        for dv in 0..h {
                            for du in 0..w {
                                mask[(u + du) + (v + dv) * CHUNK_SIZE] = None;
                            }
                        }

                        emit_greedy_quad(&mut mesh, face, slice, u, v, w, h, key);
                        u += w;
                    }
                    v += 1;
                }
            }
        }

        // Step 3: Mesh sculpted architectural composite blocks & branch clusters (0.25m-0.5m craft, culled & zero Z-fighting!)
        for (bx, by, bz, block_id) in subvoxel_positions {
            let wp = origin + IVec3::new(bx as i32, by as i32, bz as i32);
            let Some(grid) = SubVoxelGrid::for_block(block_id, wp) else {
                continue;
            };
            let sky = sky_field.get_local(bx as i32, by as i32, bz as i32);
            let roughness = block_id.def().roughness;
            mesh_subvoxel_block(
                &mut mesh,
                wp,
                Vec3::new(bx as f32, by as f32, bz as f32),
                &grid,
                &nb,
                roughness,
                sky,
            );
        }

        // Step 4: Mesh exposed water surfaces (slightly recessed at +0.86m so pond banks frame water cleanly!)
        for (wx, wy, wz) in water_positions {
            let wp = origin + IVec3::new(wx as i32, wy as i32, wz as i32);
            let above = nb.get_block(wp + IVec3::Y);
            if !above.is_water() && !above.is_opaque_full_cube() {
                let sky = sky_field.get_local(wx as i32, wy as i32 + 1, wz as i32);
                let x0 = wx as f32;
                let z0 = wz as f32;
                let y_top = wy as f32 + 0.86;
                let base = mesh.water_vertices.len() as u32;
                let tile = crate::block::tiles::WATER;
                let corners = [
                    [x0, y_top, z0],
                    [x0 + 1.0, y_top, z0],
                    [x0 + 1.0, y_top, z0 + 1.0],
                    [x0, y_top, z0 + 1.0],
                ];
                let uvs = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
                for i in 0..4 {
                    mesh.water_vertices.push(VoxelVertex::with_all(
                        corners[i], uvs[i], 2, tile, 3, 0.05, false, false, false, sky,
                    ));
                }
                mesh.water_indices.extend_from_slice(&[
                    base,
                    base + 2,
                    base + 1,
                    base,
                    base + 3,
                    base + 2,
                    base,
                    base + 1,
                    base + 2,
                    base,
                    base + 2,
                    base + 3,
                ]);
            }
        }
    }

    // Step 5: Mesh any legacy sparse 0.125m micro-voxels if loaded from an older save file
    if has_micro {
        sampler.for_each_micro_block_in_chunk(chunk.coord, &mut |wp, grid| {
            let local_block = wp - origin;
            mesh_micro_voxel_block(&mut mesh, wp, local_block, grid, sampler, &sky_field);
        });
    }

    mesh
}

#[inline]
fn is_micro_occluder<S: BlockSampler>(
    sampler: &S,
    block_pos: IVec3,
    grid: &MicroBlockGrid,
    local_micro: IVec3,
) -> bool {
    if local_micro.x >= 0
        && local_micro.y >= 0
        && local_micro.z >= 0
        && local_micro.x < MICRO_RES_I32
        && local_micro.y < MICRO_RES_I32
        && local_micro.z < MICRO_RES_I32
    {
        return !grid.get_ivec(local_micro).is_air();
    }
    let (nb_block, nb_local) = normalize_micro_coord(block_pos, local_micro);
    if sampler.get_block(nb_block).is_opaque_full_cube() {
        return true;
    }
    sampler
        .micro_block(nb_block)
        .is_some_and(|nb_grid| !nb_grid.get_ivec(nb_local).is_air())
}

#[inline]
fn compute_micro_voxel_ao<S: BlockSampler>(
    sampler: &S,
    block_pos: IVec3,
    grid: &MicroBlockGrid,
    local_micro: IVec3,
    face_idx: usize,
) -> [u8; 4] {
    let n = FACE_NORMALS[face_idx];
    let base = local_micro + n;
    let corner_dirs: [(IVec3, IVec3); 4] = match face_idx {
        0 | 1 => [
            (IVec3::NEG_Z, IVec3::NEG_Y),
            (IVec3::Z, IVec3::NEG_Y),
            (IVec3::Z, IVec3::Y),
            (IVec3::NEG_Z, IVec3::Y),
        ],
        2 | 3 => [
            (IVec3::NEG_X, IVec3::NEG_Z),
            (IVec3::X, IVec3::NEG_Z),
            (IVec3::X, IVec3::Z),
            (IVec3::NEG_X, IVec3::Z),
        ],
        _ => [
            (IVec3::NEG_X, IVec3::NEG_Y),
            (IVec3::X, IVec3::NEG_Y),
            (IVec3::X, IVec3::Y),
            (IVec3::NEG_X, IVec3::Y),
        ],
    };

    let mut out = [3u8; 4];
    for (i, &(d1, d2)) in corner_dirs.iter().enumerate() {
        let s1 = is_micro_occluder(sampler, block_pos, grid, base + d1) as u8;
        let s2 = is_micro_occluder(sampler, block_pos, grid, base + d2) as u8;
        let c = is_micro_occluder(sampler, block_pos, grid, base + d1 + d2) as u8;
        out[i] = if s1 == 1 && s2 == 1 {
            0
        } else {
            3 - (s1 + s2 + c)
        };
    }
    out
}

fn mesh_micro_voxel_block<S: BlockSampler>(
    mesh: &mut ChunkMesh,
    world_block_pos: IVec3,
    local_block: IVec3,
    grid: &MicroBlockGrid,
    sampler: &S,
    sky_field: &LocalSkyField,
) {
    let base = local_block.as_vec3();
    let s = MICRO_CELL_SIZE;
    let block_sky = sky_field.get_local(local_block.x, local_block.y, local_block.z);

    let mut emit_pos_sum = Vec3::ZERO;
    let mut emit_color = Vec3::ZERO;
    let mut emit_radius = 0.0f32;
    let mut emit_count = 0u32;

    for my in 0..MICRO_RES {
        for mz in 0..MICRO_RES {
            for mx in 0..MICRO_RES {
                let cell_id = grid.get(mx, my, mz);
                if cell_id.is_air() {
                    continue;
                }
                let def = cell_id.def();
                let emissive = def.light_radius > 0.0;
                if emissive {
                    let wp = world_block_pos.as_vec3()
                        + (Vec3::new(mx as f32, my as f32, mz as f32) + 0.5) * s;
                    emit_pos_sum += wp;
                    emit_color = Vec3::from_array(def.emission);
                    emit_radius = emit_radius.max(def.light_radius);
                    emit_count += 1;
                }

                let local_m = IVec3::new(mx as i32, my as i32, mz as i32);
                let x0 = base.x + mx as f32 * s;
                let y0 = base.y + my as f32 * s;
                let z0 = base.z + mz as f32 * s;
                let x1 = x0 + s;
                let y1 = y0 + s;
                let z1 = z0 + s;

                let ux = mx as f32 * s;
                let uy = ((MICRO_RES - 1 - my) as f32) * s;
                let uz = mz as f32 * s;

                for face_idx in 0..6usize {
                    let n = FACE_NORMALS[face_idx];
                    if is_micro_occluder(sampler, world_block_pos, grid, local_m + n) {
                        continue;
                    }

                    let tile = cell_id.tile_for_face(face_idx);
                    let (corners, default_uvs, flip) = match face_idx {
                        0 => (
                            [[x1, y0, z0], [x1, y0, z1], [x1, y1, z1], [x1, y1, z0]],
                            [[uz, uy + s], [uz + s, uy + s], [uz + s, uy], [uz, uy]],
                            true,
                        ),
                        1 => (
                            [[x0, y0, z0], [x0, y0, z1], [x0, y1, z1], [x0, y1, z0]],
                            [[uz, uy + s], [uz + s, uy + s], [uz + s, uy], [uz, uy]],
                            false,
                        ),
                        2 => (
                            [[x0, y1, z0], [x1, y1, z0], [x1, y1, z1], [x0, y1, z1]],
                            [[ux, uz], [ux + s, uz], [ux + s, uz + s], [ux, uz + s]],
                            true,
                        ),
                        3 => (
                            [[x0, y0, z0], [x1, y0, z0], [x1, y0, z1], [x0, y0, z1]],
                            [[ux, uz], [ux + s, uz], [ux + s, uz + s], [ux, uz + s]],
                            false,
                        ),
                        4 => (
                            [[x0, y0, z1], [x1, y0, z1], [x1, y1, z1], [x0, y1, z1]],
                            [[ux, uy + s], [ux + s, uy + s], [ux + s, uy], [ux, uy]],
                            false,
                        ),
                        _ => (
                            [[x0, y0, z0], [x1, y0, z0], [x1, y1, z0], [x0, y1, z0]],
                            [[ux + s, uy + s], [ux, uy + s], [ux, uy], [ux + s, uy]],
                            true,
                        ),
                    };

                    let uvs = if cell_id == BlockId::MICRO_AMBER {
                        [[0.25, 0.75], [0.75, 0.75], [0.75, 0.25], [0.25, 0.25]]
                    } else {
                        default_uvs
                    };

                    let ao = if emissive {
                        [3, 3, 3, 3]
                    } else {
                        compute_micro_voxel_ao(sampler, world_block_pos, grid, local_m, face_idx)
                    };
                    let base_idx = mesh.vertices.len() as u32;
                    for i in 0..4 {
                        mesh.vertices.push(VoxelVertex::with_all(
                            corners[i],
                            uvs[i],
                            face_idx as u8,
                            tile,
                            ao[i],
                            def.roughness,
                            emissive,
                            false,
                            false,
                            block_sky,
                        ));
                    }

                    let flip_diag = (ao[0] + ao[2]) < (ao[1] + ao[3]);
                    let tris: [u32; 6] = match (flip, flip_diag) {
                        (false, false) => [0, 1, 2, 0, 2, 3],
                        (false, true) => [1, 2, 3, 1, 3, 0],
                        (true, false) => [0, 2, 1, 0, 3, 2],
                        (true, true) => [1, 3, 2, 1, 0, 3],
                    };
                    for t in tris {
                        mesh.indices.push(base_idx + t);
                    }
                }
            }
        }
    }

    if emit_count > 0 {
        mesh.emitters.push(EmitterLight {
            world_pos: emit_pos_sum / emit_count as f32,
            color: emit_color,
            radius: emit_radius,
        });
    }
}

#[inline]
fn slice_to_xyz(face: usize, slice: usize, u: usize, v: usize) -> (usize, usize, usize) {
    match face {
        0 | 1 => (slice, v, u),
        2 | 3 => (u, slice, v),
        _ => (u, v, slice),
    }
}

/// Computes smooth 4-corner Voxel AO (0..=3) AND smooth 4-corner 3D Skylight (0..=15).
fn compute_face_ao_and_sky<S: BlockSampler>(
    nb: &ChunkNeighborhood<'_, S>,
    sky_field: &LocalSkyField,
    local_p: IVec3,
    wp: IVec3,
    face: usize,
) -> ([u8; 4], [u8; 4]) {
    let n = FACE_NORMALS[face];
    let (du, dv) = match face {
        0 | 1 => (IVec3::Z, IVec3::Y),
        2 | 3 => (IVec3::X, IVec3::Z),
        _ => (IVec3::X, IVec3::Y),
    };
    let base_w = wp + n;
    let base_l = local_p + n;
    let center_sky = sky_field.get_local(base_l.x, base_l.y, base_l.z) as u16;

    let corners: [(i32, i32); 4] = [(-1, -1), (1, -1), (1, 1), (-1, 1)];
    let mut ao = [3u8; 4];
    let mut sky = [15u8; 4];

    for (i, &(su, sv)) in corners.iter().enumerate() {
        let p_s1 = base_w + du * su;
        let p_s2 = base_w + dv * sv;
        let p_c = base_w + du * su + dv * sv;

        let s1 = nb.get_block(p_s1).is_opaque_full_cube() as u8;
        let s2 = nb.get_block(p_s2).is_opaque_full_cube() as u8;
        let c = nb.get_block(p_c).is_opaque_full_cube() as u8;
        ao[i] = if s1 == 1 && s2 == 1 {
            0
        } else {
            3 - (s1 + s2 + c)
        };

        let mut sky_sum = center_sky;
        let mut sky_cnt = 1u16;
        if s1 == 0 {
            let l1 = base_l + du * su;
            sky_sum += sky_field.get_local(l1.x, l1.y, l1.z) as u16;
            sky_cnt += 1;
        }
        if s2 == 0 {
            let l2 = base_l + dv * sv;
            sky_sum += sky_field.get_local(l2.x, l2.y, l2.z) as u16;
            sky_cnt += 1;
        }
        if c == 0 && !(s1 == 1 && s2 == 1) {
            let lc = base_l + du * su + dv * sv;
            sky_sum += sky_field.get_local(lc.x, lc.y, lc.z) as u16;
            sky_cnt += 1;
        }
        sky[i] = ((sky_sum + sky_cnt / 2) / sky_cnt).min(15) as u8;
    }

    (ao, sky)
}

fn emit_greedy_quad(
    mesh: &mut ChunkMesh,
    face: usize,
    slice: usize,
    u: usize,
    v: usize,
    w: usize,
    h: usize,
    key: FaceKey,
) {
    let u0 = u as f32;
    let u1 = (u + w) as f32;
    let v0 = v as f32;
    let v1 = (v + h) as f32;
    let wf = w as f32;
    let hf = h as f32;

    let (positions, uvs, flip_winding) = match face {
        0 => {
            let x = (slice + 1) as f32;
            (
                [[x, v0, u0], [x, v0, u1], [x, v1, u1], [x, v1, u0]],
                [[0.0, hf], [wf, hf], [wf, 0.0], [0.0, 0.0]],
                true,
            )
        }
        1 => {
            let x = slice as f32;
            (
                [[x, v0, u0], [x, v0, u1], [x, v1, u1], [x, v1, u0]],
                [[0.0, hf], [wf, hf], [wf, 0.0], [0.0, 0.0]],
                false,
            )
        }
        2 => {
            let y = (slice + 1) as f32;
            (
                [[u0, y, v0], [u1, y, v0], [u1, y, v1], [u0, y, v1]],
                [[0.0, 0.0], [wf, 0.0], [wf, hf], [0.0, hf]],
                true,
            )
        }
        3 => {
            let y = slice as f32;
            (
                [[u0, y, v0], [u1, y, v0], [u1, y, v1], [u0, y, v1]],
                [[0.0, 0.0], [wf, 0.0], [wf, hf], [0.0, hf]],
                false,
            )
        }
        4 => {
            let z = (slice + 1) as f32;
            (
                [[u0, v0, z], [u1, v0, z], [u1, v1, z], [u0, v1, z]],
                [[0.0, hf], [wf, hf], [wf, 0.0], [0.0, 0.0]],
                false,
            )
        }
        _ => {
            let z = slice as f32;
            (
                [[u0, v0, z], [u1, v0, z], [u1, v1, z], [u0, v1, z]],
                [[wf, hf], [0.0, hf], [0.0, 0.0], [wf, 0.0]],
                true,
            )
        }
    };

    let base_idx = mesh.vertices.len() as u32;
    let rough = key.rough_u8 as f32 / 255.0;
    for i in 0..4 {
        mesh.vertices.push(VoxelVertex::with_all(
            positions[i],
            uvs[i],
            face as u8,
            key.tile,
            key.ao[i],
            rough,
            key.emissive,
            false,
            false,
            key.sky[i],
        ));
    }

    let flip_diag = (key.ao[0] + key.ao[2]) < (key.ao[1] + key.ao[3]);
    let tris: [u32; 6] = match (flip_winding, flip_diag) {
        (false, false) => [0, 1, 2, 0, 2, 3],
        (false, true) => [1, 2, 3, 1, 3, 0],
        (true, false) => [0, 2, 1, 0, 3, 2],
        (true, true) => [1, 3, 2, 1, 0, 3],
    };
    for t in tris {
        mesh.indices.push(base_idx + t);
    }
}

/// Meshes sculpted 0.25m-0.5m composite architectural blocks (`CARVED_PILLAR`, `LANTERN_POST`,
/// `TIMBER_BEAM`, `STONE_SLAB`, `MOSSY_PLINTH`) and `BRANCH_CLUSTER` with seamless 32x32 PBR UVs,
/// neighbor culling against both adjacent composites AND full 1m cubes (zero Z-fighting!), 4-corner AO,
/// skylight, and emissive HDR cores.
fn mesh_subvoxel_block<S: BlockSampler>(
    mesh: &mut ChunkMesh,
    world_pos: IVec3,
    base: Vec3,
    grid: &SubVoxelGrid,
    nb: &ChunkNeighborhood<'_, S>,
    fallback_roughness: f32,
    sky: u8,
) {
    // Cache adjacent 6 blocks' opaque status or neighbor SubVoxelGrid for seamless cross-block culling
    let mut adj_opaque = [false; 6];
    let mut adj_grids: [Option<SubVoxelGrid>; 6] = [None; 6];
    for face_idx in 0..6usize {
        let n_wp = world_pos + FACE_NORMALS[face_idx];
        let nb_block = nb.get_block(n_wp);
        if nb_block.is_opaque_full_cube() {
            adj_opaque[face_idx] = true;
        } else if nb_block.is_subvoxel() {
            adj_grids[face_idx] = SubVoxelGrid::for_block(nb_block, n_wp);
        }
    }

    let is_filled = |lx: i32, ly: i32, lz: i32| -> bool {
        let r = SUBVOXEL_RES as i32;
        if (0..r).contains(&lx) && (0..r).contains(&ly) && (0..r).contains(&lz) {
            return grid.get(lx as usize, ly as usize, lz as usize).is_filled();
        }
        // Check immediate 6-connected face neighbor block for seamless slabs/beams/pillars
        let (face_idx, nx, ny, nz) = if lx >= r && (0..r).contains(&ly) && (0..r).contains(&lz) {
            (0usize, lx - r, ly, lz)
        } else if lx < 0 && (0..r).contains(&ly) && (0..r).contains(&lz) {
            (1usize, lx + r, ly, lz)
        } else if ly >= r && (0..r).contains(&lx) && (0..r).contains(&lz) {
            (2usize, lx, ly - r, lz)
        } else if ly < 0 && (0..r).contains(&lx) && (0..r).contains(&lz) {
            (3usize, lx, ly + r, lz)
        } else if lz >= r && (0..r).contains(&lx) && (0..r).contains(&ly) {
            (4usize, lx, ly, lz - r)
        } else if lz < 0 && (0..r).contains(&lx) && (0..r).contains(&ly) {
            (5usize, lx, ly, lz + r)
        } else {
            return false;
        };
        if adj_opaque[face_idx] {
            return true;
        }
        adj_grids[face_idx]
            .as_ref()
            .is_some_and(|g| g.get(nx as usize, ny as usize, nz as usize).is_filled())
    };

    let s = SUBVOXEL_CELL_SIZE;
    for y in 0..SUBVOXEL_RES {
        for z in 0..SUBVOXEL_RES {
            for x in 0..SUBVOXEL_RES {
                let cell = grid.get(x, y, z);
                if !cell.is_filled() {
                    continue;
                }
                let is_leaf = cell.is_foliage();
                let emissive = cell.is_emissive();
                let roughness = cell.roughness(fallback_roughness);

                let x0 = base.x + x as f32 * s;
                let y0 = base.y + y as f32 * s;
                let z0 = base.z + z as f32 * s;
                let x1 = x0 + s;
                let y1 = y0 + s;
                let z1 = z0 + s;

                let ux = x as f32 * s;
                let uy = ((SUBVOXEL_RES - 1 - y) as f32) * s;
                let uz = z as f32 * s;

                let lx = x as i32;
                let ly = y as i32;
                let lz = z as i32;

                for face_idx in 0..6usize {
                    let n = FACE_NORMALS[face_idx];
                    if is_filled(lx + n.x, ly + n.y, lz + n.z) {
                        continue;
                    }

                    let tile = cell.tile_for_face(face_idx);
                    let (corners, default_uvs, flip) = match face_idx {
                        0 => (
                            [[x1, y0, z0], [x1, y0, z1], [x1, y1, z1], [x1, y1, z0]],
                            [[uz, uy + s], [uz + s, uy + s], [uz + s, uy], [uz, uy]],
                            true,
                        ),
                        1 => (
                            [[x0, y0, z0], [x0, y0, z1], [x0, y1, z1], [x0, y1, z0]],
                            [[uz, uy + s], [uz + s, uy + s], [uz + s, uy], [uz, uy]],
                            false,
                        ),
                        2 => (
                            [[x0, y1, z0], [x1, y1, z0], [x1, y1, z1], [x0, y1, z1]],
                            [[ux, uz], [ux + s, uz], [ux + s, uz + s], [ux, uz + s]],
                            true,
                        ),
                        3 => (
                            [[x0, y0, z0], [x1, y0, z0], [x1, y0, z1], [x0, y0, z1]],
                            [[ux, uz], [ux + s, uz], [ux + s, uz + s], [ux, uz + s]],
                            false,
                        ),
                        4 => (
                            [[x0, y0, z1], [x1, y0, z1], [x1, y1, z1], [x0, y1, z1]],
                            [[ux, uy + s], [ux + s, uy + s], [ux + s, uy], [ux, uy]],
                            false,
                        ),
                        _ => (
                            [[x0, y0, z0], [x1, y0, z0], [x1, y1, z0], [x0, y1, z0]],
                            [[ux + s, uy + s], [ux, uy + s], [ux, uy], [ux + s, uy]],
                            true,
                        ),
                    };

                    // Keep glowing AmberCore centered inside the molten glass region of AMBER_LANTERN
                    let uvs = if cell == SubVoxelCell::AmberCore {
                        [[0.22, 0.78], [0.78, 0.78], [0.78, 0.22], [0.22, 0.22]]
                    } else {
                        default_uvs
                    };

                    let ao = if emissive {
                        [3u8; 4]
                    } else {
                        let corner_dirs: [(IVec3, IVec3); 4] = match face_idx {
                            0 | 1 => [
                                (IVec3::NEG_Z, IVec3::NEG_Y),
                                (IVec3::Z, IVec3::NEG_Y),
                                (IVec3::Z, IVec3::Y),
                                (IVec3::NEG_Z, IVec3::Y),
                            ],
                            2 | 3 => [
                                (IVec3::NEG_X, IVec3::NEG_Z),
                                (IVec3::X, IVec3::NEG_Z),
                                (IVec3::X, IVec3::Z),
                                (IVec3::NEG_X, IVec3::Z),
                            ],
                            _ => [
                                (IVec3::NEG_X, IVec3::NEG_Y),
                                (IVec3::X, IVec3::NEG_Y),
                                (IVec3::X, IVec3::Y),
                                (IVec3::NEG_X, IVec3::Y),
                            ],
                        };
                        let bx = lx + n.x;
                        let by = ly + n.y;
                        let bz = lz + n.z;
                        let mut out_ao = [3u8; 4];
                        for (i, &(d1, d2)) in corner_dirs.iter().enumerate() {
                            let s1 = is_filled(bx + d1.x, by + d1.y, bz + d1.z) as u8;
                            let s2 = is_filled(bx + d2.x, by + d2.y, bz + d2.z) as u8;
                            let c = is_filled(
                                bx + d1.x + d2.x,
                                by + d1.y + d2.y,
                                bz + d1.z + d2.z,
                            ) as u8;
                            out_ao[i] = if s1 == 1 && s2 == 1 {
                                0
                            } else {
                                3 - (s1 + s2 + c)
                            };
                        }
                        out_ao
                    };

                    let base_idx = mesh.vertices.len() as u32;
                    for i in 0..4 {
                        mesh.vertices.push(VoxelVertex::with_all(
                            corners[i],
                            uvs[i],
                            face_idx as u8,
                            tile,
                            ao[i],
                            roughness,
                            emissive,
                            is_leaf,
                            false,
                            sky,
                        ));
                    }
                    let flip_diag = (ao[0] + ao[2]) < (ao[1] + ao[3]);
                    let tris: [u32; 6] = match (flip, flip_diag) {
                        (false, false) => [0, 1, 2, 0, 2, 3],
                        (false, true) => [1, 2, 3, 1, 3, 0],
                        (true, false) => [0, 2, 1, 0, 3, 2],
                        (true, true) => [1, 3, 2, 1, 0, 3],
                    };
                    for t in tris {
                        mesh.indices.push(base_idx + t);
                    }
                }
            }
        }
    }
}
