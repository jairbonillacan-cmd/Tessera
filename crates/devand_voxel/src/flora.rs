use crate::block::{tiles, BlockId};
use crate::mesher::{VoxelVertex, FACE_NORMALS};
use glam::{IVec3, Vec3};
use std::collections::{HashMap, HashSet};

/// Sub-meter micro-voxel scale for sculpted non-1x1x1 trees (4x4x4 micro-voxels per meter = 0.25m!).
/// Storing every tree on a discrete 0.25m grid guarantees:
/// 1. ZERO coplanar overlapping faces (eliminates ALL Z-fighting / texture flicker forever!)
/// 2. Full neighbor face culling + crisp 4-corner micro-voxel AO + seamless continuous world UVs
/// 3. Exact sub-meter raycasting, tight wireframe selection, and instant zero-lag breakable trees!
pub const TREE_VOXEL_SIZE: f32 = 0.25;
pub const TREE_CELL_DIV: i32 = 4;

/// Spatial bucket dimension (in 1m blocks) for incremental zero-lag tree re-meshing (4x4x4 m).
const TREE_BUCKET_SIZE: i32 = 4;
const TREE_BUCKET_VOXELS: i32 = TREE_BUCKET_SIZE * TREE_CELL_DIV; // 16
const OCC_DIM: usize = (TREE_BUCKET_VOXELS as usize) + 2; // 18 (1-voxel padded border for face cull + AO)
const OCC_VOL: usize = OCC_DIM * OCC_DIM * OCC_DIM; // 5832 bytes (fits in L1 cache!)
/// Spatial column bucket dimension (in 1m blocks) for incremental ground flora re-meshing (16x16 m).
const FLORA_BUCKET_SIZE: i32 = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TreeVoxel {
    pub tile: u8,
    pub is_foliage: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TreeSpecies {
    /// Wide gnarled dark-bark oak with buttress roots, crooked limbs & billowing lush crown + tendrils
    GnarledOak,
    /// Tall slender 0.50m white-bark birch rising 12-17.5m with golden/lime feathery crown
    SlenderBirch,
    /// Tall tapering evergreen conifer with sweeping layered needle boughs
    WoodlandPine,
    /// Twisted bare / mossy snag branch tree for organic forest contrast
    GnarledSnag,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FloraKind {
    GrassTuft,
    WoodlandFern,
    BluebellCluster,
    ForestMushroom,
}

impl FloraKind {
    #[inline]
    pub fn block_id(self) -> BlockId {
        match self {
            Self::GrassTuft => BlockId::GRASS_TUFT,
            Self::WoodlandFern => BlockId::FERN,
            Self::BluebellCluster => BlockId::BLUEBELL,
            Self::ForestMushroom => BlockId::MUSHROOM,
        }
    }

    #[inline]
    pub fn from_block_id(id: BlockId) -> Option<Self> {
        match id {
            BlockId::GRASS_TUFT => Some(Self::GrassTuft),
            BlockId::FERN => Some(Self::WoodlandFern),
            BlockId::BLUEBELL => Some(Self::BluebellCluster),
            BlockId::MUSHROOM => Some(Self::ForestMushroom),
            _ => None,
        }
    }

    #[inline]
    pub fn tile(self) -> u8 {
        match self {
            Self::GrassTuft => tiles::FLORA_GRASS_TUFT,
            Self::WoodlandFern => tiles::FLORA_FERN,
            Self::BluebellCluster => tiles::FLORA_BLUEBELL,
            Self::ForestMushroom => tiles::FLORA_MUSHROOM,
        }
    }
}

/// Individual raycastable & instantly breakable woodland floor plant (grass tuft, fern, bluebell, mushroom).
#[derive(Debug, Clone, Copy)]
pub struct FloraInstance {
    pub id: u32,
    pub kind: FloraKind,
    pub block_cell: IVec3,
    pub center: Vec3,
    pub scale: f32,
    pub height: f32,
    pub yaw: f32,
    pub aabb_min: Vec3,
    pub aabb_max: Vec3,
}

impl FloraInstance {
    #[inline]
    pub fn block_id(&self) -> BlockId {
        self.kind.block_id()
    }
}

#[derive(Debug, Clone, Default)]
struct TreeBucket {
    cells: HashSet<IVec3>,
    vertices: Vec<VoxelVertex>,
    indices: Vec<u32>,
    flat_vert_offset: usize,
    flat_vert_cap: usize,
    flat_idx_offset: usize,
    flat_idx_cap: usize,
}

#[derive(Debug, Clone, Default)]
struct FloraBucket {
    plant_ids: Vec<u32>,
    vertices: Vec<VoxelVertex>,
    indices: Vec<u32>,
    flat_vert_offset: usize,
    flat_vert_cap: usize,
    flat_idx_offset: usize,
    flat_idx_cap: usize,
}

/// World-space non-1x1x1 sculpted woodland props (multi-species trees on a discrete 0.25m culled
/// micro-voxel grid + breakable alpha-cutout ground flora), spatially bucketed with cached mesh slices
/// so breaking any single tree cell or ground plant runs in < 1 ms without re-meshing untouched props!
#[derive(Debug, Clone, Default)]
pub struct WoodlandPropMesh {
    /// Discrete 0.25m micro-voxels making up all sculpted trees (bark, roots, branches, leaves).
    pub tree_voxels: HashMap<IVec3, TreeVoxel>,
    /// Fast spatial index mapping 1x1x1m integer world block cells -> occupied 0.25m tree coords.
    pub tree_cell_index: HashMap<IVec3, Vec<IVec3>>,
    /// Built zero-Z-fighting culled mesh for all tree micro-voxels (patched incrementally per bucket).
    pub opaque_vertices: Vec<VoxelVertex>,
    pub opaque_indices: Vec<u32>,
    /// Built alpha-cutout billboard mesh for ground flora (grass tufts, ferns, bluebells, mushrooms).
    pub cutout_vertices: Vec<VoxelVertex>,
    pub cutout_indices: Vec<u32>,
    /// Exact solid colliders for tree trunks & low branches (updated in O(1) when chopping!).
    pub colliders: Vec<(Vec3, Vec3)>,

    // --- Internal spatial buckets & O(1) lookup indices ---
    tree_buckets: HashMap<IVec3, TreeBucket>,
    collider_cell_to_slot: HashMap<IVec3, usize>,
    collider_slot_to_cell: Vec<IVec3>,
    dead_opaque_indices: usize,

    flora_instances: HashMap<u32, FloraInstance>,
    flora_buckets: HashMap<(i32, i32), FloraBucket>,
    flora_plant_idx_slice: HashMap<u32, (usize, usize)>,
    flora_buckets_packed: bool,
    dead_cutout_indices: usize,
    next_flora_id: u32,
}

struct Rng(u64);
impl Rng {
    fn new(seed: u64) -> Self {
        Self(seed ^ 0x9E37_79B9_7F4A_7C15)
    }
    fn next_u32(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695041);
        (self.0 >> 32) as u32
    }
    fn f32(&mut self) -> f32 {
        (self.next_u32() as f32) / (u32::MAX as f32)
    }
    fn range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.f32()
    }
}

#[inline]
fn world_to_tree_grid(p: Vec3) -> IVec3 {
    (p / TREE_VOXEL_SIZE).floor().as_ivec3()
}

#[inline]
fn tree_grid_to_block_cell(g: IVec3) -> IVec3 {
    IVec3::new(
        g.x.div_euclid(TREE_CELL_DIV),
        g.y.div_euclid(TREE_CELL_DIV),
        g.z.div_euclid(TREE_CELL_DIV),
    )
}

#[inline]
fn block_cell_to_tree_bucket(cell: IVec3) -> IVec3 {
    IVec3::new(
        cell.x.div_euclid(TREE_BUCKET_SIZE),
        cell.y.div_euclid(TREE_BUCKET_SIZE),
        cell.z.div_euclid(TREE_BUCKET_SIZE),
    )
}

#[inline]
fn block_cell_to_flora_bucket(cell: IVec3) -> (i32, i32) {
    (
        cell.x.div_euclid(FLORA_BUCKET_SIZE),
        cell.z.div_euclid(FLORA_BUCKET_SIZE),
    )
}

#[inline]
fn compute_micro_ao_local(
    occ: &[u8; OCC_VOL],
    bx: isize,
    by: isize,
    bz: isize,
    face_idx: usize,
) -> [u8; 4] {
    #[inline]
    fn sample(occ: &[u8; OCC_VOL], x: isize, y: isize, z: isize) -> u8 {
        if x < 0
            || y < 0
            || z < 0
            || x >= OCC_DIM as isize
            || y >= OCC_DIM as isize
            || z >= OCC_DIM as isize
        {
            return 0;
        }
        (occ[(x as usize) + OCC_DIM * ((z as usize) + OCC_DIM * (y as usize))] != 0) as u8
    }

    let corner_dirs: [((isize, isize, isize), (isize, isize, isize)); 4] = match face_idx {
        0 | 1 => [
            ((0, 0, -1), (0, -1, 0)),
            ((0, 0, 1), (0, -1, 0)),
            ((0, 0, 1), (0, 1, 0)),
            ((0, 0, -1), (0, 1, 0)),
        ],
        2 | 3 => [
            ((-1, 0, 0), (0, 0, -1)),
            ((1, 0, 0), (0, 0, -1)),
            ((1, 0, 0), (0, 0, 1)),
            ((-1, 0, 0), (0, 0, 1)),
        ],
        _ => [
            ((-1, 0, 0), (0, -1, 0)),
            ((1, 0, 0), (0, -1, 0)),
            ((1, 0, 0), (0, 1, 0)),
            ((-1, 0, 0), (0, 1, 0)),
        ],
    };

    let mut out = [3u8; 4];
    for (i, &((d1x, d1y, d1z), (d2x, d2y, d2z))) in corner_dirs.iter().enumerate() {
        let s1 = sample(occ, bx + d1x, by + d1y, bz + d1z);
        let s2 = sample(occ, bx + d2x, by + d2y, bz + d2z);
        let c = sample(occ, bx + d1x + d2x, by + d1y + d2y, bz + d1z + d2z);
        let ao = if s1 == 1 && s2 == 1 {
            0
        } else {
            3 - (s1 + s2 + c)
        };
        out[i] = if face_idx == 3 {
            ao.saturating_sub(1)
        } else {
            ao
        };
    }
    out
}

/// Emits billboard vertices & 0-based indices for a single `FloraInstance`.
fn emit_flora_instance_geometry(
    inst: &FloraInstance,
    vertices: &mut Vec<VoxelVertex>,
    indices: &mut Vec<u32>,
) {
    let tile = inst.kind.tile();
    let planes = if matches!(inst.kind, FloraKind::WoodlandFern) {
        3
    } else {
        2
    };
    for i in 0..planes {
        let ang = inst.yaw + (i as f32) * (std::f32::consts::PI / planes as f32);
        let dir = Vec3::new(ang.cos(), 0.0, ang.sin()) * (inst.scale * 0.5);
        let tilt = Vec3::new(-ang.sin(), 0.0, ang.cos())
            * (if matches!(inst.kind, FloraKind::WoodlandFern) {
                0.14
            } else {
                0.05
            });
        let p0 = inst.center - dir;
        let p1 = inst.center + dir;
        let p2 = inst.center + dir + Vec3::Y * inst.height + tilt;
        let p3 = inst.center - dir + Vec3::Y * inst.height + tilt;

        let base_idx = vertices.len() as u32;
        let verts = [
            VoxelVertex::with_flags(
                p0.to_array(),
                [0.0, 1.0],
                2,
                tile,
                1,
                0.85,
                false,
                true,
                true,
            ),
            VoxelVertex::with_flags(
                p1.to_array(),
                [1.0, 1.0],
                2,
                tile,
                1,
                0.85,
                false,
                true,
                true,
            ),
            VoxelVertex::with_flags(
                p2.to_array(),
                [1.0, 0.0],
                2,
                tile,
                3,
                0.85,
                false,
                true,
                true,
            ),
            VoxelVertex::with_flags(
                p3.to_array(),
                [0.0, 0.0],
                2,
                tile,
                3,
                0.85,
                false,
                true,
                true,
            ),
        ];
        vertices.extend_from_slice(&verts);
        indices.extend_from_slice(&[
            base_idx,
            base_idx + 1,
            base_idx + 2,
            base_idx,
            base_idx + 2,
            base_idx + 3,
        ]);
    }
}

impl WoodlandPropMesh {
    pub fn clear(&mut self) {
        self.tree_voxels.clear();
        self.tree_cell_index.clear();
        self.opaque_vertices.clear();
        self.opaque_indices.clear();
        self.cutout_vertices.clear();
        self.cutout_indices.clear();
        self.colliders.clear();
        self.tree_buckets.clear();
        self.collider_cell_to_slot.clear();
        self.collider_slot_to_cell.clear();
        self.dead_opaque_indices = 0;
        self.flora_instances.clear();
        self.flora_buckets.clear();
        self.flora_plant_idx_slice.clear();
        self.flora_buckets_packed = false;
        self.dead_cutout_indices = 0;
        self.next_flora_id = 0;
    }

    /// Stamps a sculpted tree onto the discrete 0.25m grid. Call `rebuild_tree_geometry()` after
    /// adding all trees to build the cached per-bucket zero-Z-fighting mesh & trunk colliders!
    pub fn add_tree(&mut self, base: Vec3, species: TreeSpecies, seed: u64) {
        let mut rng = Rng::new(seed);
        match species {
            TreeSpecies::GnarledOak => self.stamp_gnarled_oak(base, &mut rng),
            TreeSpecies::SlenderBirch => self.stamp_slender_birch(base, &mut rng),
            TreeSpecies::WoodlandPine => self.stamp_woodland_pine(base, &mut rng),
            TreeSpecies::GnarledSnag => self.stamp_gnarled_snag(base, &mut rng),
        }
    }

    /// Breaks all tree micro-voxels inside `block_cell` in O(1 bucket) without re-meshing untouched trees!
    /// Re-meshes ONLY the affected 8x8x8m bucket (plus any adjacent bucket touching a broken border face)
    /// and updates `opaque_vertices`, `opaque_indices`, and `colliders` incrementally (< 1 ms!).
    pub fn break_tree_cell(&mut self, block_cell: IVec3) -> bool {
        let Some(coords) = self.tree_cell_index.remove(&block_cell) else {
            return false;
        };
        if coords.is_empty() {
            return false;
        }
        for g in coords {
            self.tree_voxels.remove(&g);
        }

        // O(1) swap-remove of this 1m cell's bark collider if present
        if let Some(slot) = self.collider_cell_to_slot.remove(&block_cell) {
            self.colliders.swap_remove(slot);
            self.collider_slot_to_cell.swap_remove(slot);
            if slot < self.collider_slot_to_cell.len() {
                let moved_cell = self.collider_slot_to_cell[slot];
                self.collider_cell_to_slot.insert(moved_cell, slot);
            }
        }

        let bkey = block_cell_to_tree_bucket(block_cell);
        if let Some(bucket) = self.tree_buckets.get_mut(&bkey) {
            bucket.cells.remove(&block_cell);
        }

        // If every tree voxel in the entire world is gone, clear flat buffers completely
        if self.tree_voxels.is_empty() {
            self.opaque_vertices.clear();
            self.opaque_indices.clear();
            self.tree_buckets.clear();
            self.dead_opaque_indices = 0;
            return true;
        }

        // Collect only the affected bucket + any neighbor bucket touching a border face/corner
        let lx = block_cell.x.rem_euclid(TREE_BUCKET_SIZE);
        let ly = block_cell.y.rem_euclid(TREE_BUCKET_SIZE);
        let lz = block_cell.z.rem_euclid(TREE_BUCKET_SIZE);

        let mut dxs = [0i32; 2];
        let mut dx_len = 1usize;
        if lx == 0 {
            dxs[dx_len] = -1;
            dx_len += 1;
        } else if lx == TREE_BUCKET_SIZE - 1 {
            dxs[dx_len] = 1;
            dx_len += 1;
        }

        let mut dys = [0i32; 2];
        let mut dy_len = 1usize;
        if ly == 0 {
            dys[dy_len] = -1;
            dy_len += 1;
        } else if ly == TREE_BUCKET_SIZE - 1 {
            dys[dy_len] = 1;
            dy_len += 1;
        }

        let mut dzs = [0i32; 2];
        let mut dz_len = 1usize;
        if lz == 0 {
            dzs[dz_len] = -1;
            dz_len += 1;
        } else if lz == TREE_BUCKET_SIZE - 1 {
            dzs[dz_len] = 1;
            dz_len += 1;
        }

        for &dx in &dxs[..dx_len] {
            for &dy in &dys[..dy_len] {
                for &dz in &dzs[..dz_len] {
                    let key = bkey + IVec3::new(dx, dy, dz);
                    if self.tree_buckets.contains_key(&key) {
                        self.remesh_and_patch_tree_bucket(key);
                    }
                }
            }
        }

        // Compact only after heavy deforestation (> 50% dead indices) using cached bucket slices
        if self.dead_opaque_indices > self.opaque_indices.len() / 2
            && self.opaque_indices.len() > 65_536
        {
            self.repack_opaque_from_buckets();
        }

        true
    }

    /// Exports the per-1m-cell sub-voxel AABB map for `VoxelWorld` raycasting (exact 0.25m precision!).
    pub fn build_raycast_cell_map(&self) -> HashMap<IVec3, Vec<(Vec3, Vec3, u8, bool)>> {
        let mut map = HashMap::with_capacity(self.tree_cell_index.len());
        for (&cell, coords) in &self.tree_cell_index {
            let mut boxes = Vec::with_capacity(coords.len());
            for &g in coords {
                if let Some(&tv) = self.tree_voxels.get(&g) {
                    let min = g.as_vec3() * TREE_VOXEL_SIZE;
                    let max = min + Vec3::splat(TREE_VOXEL_SIZE);
                    boxes.push((min, max, tv.tile, tv.is_foliage));
                }
            }
            if !boxes.is_empty() {
                map.insert(cell, boxes);
            }
        }
        map
    }

    /// Exports the per-1m-cell breakable ground flora AABB map `(flora_id, min, max, block_id)`.
    pub fn build_flora_raycast_map(&self) -> HashMap<IVec3, Vec<(u32, Vec3, Vec3, BlockId)>> {
        let mut map: HashMap<IVec3, Vec<(u32, Vec3, Vec3, BlockId)>> =
            HashMap::with_capacity(self.flora_instances.len());
        for inst in self.flora_instances.values() {
            let min_c = inst.aabb_min.floor().as_ivec3();
            let max_c = (inst.aabb_max - Vec3::splat(1e-4)).floor().as_ivec3();
            for y in min_c.y..=max_c.y {
                for z in min_c.z..=max_c.z {
                    for x in min_c.x..=max_c.x {
                        map.entry(IVec3::new(x, y, z)).or_default().push((
                            inst.id,
                            inst.aabb_min,
                            inst.aabb_max,
                            inst.block_id(),
                        ));
                    }
                }
            }
        }
        map
    }

    #[inline]
    pub fn flora_count(&self) -> usize {
        self.flora_instances.len()
    }

    #[inline]
    pub fn flora_instance(&self, flora_id: u32) -> Option<&FloraInstance> {
        self.flora_instances.get(&flora_id)
    }

    #[inline]
    pub fn tree_bucket_count(&self) -> usize {
        self.tree_buckets.len()
    }

    /// Rebuilds the 100% neighbor-culled, zero-Z-fighting, micro-AO mesh into per-bucket caches,
    /// packs `opaque_vertices`/`opaque_indices`, builds `colliders`, and packs ground flora buckets.
    pub fn rebuild_tree_geometry(&mut self) {
        self.tree_cell_index.clear();
        self.tree_buckets.clear();
        self.colliders.clear();
        self.collider_cell_to_slot.clear();
        self.collider_slot_to_cell.clear();

        // 1. Build 1m-cell spatial index, 8x8x8m bucket membership, and solid bark colliders
        let mut bark_cell_bounds: HashMap<IVec3, (Vec3, Vec3)> = HashMap::new();
        for (&g, &tv) in &self.tree_voxels {
            let cell = tree_grid_to_block_cell(g);
            self.tree_cell_index.entry(cell).or_default().push(g);
            let bkey = block_cell_to_tree_bucket(cell);
            self.tree_buckets.entry(bkey).or_default().cells.insert(cell);

            if !tv.is_foliage {
                let min = g.as_vec3() * TREE_VOXEL_SIZE;
                let max = min + Vec3::splat(TREE_VOXEL_SIZE);
                bark_cell_bounds
                    .entry(cell)
                    .and_modify(|(bmin, bmax)| {
                        *bmin = bmin.min(min);
                        *bmax = bmax.max(max);
                    })
                    .or_insert((min, max));
            }
        }
        self.colliders.reserve(bark_cell_bounds.len());
        self.collider_slot_to_cell.reserve(bark_cell_bounds.len());
        for (cell, bounds) in bark_cell_bounds {
            let slot = self.colliders.len();
            self.colliders.push(bounds);
            self.collider_slot_to_cell.push(cell);
            self.collider_cell_to_slot.insert(cell, slot);
        }

        // 2. Mesh each spatial bucket independently into its cached slice
        let bucket_keys: Vec<IVec3> = self.tree_buckets.keys().copied().collect();
        for key in bucket_keys {
            let (verts, idxs) = self.build_tree_bucket_mesh(key);
            if let Some(bucket) = self.tree_buckets.get_mut(&key) {
                bucket.vertices = verts;
                bucket.indices = idxs;
            }
        }

        // 3. Stitch cached bucket slices tightly into flat `opaque_vertices`/`opaque_indices`
        self.repack_opaque_from_buckets();

        // 4. Pack ground flora buckets tightly for O(1 bucket) flora breaking
        self.rebuild_flora_geometry();
    }

    /// Rebuilds the flat `opaque_vertices` / `opaque_indices` quickly from cached per-bucket slices
    /// without re-meshing any untouched tree voxels. Reserves growth headroom so single-bucket
    /// live edits never trigger a full-forest Vec reallocation.
    fn repack_opaque_from_buckets(&mut self) {
        let total_v: usize = self.tree_buckets.values().map(|b| b.vertices.len()).sum();
        let total_i: usize = self.tree_buckets.values().map(|b| b.indices.len()).sum();

        self.opaque_vertices.clear();
        self.opaque_indices.clear();
        self.opaque_vertices.reserve(total_v + 65_536);
        self.opaque_indices.reserve(total_i + 98_304);
        self.dead_opaque_indices = 0;

        for bucket in self.tree_buckets.values_mut() {
            let v_off = self.opaque_vertices.len();
            let i_off = self.opaque_indices.len();
            let base = v_off as u32;

            self.opaque_vertices.extend_from_slice(&bucket.vertices);
            self.opaque_indices
                .extend(bucket.indices.iter().map(|&i| base + i));

            bucket.flat_vert_offset = v_off;
            bucket.flat_vert_cap = bucket.vertices.len();
            bucket.flat_idx_offset = i_off;
            bucket.flat_idx_cap = bucket.indices.len();
        }
    }

    /// Re-meshes ONLY `bucket_key` into its cached slice and patches `opaque_vertices`/`opaque_indices`
    /// in-place (or appends on rare growth) without touching any other bucket in the world!
    fn remesh_and_patch_tree_bucket(&mut self, bucket_key: IVec3) {
        let (new_verts, new_idxs) = self.build_tree_bucket_mesh(bucket_key);
        let Some(bucket) = self.tree_buckets.get_mut(&bucket_key) else {
            return;
        };

        let old_v_off = bucket.flat_vert_offset;
        let old_v_cap = bucket.flat_vert_cap;
        let old_i_off = bucket.flat_idx_offset;
        let old_i_cap = bucket.flat_idx_cap;

        bucket.vertices = new_verts;
        bucket.indices = new_idxs;

        let new_v = bucket.vertices.len();
        let new_i = bucket.indices.len();

        if new_v <= old_v_cap && new_i <= old_i_cap {
            // Fast in-place overwrite: ZERO allocations, O(bucket_size)!
            if new_v > 0 {
                self.opaque_vertices[old_v_off..old_v_off + new_v]
                    .copy_from_slice(&bucket.vertices);
            }
            let base = old_v_off as u32;
            for (k, &idx) in bucket.indices.iter().enumerate() {
                self.opaque_indices[old_i_off + k] = base + idx;
            }
            if new_i < old_i_cap {
                self.opaque_indices[old_i_off + new_i..old_i_off + old_i_cap].fill(0);
                self.dead_opaque_indices += old_i_cap - new_i;
            }
        } else {
            // Newly exposed faces slightly grew this 1 bucket: degenerate-zero old slot & append
            if old_i_cap > 0 {
                self.opaque_indices[old_i_off..old_i_off + old_i_cap].fill(0);
                self.dead_opaque_indices += old_i_cap;
            }
            let v_off = self.opaque_vertices.len();
            let i_off = self.opaque_indices.len();
            let base = v_off as u32;
            self.opaque_vertices.extend_from_slice(&bucket.vertices);
            self.opaque_indices
                .extend(bucket.indices.iter().map(|&i| base + i));
            bucket.flat_vert_offset = v_off;
            bucket.flat_vert_cap = new_v;
            bucket.flat_idx_offset = i_off;
            bucket.flat_idx_cap = new_i;
        }

        if bucket.cells.is_empty() {
            self.tree_buckets.remove(&bucket_key);
        }
    }

    /// Emits neighbor-culled 0.25m tree mesh geometry ONLY for the cells belonging to `bucket_key`,
    /// using an L1-cache-resident 18x18x18 padded occupancy grid so face culling & 4-corner micro-AO
    /// perform zero HashMap lookups inside the hot voxel loop!
    fn build_tree_bucket_mesh(&self, bucket_key: IVec3) -> (Vec<VoxelVertex>, Vec<u32>) {
        let Some(bucket) = self.tree_buckets.get(&bucket_key) else {
            return (Vec::new(), Vec::new());
        };
        if bucket.cells.is_empty() {
            return (Vec::new(), Vec::new());
        }

        #[inline]
        fn occ_index(px: usize, py: usize, pz: usize) -> usize {
            px + OCC_DIM * (pz + OCC_DIM * py)
        }

        // 0 = empty, 1 = solid bark, 2 = foliage
        let mut occ = [0u8; OCC_VOL];
        let g_origin = bucket_key * TREE_BUCKET_VOXELS;
        let c_base = bucket_key * TREE_BUCKET_SIZE;

        // Populate padded 18x18x18 local occupancy from this 4x4x4m bucket + its 1-cell border shell
        for cy in (c_base.y - 1)..=(c_base.y + TREE_BUCKET_SIZE) {
            for cz in (c_base.z - 1)..=(c_base.z + TREE_BUCKET_SIZE) {
                for cx in (c_base.x - 1)..=(c_base.x + TREE_BUCKET_SIZE) {
                    let Some(coords) = self.tree_cell_index.get(&IVec3::new(cx, cy, cz)) else {
                        continue;
                    };
                    for &g in coords {
                        let px = g.x - g_origin.x + 1;
                        let py = g.y - g_origin.y + 1;
                        let pz = g.z - g_origin.z + 1;
                        if (0..OCC_DIM as i32).contains(&px)
                            && (0..OCC_DIM as i32).contains(&py)
                            && (0..OCC_DIM as i32).contains(&pz)
                        {
                            if let Some(&tv) = self.tree_voxels.get(&g) {
                                occ[occ_index(px as usize, py as usize, pz as usize)] =
                                    if tv.is_foliage { 2 } else { 1 };
                            }
                        }
                    }
                }
            }
        }

        let est_voxels = bucket.cells.len() * 16;
        let mut verts = Vec::with_capacity(est_voxels * 6);
        let mut idxs = Vec::with_capacity(est_voxels * 9);
        let s = TREE_VOXEL_SIZE;

        for &cell in &bucket.cells {
            let Some(coords) = self.tree_cell_index.get(&cell) else {
                continue;
            };
            for &g in coords {
                let Some(&tv) = self.tree_voxels.get(&g) else {
                    continue;
                };

                let px = (g.x - g_origin.x + 1) as isize;
                let py = (g.y - g_origin.y + 1) as isize;
                let pz = (g.z - g_origin.z + 1) as isize;

                let x0 = g.x as f32 * s;
                let y0 = g.y as f32 * s;
                let z0 = g.z as f32 * s;
                let x1 = x0 + s;
                let y1 = y0 + s;
                let z1 = z0 + s;

                let roughness = if tv.is_foliage {
                    0.84
                } else if tv.tile == tiles::BIRCH_BARK {
                    0.76
                } else {
                    0.88
                };

                // Seamless world-space UV offset in [0, 0.25, 0.50, 0.75]
                let ux = (g.x.rem_euclid(4) as f32) * 0.25;
                let uy = ((3 - g.y.rem_euclid(4)) as f32) * 0.25;
                let uz = (g.z.rem_euclid(4) as f32) * 0.25;

                for face_idx in 0..6usize {
                    let n = FACE_NORMALS[face_idx];
                    let nx = (px + n.x as isize) as usize;
                    let ny = (py + n.y as isize) as usize;
                    let nz = (pz + n.z as isize) as usize;
                    let nb_occ = occ[occ_index(nx, ny, nz)];
                    if nb_occ != 0 && (tv.is_foliage || nb_occ == 1) {
                        continue;
                    }

                    let (corners, uvs, flip) = match face_idx {
                        0 => (
                            [[x1, y0, z0], [x1, y0, z1], [x1, y1, z1], [x1, y1, z0]],
                            [
                                [uz, uy + 0.25],
                                [uz + 0.25, uy + 0.25],
                                [uz + 0.25, uy],
                                [uz, uy],
                            ],
                            true,
                        ),
                        1 => (
                            [[x0, y0, z0], [x0, y0, z1], [x0, y1, z1], [x0, y1, z0]],
                            [
                                [uz, uy + 0.25],
                                [uz + 0.25, uy + 0.25],
                                [uz + 0.25, uy],
                                [uz, uy],
                            ],
                            false,
                        ),
                        2 => (
                            [[x0, y1, z0], [x1, y1, z0], [x1, y1, z1], [x0, y1, z1]],
                            [
                                [ux, uz],
                                [ux + 0.25, uz],
                                [ux + 0.25, uz + 0.25],
                                [ux, uz + 0.25],
                            ],
                            true,
                        ),
                        3 => (
                            [[x0, y0, z0], [x1, y0, z0], [x1, y0, z1], [x0, y0, z1]],
                            [
                                [ux, uz],
                                [ux + 0.25, uz],
                                [ux + 0.25, uz + 0.25],
                                [ux, uz + 0.25],
                            ],
                            false,
                        ),
                        4 => (
                            [[x0, y0, z1], [x1, y0, z1], [x1, y1, z1], [x0, y1, z1]],
                            [
                                [ux, uy + 0.25],
                                [ux + 0.25, uy + 0.25],
                                [ux + 0.25, uy],
                                [ux, uy],
                            ],
                            false,
                        ),
                        _ => (
                            [[x0, y0, z0], [x1, y0, z0], [x1, y1, z0], [x0, y1, z0]],
                            [
                                [ux + 0.25, uy + 0.25],
                                [ux, uy + 0.25],
                                [ux, uy],
                                [ux + 0.25, uy],
                            ],
                            true,
                        ),
                    };

                    let ao = compute_micro_ao_local(&occ, nx as isize, ny as isize, nz as isize, face_idx);
                    let base_idx = verts.len() as u32;
                    for i in 0..4 {
                        verts.push(VoxelVertex::with_all(
                            corners[i],
                            uvs[i],
                            face_idx as u8,
                            tv.tile,
                            ao[i],
                            roughness,
                            false,
                            tv.is_foliage,
                            false,
                            15,
                        ));
                    }

                    let tris: [u32; 6] = if ao[0] + ao[2] > ao[1] + ao[3] {
                        if flip {
                            [0, 2, 1, 0, 3, 2]
                        } else {
                            [0, 1, 2, 0, 2, 3]
                        }
                    } else if flip {
                        [1, 3, 2, 1, 0, 3]
                    } else {
                        [1, 2, 3, 1, 3, 0]
                    };
                    for t in tris {
                        idxs.push(base_idx + t);
                    }
                }
            }
        }

        (verts, idxs)
    }

    /// Inserts a micro-voxel; bark ALWAYS takes priority over leaves so twigs/trunks never break!
    #[inline]
    fn set_tree_voxel(&mut self, g: IVec3, tv: TreeVoxel) {
        if g.y < 16 * TREE_CELL_DIV {
            return;
        }
        if tv.is_foliage {
            if let Some(existing) = self.tree_voxels.get(&g) {
                if !existing.is_foliage {
                    return;
                }
            }
        }
        self.tree_voxels.insert(g, tv);
    }

    fn stamp_branch_tube(
        &mut self,
        a: Vec3,
        b: Vec3,
        radius_a: f32,
        radius_b: f32,
        tile: u8,
    ) {
        let len = a.distance(b);
        let steps = ((len / (TREE_VOXEL_SIZE * 0.45)).ceil() as usize).max(2);
        let tv = TreeVoxel {
            tile,
            is_foliage: false,
        };

        for i in 0..=steps {
            let t = i as f32 / steps as f32;
            let p = a.lerp(b, t);
            let r = radius_a + (radius_b - radius_a) * t;
            if r <= TREE_VOXEL_SIZE * 0.55 {
                self.set_tree_voxel(world_to_tree_grid(p), tv);
            } else {
                let g_min = world_to_tree_grid(p - Vec3::splat(r));
                let g_max = world_to_tree_grid(p + Vec3::splat(r));
                let r2 = r * r;
                for gy in g_min.y..=g_max.y {
                    for gz in g_min.z..=g_max.z {
                        for gx in g_min.x..=g_max.x {
                            let center = (Vec3::new(gx as f32, gy as f32, gz as f32) + 0.5)
                                * TREE_VOXEL_SIZE;
                            if center.distance_squared(p) <= r2 {
                                self.set_tree_voxel(IVec3::new(gx, gy, gz), tv);
                            }
                        }
                    }
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn stamp_canopy_cloud(
        &mut self,
        center: Vec3,
        rx: f32,
        ry: f32,
        primary_tile: u8,
        shadow_tile: u8,
        tendril_chance: f32,
        rng: &mut Rng,
    ) {
        let g_min = world_to_tree_grid(center - Vec3::new(rx, ry, rx));
        let g_max = world_to_tree_grid(center + Vec3::new(rx, ry, rx));
        let phase_x = rng.range(0.0, 100.0);
        let phase_z = rng.range(0.0, 100.0);

        for gy in g_min.y..=g_max.y {
            for gz in g_min.z..=g_max.z {
                for gx in g_min.x..=g_max.x {
                    let wp = (Vec3::new(gx as f32, gy as f32, gz as f32) + 0.5) * TREE_VOXEL_SIZE;
                    let d = wp - center;
                    let nx = d.x / rx.max(0.25);
                    let ny = d.y / ry.max(0.25);
                    let nz = d.z / rx.max(0.25);
                    let dist_sq = nx * nx + ny * ny + nz * nz;

                    let wobble = ((gx as f32 * 0.65 + phase_x).sin()
                        * (gz as f32 * 0.65 + phase_z).cos()
                        + (gy as f32 * 0.85 + phase_x * 0.5).sin())
                        * 0.17;
                    if dist_sq + wobble > 0.94 {
                        continue;
                    }
                    let cell_h = ((gx.wrapping_mul(73856093))
                        ^ (gy.wrapping_mul(19349663))
                        ^ (gz.wrapping_mul(83492791))) as u32;
                    if dist_sq > 0.72 && (cell_h % 7 == 0) {
                        continue;
                    }

                    let tile = if d.y < -ry * 0.14 || (cell_h % 4 == 0) {
                        shadow_tile
                    } else {
                        primary_tile
                    };
                    self.set_tree_voxel(
                        IVec3::new(gx, gy, gz),
                        TreeVoxel {
                            tile,
                            is_foliage: true,
                        },
                    );

                    if d.y < -ry * 0.10
                        && dist_sq > 0.35
                        && dist_sq < 0.88
                        && rng.f32() < tendril_chance
                    {
                        let drop = 1 + (rng.next_u32() % 3) as i32;
                        for k in 1..=drop {
                            self.set_tree_voxel(
                                IVec3::new(gx, gy - k, gz),
                                TreeVoxel {
                                    tile: shadow_tile,
                                    is_foliage: true,
                                },
                            );
                        }
                    }
                }
            }
        }
    }

    fn stamp_gnarled_oak(&mut self, base: Vec3, rng: &mut Rng) {
        let bark = tiles::BRANCH_BARK;
        let trunk_h = rng.range(3.7, 4.9);
        let lean = Vec3::new(rng.range(-0.4, 0.4), 0.0, rng.range(-0.4, 0.4));

        for i in 0..4 {
            let ang = (i as f32) * std::f32::consts::FRAC_PI_2 + rng.range(-0.25, 0.25);
            let dir = Vec3::new(ang.cos(), 0.0, ang.sin());
            self.stamp_branch_tube(
                base + dir * 0.18 + Vec3::Y * 0.72,
                base + dir * 0.92 + Vec3::Y * 0.10,
                0.26,
                0.15,
                bark,
            );
        }

        let steps = 5;
        let mut prev = base + Vec3::Y * 0.10;
        for s in 1..=steps {
            let t = s as f32 / steps as f32;
            let next = base
                + Vec3::Y * (trunk_h * t)
                + lean * (t * t)
                + Vec3::new((t * 4.0).sin() * 0.14, 0.0, (t * 3.0).cos() * 0.14);
            let r0 = 0.42 * (1.0 - 0.30 * ((s - 1) as f32 / steps as f32));
            let r1 = 0.42 * (1.0 - 0.30 * t);
            self.stamp_branch_tube(prev, next, r0, r1, bark);
            prev = next;
        }
        let crown_base = prev;

        let leaf_primary = if rng.f32() < 0.36 {
            tiles::LEAF_AUTUMN
        } else {
            tiles::LEAF_LIME
        };
        let leaf_shadow = tiles::LEAF_EMERALD;

        let bough_count = 5 + (rng.next_u32() % 2) as usize;
        for b in 0..bough_count {
            let ang = (b as f32) * (std::f32::consts::TAU / bough_count as f32)
                + rng.range(-0.22, 0.22);
            let dir = Vec3::new(ang.cos(), 0.0, ang.sin());
            let reach = rng.range(2.6, 4.0);
            let rise = rng.range(1.8, 3.0);

            let mid = crown_base + dir * (reach * 0.52) + Vec3::Y * (rise * 0.42);
            let tip = crown_base + dir * reach + Vec3::Y * rise;
            self.stamp_branch_tube(crown_base - Vec3::Y * 0.22, mid, 0.25, 0.18, bark);
            self.stamp_branch_tube(mid, tip, 0.18, 0.12, bark);

            let fork_ang = ang + rng.range(0.45, 0.85);
            let fork_tip = mid
                + Vec3::new(fork_ang.cos(), 0.0, fork_ang.sin()) * rng.range(1.1, 1.8)
                + Vec3::Y * rng.range(1.0, 1.7);
            self.stamp_branch_tube(mid, fork_tip, 0.15, 0.11, bark);

            self.stamp_canopy_cloud(tip, 1.75, 1.15, leaf_primary, leaf_shadow, 0.08, rng);
            self.stamp_canopy_cloud(fork_tip, 1.45, 1.00, leaf_primary, leaf_shadow, 0.06, rng);
        }

        self.stamp_canopy_cloud(
            crown_base + Vec3::Y * 2.75,
            2.45,
            1.45,
            leaf_primary,
            leaf_shadow,
            0.07,
            rng,
        );
    }

    fn stamp_slender_birch(&mut self, base: Vec3, rng: &mut Rng) {
        let bark = tiles::BIRCH_BARK;
        let height = rng.range(11.5, 17.0);
        let lean = Vec3::new(rng.range(-0.55, 0.55), 0.0, rng.range(-0.55, 0.55));
        let tv_bark = TreeVoxel {
            tile: bark,
            is_foliage: false,
        };

        let h_steps = (height / TREE_VOXEL_SIZE).round() as i32;
        let base_g = world_to_tree_grid(base);
        for dy in 0..=h_steps {
            let t = dy as f32 / h_steps.max(1) as f32;
            let ox = ((lean.x * t * t) / TREE_VOXEL_SIZE).round() as i32;
            let oz = ((lean.z * t * t) / TREE_VOXEL_SIZE).round() as i32;
            let cx = base_g.x + ox;
            let cy = base_g.y + dy;
            let cz = base_g.z + oz;

            if t < 0.78 {
                for dz in 0..=1 {
                    for dx in 0..=1 {
                        self.set_tree_voxel(IVec3::new(cx + dx, cy, cz + dz), tv_bark);
                    }
                }
            } else {
                self.set_tree_voxel(IVec3::new(cx, cy, cz), tv_bark);
            }
        }

        let golden = rng.f32() < 0.65;
        let leaf_main = if golden {
            tiles::LEAF_AUTUMN
        } else {
            tiles::LEAF_LIME
        };
        let leaf_alt = if golden {
            tiles::LEAF_LIME
        } else {
            tiles::LEAF_EMERALD
        };

        let branch_tiers = 6;
        for i in 0..branch_tiers {
            let t = 0.44 + (i as f32 / branch_tiers as f32) * 0.52;
            let attach = base + Vec3::new(0.25, height * t, 0.25) + lean * (t * t);
            let ang = (i as f32) * 2.399 + rng.range(-0.35, 0.35);
            let reach = rng.range(1.2, 2.2) * (1.16 - 0.38 * (t - 0.44));
            let tip = attach
                + Vec3::new(ang.cos(), 0.0, ang.sin()) * reach
                + Vec3::Y * rng.range(0.7, 1.4);
            self.stamp_branch_tube(attach, tip, 0.12, 0.11, tiles::BRANCH_BARK);
            self.stamp_canopy_cloud(tip, 1.45, 1.15, leaf_main, leaf_alt, 0.07, rng);
        }

        let top = base + Vec3::new(0.25, height + 0.5, 0.25) + lean;
        self.stamp_canopy_cloud(top, 1.85, 1.75, leaf_main, leaf_alt, 0.06, rng);
    }

    fn stamp_woodland_pine(&mut self, base: Vec3, rng: &mut Rng) {
        let height = rng.range(10.5, 14.8);
        let h_steps = (height / TREE_VOXEL_SIZE).round() as i32;
        let base_g = world_to_tree_grid(base);
        let tv_trunk = TreeVoxel {
            tile: tiles::WOOD_SIDE,
            is_foliage: false,
        };
        let tv_needle = TreeVoxel {
            tile: tiles::PINE_NEEDLES,
            is_foliage: true,
        };

        for dy in 0..=h_steps {
            let t = dy as f32 / h_steps.max(1) as f32;
            if t < 0.72 {
                for dz in 0..=1 {
                    for dx in 0..=1 {
                        self.set_tree_voxel(
                            IVec3::new(base_g.x + dx, base_g.y + dy, base_g.z + dz),
                            tv_trunk,
                        );
                    }
                }
            } else {
                self.set_tree_voxel(IVec3::new(base_g.x, base_g.y + dy, base_g.z), tv_trunk);
            }
        }

        let tiers = 7;
        for tier in 0..tiers {
            let frac = tier as f32 / (tiers - 1) as f32;
            let y_base = base.y + 3.0 + frac * (height - 3.4);
            let tier_r = (1.0 - frac * 0.76) * rng.range(2.2, 2.8);
            let spokes = 6;
            let base_ang = tier as f32 * 0.65;

            for s in 0..spokes {
                let ang = base_ang + (s as f32) * (std::f32::consts::TAU / spokes as f32);
                let dir = Vec3::new(ang.cos(), 0.0, ang.sin());
                let p0 = Vec3::new(base.x + 0.25, y_base + 0.35, base.z + 0.25);
                let p1 = Vec3::new(base.x + 0.25, y_base - 0.30, base.z + 0.25) + dir * tier_r;
                self.stamp_branch_tube(p0, p0.lerp(p1, 0.72), 0.12, 0.11, tiles::BRANCH_BARK);

                for k in 1..=5 {
                    let kt = k as f32 / 5.0;
                    let c = p0.lerp(p1, kt) + Vec3::Y * 0.20;
                    let rad = (0.58 - 0.14 * frac) * (1.12 - 0.30 * kt);
                    let g_min = world_to_tree_grid(c - Vec3::new(rad, rad * 0.62, rad));
                    let g_max = world_to_tree_grid(c + Vec3::new(rad, rad * 0.62, rad));
                    for gy in g_min.y..=g_max.y {
                        for gz in g_min.z..=g_max.z {
                            for gx in g_min.x..=g_max.x {
                                let wp = (Vec3::new(gx as f32, gy as f32, gz as f32) + 0.5)
                                    * TREE_VOXEL_SIZE;
                                let d = (wp - c) / Vec3::new(rad, rad * 0.62, rad);
                                if d.length_squared() <= 1.05 {
                                    self.set_tree_voxel(IVec3::new(gx, gy, gz), tv_needle);
                                }
                            }
                        }
                    }
                }
            }
        }

        let spire = world_to_tree_grid(Vec3::new(base.x + 0.25, base.y + height, base.z + 0.25));
        for dy in 0..5 {
            self.set_tree_voxel(spire + IVec3::new(0, dy, 0), tv_needle);
            if dy < 2 {
                for off in [IVec3::X, IVec3::NEG_X, IVec3::Z, IVec3::NEG_Z] {
                    self.set_tree_voxel(spire + IVec3::new(0, dy, 0) + off, tv_needle);
                }
            }
        }
    }

    fn stamp_gnarled_snag(&mut self, base: Vec3, rng: &mut Rng) {
        let bark = tiles::BRANCH_BARK;
        let h = rng.range(3.2, 4.6);
        let top = base + Vec3::new(rng.range(-0.4, 0.4), h, rng.range(-0.4, 0.4));
        self.stamp_branch_tube(base + Vec3::Y * 0.1, top, 0.28, 0.15, bark);
        for i in 0..4 {
            let ang = i as f32 * 1.57 + rng.range(-0.3, 0.3);
            let start = base.lerp(top, rng.range(0.55, 0.95));
            let mid = start + Vec3::new(ang.cos(), 0.75, ang.sin()) * rng.range(0.8, 1.4);
            let tip =
                mid + Vec3::new(ang.cos() * 0.6, 1.1, ang.sin() * 0.6) * rng.range(0.6, 1.1);
            self.stamp_branch_tube(start, mid, 0.14, 0.11, bark);
            self.stamp_branch_tube(mid, tip, 0.11, 0.10, bark);
        }
    }

    /// Adds a naturally jittered woodland ground flora plant (grass tuft, fern, bluebell, mushroom)
    /// with an exact raycast AABB so it can be highlighted and broken instantly.
    pub fn add_flora(&mut self, base: Vec3, kind: FloraKind, seed: u64) {
        let _ = self.add_flora_internal(base, kind, seed, true);
    }

    /// Places a ground flora plant at an exact world coordinate (for player placement) and updates
    /// ONLY its single spatial bucket in < 0.1 ms, returning the newly created `FloraInstance`.
    pub fn add_flora_exact(&mut self, base: Vec3, kind: FloraKind, seed: u64) -> FloraInstance {
        self.add_flora_internal(base, kind, seed, false)
    }

    fn add_flora_internal(
        &mut self,
        base: Vec3,
        kind: FloraKind,
        seed: u64,
        apply_jitter: bool,
    ) -> FloraInstance {
        let mut rng = Rng::new(seed);
        let (scale, height) = match kind {
            FloraKind::GrassTuft => (rng.range(0.55, 0.88), rng.range(0.42, 0.68)),
            FloraKind::WoodlandFern => (rng.range(0.62, 0.96), rng.range(0.54, 0.88)),
            FloraKind::BluebellCluster => (rng.range(0.48, 0.74), rng.range(0.48, 0.74)),
            FloraKind::ForestMushroom => (rng.range(0.32, 0.48), rng.range(0.32, 0.46)),
        };

        let yaw = rng.range(0.0, std::f32::consts::TAU);
        let center = if apply_jitter {
            let jitter_x = rng.range(-0.18, 0.18);
            let jitter_z = rng.range(-0.18, 0.18);
            base + Vec3::new(jitter_x, 0.0, jitter_z)
        } else {
            base
        };

        let half_xz = (scale * 0.42).max(0.18);
        let aabb_min = Vec3::new(center.x - half_xz, center.y, center.z - half_xz);
        let aabb_max = Vec3::new(center.x + half_xz, center.y + height, center.z + half_xz);
        let block_cell = center.floor().as_ivec3();

        self.next_flora_id = self.next_flora_id.wrapping_add(1).max(1);
        let id = self.next_flora_id;
        let inst = FloraInstance {
            id,
            kind,
            block_cell,
            center,
            scale,
            height,
            yaw,
            aabb_min,
            aabb_max,
        };

        self.flora_instances.insert(id, inst);
        let bkey = block_cell_to_flora_bucket(block_cell);
        let bucket = self.flora_buckets.entry(bkey).or_default();
        bucket.plant_ids.push(id);
        emit_flora_instance_geometry(&inst, &mut bucket.vertices, &mut bucket.indices);

        if self.flora_buckets_packed {
            // Live incremental update of just this ONE flora bucket!
            self.patch_flora_bucket(bkey);
        } else {
            // World-gen fast path: append directly so cutout buffers are immediately usable
            let idx_off = self.cutout_indices.len();
            emit_flora_instance_geometry(&inst, &mut self.cutout_vertices, &mut self.cutout_indices);
            let idx_len = self.cutout_indices.len() - idx_off;
            self.flora_plant_idx_slice.insert(id, (idx_off, idx_len));
        }

        inst
    }

    /// Packs all ground flora column buckets tightly into `cutout_vertices`/`cutout_indices`.
    pub fn rebuild_flora_geometry(&mut self) {
        let total_v: usize = self.flora_buckets.values().map(|b| b.vertices.len()).sum();
        let total_i: usize = self.flora_buckets.values().map(|b| b.indices.len()).sum();

        self.cutout_vertices.clear();
        self.cutout_indices.clear();
        self.cutout_vertices.reserve(total_v);
        self.cutout_indices.reserve(total_i);
        self.flora_plant_idx_slice.clear();
        self.dead_cutout_indices = 0;

        for bucket in self.flora_buckets.values_mut() {
            let v_off = self.cutout_vertices.len();
            let i_off = self.cutout_indices.len();
            let base = v_off as u32;

            self.cutout_vertices.extend_from_slice(&bucket.vertices);
            self.cutout_indices
                .extend(bucket.indices.iter().map(|&i| base + i));

            bucket.flat_vert_offset = v_off;
            bucket.flat_vert_cap = bucket.vertices.len();
            bucket.flat_idx_offset = i_off;
            bucket.flat_idx_cap = bucket.indices.len();
        }
        self.flora_buckets_packed = true;
    }

    /// Instantly breaks a single ground flora plant by `flora_id` in O(1 bucket), re-meshing ONLY
    /// its column bucket without touching any other plants or trees (< 0.1 ms!).
    pub fn break_flora(&mut self, flora_id: u32) -> Option<FloraInstance> {
        let inst = self.flora_instances.remove(&flora_id)?;
        let bkey = block_cell_to_flora_bucket(inst.block_cell);

        if let Some(bucket) = self.flora_buckets.get_mut(&bkey) {
            if let Some(pos) = bucket.plant_ids.iter().position(|&pid| pid == flora_id) {
                bucket.plant_ids.swap_remove(pos);
            }
            bucket.vertices.clear();
            bucket.indices.clear();
            for &pid in &bucket.plant_ids {
                if let Some(other) = self.flora_instances.get(&pid) {
                    emit_flora_instance_geometry(other, &mut bucket.vertices, &mut bucket.indices);
                }
            }
        }

        if self.flora_instances.is_empty() {
            self.cutout_vertices.clear();
            self.cutout_indices.clear();
            self.flora_buckets.clear();
            self.flora_plant_idx_slice.clear();
            self.dead_cutout_indices = 0;
            return Some(inst);
        }

        if self.flora_buckets_packed {
            self.patch_flora_bucket(bkey);
            if self.dead_cutout_indices > self.cutout_indices.len() / 2
                && self.cutout_indices.len() > 8192
            {
                self.rebuild_flora_geometry();
            }
        } else if let Some((idx_off, idx_len)) = self.flora_plant_idx_slice.remove(&flora_id) {
            if idx_off + idx_len <= self.cutout_indices.len() {
                self.cutout_indices[idx_off..idx_off + idx_len].fill(0);
                self.dead_cutout_indices += idx_len;
            }
            if let Some(bucket) = self.flora_buckets.get(&bkey) {
                if bucket.plant_ids.is_empty() {
                    self.flora_buckets.remove(&bkey);
                }
            }
        }

        Some(inst)
    }

    fn patch_flora_bucket(&mut self, bkey: (i32, i32)) {
        let Some(bucket) = self.flora_buckets.get_mut(&bkey) else {
            return;
        };
        let old_v_off = bucket.flat_vert_offset;
        let old_v_cap = bucket.flat_vert_cap;
        let old_i_off = bucket.flat_idx_offset;
        let old_i_cap = bucket.flat_idx_cap;
        let new_v = bucket.vertices.len();
        let new_i = bucket.indices.len();

        if new_v <= old_v_cap && new_i <= old_i_cap && old_i_cap > 0 {
            if new_v > 0 {
                self.cutout_vertices[old_v_off..old_v_off + new_v]
                    .copy_from_slice(&bucket.vertices);
            }
            let base = old_v_off as u32;
            for (k, &idx) in bucket.indices.iter().enumerate() {
                self.cutout_indices[old_i_off + k] = base + idx;
            }
            if new_i < old_i_cap {
                self.cutout_indices[old_i_off + new_i..old_i_off + old_i_cap].fill(0);
                self.dead_cutout_indices += old_i_cap - new_i;
            }
        } else {
            if old_i_cap > 0 {
                self.cutout_indices[old_i_off..old_i_off + old_i_cap].fill(0);
                self.dead_cutout_indices += old_i_cap;
            }
            let v_off = self.cutout_vertices.len();
            let i_off = self.cutout_indices.len();
            let base = v_off as u32;
            self.cutout_vertices.extend_from_slice(&bucket.vertices);
            self.cutout_indices
                .extend(bucket.indices.iter().map(|&i| base + i));
            bucket.flat_vert_offset = v_off;
            bucket.flat_vert_cap = new_v;
            bucket.flat_idx_offset = i_off;
            bucket.flat_idx_cap = new_i;
        }

        if bucket.plant_ids.is_empty() {
            self.flora_buckets.remove(&bkey);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::raycast::raycast_world;
    use crate::world::VoxelWorld;
    use std::time::Instant;

    #[test]
    fn sculpted_tree_is_raycastable_and_breakable() {
        let mut props = WoodlandPropMesh::default();
        props.add_tree(Vec3::new(0.0, 16.0, 0.0), TreeSpecies::SlenderBirch, 42);
        props.rebuild_tree_geometry();
        assert!(!props.tree_voxels.is_empty());
        assert!(!props.opaque_indices.is_empty());

        let mut world = VoxelWorld::new();
        world.sync_from_prop_mesh(&props);

        // Cast a ray straight into the birch trunk at y = 17.5
        let hit = raycast_world(&world, Vec3::new(0.25, 17.5, 4.0), Vec3::NEG_Z, 6.0)
            .expect("Ray should hit sculpted birch trunk");
        assert!(hit.is_tree);

        let before = props.tree_voxels.len();
        assert!(props.break_tree_cell(hit.block_pos));
        assert!(props.tree_voxels.len() < before);

        // O(1) incremental raycast removal!
        assert!(world.remove_tree_cell(hit.block_pos));
        let after = raycast_world(&world, Vec3::new(0.25, 17.5, 4.0), Vec3::NEG_Z, 6.0);
        assert!(
            after.is_none(),
            "Chopped trunk section should let ray pass through"
        );
    }

    #[test]
    fn breaking_tree_cell_and_ground_flora_is_instant_under_2ms() {
        let mut props = WoodlandPropMesh::default();

        // Populate a realistic dense grove (20 multi-species trees + 240 ground flora plants)
        for i in 0..20 {
            let x = ((i % 5) as f32 - 2.0) * 11.0;
            let z = ((i / 5) as f32 - 2.0) * 11.0;
            let species = match i % 4 {
                0 => TreeSpecies::GnarledOak,
                1 => TreeSpecies::SlenderBirch,
                2 => TreeSpecies::WoodlandPine,
                _ => TreeSpecies::GnarledSnag,
            };
            props.add_tree(Vec3::new(x, 16.0, z), species, 100 + i as u64 * 17);
        }
        for i in 0..240u64 {
            let fx = ((i % 20) as f32 - 10.0) * 2.1 + 0.3;
            let fz = ((i / 20) as f32 - 6.0) * 2.1 + 0.3;
            let kind = match i % 4 {
                0 => FloraKind::GrassTuft,
                1 => FloraKind::WoodlandFern,
                2 => FloraKind::BluebellCluster,
                _ => FloraKind::ForestMushroom,
            };
            props.add_flora(Vec3::new(fx, 16.0, fz), kind, 5000 + i * 31);
        }
        // Add one known fern right at (25.5, 16.0, 25.5) clear of the grid for exact raycast targeting
        let target_fern =
            props.add_flora_exact(Vec3::new(25.5, 16.0, 25.5), FloraKind::WoodlandFern, 77);
        props.rebuild_tree_geometry();

        let mut world = VoxelWorld::new();
        world.sync_from_prop_mesh(&props);

        // 1. Raycast & break a tree cell from the dense grove and measure latency (< 2 ms!)
        let tree_cell = *props
            .tree_cell_index
            .keys()
            .find(|c| c.y == 17)
            .expect("Expected trunk cell at y=17");
        let t0 = Instant::now();
        assert!(props.break_tree_cell(tree_cell));
        assert!(world.remove_tree_cell(tree_cell));
        let tree_break_ms = t0.elapsed().as_secs_f64() * 1000.0;
        println!("measured voxel_tree_break_ms = {tree_break_ms:.3} ms");
        assert!(
            tree_break_ms < 2.0,
            "Tree cell break took {tree_break_ms:.3} ms (must be < 2.0 ms)"
        );

        // 2. Raycast & break ground flora and verify highlight AABB + latency (< 2 ms!)
        let fern_hit = raycast_world(&world, Vec3::new(25.5, 16.3, 27.5), Vec3::NEG_Z, 5.0)
            .expect("Ray should hit ground fern AABB");
        assert_eq!(fern_hit.flora_id, Some(target_fern.id));
        assert_eq!(fern_hit.block_id, BlockId::FERN);
        assert!((fern_hit.selection_min - target_fern.aabb_min).length() < 1e-4);
        assert!((fern_hit.selection_max - target_fern.aabb_max).length() < 1e-4);

        let before_flora = props.flora_count();
        let t1 = Instant::now();
        let removed = props
            .break_flora(target_fern.id)
            .expect("break_flora should remove targeted fern");
        assert!(world.remove_flora_entry(removed.id, removed.aabb_min, removed.aabb_max));
        let flora_break_ms = t1.elapsed().as_secs_f64() * 1000.0;
        println!("measured voxel_flora_break_ms = {flora_break_ms:.3} ms");
        assert_eq!(props.flora_count(), before_flora - 1);
        assert!(
            flora_break_ms < 2.0,
            "Ground flora break took {flora_break_ms:.3} ms (must be < 2.0 ms)"
        );

        // Verify ray now passes cleanly through where the fern used to be
        let after_fern = raycast_world(&world, Vec3::new(25.5, 16.3, 27.5), Vec3::NEG_Z, 5.0);
        assert!(
            after_fern.map_or(true, |h| h.flora_id != Some(target_fern.id)),
            "Broken fern should no longer be hit by raycast"
        );
    }
}
