use crate::block::{BlockId, SubVoxelGrid, SUBVOXEL_CELL_SIZE, SUBVOXEL_RES};
use crate::chunk::{Chunk, CHUNK_SIZE};
use bytemuck::{Pod, Zeroable};
use glam::{IVec3, Vec3};
use std::collections::VecDeque;

/// Compact 24-byte vertex format shared by greedy-meshed blocks, sub-voxels, sculpted trees, flora, and water.
///
/// `packed_meta` bit layout:
/// - bits  0..3  : face normal index (0:+X, 1:-X, 2:+Y, 3:-Y, 4:+Z, 5:-Z)
/// - bits  3..11 : PBR Texture2DArray layer index (0..255)
/// - bits 11..13 : per-vertex ambient occlusion level (0..3, where 3 = fully lit)
/// - bits 13..21 : quantized PBR roughness fallback (0..255 -> 0.0..1.0)
/// - bit  21     : emissive flag (1 = Amber Lantern)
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
        Self::with_all(pos, uv, normal_idx, tile, ao, roughness, emissive, foliage, false, 15)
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
        Self::with_all(pos, uv, normal_idx, tile, ao, roughness, emissive, foliage, cutout_flora, 15)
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

/// CPU-built mesh for a single 32^3 chunk (opaque blocks + sub-voxels + translucent water surface).
#[derive(Debug, Clone, Default)]
pub struct ChunkMesh {
    pub chunk_coord: IVec3,
    pub vertices: Vec<VoxelVertex>,
    pub indices: Vec<u32>,
    pub water_vertices: Vec<VoxelVertex>,
    pub water_indices: Vec<u32>,
    pub emitters: Vec<EmitterLight>,
}

/// Read-only sampler resolving blocks & extra non-1x1x1 colliders across chunk boundaries.
pub trait BlockSampler: Sync {
    fn get_block(&self, world_pos: IVec3) -> BlockId;
    fn extra_colliders(&self) -> &[(Vec3, Vec3)] {
        &[]
    }
    /// Sub-meter (0.25m) tree micro-voxel AABBs inside a 1x1x1m world block cell `(min, max, tile, is_foliage)`.
    fn tree_cell_boxes(&self, _block_pos: IVec3, _out: &mut Vec<(Vec3, Vec3, u8, bool)>) {}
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

/// Padded 34x34x34 local 3D skylight field (`0..=15`) computed via downward ray + BFS flood-fill.
/// Gives genuine dark caves/interiors where Amber Lanterns shine warmly against cool blue sky doorways!
struct LocalSkyField {
    vals: Vec<u8>, // 34*34*34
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

    fn compute<S: BlockSampler>(origin: IVec3, sampler: &S) -> Self {
        let mut vals = vec![0u8; PAD_DIM * PAD_DIM * PAD_DIM];
        let mut opaque = vec![false; PAD_DIM * PAD_DIM * PAD_DIM];
        let mut queue: VecDeque<(usize, usize, usize)> = VecDeque::with_capacity(2048);

        // Step 1: Direct sky column check from above the padded volume downward
        for pz in 0..PAD_DIM {
            for px in 0..PAD_DIM {
                let wx = origin.x + px as i32 - 1;
                let wz = origin.z + pz as i32 - 1;

                // Check overhead blocks for roofs/overhangs (and ensure deep underground y < 0 stays dark
                // whenever flat surface cap at y=15 is solid above!)
                let mut sunlit = true;
                if origin.y < 0 && sampler.get_block(IVec3::new(wx, 15, wz)).is_opaque_full_cube() {
                    sunlit = false;
                }
                if sunlit {
                    for check_y in
                        (origin.y + CHUNK_SIZE as i32 + 1)..=(origin.y + CHUNK_SIZE as i32 + 24)
                    {
                        if sampler.get_block(IVec3::new(wx, check_y, wz)).is_opaque_full_cube() {
                            sunlit = false;
                            break;
                        }
                    }
                }

                for py in (0..PAD_DIM).rev() {
                    let wy = origin.y + py as i32 - 1;
                    let b = sampler.get_block(IVec3::new(wx, wy, wz));
                    let i = Self::idx(px, py, pz);
                    if b.is_opaque_full_cube() {
                        opaque[i] = true;
                        sunlit = false;
                    } else if sunlit {
                        vals[i] = 15;
                        // Only enqueue cells adjacent to dark/shaded zones later; enqueueing boundary cells below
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
                    let has_dark_neighbor =
                        (px > 0 && !opaque[Self::idx(px - 1, py, pz)] && vals[Self::idx(px - 1, py, pz)] < 14)
                        || (px + 1 < PAD_DIM && !opaque[Self::idx(px + 1, py, pz)] && vals[Self::idx(px + 1, py, pz)] < 14)
                        || (pz > 0 && !opaque[Self::idx(px, py, pz - 1)] && vals[Self::idx(px, py, pz - 1)] < 14)
                        || (pz + 1 < PAD_DIM && !opaque[Self::idx(px, py, pz + 1)] && vals[Self::idx(px, py, pz + 1)] < 14)
                        || (py > 0 && !opaque[Self::idx(px, py - 1, pz)] && vals[Self::idx(px, py - 1, pz)] < 14);
                    if has_dark_neighbor {
                        queue.push_back((px, py, pz));
                    }
                }
            }
        }

        // Step 2: 3D BFS sky-light diffusion into doorways, arches, and caves (attenuating -2 per step for crisp moody caves!)
        let dirs: [(isize, isize, isize); 6] = [
            (1, 0, 0), (-1, 0, 0), (0, 1, 0), (0, -1, 0), (0, 0, 1), (0, 0, -1),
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
                if nx < 0 || ny < 0 || nz < 0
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

/// Binary face culling + 2D Greedy Meshing + 3D Skylight + Sub-Voxel Meshing + Water Surface Meshing.
pub fn mesh_chunk<S: BlockSampler>(chunk: &Chunk, sampler: &S) -> ChunkMesh {
    let mut mesh = ChunkMesh {
        chunk_coord: chunk.coord,
        vertices: Vec::with_capacity(4096),
        indices: Vec::with_capacity(6144),
        water_vertices: Vec::new(),
        water_indices: Vec::new(),
        emitters: Vec::new(),
    };

    if chunk.storage.is_empty() {
        return mesh;
    }

    let origin = chunk.world_origin();
    let sky_field = LocalSkyField::compute(origin, sampler);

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
                    mesh.emitters.push(EmitterLight {
                        world_pos: (origin + IVec3::new(x as i32, y as i32, z as i32)).as_vec3()
                            + Vec3::splat(0.5),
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
                    if sampler.get_block(n_wp).is_opaque_full_cube() {
                        continue;
                    }

                    let b = chunk.get(x, y, z);
                    let def = b.def();
                    let (ao, sky) =
                        compute_face_ao_and_sky(sampler, &sky_field, IVec3::new(x as i32, y as i32, z as i32), wp, face);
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

    // Step 3: Mesh sub-voxel blocks (4x4x4 micro-voxels at 0.25m resolution)
    for (bx, by, bz, block_id) in subvoxel_positions {
        let wp = origin + IVec3::new(bx as i32, by as i32, bz as i32);
        let Some(grid) = SubVoxelGrid::for_block(block_id, wp) else {
            continue;
        };
        let sky = sky_field.get_local(bx as i32, by as i32, bz as i32);
        let roughness = block_id.def().roughness;
        mesh_subvoxel_block(
            &mut mesh,
            Vec3::new(bx as f32, by as f32, bz as f32),
            &grid,
            roughness,
            sky,
        );
    }

    // Step 4: Mesh exposed water surfaces (slightly recessed at +0.86m so pond banks frame water cleanly!)
    for (wx, wy, wz) in water_positions {
        let wp = origin + IVec3::new(wx as i32, wy as i32, wz as i32);
        let above = sampler.get_block(wp + IVec3::Y);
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
            // Double-sided water surface (visible from above & submerged)
            mesh.water_indices.extend_from_slice(&[
                base, base + 2, base + 1, base, base + 3, base + 2,
                base, base + 1, base + 2, base, base + 2, base + 3,
            ]);
        }
    }

    mesh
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
    sampler: &S,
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

        let s1 = sampler.get_block(p_s1).is_opaque_full_cube() as u8;
        let s2 = sampler.get_block(p_s2).is_opaque_full_cube() as u8;
        let c = sampler.get_block(p_c).is_opaque_full_cube() as u8;
        ao[i] = if s1 == 1 && s2 == 1 {
            0
        } else {
            3 - (s1 + s2 + c)
        };

        // Smooth sky light interpolation across non-occluded corner neighbors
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

fn mesh_subvoxel_block(
    mesh: &mut ChunkMesh,
    base: Vec3,
    grid: &SubVoxelGrid,
    roughness: f32,
    sky: u8,
) {
    let s = SUBVOXEL_CELL_SIZE;
    for y in 0..SUBVOXEL_RES {
        for z in 0..SUBVOXEL_RES {
            for x in 0..SUBVOXEL_RES {
                let cell = grid.get(x, y, z);
                if !cell.is_filled() {
                    continue;
                }
                let tile = cell.tile();
                let is_leaf = tile != crate::block::tiles::BRANCH_BARK;
                let x0 = base.x + x as f32 * s;
                let y0 = base.y + y as f32 * s;
                let z0 = base.z + z as f32 * s;
                let x1 = x0 + s;
                let y1 = y0 + s;
                let z1 = z0 + s;

                let neighbors = [
                    x + 1 < SUBVOXEL_RES && grid.get(x + 1, y, z).is_filled(),
                    x > 0 && grid.get(x - 1, y, z).is_filled(),
                    y + 1 < SUBVOXEL_RES && grid.get(x, y + 1, z).is_filled(),
                    y > 0 && grid.get(x, y - 1, z).is_filled(),
                    z + 1 < SUBVOXEL_RES && grid.get(x, y, z + 1).is_filled(),
                    z > 0 && grid.get(x, y, z - 1).is_filled(),
                ];

                let faces: [([[f32; 3]; 4], bool); 6] = [
                    ([[x1, y0, z0], [x1, y0, z1], [x1, y1, z1], [x1, y1, z0]], true),
                    ([[x0, y0, z0], [x0, y0, z1], [x0, y1, z1], [x0, y1, z0]], false),
                    ([[x0, y1, z0], [x1, y1, z0], [x1, y1, z1], [x0, y1, z1]], true),
                    ([[x0, y0, z0], [x1, y0, z0], [x1, y0, z1], [x0, y0, z1]], false),
                    ([[x0, y0, z1], [x1, y0, z1], [x1, y1, z1], [x0, y1, z1]], false),
                    ([[x0, y0, z0], [x1, y0, z0], [x1, y1, z0], [x0, y1, z0]], true),
                ];

                let uvs = [[0.0, 0.25], [0.25, 0.25], [0.25, 0.0], [0.0, 0.0]];

                for (face_idx, (corners, flip)) in faces.iter().enumerate() {
                    if neighbors[face_idx] {
                        continue;
                    }
                    let ao = if face_idx == 2 { 3 } else { 2 };
                    let base_idx = mesh.vertices.len() as u32;
                    for i in 0..4 {
                        mesh.vertices.push(VoxelVertex::with_all(
                            corners[i],
                            uvs[i],
                            face_idx as u8,
                            tile,
                            ao,
                            roughness,
                            false,
                            is_leaf,
                            false,
                            sky,
                        ));
                    }
                    let tris: [u32; 6] = if *flip {
                        [0, 2, 1, 0, 3, 2]
                    } else {
                        [0, 1, 2, 0, 2, 3]
                    };
                    for t in tris {
                        mesh.indices.push(base_idx + t);
                    }
                }
            }
        }
    }
}
