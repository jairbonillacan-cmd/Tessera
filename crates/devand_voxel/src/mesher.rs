use crate::block::{BlockId, SubVoxelCell, SubVoxelGrid, SUBVOXEL_CELL_SIZE, SUBVOXEL_RES};
use crate::chunk::{Chunk, ChunkStorage, CHUNK_SIZE};
use crate::fluid::{
    effective_spread_level, fluid_level_height, FLUID_EMPTY, FLUID_MAX_LEVEL,
    FLUID_MIN_SURFACE_HEIGHT,
};
use crate::micro::{
    normalize_micro_coord, MicroBlockGrid, MICRO_CELL_SIZE, MICRO_RES, MICRO_RES_I32,
};
use bytemuck::{Pod, Zeroable};
use glam::{IVec3, Vec3};
use std::cell::RefCell;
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
/// - bit  28     : water-submerged adjacency flag (1 = face borders real liquid water in front)
/// - bit  29     : wet-bank adjacency flag (1 = face borders real liquid water or horizontal rim directly above water)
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
        Self::with_all_water_adj(
            pos,
            uv,
            normal_idx,
            tile,
            ao,
            roughness,
            emissive,
            foliage,
            cutout_flora,
            sky_light,
            false,
            false,
        )
    }

    #[inline]
    #[allow(clippy::too_many_arguments)]
    pub fn with_all_water_adj(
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
        water_submerged: bool,
        water_bank: bool,
    ) -> Self {
        let rough_u8 = (roughness.clamp(0.0, 1.0) * 255.0) as u32;
        let packed_meta = (normal_idx as u32 & 0x7)
            | ((tile as u32) << 3)
            | ((ao as u32 & 0x3) << 11)
            | (rough_u8 << 13)
            | ((emissive as u32) << 21)
            | ((foliage as u32) << 22)
            | ((cutout_flora as u32) << 23)
            | ((sky_light as u32 & 0xF) << 24)
            | ((water_submerged as u32) << 28)
            | ((water_bank as u32) << 29);
        Self {
            pos,
            uv,
            packed_meta,
        }
    }

    /// Packs a volumetric cellular water vertex:
    /// - `uv`: horizontal flow velocity `[vel.x, vel.z]` clamped to `[-4.0..=4.0]` m/s
    /// - bits `0..3`: `normal_idx`
    /// - bits `3..11`: `tiles::WATER`
    /// - bits `11..13`: `3` (`ao`)
    /// - bits `13..21`: quantized flow speed (`0..=255` -> `0.0..=4.0` m/s)
    /// - bits `24..28`: propagated `sky_light` (`0..=15`)
    /// - bits `28..32`: quantized cellular depth `depth_u4` (`1..=15`)
    #[inline]
    pub fn water(
        pos: [f32; 3],
        vel_xz: [f32; 2],
        normal_idx: u8,
        flow_speed_mps: f32,
        sky_light: u8,
        mass: u8,
    ) -> Self {
        let eff_lvl = effective_spread_level(mass).min(FLUID_MAX_LEVEL);
        let speed_u8 = ((flow_speed_mps / 4.0).clamp(0.0, 1.0) * 255.0).round() as u32;
        let depth_u4 = (((eff_lvl as f32) / (FLUID_MAX_LEVEL as f32)) * 14.0).round() as u32 + 1;
        let packed_meta = (normal_idx as u32 & 0x7)
            | ((crate::block::tiles::WATER as u32) << 3)
            | (3u32 << 11)
            | ((speed_u8 & 0xFF) << 13)
            | ((sky_light as u32 & 0xF) << 24)
            | ((depth_u4 & 0xF) << 28);
        Self {
            pos,
            uv: [vel_xz[0].clamp(-4.0, 4.0), vel_xz[1].clamp(-4.0, 4.0)],
            packed_meta,
        }
    }

    /// Packs a top (`+Y`, `normal_idx = 2`) free-surface cellular water vertex with smooth
    /// C0-continuous per-vertex slope `(dh_dx, dh_dz)` in bits `3..11` (`sx_q` in `3..7`,
    /// `sz_q` in `7..11`, exact zero centered at `7`) for crease-free water normals.
    #[inline]
    pub fn water_top(
        pos: [f32; 3],
        vel_xz: [f32; 2],
        slope_xz: [f32; 2],
        flow_speed_mps: f32,
        sky_light: u8,
        mass: u8,
    ) -> Self {
        let sx_q = ((slope_xz[0].clamp(-1.0, 1.0) * 0.5 + 0.5) * 14.0)
            .round()
            .clamp(0.0, 14.0) as u32;
        let sz_q = ((slope_xz[1].clamp(-1.0, 1.0) * 0.5 + 0.5) * 14.0)
            .round()
            .clamp(0.0, 14.0) as u32;
        let slope_bits = (sx_q & 0xF) | ((sz_q & 0xF) << 4);
        let eff_lvl = effective_spread_level(mass).min(FLUID_MAX_LEVEL);
        let speed_u8 = ((flow_speed_mps / 4.0).clamp(0.0, 1.0) * 255.0).round() as u32;
        let depth_u4 = (((eff_lvl as f32) / (FLUID_MAX_LEVEL as f32)) * 14.0).round() as u32 + 1;
        let packed_meta = 2u32
            | (slope_bits << 3)
            | (3u32 << 11)
            | ((speed_u8 & 0xFF) << 13)
            | ((sky_light as u32 & 0xF) << 24)
            | ((depth_u4 & 0xF) << 28);
        Self {
            pos,
            uv: [vel_xz[0].clamp(-4.0, 4.0), vel_xz[1].clamp(-4.0, 4.0)],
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
    /// Reads cellular fluid mass (`0..=FLUID_MAX_MASS`) at `world_pos`.
    fn get_fluid_mass(&self, world_pos: IVec3) -> u8 {
        if self.get_block(world_pos).is_water() {
            FLUID_MAX_LEVEL
        } else {
            FLUID_EMPTY
        }
    }
    /// Reads 3D cellular fluid velocity (m/s) at `world_pos`.
    fn get_fluid_velocity(&self, _world_pos: IVec3) -> Vec3 {
        Vec3::ZERO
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

    #[inline]
    fn get_fluid_mass(&self, wp: IVec3) -> u8 {
        if !self.use_fast_chunks {
            return self.sampler.get_fluid_mass(wp);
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
                .map_or(0, |c| c.fluid_mass(lx, ly, lz));
        }
        self.sampler.get_fluid_mass(wp)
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
    water_submerged: bool,
    water_bank: bool,
}

pub const FACE_NORMALS: [IVec3; 6] = [
    IVec3::new(1, 0, 0),
    IVec3::new(-1, 0, 0),
    IVec3::new(0, 1, 0),
    IVec3::new(0, -1, 0),
    IVec3::new(0, 0, 1),
    IVec3::new(0, 0, -1),
];

/// Read-only view into the thread-local padded 34x34x34 3D skylight field (`0..=15`) computed via
/// airtight overhead column occlusion + 3D BFS flood-fill propagation. Unloaded underground chunks
/// (`y < 16`) strictly occlude sky!
struct LocalSkyField<'a> {
    vals: &'a [u8],
}

const PAD_DIM: usize = CHUNK_SIZE + 2;
const PAD_VOL: usize = PAD_DIM * PAD_DIM * PAD_DIM;

/// Thread-local reusable scratch buffers for zero-allocation Rayon chunk meshing.
/// Allocated once per Rayon worker thread and reused across every `mesh_chunk` invocation.
struct MesherScratch {
    sky_vals: Vec<u8>,
    sky_opaque: Vec<bool>,
    sky_queue: VecDeque<(usize, usize, usize)>,
    opaque_x: Vec<u32>,
    mask: Vec<Option<FaceKey>>,
    subvoxel_positions: Vec<(usize, usize, usize, BlockId)>,
    water_positions: Vec<(usize, usize, usize)>,
}

impl MesherScratch {
    fn new() -> Self {
        Self {
            sky_vals: vec![0u8; PAD_VOL],
            sky_opaque: vec![false; PAD_VOL],
            sky_queue: VecDeque::with_capacity(2048),
            opaque_x: vec![0u32; CHUNK_SIZE * CHUNK_SIZE],
            mask: vec![None; CHUNK_SIZE * CHUNK_SIZE],
            subvoxel_positions: Vec::with_capacity(64),
            water_positions: Vec::with_capacity(128),
        }
    }
}

thread_local! {
    static SCRATCH: RefCell<MesherScratch> = RefCell::new(MesherScratch::new());
}

impl<'a> LocalSkyField<'a> {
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

    fn compute_into<S: BlockSampler>(
        vals: &'a mut [u8],
        opaque: &mut [bool],
        queue: &mut VecDeque<(usize, usize, usize)>,
        origin: IVec3,
        nb: &ChunkNeighborhood<'_, S>,
    ) -> Self {
        vals.fill(0);
        opaque.fill(false);
        queue.clear();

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

        // Step 2: Silky directional 3D BFS sky-light diffusion into overhangs, arches, and cave mouths:
        // - Near open-air light (above-ground y >= 16, cur >= 11, horizontal/downward): smooth -1/block falloff
        //   so light spilling under the pavilion roof, stone bridge arch, and pillars looks natural & silky!
        // - Deeper interiors (cur <= 10), upward ceiling bounces (dy > 0), and underground caves (y < 16):
        //   crisp -2/block attenuation so enclosed sanctuaries & deep caves stay richly moody & dark!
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
            if cur <= 1 {
                continue;
            }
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
                if opaque[ni] {
                    continue;
                }
                let n_wy = origin.y + ny as i32 - 1;
                let step_cost = if n_wy >= FLAT_TERRAIN_SURFACE_Y && cur >= 11 && dy <= 0 {
                    1u8
                } else {
                    2u8
                };
                let next_val = cur.saturating_sub(step_cost);
                if next_val > 0 && vals[ni] < next_val {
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

    SCRATCH.with(|cell| {
        let mut scratch_guard = cell.borrow_mut();
        let scratch = &mut *scratch_guard;

        let sky_field = LocalSkyField::compute_into(
            &mut scratch.sky_vals,
            &mut scratch.sky_opaque,
            &mut scratch.sky_queue,
            origin,
            &nb,
        );

        if !chunk.storage.is_empty() {
            let opaque_x = &mut scratch.opaque_x;
            let mask = &mut scratch.mask;
            let subvoxel_positions = &mut scratch.subvoxel_positions;
            let water_positions = &mut scratch.water_positions;
            subvoxel_positions.clear();
            water_positions.clear();

            for y in 0..CHUNK_SIZE {
                let row_base = y * CHUNK_SIZE;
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
                    opaque_x[row_base + z] = row_mask;
                }
            }

            // Step 2: Binary-culled 2D Greedy Meshing across all 6 faces with Smooth 4-Corner AO + 4-Corner Skylight!
            mask.fill(None);

            for face in 0..6usize {
                for slice in 0..CHUNK_SIZE {
                    let mut any_face = false;

                    for v in 0..CHUNK_SIZE {
                        for u in 0..CHUNK_SIZE {
                            let (x, y, z) = slice_to_xyz(face, slice, u, v);
                            if (opaque_x[y * CHUNK_SIZE + z] & (1u32 << x)) == 0 {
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
                            let n_dir = FACE_NORMALS[face];
                            let water_submerged = nb.get_fluid_mass(n_wp) > 0;
                            let water_bank = water_submerged
                                || (n_dir.y == 0 && nb.get_fluid_mass(n_wp - IVec3::Y) > 0);
                            mask[u + v * CHUNK_SIZE] = Some(FaceKey {
                                tile: b.tile_for_face(face),
                                ao,
                                sky,
                                rough_u8: (def.roughness.clamp(0.0, 1.0) * 255.0) as u8,
                                emissive: def.light_radius > 0.0,
                                water_submerged,
                                water_bank,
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
                            while u + w < CHUNK_SIZE && mask[(u + w) + v * CHUNK_SIZE] == Some(key)
                            {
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
                    debug_assert!(mask.iter().all(|m| m.is_none()));
                }
            }

            // Step 3: Mesh sculpted architectural composite blocks & branch clusters (0.25m-0.5m craft, culled & zero Z-fighting!)
            for &(bx, by, bz, block_id) in subvoxel_positions.iter() {
                let wp = origin + IVec3::new(bx as i32, by as i32, bz as i32);
                let Some(grid) = SubVoxelGrid::for_block(block_id, wp) else {
                    continue;
                };
                let sky = sky_field.get_local(bx as i32, by as i32, bz as i32);
                let mut face_sky = [sky; 6];
                for (f_idx, n) in FACE_NORMALS.iter().enumerate() {
                    let s_nb = sky_field.get_local(bx as i32 + n.x, by as i32 + n.y, bz as i32 + n.z);
                    face_sky[f_idx] = s_nb;
                }
                let roughness = block_id.def().roughness;
                mesh_subvoxel_block(
                    &mut mesh,
                    wp,
                    Vec3::new(bx as f32, by as f32, bz as f32),
                    &grid,
                    &nb,
                    roughness,
                    sky,
                    face_sky,
                );
            }

            // Step 4: Smoothed 4-corner free-surface cellular water meshing + seamless trapezoidal side walls
            let emit_water_quad = |mesh: &mut ChunkMesh,
                                   corners: [[f32; 3]; 4],
                                   vel_xz: [f32; 2],
                                   normal_idx: u8,
                                   flow_speed: f32,
                                   sky: u8,
                                   mass: u8| {
                let base = mesh.water_vertices.len() as u32;
                for corner in corners {
                    mesh.water_vertices.push(VoxelVertex::water(
                        corner, vel_xz, normal_idx, flow_speed, sky, mass,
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
            };

            for &(wx, wy, wz) in water_positions.iter() {
                let wp = origin + IVec3::new(wx as i32, wy as i32, wz as i32);
                let mass = chunk.fluid_mass(wx, wy, wz);
                if mass == 0 {
                    continue;
                }

                let above_block = nb.get_block(wp + IVec3::Y);
                let above_mass = nb.get_fluid_mass(wp + IVec3::Y);
                let above_has_water = above_mass > 0;
                let above_opaque = above_block.is_opaque_full_cube();

                let c = compute_water_corners(&nb, wp);
                let vel = sampler.get_fluid_velocity(wp);
                let vel_xz = [vel.x, vel.z];
                let base_speed = vel.length();

                let x0 = wx as f32;
                let x1 = x0 + 1.0;
                let y0 = wy as f32;
                let z0 = wz as f32;
                let z1 = z0 + 1.0;

                // Top +Y smoothed 4-corner free surface (normal_idx = 2) with C0-continuous per-vertex slopes
                if !above_has_water && !above_opaque {
                    let sky = sky_field.get_local(wx as i32, wy as i32 + 1, wz as i32);
                    // Detect waterfall splash turbulence when an adjacent upper column plunges beside us
                    let corner_lift = c[0] >= 0.99 || c[1] >= 0.99 || c[2] >= 0.99 || c[3] >= 0.99;
                    let top_speed = if corner_lift && base_speed > 0.05 {
                        base_speed.max(1.25)
                    } else {
                        base_speed
                    };
                    let top_corners = [
                        ([x0, y0 + c[0], z0], wp.x, wp.z, c[0]),
                        ([x1, y0 + c[1], z0], wp.x + 1, wp.z, c[1]),
                        ([x1, y0 + c[2], z1], wp.x + 1, wp.z + 1, c[2]),
                        ([x0, y0 + c[3], z1], wp.x, wp.z + 1, c[3]),
                    ];
                    let base = mesh.water_vertices.len() as u32;
                    for (corner_pos, gx, gz, ch) in top_corners {
                        let slope = compute_water_corner_slope(
                            &nb,
                            gx,
                            wp.y,
                            gz,
                            wp.y as f32 + ch,
                        );
                        mesh.water_vertices.push(VoxelVertex::water_top(
                            corner_pos, vel_xz, slope, top_speed, sky, mass,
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

                // Bottom -Y face (normal_idx = 3) when exposed below
                let below_block = nb.get_block(wp - IVec3::Y);
                let below_mass = nb.get_fluid_mass(wp - IVec3::Y);
                if below_mass == 0 && !below_block.is_opaque_full_cube() {
                    let sky = sky_field.get_local(wx as i32, wy as i32 - 1, wz as i32);
                    emit_water_quad(
                        &mut mesh,
                        [
                            [x0, y0, z0],
                            [x1, y0, z0],
                            [x1, y0, z1],
                            [x0, y0, z1],
                        ],
                        vel_xz,
                        3,
                        base_speed,
                        sky,
                        mass,
                    );
                }

                // Trapezoidal vertical side walls (+X: 0, -X: 1, +Z: 4, -Z: 5)
                // Emitted against non-opaque non-water neighbors OR lower neighboring water to seal steps/cascades
                let side_specs: [(IVec3, u8, f32, f32, usize, usize, [f32; 2], [f32; 2]); 4] = [
                    // +X: edge (1,0)->(1,1) = c[1], c[2]; neighbor's -X edge = nb_c[0], nb_c[3]
                    (IVec3::X, 0, c[1], c[2], 0, 3, [x1, z0], [x1, z1]),
                    // -X: edge (0,0)->(0,1) = c[0], c[3]; neighbor's +X edge = nb_c[1], nb_c[2]
                    (IVec3::NEG_X, 1, c[0], c[3], 1, 2, [x0, z0], [x0, z1]),
                    // +Z: edge (0,1)->(1,1) = c[3], c[2]; neighbor's -Z edge = nb_c[0], nb_c[1]
                    (IVec3::Z, 4, c[3], c[2], 0, 1, [x0, z1], [x1, z1]),
                    // -Z: edge (0,0)->(1,0) = c[0], c[1]; neighbor's +Z edge = nb_c[3], nb_c[2]
                    (IVec3::NEG_Z, 5, c[0], c[1], 3, 2, [x0, z0], [x1, z0]),
                ];

                for (dir, n_idx, h_a, h_b, nb_ia, nb_ib, pa, pb) in side_specs {
                    let np = wp + dir;
                    let nb_block = nb.get_block(np);
                    if nb_block.is_opaque_full_cube() {
                        continue;
                    }
                    let nb_mass = nb.get_fluid_mass(np);
                    let (bot_a, bot_b, emit) = if nb_mass == 0 {
                        (0.0f32, 0.0f32, true)
                    } else {
                        let nb_c = compute_water_corners(&nb, np);
                        let nb_ha = nb_c[nb_ia];
                        let nb_hb = nb_c[nb_ib];
                        if h_a > nb_ha + 0.015 || h_b > nb_hb + 0.015 {
                            (nb_ha.min(h_a), nb_hb.min(h_b), true)
                        } else {
                            (0.0, 0.0, false)
                        }
                    };

                    if emit {
                        let sky = sky_field.get_local(
                            wx as i32 + dir.x,
                            wy as i32 + dir.y,
                            wz as i32 + dir.z,
                        );
                        // Plunging waterfall side curtains carry crisp foam turbulence
                        let side_speed = if above_has_water && (vel.y < -0.10 || nb_mass == 0) {
                            base_speed.max(1.45)
                        } else {
                            base_speed
                        };
                        emit_water_quad(
                            &mut mesh,
                            [
                                [pa[0], y0 + bot_a, pa[1]],
                                [pb[0], y0 + bot_b, pb[1]],
                                [pb[0], y0 + h_b, pb[1]],
                                [pa[0], y0 + h_a, pa[1]],
                            ],
                            vel_xz,
                            n_idx,
                            side_speed,
                            sky,
                            mass,
                        );
                    }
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
    });

    mesh
}

/// Computes smoothed 4-corner water surface heights `[h00, h10, h11, h01]` in `[0.08..=1.0]`
/// for a water cell at `wp`:
/// - Submerged cells (`wp + Y` has water) return `[1.0; 4]` so columns seal seamlessly.
/// - Free-surface cells average `fluid_level_height` across occupied cells touching each corner.
/// - Corner lift to `1.0` activates ONLY when a solid step at `q` supports upper water (`q + Y`)
///   and `my_mass >= 16` (preventing pyramid spikes or floating fins at free-falling waterfall bases!).
/// - Gentle `-0.04` waterfall lip applies ONLY when `wp` itself rests on a solid block underneath.
fn compute_water_corners<S: BlockSampler>(nb: &ChunkNeighborhood<'_, S>, wp: IVec3) -> [f32; 4] {
    if nb.get_fluid_mass(wp + IVec3::Y) > 0 {
        return [1.0; 4];
    }

    const CORNER_CELLS: [([i32; 2], [i32; 2]); 4] = [
        ([-1, 0], [-1, 0]), // (0, 0)
        ([0, 1], [-1, 0]),  // (1, 0)
        ([0, 1], [0, 1]),   // (1, 1)
        ([-1, 0], [0, 1]),  // (0, 1)
    ];

    let my_mass = nb.get_fluid_mass(wp);
    let solid_below_me = nb.get_block(wp - IVec3::Y).is_opaque_full_cube();
    let mut heights = [FLUID_MIN_SURFACE_HEIGHT; 4];

    for (ci, &(dxs, dzs)) in CORNER_CELLS.iter().enumerate() {
        let mut sum = 0.0f32;
        let mut count = 0u32;
        let mut touches_upper_water = false;
        let mut has_waterfall_lip = false;

        for &dx in &dxs {
            for &dz in &dzs {
                let q = wp + IVec3::new(dx, 0, dz);
                if nb.get_block(q).is_opaque_full_cube()
                    && nb.get_fluid_mass(q + IVec3::Y) > 0
                    && effective_spread_level(my_mass) >= 2
                {
                    touches_upper_water = true;
                    break;
                }
                let qm = nb.get_fluid_mass(q);
                if qm > 0 {
                    sum += fluid_level_height(qm, false);
                    count += 1;
                } else if solid_below_me && !nb.get_block(q).is_opaque_full_cube() {
                    let q_below = q - IVec3::Y;
                    if nb.get_fluid_mass(q_below) == 0
                        && !nb.get_block(q_below).is_opaque_full_cube()
                    {
                        has_waterfall_lip = true;
                    }
                }
            }
            if touches_upper_water {
                break;
            }
        }

        if touches_upper_water {
            heights[ci] = 1.0;
        } else if count > 0 {
            let mut h = sum / count as f32;
            if has_waterfall_lip {
                h = (h - 0.04).max(FLUID_MIN_SURFACE_HEIGHT);
            }
            heights[ci] = h;
        }
    }
    heights
}

/// Samples the continuous water surface world-Y for a quadrant column `(x, z)` around layer `wy`,
/// ignoring isolated free-falling columns (`m_above2 > 0`) so slope normals stay smooth & artifact-free.
fn sample_corner_quad_col_y<S: BlockSampler>(
    nb: &ChunkNeighborhood<'_, S>,
    x: i32,
    wy: i32,
    z: i32,
    fallback_y: f32,
) -> f32 {
    let p_cur = IVec3::new(x, wy, z);
    let m_cur = nb.get_fluid_mass(p_cur);
    let p_above = IVec3::new(x, wy + 1, z);
    let m_above = nb.get_fluid_mass(p_above);
    let m_above2 = nb.get_fluid_mass(IVec3::new(x, wy + 2, z));

    if nb.get_block(p_cur).is_opaque_full_cube() && m_above > 0 && m_above2 == 0 {
        return (wy + 1) as f32 + fluid_level_height(m_above, false);
    }
    if m_cur > 0 {
        if m_above > 0 && m_above2 == 0 {
            return (wy + 1) as f32 + fluid_level_height(m_above, false);
        }
        return wy as f32 + fluid_level_height(m_cur, false);
    }
    if !nb.get_block(p_cur).is_opaque_full_cube() {
        let m_below = nb.get_fluid_mass(IVec3::new(x, wy - 1, z));
        if m_below > 0 {
            return (wy - 1) as f32 + fluid_level_height(m_below, false);
        }
    }
    fallback_y
}

/// Computes C0-continuous per-vertex water surface slope `(dh_dx, dh_dz)` in `[-1.0..=1.0]`
/// at shared world corner `(gx, gz)` on layer `wy` using central differences across the 4
/// touching quadrant columns.
fn compute_water_corner_slope<S: BlockSampler>(
    nb: &ChunkNeighborhood<'_, S>,
    gx: i32,
    wy: i32,
    gz: i32,
    fallback_y: f32,
) -> [f32; 2] {
    let h00 = sample_corner_quad_col_y(nb, gx - 1, wy, gz - 1, fallback_y);
    let h10 = sample_corner_quad_col_y(nb, gx, wy, gz - 1, fallback_y);
    let h01 = sample_corner_quad_col_y(nb, gx - 1, wy, gz, fallback_y);
    let h11 = sample_corner_quad_col_y(nb, gx, wy, gz, fallback_y);

    let dh_dx = (0.5 * (h10 + h11) - 0.5 * (h00 + h01)).clamp(-1.0, 1.0);
    let dh_dz = (0.5 * (h01 + h11) - 0.5 * (h00 + h10)).clamp(-1.0, 1.0);
    [dh_dx, dh_dz]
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
    sky_field: &LocalSkyField<'_>,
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
                    let face_front = world_block_pos + n;
                    let water_submerged = sampler.get_fluid_mass(face_front) > 0;
                    let water_bank = water_submerged
                        || (n.y == 0 && sampler.get_fluid_mass(face_front - IVec3::Y) > 0);
                    for i in 0..4 {
                        mesh.vertices.push(VoxelVertex::with_all_water_adj(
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
                            water_submerged,
                            water_bank,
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
    sky_field: &LocalSkyField<'_>,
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
        mesh.vertices.push(VoxelVertex::with_all_water_adj(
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
            key.water_submerged,
            key.water_bank,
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
#[allow(clippy::too_many_arguments)]
fn mesh_subvoxel_block<S: BlockSampler>(
    mesh: &mut ChunkMesh,
    world_pos: IVec3,
    base: Vec3,
    grid: &SubVoxelGrid,
    nb: &ChunkNeighborhood<'_, S>,
    fallback_roughness: f32,
    sky: u8,
    face_sky: [u8; 6],
) {
    // Cache adjacent 6 blocks' opaque status, neighbor SubVoxelGrid, and real water adjacency (L3)
    let mut adj_opaque = [false; 6];
    let mut adj_grids: [Option<SubVoxelGrid>; 6] = [None; 6];
    let mut adj_water_sub = [false; 6];
    let mut adj_water_bank = [false; 6];
    for face_idx in 0..6usize {
        let n = FACE_NORMALS[face_idx];
        let n_wp = world_pos + n;
        let nb_block = nb.get_block(n_wp);
        if nb_block.is_opaque_full_cube() {
            adj_opaque[face_idx] = true;
        } else if nb_block.is_subvoxel() {
            adj_grids[face_idx] = SubVoxelGrid::for_block(nb_block, n_wp);
        }
        let sub = nb.get_fluid_mass(n_wp) > 0;
        adj_water_sub[face_idx] = sub;
        adj_water_bank[face_idx] = sub || (n.y == 0 && nb.get_fluid_mass(n_wp - IVec3::Y) > 0);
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

                    let r_i = SUBVOXEL_RES as i32;
                    let on_outer_boundary = lx + n.x < 0
                        || lx + n.x >= r_i
                        || ly + n.y < 0
                        || ly + n.y >= r_i
                        || lz + n.z < 0
                        || lz + n.z >= r_i;
                    let vert_sky = if on_outer_boundary {
                        face_sky[face_idx]
                    } else {
                        sky.max(face_sky[face_idx].saturating_sub(1))
                    };
                    let base_idx = mesh.vertices.len() as u32;
                    for i in 0..4 {
                        mesh.vertices.push(VoxelVertex::with_all_water_adj(
                            corners[i],
                            uvs[i],
                            face_idx as u8,
                            tile,
                            ao[i],
                            roughness,
                            emissive,
                            is_leaf,
                            false,
                            vert_sky,
                            adj_water_sub[face_idx],
                            adj_water_bank[face_idx],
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::VoxelWorld;

    #[test]
    fn thread_local_scratch_produces_deterministic_zero_leak_meshes() {
        let mut world = VoxelWorld::new();
        // Chunk A: rich mix of solid blocks, water, and sculpted architectural composites
        for x in 0..8 {
            for z in 0..8 {
                world.set_block(IVec3::new(x, 15, z), BlockId::GRASS, false);
                if (2..6).contains(&x) && (2..6).contains(&z) {
                    world.set_block(IVec3::new(x, 15, z), BlockId::WATER, false);
                    world.set_block(IVec3::new(x, 14, z), BlockId::STONE, false);
                }
            }
        }
        world.set_block(IVec3::new(1, 16, 1), BlockId::CARVED_PILLAR, false);
        world.set_block(IVec3::new(6, 16, 6), BlockId::LANTERN_POST, false);
        world.set_block(IVec3::new(3, 16, 1), BlockId::STONE_SLAB, false);

        // Chunk B: a completely different distant chunk to dirty all thread-local scratch buffers
        for x in 32..40 {
            for z in 32..40 {
                world.set_block(IVec3::new(x, 10, z), BlockId::STONE, false);
                world.set_block(IVec3::new(x, 11, z), BlockId::WATER, false);
            }
        }
        world.set_block(IVec3::new(35, 12, 35), BlockId::TIMBER_BEAM, false);

        let chunk_a = world.get_chunk(IVec3::ZERO).expect("chunk A").clone();
        let chunk_b = world
            .get_chunk(IVec3::new(1, 0, 1))
            .expect("chunk B")
            .clone();

        let mesh_a1 = mesh_chunk(&chunk_a, &world);
        let mesh_b = mesh_chunk(&chunk_b, &world);
        let mesh_a2 = mesh_chunk(&chunk_a, &world);

        assert!(!mesh_a1.vertices.is_empty());
        assert!(!mesh_a1.water_vertices.is_empty());
        assert!(!mesh_a1.emitters.is_empty());
        assert!(!mesh_b.vertices.is_empty());

        // Re-meshing Chunk A after Chunk B reused the exact same thread-local scratch must be bit-identical
        assert_eq!(mesh_a1.vertices.len(), mesh_a2.vertices.len());
        assert_eq!(mesh_a1.indices, mesh_a2.indices);
        assert_eq!(mesh_a1.water_indices, mesh_a2.water_indices);
        assert_eq!(mesh_a1.emitters.len(), mesh_a2.emitters.len());
        for (v1, v2) in mesh_a1.vertices.iter().zip(mesh_a2.vertices.iter()) {
            assert_eq!(v1.pos, v2.pos);
            assert_eq!(v1.uv, v2.uv);
            assert_eq!(v1.packed_meta, v2.packed_meta);
        }
        for (w1, w2) in mesh_a1
            .water_vertices
            .iter()
            .zip(mesh_a2.water_vertices.iter())
        {
            assert_eq!(w1.pos, w2.pos);
            assert_eq!(w1.uv, w2.uv);
            assert_eq!(w1.packed_meta, w2.packed_meta);
        }
    }

    #[test]
    fn water_mesher_emits_volumetric_side_and_bottom_faces_with_proper_culling() {
        // Case 1: Floating isolated water block emits all 6 faces (24 verts, 72 double-sided indices)
        // with waterfall lip (-0.04 -> 0.84), exact WATER tile, sky=15, and depth_u4=15!
        let mut world = VoxelWorld::new();
        world.set_block(IVec3::new(4, 20, 4), BlockId::WATER, false);
        let chunk = world.get_chunk(IVec3::ZERO).expect("chunk").clone();
        let mesh = mesh_chunk(&chunk, &world);

        assert_eq!(mesh.water_vertices.len(), 24);
        assert_eq!(mesh.water_indices.len(), 72);

        let mut seen_normals = [0usize; 6];
        for v in &mesh.water_vertices {
            let n_idx = (v.packed_meta & 0x7) as usize;
            let sky = ((v.packed_meta >> 24) & 0xF) as u8;
            let depth_u4 = ((v.packed_meta >> 28) & 0xF) as u8;
            if n_idx == 2 {
                // Top +Y face packs smooth slope (sx_q, sz_q) in bits 3..11 (exact 7 == 0.0 for flat)
                let sx_q = (v.packed_meta >> 3) & 0xF;
                let sz_q = (v.packed_meta >> 7) & 0xF;
                assert_eq!((sx_q, sz_q), (7, 7), "Flat isolated water top must pack zero slope (7, 7)");
            } else {
                let tile = ((v.packed_meta >> 3) & 0xFF) as u8;
                assert_eq!(tile, crate::block::tiles::WATER);
            }
            assert_eq!(sky, 15, "Open-sky isolated water block must have sky=15");
            assert_eq!(depth_u4, 15, "Full mass=64 water cell must pack depth_u4=15");
            seen_normals[n_idx] += 1;
            assert!(
                v.pos[1] >= 20.0 - 1e-4 && v.pos[1] <= 20.88 + 1e-4,
                "Exposed water block Y should span [20.0, 20.88], got {}",
                v.pos[1]
            );
        }
        assert_eq!(seen_normals, [4, 4, 4, 4, 4, 4]);

        // Case 2: 2-high water column on solid stone floor + stone wall on +X of lower cell + calm stone rim
        let mut world2 = VoxelWorld::new();
        for z in 7..=9 {
            for x in 7..=9 {
                world2.set_block(IVec3::new(x, 19, z), BlockId::STONE, false);
            }
        }
        world2.set_block(IVec3::new(9, 20, 8), BlockId::STONE, false);
        world2.set_fluid_mass(IVec3::new(8, 20, 8), 66, false);
        world2.set_fluid_mass(IVec3::new(8, 21, 8), 64, false);
        let chunk2 = world2.get_chunk(IVec3::ZERO).expect("chunk2").clone();
        let mesh2 = mesh_chunk(&chunk2, &world2);

        // Lower water cell: -X, +Z, -Z (3 faces, reaching full y=21.0; +Y water, -Y stone, +X stone culled)
        // Upper water cell: +Y, +X, -X, +Z, -Z (5 faces, reaching y=21.84 over air lip; -Y water culled)
        assert_eq!(mesh2.water_vertices.len(), 8 * 4);
        assert_eq!(mesh2.water_indices.len(), 8 * 12);

        // Verify lower side walls seal flush to y = 21.0 where water sits above
        let lower_side_max_y = mesh2
            .water_vertices
            .iter()
            .filter(|v| v.pos[1] <= 21.01)
            .map(|v| v.pos[1])
            .fold(0.0f32, f32::max);
        assert!(
            (lower_side_max_y - 21.0).abs() < 1e-4,
            "Submerged water side walls must reach y_top = wy + 1.0 (got {lower_side_max_y})"
        );

        // Case 3: Calm recessed pond cell surrounded by stone walls stays perfectly level at +0.88,
        // while an adjacent partial cell (mass=16) creates a smooth sloped surface & lower depth_u4!
        let mut world3 = VoxelWorld::new();
        for z in 1..=5 {
            for x in 1..=6 {
                world3.set_block(IVec3::new(x, 15, z), BlockId::STONE, false);
                if x == 1 || x == 6 || z == 1 || z == 5 {
                    world3.set_block(IVec3::new(x, 16, z), BlockId::STONE, false);
                }
            }
        }
        world3.set_fluid_mass(IVec3::new(2, 16, 3), crate::fluid::WATER_SOURCE, false);
        world3.set_fluid_mass(IVec3::new(3, 16, 3), 2, false);
        let chunk3 = world3.get_chunk(IVec3::ZERO).expect("chunk3").clone();
        let mesh3 = mesh_chunk(&chunk3, &world3);

        let top_verts: Vec<&VoxelVertex> = mesh3
            .water_vertices
            .iter()
            .filter(|v| (v.packed_meta & 0x7) == 2)
            .collect();
        assert_eq!(top_verts.len(), 8);
        let mut depths: Vec<u8> = top_verts
            .iter()
            .map(|v| ((v.packed_meta >> 28) & 0xF) as u8)
            .collect();
        depths.sort_unstable();
        depths.dedup();
        assert!(
            depths.len() == 2 && depths[0] < depths[1] && depths[1] == 15,
            "Flowing (2) and source (8) water cells must pack distinct depth_u4 values (got {depths:?})"
        );
        // Back edge of full cell (x=2) touches only itself & stone wall -> exact 16.88;
        // shared edge (x=3) averages 0.88 and 0.295 -> ~16.5875!
        let max_y_back = top_verts
            .iter()
            .filter(|v| (v.pos[0] - 2.0).abs() < 1e-4)
            .map(|v| v.pos[1])
            .fold(0.0f32, f32::max);
        let shared_y = top_verts
            .iter()
            .find(|v| (v.pos[0] - 3.0).abs() < 1e-4)
            .expect("shared edge vert")
            .pos[1];
        assert!((max_y_back - 16.88).abs() < 1e-4, "Expected 16.88, got {max_y_back}");
        assert!(
            shared_y > 16.50 && shared_y < 16.70,
            "Shared edge between source (8) and flowing (2) should smoothly average around 16.59 (got {shared_y})"
        );
        // Verify C0-continuous slope packing on the shared edge (both cells emit identical negative dh_dx < 7)
        let shared_slopes: Vec<(u32, u32)> = top_verts
            .iter()
            .filter(|v| (v.pos[0] - 3.0).abs() < 1e-4 && (v.pos[2] - 3.0).abs() < 1e-4)
            .map(|v| ((v.packed_meta >> 3) & 0xF, (v.packed_meta >> 7) & 0xF))
            .collect();
        assert_eq!(shared_slopes.len(), 2);
        assert_eq!(
            shared_slopes[0], shared_slopes[1],
            "Adjacent water quads must share identical per-vertex slopes (zero diagonal crease!)"
        );
        assert!(
            shared_slopes[0].0 < 7,
            "Downward +X slope (source -> flowing 2) must encode sx_q < 7, got {:?}",
            shared_slopes[0]
        );

        // Case 4: Waterfall column plunging into open pond MUST NOT lift surrounding pond corners to 1.0!
        let mut world4 = VoxelWorld::new();
        for z in 1..=5 {
            for x in 1..=5 {
                world4.set_block(IVec3::new(x, 14, z), BlockId::STONE, false);
                if x == 1 || x == 5 || z == 1 || z == 5 {
                    world4.set_block(IVec3::new(x, 15, z), BlockId::STONE, false);
                } else {
                    world4.set_fluid_mass(IVec3::new(x, 15, z), crate::fluid::WATER_SOURCE, false);
                }
            }
        }
        // Free-falling waterfall column hitting center (3, 15, 3) from y=16..=18
        world4.set_fluid_mass(IVec3::new(3, 16, 3), crate::fluid::WATER_SOURCE | crate::fluid::WATER_FALLING_BIT, false);
        world4.set_fluid_mass(IVec3::new(3, 17, 3), crate::fluid::WATER_SOURCE | crate::fluid::WATER_FALLING_BIT, false);
        world4.set_fluid_mass(IVec3::new(3, 18, 3), crate::fluid::WATER_SOURCE, false);
        let chunk4 = world4.get_chunk(IVec3::ZERO).expect("chunk4").clone();
        let mesh4 = mesh_chunk(&chunk4, &world4);

        let pond_top_max_y = mesh4
            .water_vertices
            .iter()
            .filter(|v| (v.packed_meta & 0x7) == 2 && v.pos[1] < 16.5)
            .map(|v| v.pos[1])
            .fold(0.0f32, f32::max);
        assert!(
            (pond_top_max_y - 15.88).abs() < 1e-4,
            "Pond cells adjacent to a free-falling waterfall must stay flat at 15.88 (no pyramid spike! got {pond_top_max_y})"
        );
    }

    #[test]
    fn l2_subvoxel_per_face_skylight_and_l3_dry_trench_water_bits() {
        let mut world = VoxelWorld::new();
        for z in 0..10 {
            for x in 0..10 {
                world.set_block(IVec3::new(x, 12, z), BlockId::STONE, false);
            }
        }
        // Carve a dry trench at y = 13..=15 (< 16.0): ZERO water anywhere!
        // Place a dry CARVED_PILLAR at (5, 13, 5) with a STONE wall directly East (6, 13, 5) and open sky above (5, 14..32, 5)
        world.set_block(IVec3::new(5, 13, 5), BlockId::CARVED_PILLAR, false);
        world.set_block(IVec3::new(6, 13, 5), BlockId::STONE, false);
        // Put a pond block only at (2, 14, 2) with STONE floor (2, 13, 2)
        world.set_block(IVec3::new(2, 13, 2), BlockId::STONE, false);
        world.set_fluid_mass(IVec3::new(2, 14, 2), crate::fluid::WATER_SOURCE, false);

        let chunk = world.get_chunk(IVec3::ZERO).expect("chunk").clone();
        let mesh = mesh_chunk(&chunk, &world);

        // L3: Every vertex on dry stone floor around (5, 12, 5) MUST have water_submerged=0 & water_bank=0 even though y < 16!
        let dry_trench_vert = mesh
            .vertices
            .iter()
            .find(|v| (v.pos[0] - 5.0).abs() < 0.1 && (v.pos[1] - 13.0).abs() < 0.05 && (v.pos[2] - 5.0).abs() < 0.1)
            .expect("dry trench floor vertex");
        assert_eq!((dry_trench_vert.packed_meta >> 28) & 0x3, 0, "L3: Dry trench <y16 must NEVER get submerged/wet bank flags");

        // Meanwhile (2, 13, 2) +Y top face directly beneath WATER_SOURCE MUST carry water_submerged=1!
        let underwater_floor = mesh
            .vertices
            .iter()
            .find(|v| (v.packed_meta & 0x7) == 2 && (v.pos[0] - 2.0).abs() < 0.1 && (v.pos[1] - 14.0).abs() < 0.05 && (v.pos[2] - 2.0).abs() < 0.1)
            .expect("wet pond floor vertex");
        assert_ne!((underwater_floor.packed_meta >> 28) & 0x1, 0, "L3: Real pond bed must carry water_submerged bit 28");

        // L2: Subvoxel pillar outer faces under open sky vs dark ceiling carry neighbor face skylight
        let mut enclosed = VoxelWorld::new();
        for z in 4..=6 {
            for x in 4..=6 {
                enclosed.set_block(IVec3::new(x, 15, z), BlockId::STONE, false);
                enclosed.set_block(IVec3::new(x, 17, z), BlockId::STONE, false);
            }
        }
        enclosed.set_block(IVec3::new(4, 16, 5), BlockId::STONE, false);
        enclosed.set_block(IVec3::new(5, 16, 4), BlockId::STONE, false);
        enclosed.set_block(IVec3::new(5, 16, 6), BlockId::STONE, false);
        enclosed.set_block(IVec3::new(5, 16, 5), BlockId::CARVED_PILLAR, false);
        // East +X side (6, 16, 5) opens directly to skylight, while West -X is dark stone!
        let enc_chunk = enclosed.get_chunk(IVec3::ZERO).expect("enc chunk").clone();
        let enc_mesh = mesh_chunk(&enc_chunk, &enclosed);
        let east_sky = enc_mesh
            .vertices
            .iter()
            .filter(|v| (v.packed_meta & 0x7) == 0 && (v.pos[0] - 6.0).abs() < 0.1)
            .map(|v| (v.packed_meta >> 24) & 0xF)
            .max()
            .unwrap();
        assert!(east_sky >= 14, "L2: Exterior +X boundary face of enclosed pillar must read sunlit neighbor face_sky (got {east_sky})");
    }
}
