use crate::block::{tiles, BlockId};
use crate::mesher::{VoxelVertex, FACE_NORMALS};
use glam::{IVec3, Vec3};
use std::collections::{BTreeMap, HashMap, HashSet};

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
/// Frustum-culling prop region dimension (32x32 m horizontal columns matching chunk columns).
pub const PROP_REGION_SIZE: i32 = 32;

/// A frustum-cullable 32x32 m world-space prop mesh slice (trees or ground flora) with exact
/// tight vertex AABB bounds (`min`, `max`) for Shadow and Main pass frustum culling.
#[derive(Debug, Clone)]
pub struct PropRegionMesh {
    pub min: Vec3,
    pub max: Vec3,
    pub vertices: Vec<VoxelVertex>,
    pub indices: Vec<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TreePart {
    Trunk,
    Branch,
    Foliage,
}

impl TreePart {
    #[inline]
    const fn priority(self) -> u8 {
        match self {
            Self::Foliage => 0,
            Self::Branch => 1,
            Self::Trunk => 2,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TreeVoxel {
    pub tile: u8,
    pub is_foliage: bool,
    pub part: TreePart,
}

#[derive(Debug, Clone)]
pub struct BrokenTreeInfo {
    pub dominant_part: TreePart,
    pub leaf_tile: u8,
    pub shaken_leaves: Vec<(Vec3, u8)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TreeSpecies {
    /// S-curved gnarled oak with flared buttress roots, visible crooked boughs & airy horizontal foliage pads
    GnarledOak,
    /// Graceful gently curving white-bark birch (occasionally twin-trunked) with airy feathery crown tufts
    SlenderBirch,
    /// Tall straight conifer spire with asymmetric drooping whorl boughs and clear vertical light gaps
    WoodlandPine,
    /// Lush golden-autumn maple with sweeping dark-bark boughs and warm amber/lime horizontal crown pads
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

/// Emits billboard vertices & 0-based indices for a single `FloraInstance` with propagated skylight `0..=15` (L1).
fn emit_flora_instance_geometry(
    inst: &FloraInstance,
    sky_light: u8,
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
            VoxelVertex::with_all(
                p0.to_array(),
                [0.0, 1.0],
                2,
                tile,
                1,
                0.85,
                false,
                true,
                true,
                sky_light,
            ),
            VoxelVertex::with_all(
                p1.to_array(),
                [1.0, 1.0],
                2,
                tile,
                1,
                0.85,
                false,
                true,
                true,
                sky_light,
            ),
            VoxelVertex::with_all(
                p2.to_array(),
                [1.0, 0.0],
                2,
                tile,
                3,
                0.85,
                false,
                true,
                true,
                sky_light,
            ),
            VoxelVertex::with_all(
                p3.to_array(),
                [0.0, 0.0],
                2,
                tile,
                3,
                0.85,
                false,
                true,
                true,
                sky_light,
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

    /// Breaks all tree micro-voxels inside `block_cell` in O(1 bucket) without re-meshing untouched trees.
    pub fn break_tree_cell(&mut self, block_cell: IVec3) -> bool {
        self.break_tree_cell_detailed(block_cell).is_some()
    }

    /// Breaks all tree micro-voxels inside `block_cell` and classifies whether the broken cell
    /// was predominantly `Trunk`, `Branch`, or `Foliage`, collecting nearby disturbed canopy leaf
    /// anchors (`shaken_leaves`) so breaking branches or chopping trunks sheds fluttering leaves!
    pub fn break_tree_cell_detailed(&mut self, block_cell: IVec3) -> Option<BrokenTreeInfo> {
        let coords = self.tree_cell_index.remove(&block_cell)?;
        if coords.is_empty() {
            return None;
        }

        let mut trunk_n = 0usize;
        let mut branch_n = 0usize;
        let mut foliage_n = 0usize;
        let mut local_leaf_tile: Option<u8> = None;
        let mut shaken_leaves: Vec<(Vec3, u8)> = Vec::with_capacity(14);

        for g in coords {
            if let Some(tv) = self.tree_voxels.remove(&g) {
                match tv.part {
                    TreePart::Trunk => trunk_n += 1,
                    TreePart::Branch => branch_n += 1,
                    TreePart::Foliage => {
                        foliage_n += 1;
                        local_leaf_tile.get_or_insert(tv.tile);
                        if shaken_leaves.len() < 8 {
                            let wp = (g.as_vec3() + 0.5) * TREE_VOXEL_SIZE;
                            shaken_leaves.push((wp, tv.tile));
                        }
                    }
                }
            }
        }

        // O(1) probe 1..=2 cells above struck branch/trunk for disturbed canopy leaves (< 0.05 ms!)
        'scan: for dy in 1..=2 {
            let c = block_cell + IVec3::new(0, dy, 0);
            if let Some(c_coords) = self.tree_cell_index.get(&c) {
                for &g in c_coords.iter().step_by(8) {
                    if let Some(tv) = self.tree_voxels.get(&g) {
                        if tv.part == TreePart::Foliage {
                            local_leaf_tile.get_or_insert(tv.tile);
                            let wp = (g.as_vec3() + Vec3::new(0.5, 0.1, 0.5)) * TREE_VOXEL_SIZE;
                            shaken_leaves.push((wp, tv.tile));
                            if shaken_leaves.len() >= 8 {
                                break 'scan;
                            }
                        }
                    }
                }
            }
        }

        let dominant_part = if trunk_n > 0 && trunk_n >= branch_n {
            TreePart::Trunk
        } else if branch_n > 0 {
            TreePart::Branch
        } else if foliage_n > 0 {
            TreePart::Foliage
        } else {
            TreePart::Branch
        };
        let leaf_tile = local_leaf_tile.unwrap_or(tiles::LEAF_EMERALD);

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
            return Some(BrokenTreeInfo {
                dominant_part,
                leaf_tile,
                shaken_leaves,
            });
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

        Some(BrokenTreeInfo {
            dominant_part,
            leaf_tile,
            shaken_leaves,
        })
    }

    /// Deterministically picks one exposed underside canopy leaf within `radius_blocks` of `center`
    /// for gentle ambient falling leaf drift without scanning the whole forest.
    pub fn sample_canopy_leaf(
        &self,
        seed: u32,
        center: Vec3,
        radius_blocks: i32,
    ) -> Option<(Vec3, u8)> {
        if self.tree_cell_index.is_empty() {
            return None;
        }
        let base_c = center.floor().as_ivec3();
        let r = radius_blocks.clamp(4, 24);
        let mut h = seed.wrapping_mul(0x9E37_79B9);
        for attempt in 0..24u32 {
            h ^= h.wrapping_add(attempt.wrapping_mul(73_856_093)) << 13;
            h ^= h >> 17;
            h = h.wrapping_mul(0xBF58_476D);
            let dx = ((h as i32).rem_euclid(2 * r + 1)) - r;
            let dz = (((h >> 10) as i32).rem_euclid(2 * r + 1)) - r;
            let dy = 2 + (((h >> 20) as i32).rem_euclid(14));
            let cell = base_c + IVec3::new(dx, dy, dz);
            let Some(coords) = self.tree_cell_index.get(&cell) else {
                continue;
            };
            if coords.is_empty() {
                continue;
            }
            let start = (h as usize) % coords.len();
            for step in 0..coords.len().min(6) {
                let g = coords[(start + step) % coords.len()];
                if let Some(tv) = self.tree_voxels.get(&g) {
                    if tv.part == TreePart::Foliage
                        && !self.tree_voxels.contains_key(&(g - IVec3::Y))
                    {
                        let pos = (g.as_vec3() + Vec3::new(0.5, 0.12, 0.5)) * TREE_VOXEL_SIZE;
                        return Some((pos, tv.tile));
                    }
                }
            }
        }
        None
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

    /// Groups cached opaque tree bucket meshes into frustum-cullable 32x32 m horizontal regions
    /// `(block_x.div_euclid(32), block_z.div_euclid(32))` with exact tight vertex AABBs (`min`, `max`).
    pub fn build_opaque_regions(&self) -> Vec<PropRegionMesh> {
        const BUCKETS_PER_REGION: i32 = PROP_REGION_SIZE / TREE_BUCKET_SIZE;
        let mut counts: BTreeMap<(i32, i32), (usize, usize)> = BTreeMap::new();
        for (&bkey, bucket) in &self.tree_buckets {
            if bucket.indices.is_empty() || bucket.vertices.is_empty() {
                continue;
            }
            let rkey = (
                bkey.x.div_euclid(BUCKETS_PER_REGION),
                bkey.z.div_euclid(BUCKETS_PER_REGION),
            );
            let entry = counts.entry(rkey).or_insert((0, 0));
            entry.0 += bucket.vertices.len();
            entry.1 += bucket.indices.len();
        }
        if counts.is_empty() {
            return Vec::new();
        }

        let mut regions: HashMap<(i32, i32), PropRegionMesh> =
            HashMap::with_capacity(counts.len());
        for (&rkey, &(v_cap, i_cap)) in &counts {
            regions.insert(
                rkey,
                PropRegionMesh {
                    min: Vec3::splat(f32::INFINITY),
                    max: Vec3::splat(f32::NEG_INFINITY),
                    vertices: Vec::with_capacity(v_cap),
                    indices: Vec::with_capacity(i_cap),
                },
            );
        }

        for (&bkey, bucket) in &self.tree_buckets {
            if bucket.indices.is_empty() || bucket.vertices.is_empty() {
                continue;
            }
            let rkey = (
                bkey.x.div_euclid(BUCKETS_PER_REGION),
                bkey.z.div_euclid(BUCKETS_PER_REGION),
            );
            if let Some(region) = regions.get_mut(&rkey) {
                let base = region.vertices.len() as u32;
                for v in &bucket.vertices {
                    let p = Vec3::from_array(v.pos);
                    region.min = region.min.min(p);
                    region.max = region.max.max(p);
                }
                region.vertices.extend_from_slice(&bucket.vertices);
                region
                    .indices
                    .extend(bucket.indices.iter().map(|&idx| base + idx));
            }
        }

        counts
            .keys()
            .filter_map(|rkey| regions.remove(rkey))
            .filter(|r| !r.indices.is_empty() && r.min.is_finite() && r.max.is_finite())
            .collect()
    }

    /// Groups cached alpha-cutout ground flora bucket meshes into frustum-cullable 32x32 m horizontal
    /// regions `(block_x.div_euclid(32), block_z.div_euclid(32))` with exact tight vertex AABBs.
    pub fn build_cutout_regions(&self) -> Vec<PropRegionMesh> {
        const BUCKETS_PER_REGION: i32 = PROP_REGION_SIZE / FLORA_BUCKET_SIZE;
        let mut counts: BTreeMap<(i32, i32), (usize, usize)> = BTreeMap::new();
        for (&bkey, bucket) in &self.flora_buckets {
            if bucket.indices.is_empty() || bucket.vertices.is_empty() {
                continue;
            }
            let rkey = (
                bkey.0.div_euclid(BUCKETS_PER_REGION),
                bkey.1.div_euclid(BUCKETS_PER_REGION),
            );
            let entry = counts.entry(rkey).or_insert((0, 0));
            entry.0 += bucket.vertices.len();
            entry.1 += bucket.indices.len();
        }
        if counts.is_empty() {
            return Vec::new();
        }

        let mut regions: HashMap<(i32, i32), PropRegionMesh> =
            HashMap::with_capacity(counts.len());
        for (&rkey, &(v_cap, i_cap)) in &counts {
            regions.insert(
                rkey,
                PropRegionMesh {
                    min: Vec3::splat(f32::INFINITY),
                    max: Vec3::splat(f32::NEG_INFINITY),
                    vertices: Vec::with_capacity(v_cap),
                    indices: Vec::with_capacity(i_cap),
                },
            );
        }

        for (&bkey, bucket) in &self.flora_buckets {
            if bucket.indices.is_empty() || bucket.vertices.is_empty() {
                continue;
            }
            let rkey = (
                bkey.0.div_euclid(BUCKETS_PER_REGION),
                bkey.1.div_euclid(BUCKETS_PER_REGION),
            );
            if let Some(region) = regions.get_mut(&rkey) {
                let base = region.vertices.len() as u32;
                for v in &bucket.vertices {
                    let p = Vec3::from_array(v.pos);
                    region.min = region.min.min(p);
                    region.max = region.max.max(p);
                }
                region.vertices.extend_from_slice(&bucket.vertices);
                region
                    .indices
                    .extend(bucket.indices.iter().map(|&idx| base + idx));
            }
        }

        counts
            .keys()
            .filter_map(|rkey| regions.remove(rkey))
            .filter(|r| !r.indices.is_empty() && r.min.is_finite() && r.max.is_finite())
            .collect()
    }

    /// Rebuilds the 100% neighbor-culled, zero-Z-fighting, micro-AO mesh into per-bucket caches,
    /// packs `opaque_vertices`/`opaque_indices`, builds `colliders`, and packs ground flora buckets.
    pub fn rebuild_tree_geometry(&mut self) {
        self.rebuild_tree_geometry_with_sky(&|_| 15);
    }

    /// Rebuilds tree & ground flora geometry using a real-world skylight sampler `sky_fn(block_cell) -> 0..=15` (L1).
    pub fn rebuild_tree_geometry_with_sky(&mut self, sky_fn: &dyn Fn(IVec3) -> u8) {
        // Remove any disconnected floating 1-2 voxel leaf specks before indexing/meshing
        self.prune_orphan_foliage();

        self.tree_cell_index.clear();
        self.tree_buckets.clear();
        self.colliders.clear();
        self.collider_cell_to_slot.clear();
        self.collider_slot_to_cell.clear();

        // 1. Build 1m-cell spatial index, 4x4x4m bucket membership, and solid bark colliders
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
            let (verts, idxs) = self.build_tree_bucket_mesh_with_sky(key, sky_fn);
            if let Some(bucket) = self.tree_buckets.get_mut(&key) {
                bucket.vertices = verts;
                bucket.indices = idxs;
            }
        }

        // 3. Stitch cached bucket slices tightly into flat `opaque_vertices`/`opaque_indices`
        self.repack_opaque_from_buckets();

        // 4. Pack ground flora buckets tightly with real skylight
        self.rebuild_flora_geometry_with_sky(sky_fn);
    }

    /// Refreshes skylight on ALL existing tree & ground flora buckets without rebuilding spatial indices.
    pub fn refresh_all_sky(&mut self, sky_fn: &dyn Fn(IVec3) -> u8) {
        let keys: Vec<IVec3> = self.tree_buckets.keys().copied().collect();
        for key in keys {
            let (verts, idxs) = self.build_tree_bucket_mesh_with_sky(key, sky_fn);
            if let Some(bucket) = self.tree_buckets.get_mut(&key) {
                bucket.vertices = verts;
                bucket.indices = idxs;
            }
        }
        self.repack_opaque_from_buckets();
        self.rebuild_flora_geometry_with_sky(sky_fn);
    }

    /// Incrementally re-meshes ONLY tree & flora buckets near `center_block` when nearby overhead blocks
    /// are placed or broken (L1). Returns `true` if any prop bucket changed.
    pub fn refresh_sky_around(
        &mut self,
        center_block: IVec3,
        horiz_radius: i32,
        sky_fn: &dyn Fn(IVec3) -> u8,
    ) -> bool {
        let mut touched = false;
        let tree_keys: Vec<IVec3> = self
            .tree_buckets
            .keys()
            .copied()
            .filter(|bkey| {
                let bx0 = bkey.x * TREE_BUCKET_SIZE;
                let bz0 = bkey.z * TREE_BUCKET_SIZE;
                let by0 = bkey.y * TREE_BUCKET_SIZE;
                bx0 <= center_block.x + horiz_radius
                    && bx0 + TREE_BUCKET_SIZE - 1 >= center_block.x - horiz_radius
                    && bz0 <= center_block.z + horiz_radius
                    && bz0 + TREE_BUCKET_SIZE - 1 >= center_block.z - horiz_radius
                    && by0 <= center_block.y + 4
            })
            .collect();
        if !tree_keys.is_empty() {
            touched = true;
            for key in tree_keys {
                self.remesh_and_patch_tree_bucket_with_sky(key, sky_fn);
            }
        }

        let flora_keys: Vec<(i32, i32)> = self
            .flora_buckets
            .keys()
            .copied()
            .filter(|&(fkx, fkz)| {
                let fx0 = fkx * FLORA_BUCKET_SIZE;
                let fz0 = fkz * FLORA_BUCKET_SIZE;
                fx0 <= center_block.x + horiz_radius
                    && fx0 + FLORA_BUCKET_SIZE - 1 >= center_block.x - horiz_radius
                    && fz0 <= center_block.z + horiz_radius
                    && fz0 + FLORA_BUCKET_SIZE - 1 >= center_block.z - horiz_radius
            })
            .collect();
        if !flora_keys.is_empty() {
            touched = true;
            for bkey in flora_keys {
                if let Some(bucket) = self.flora_buckets.get_mut(&bkey) {
                    bucket.vertices.clear();
                    bucket.indices.clear();
                    for &pid in &bucket.plant_ids {
                        if let Some(inst) = self.flora_instances.get(&pid) {
                            let sky = sky_fn(inst.block_cell);
                            emit_flora_instance_geometry(
                                inst,
                                sky,
                                &mut bucket.vertices,
                                &mut bucket.indices,
                            );
                        }
                    }
                }
                if self.flora_buckets_packed {
                    self.patch_flora_bucket(bkey);
                }
            }
            if !self.flora_buckets_packed {
                self.rebuild_flora_geometry_with_sky(sky_fn);
            }
        }

        touched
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

    fn remesh_and_patch_tree_bucket(&mut self, bucket_key: IVec3) {
        self.remesh_and_patch_tree_bucket_with_sky(bucket_key, &|_| 15);
    }

    /// Re-meshes ONLY `bucket_key` into its cached slice and patches `opaque_vertices`/`opaque_indices`
    /// in-place (or appends on rare growth) without touching any other bucket in the world!
    fn remesh_and_patch_tree_bucket_with_sky(
        &mut self,
        bucket_key: IVec3,
        sky_fn: &dyn Fn(IVec3) -> u8,
    ) {
        let (new_verts, new_idxs) = self.build_tree_bucket_mesh_with_sky(bucket_key, sky_fn);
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
    /// using an L1-cache-resident 18x18x18 padded occupancy grid and a cached 6x6x6 1m-cell skylight grid (L1).
    fn build_tree_bucket_mesh_with_sky(
        &self,
        bucket_key: IVec3,
        sky_fn: &dyn Fn(IVec3) -> u8,
    ) -> (Vec<VoxelVertex>, Vec<u32>) {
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

        // Cached 6x6x6 skylight lookup around `c_base - 1 ..= c_base + 4` (array-indexed in hot loop!)
        const SKY_DIM: usize = (TREE_BUCKET_SIZE as usize) + 2;
        let mut sky_cache = [u8::MAX; SKY_DIM * SKY_DIM * SKY_DIM];
        #[inline]
        fn sky_slot(c_base: IVec3, cell: IVec3) -> Option<usize> {
            let sx = cell.x - (c_base.x - 1);
            let sy = cell.y - (c_base.y - 1);
            let sz = cell.z - (c_base.z - 1);
            if (0..SKY_DIM as i32).contains(&sx)
                && (0..SKY_DIM as i32).contains(&sy)
                && (0..SKY_DIM as i32).contains(&sz)
            {
                Some((sx as usize) + SKY_DIM * ((sz as usize) + SKY_DIM * (sy as usize)))
            } else {
                None
            }
        }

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
                    let sky_cell = tree_grid_to_block_cell(g + n);
                    let face_sky = match sky_slot(c_base, sky_cell) {
                        Some(s_idx) => {
                            let cached = sky_cache[s_idx];
                            if cached != u8::MAX {
                                cached
                            } else {
                                let v = sky_fn(sky_cell).min(15);
                                sky_cache[s_idx] = v;
                                v
                            }
                        }
                        None => sky_fn(sky_cell).min(15),
                    };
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
                            face_sky,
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

    /// Prunes any isolated floating foliage micro-voxels (0 orthogonal neighbors, iterated twice to
    /// also clean tiny detached 2-voxel specks) so every canopy silhouette stays lush and cohesive.
    fn prune_orphan_foliage(&mut self) {
        for _ in 0..2 {
            let orphans: Vec<IVec3> = self
                .tree_voxels
                .iter()
                .filter_map(|(&g, &tv)| {
                    if !tv.is_foliage {
                        return None;
                    }
                    let neighbors = FACE_NORMALS
                        .iter()
                        .filter(|&&n| self.tree_voxels.contains_key(&(g + n)))
                        .count();
                    if neighbors == 0 {
                        Some(g)
                    } else {
                        None
                    }
                })
                .collect();
            if orphans.is_empty() {
                break;
            }
            for g in orphans {
                self.tree_voxels.remove(&g);
            }
        }
    }

    /// Inserts a micro-voxel respecting hierarchy: Trunk > Branch > Foliage so sturdy limbs
    /// never vanish beneath foliage passes or get overwritten by thinner twigs!
    #[inline]
    fn set_tree_voxel(&mut self, g: IVec3, tv: TreeVoxel) {
        if g.y < 16 * TREE_CELL_DIV {
            return;
        }
        if let Some(existing) = self.tree_voxels.get(&g) {
            if tv.part.priority() < existing.part.priority() {
                return;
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

        for i in 0..=steps {
            let t = i as f32 / steps as f32;
            let p = a.lerp(b, t);
            let r = radius_a + (radius_b - radius_a) * t;
            let part = if r >= 0.245 {
                TreePart::Trunk
            } else {
                TreePart::Branch
            };
            let tv = TreeVoxel {
                tile,
                is_foliage: false,
                part,
            };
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

    /// Stamps a flattened horizontal botanical foliage pad (`ry = ~0.54 * rx`) with a slightly
    /// flatter underside (keeping spreading boughs clearly visible below), a softly domed sunlit
    /// upper crown, organic silhouette edge wobble, and subtle connected rim leaf tips.
    #[allow(clippy::too_many_arguments)]
    fn stamp_foliage_pad(
        &mut self,
        center: Vec3,
        rx: f32,
        ry: f32,
        rz: f32,
        sunlit_tile: u8,
        mid_tile: u8,
        shadow_tile: u8,
        tendril_chance: f32,
        rng: &mut Rng,
    ) {
        let g_min = world_to_tree_grid(center - Vec3::new(rx * 1.12, ry * 1.15, rz * 1.12));
        let g_max = world_to_tree_grid(center + Vec3::new(rx * 1.12, ry * 1.18, rz * 1.12));
        let phase_x = rng.range(0.0, 100.0);
        let phase_z = rng.range(0.0, 100.0);
        let inv_rx = 1.0 / rx.max(0.25);
        let inv_rz = 1.0 / rz.max(0.25);
        let inv_ry_up = 1.0 / (ry * 1.10).max(0.25);
        let inv_ry_dn = 1.0 / (ry * 0.78).max(0.25);

        for gy in g_min.y..=g_max.y {
            for gz in g_min.z..=g_max.z {
                for gx in g_min.x..=g_max.x {
                    let wp = (Vec3::new(gx as f32, gy as f32, gz as f32) + 0.5) * TREE_VOXEL_SIZE;
                    let d = wp - center;
                    let nx = d.x * inv_rx;
                    let ny = if d.y >= 0.0 {
                        d.y * inv_ry_up
                    } else {
                        d.y * inv_ry_dn
                    };
                    let nz = d.z * inv_rz;
                    let dist_sq = nx * nx + ny * ny + nz * nz;

                    let wobble = ((gx as f32 * 0.62 + phase_x).sin()
                        * (gz as f32 * 0.62 + phase_z).cos()
                        + (gy as f32 * 0.90 + phase_x * 0.45).sin() * 0.65)
                        * 0.16;
                    if dist_sq + wobble > 0.93 {
                        continue;
                    }
                    // Gentle feathery silhouette edges while keeping core pad cohesive
                    let cell_h = ((gx.wrapping_mul(73856093))
                        ^ (gy.wrapping_mul(19349663))
                        ^ (gz.wrapping_mul(83492791))) as u32;
                    if dist_sq > 0.76 && (cell_h % 8 == 0) {
                        continue;
                    }

                    // Sunlit upper crown, dappled mid-zone, shaded botanical underside
                    let tile = if d.y < -ry * 0.16 {
                        if cell_h % 5 == 0 {
                            mid_tile
                        } else {
                            shadow_tile
                        }
                    } else if d.y > ry * 0.14 {
                        if cell_h % 5 == 0 {
                            mid_tile
                        } else {
                            sunlit_tile
                        }
                    } else if cell_h % 3 == 0 {
                        mid_tile
                    } else {
                        sunlit_tile
                    };

                    self.set_tree_voxel(
                        IVec3::new(gx, gy, gz),
                        TreeVoxel {
                            tile,
                            is_foliage: true,
                            part: TreePart::Foliage,
                        },
                    );

                    // Delicate hanging leaf tips dropping cleanly from the connected outer rim
                    if d.y < -ry * 0.10
                        && dist_sq > 0.42
                        && dist_sq < 0.78
                        && rng.f32() < tendril_chance
                    {
                        let drop = 1 + (rng.next_u32() % 2) as i32;
                        for k in 1..=drop {
                            self.set_tree_voxel(
                                IVec3::new(gx, gy - k, gz),
                                TreeVoxel {
                                    tile: shadow_tile,
                                    is_foliage: true,
                                    part: TreePart::Foliage,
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
        let trunk_h = rng.range(4.2, 5.4);
        let curve_ang = rng.range(0.0, std::f32::consts::TAU);
        let curve_dir = Vec3::new(curve_ang.cos(), 0.0, curve_ang.sin());
        let curve_perp = Vec3::new(-curve_ang.sin(), 0.0, curve_ang.cos());
        let lean = curve_dir * rng.range(0.28, 0.56) + curve_perp * rng.range(-0.22, 0.22);
        let s_amp = rng.range(0.20, 0.34);

        // 5-6 sculpted buttress roots flaring organically out from a 0.72m ground flare collar
        let root_count = 5 + (rng.next_u32() % 2) as usize;
        let root_phase = rng.range(0.0, std::f32::consts::TAU);
        for i in 0..root_count {
            let ang = root_phase
                + (i as f32) * (std::f32::consts::TAU / root_count as f32)
                + rng.range(-0.22, 0.22);
            let dir = Vec3::new(ang.cos(), 0.0, ang.sin());
            let reach = rng.range(1.08, 1.52);
            let knee = base + dir * (reach * 0.48) + Vec3::Y * rng.range(0.38, 0.58);
            let toe = base + dir * reach + Vec3::Y * 0.08;
            self.stamp_branch_tube(base + dir * 0.22 + Vec3::Y * 1.10, knee, 0.32, 0.21, bark);
            self.stamp_branch_tube(knee, toe, 0.21, 0.13, bark);
        }

        // Smooth 0.72m buttress root flare tapering cleanly into the 0.42m lower trunk
        self.stamp_branch_tube(base + Vec3::Y * 0.06, base + Vec3::Y * 0.42, 0.72, 0.56, bark);
        self.stamp_branch_tube(base + Vec3::Y * 0.40, base + Vec3::Y * 0.92, 0.56, 0.42, bark);

        // S-curved trunk tapering smoothly from 0.42m -> 0.25m into the primary crown fork
        let steps = 7;
        let mut prev = base + Vec3::Y * 0.88;
        for s in 1..=steps {
            let t = s as f32 / steps as f32;
            let t_prev = (s - 1) as f32 / steps as f32;
            let y = 0.88 + (trunk_h - 0.88) * t;
            let s_bend = curve_dir * (t * std::f32::consts::TAU * 0.82).sin() * s_amp
                + curve_perp * (t * std::f32::consts::PI).sin() * (s_amp * 0.55);
            let next = base + Vec3::Y * y + lean * (t * t) + s_bend;
            let r0 = 0.42 + (0.25 - 0.42) * t_prev;
            let r1 = 0.42 + (0.25 - 0.42) * t;
            self.stamp_branch_tube(prev, next, r0, r1, bark);
            prev = next;
        }
        let crown_base = prev;

        let leaf_sun = tiles::LEAF_LIME;
        let leaf_mid = tiles::LEAF_EMERALD;
        let leaf_shadow = tiles::LEAF_EMERALD;

        // 5-6 crooked spreading primary & secondary boughs extending visibly under the canopy
        let bough_count = 5 + (rng.next_u32() % 2) as usize;
        let bough_phase = rng.range(0.0, std::f32::consts::TAU);
        for b in 0..bough_count {
            let ang = bough_phase
                + (b as f32) * (std::f32::consts::TAU / bough_count as f32)
                + rng.range(-0.24, 0.24);
            let dir = Vec3::new(ang.cos(), 0.0, ang.sin());
            let perp = Vec3::new(-ang.sin(), 0.0, ang.cos());
            let reach = rng.range(2.95, 4.25);
            let rise = rng.range(1.65, 2.75);
            let start = crown_base + Vec3::Y * rng.range(-0.48, 0.16);

            let elbow = start
                + dir * (reach * 0.48)
                + perp * rng.range(-0.42, 0.42)
                + Vec3::Y * (rise * 0.42);
            let tip = start + dir * reach + perp * rng.range(-0.28, 0.28) + Vec3::Y * rise;
            self.stamp_branch_tube(start, elbow, 0.24, 0.17, bark);
            self.stamp_branch_tube(elbow, tip, 0.17, 0.12, bark);

            // Outer crooked secondary bough curving laterally to open airy windows between pads
            let fork_sign = if b % 2 == 0 { 1.0 } else { -1.0 };
            let fork_ang = ang + fork_sign * rng.range(0.46, 0.80);
            let fork_dir = Vec3::new(fork_ang.cos(), 0.0, fork_ang.sin());
            let fork_tip = elbow
                + fork_dir * rng.range(1.35, 2.05)
                + Vec3::Y * rng.range(0.95, 1.55);
            self.stamp_branch_tube(elbow, fork_tip, 0.15, 0.10, bark);

            // Ascending inner secondary twig lifting a staggered upper pad
            let upper_ang = ang - fork_sign * rng.range(0.22, 0.50);
            let upper_tip = elbow.lerp(tip, 0.42)
                + Vec3::new(upper_ang.cos(), 0.0, upper_ang.sin()) * rng.range(0.85, 1.35)
                + Vec3::Y * rng.range(1.25, 1.85);
            self.stamp_branch_tube(elbow.lerp(tip, 0.35), upper_tip, 0.13, 0.10, bark);

            // Flattened horizontal botanical foliage pads (ry = 0.54 * rx) elevated slightly above
            // boughs so dark crooked limbs remain clearly visible from underneath!
            let tip_rx = rng.range(1.65, 2.02);
            let tip_rz = tip_rx * rng.range(0.86, 1.14);
            self.stamp_foliage_pad(
                tip + Vec3::Y * 0.36,
                tip_rx,
                tip_rx * 0.54,
                tip_rz,
                leaf_sun,
                leaf_mid,
                leaf_shadow,
                0.05,
                rng,
            );

            let fork_rx = rng.range(1.28, 1.62);
            let fork_rz = fork_rx * rng.range(0.86, 1.14);
            self.stamp_foliage_pad(
                fork_tip + Vec3::Y * 0.34,
                fork_rx,
                fork_rx * 0.54,
                fork_rz,
                leaf_sun,
                leaf_mid,
                leaf_shadow,
                0.04,
                rng,
            );

            let upper_rx = rng.range(1.15, 1.46);
            let upper_rz = upper_rx * rng.range(0.88, 1.12);
            self.stamp_foliage_pad(
                upper_tip + Vec3::Y * 0.30,
                upper_rx,
                upper_rx * 0.54,
                upper_rz,
                leaf_sun,
                leaf_mid,
                leaf_shadow,
                0.03,
                rng,
            );
        }

        // Central crooked leader rising cleanly to anchor two airy tiered crown pads
        let leader_mid = crown_base
            + curve_perp * rng.range(-0.35, 0.35)
            + Vec3::Y * rng.range(1.35, 1.85);
        let leader_top = leader_mid
            + curve_dir * rng.range(-0.45, 0.45)
            + Vec3::Y * rng.range(1.15, 1.60);
        self.stamp_branch_tube(crown_base - Vec3::Y * 0.18, leader_mid, 0.21, 0.15, bark);
        self.stamp_branch_tube(leader_mid, leader_top, 0.15, 0.11, bark);

        let crown_rx = rng.range(2.05, 2.45);
        self.stamp_foliage_pad(
            leader_top + Vec3::Y * 0.18,
            crown_rx,
            crown_rx * 0.54,
            crown_rx * rng.range(0.88, 1.12),
            leaf_sun,
            leaf_mid,
            leaf_shadow,
            0.04,
            rng,
        );

        let crest_rx = rng.range(1.35, 1.68);
        self.stamp_foliage_pad(
            leader_top + curve_dir * rng.range(-0.45, 0.45) + Vec3::Y * 1.15,
            crest_rx,
            crest_rx * 0.54,
            crest_rx * rng.range(0.88, 1.12),
            leaf_sun,
            leaf_mid,
            leaf_shadow,
            0.02,
            rng,
        );
    }

    fn stamp_slender_birch(&mut self, base: Vec3, rng: &mut Rng) {
        let bark = tiles::BIRCH_BARK;
        let height = rng.range(11.8, 17.0);
        let lean = Vec3::new(rng.range(-0.62, 0.62), 0.0, rng.range(-0.62, 0.62));
        let sway = Vec3::new(rng.range(-0.32, 0.32), 0.0, rng.range(-0.32, 0.32));
        let twin_trunk = rng.f32() < 0.30;

        let tv_bark = TreeVoxel {
            tile: bark,
            is_foliage: false,
            part: TreePart::Trunk,
        };
        let tv_root_foot = TreeVoxel {
            tile: tiles::BRANCH_BARK,
            is_foliage: false,
            part: TreePart::Branch,
        };

        let h_steps = (height / TREE_VOXEL_SIZE).round() as i32;
        let base_g = world_to_tree_grid(base);

        // Subtle flared root buttresses anchoring the graceful white-bark birch cleanly into the turf
        let root_offsets: [(IVec3, IVec3); 4] = [
            (IVec3::new(-1, 0, 0), IVec3::new(-1, 1, 0)),
            (IVec3::new(2, 0, 1), IVec3::new(2, 1, 1)),
            (IVec3::new(0, 0, -1), IVec3::new(0, 1, -1)),
            (IVec3::new(1, 0, 2), IVec3::new(1, 1, 2)),
        ];
        for (idx, &(foot, collar)) in root_offsets.iter().enumerate() {
            if idx < 3 || rng.f32() < 0.72 {
                self.set_tree_voxel(base_g + foot, tv_root_foot);
                self.set_tree_voxel(base_g + collar, tv_bark);
                let toe_dir = IVec3::new(foot.x.clamp(-1, 1), 0, foot.z.clamp(-1, 1));
                if rng.f32() < 0.55 {
                    self.set_tree_voxel(base_g + foot + toe_dir, tv_root_foot);
                }
            }
        }

        // Graceful gently curving primary birch trunk (curves smoothly above chest height)
        let trunk_offset = |t: f32| -> Vec3 {
            let curve = t * t;
            lean * curve + sway * (t * std::f32::consts::PI).sin() * curve
        };

        for dy in 0..=h_steps {
            let t = dy as f32 / h_steps.max(1) as f32;
            let off = trunk_offset(t);
            let ox = (off.x / TREE_VOXEL_SIZE).round() as i32;
            let oz = (off.z / TREE_VOXEL_SIZE).round() as i32;
            let cx = base_g.x + ox;
            let cy = base_g.y + dy;
            let cz = base_g.z + oz;

            if t < 0.74 {
                for dz in 0..=1 {
                    for dx in 0..=1 {
                        self.set_tree_voxel(IVec3::new(cx + dx, cy, cz + dz), tv_bark);
                    }
                }
            } else {
                self.set_tree_voxel(IVec3::new(cx, cy, cz), tv_bark);
            }
        }

        // Airy layered LEAF_LIME & LEAF_AUTUMN feathery crown palette
        let golden = rng.f32() < 0.54;
        let leaf_sun = if golden {
            tiles::LEAF_AUTUMN
        } else {
            tiles::LEAF_LIME
        };
        let leaf_mid = if golden {
            tiles::LEAF_LIME
        } else {
            tiles::LEAF_AUTUMN
        };
        let leaf_shadow = if golden {
            tiles::LEAF_LIME
        } else {
            tiles::LEAF_EMERALD
        };

        // Delicate rising twigs & airy layered feathery crown tufts
        let branch_tiers = 9;
        let twist_phase = rng.range(0.0, std::f32::consts::TAU);
        for i in 0..branch_tiers {
            let t = 0.36 + (i as f32 / (branch_tiers - 1) as f32) * 0.58;
            let attach = base + Vec3::new(0.25, height * t, 0.25) + trunk_offset(t);
            let ang = twist_phase + (i as f32) * 2.39996 + rng.range(-0.24, 0.24);
            let dir = Vec3::new(ang.cos(), 0.0, ang.sin());
            let reach = rng.range(1.18, 2.20) * (1.14 - 0.52 * (t - 0.36));
            let rise = rng.range(0.95, 1.65) * (1.06 - 0.28 * (t - 0.36));
            let mid = attach + dir * (reach * 0.54) + Vec3::Y * (rise * 0.46);
            let tip = attach + dir * reach + Vec3::Y * rise;

            self.stamp_branch_tube(attach, mid, 0.12, 0.10, tiles::BRANCH_BARK);
            self.stamp_branch_tube(mid, tip, 0.10, 0.09, tiles::BRANCH_BARK);

            // Delicate upward side-twig for airy feathery silhouette
            let sub_ang = ang + if i % 2 == 0 { 0.58 } else { -0.58 };
            let sub_tip = mid
                + Vec3::new(sub_ang.cos(), 0.0, sub_ang.sin()) * (reach * 0.45)
                + Vec3::Y * rng.range(0.55, 0.95);
            self.stamp_branch_tube(mid, sub_tip, 0.10, 0.09, tiles::BRANCH_BARK);

            let tip_rx = rng.range(0.92, 1.32) * (1.08 - 0.22 * (t - 0.36));
            self.stamp_foliage_pad(
                tip + Vec3::Y * 0.18,
                tip_rx,
                tip_rx * 0.52,
                tip_rx * rng.range(0.84, 1.16),
                leaf_sun,
                leaf_mid,
                leaf_shadow,
                0.05,
                rng,
            );

            let sub_rx = rng.range(0.76, 1.04);
            self.stamp_foliage_pad(
                sub_tip + Vec3::Y * 0.16,
                sub_rx,
                sub_rx * 0.52,
                sub_rx * rng.range(0.85, 1.15),
                leaf_sun,
                leaf_mid,
                leaf_shadow,
                0.03,
                rng,
            );
        }

        // Graceful airy birch summit crown
        let top = base + Vec3::new(0.25, height + 0.35, 0.25) + trunk_offset(1.0);
        let top_rx = rng.range(1.38, 1.68);
        self.stamp_foliage_pad(
            top,
            top_rx,
            top_rx * 0.56,
            top_rx * rng.range(0.88, 1.12),
            leaf_sun,
            leaf_mid,
            leaf_shadow,
            0.04,
            rng,
        );
        self.stamp_foliage_pad(
            top + Vec3::Y * 0.92,
            0.88,
            0.54,
            0.86,
            leaf_sun,
            leaf_mid,
            leaf_shadow,
            0.02,
            rng,
        );

        // ~30% chance graceful twin-trunked companion white-bark birch rising from the same root base!
        if twin_trunk {
            let sister_ang = rng.range(0.0, std::f32::consts::TAU);
            let sister_dir = Vec3::new(sister_ang.cos(), 0.0, sister_ang.sin());
            let sister_h = height * rng.range(0.72, 0.86);
            let sister_reach = rng.range(1.05, 1.65);

            let s_steps = 8;
            let mut s_prev = base + Vec3::new(0.25, 0.25, 0.25) + sister_dir * 0.22;
            let sister_pos = |t: f32| -> Vec3 {
                let arch = t.powf(0.78);
                base + Vec3::new(0.25, 0.25 + sister_h * t, 0.25)
                    + sister_dir * (0.22 + sister_reach * arch)
                    + lean * (t * t * 0.35)
            };
            for s in 1..=s_steps {
                let t0 = (s - 1) as f32 / s_steps as f32;
                let t1 = s as f32 / s_steps as f32;
                let s_next = sister_pos(t1);
                let r0 = 0.23 + (0.11 - 0.23) * t0;
                let r1 = 0.23 + (0.11 - 0.23) * t1;
                self.stamp_branch_tube(s_prev, s_next, r0, r1, bark);
                s_prev = s_next;
            }

            let sister_branches = 5;
            for j in 0..sister_branches {
                let t = 0.44 + (j as f32 / (sister_branches - 1) as f32) * 0.50;
                let attach = sister_pos(t);
                // Bias sister twigs gently outward away from the primary trunk
                let ang = sister_ang + rng.range(-1.35, 1.35);
                let dir = Vec3::new(ang.cos(), 0.0, ang.sin());
                let reach = rng.range(1.05, 1.65) * (1.08 - 0.36 * (t - 0.44));
                let tip = attach + dir * reach + Vec3::Y * rng.range(0.75, 1.25);
                self.stamp_branch_tube(attach, tip, 0.10, 0.09, tiles::BRANCH_BARK);
                let tuft_rx = rng.range(0.84, 1.18);
                self.stamp_foliage_pad(
                    tip + Vec3::Y * 0.16,
                    tuft_rx,
                    tuft_rx * 0.52,
                    tuft_rx * rng.range(0.86, 1.14),
                    leaf_sun,
                    leaf_mid,
                    leaf_shadow,
                    0.04,
                    rng,
                );
            }
            let sister_top = sister_pos(1.0) + Vec3::Y * 0.28;
            self.stamp_foliage_pad(
                sister_top,
                1.18,
                0.66,
                1.12,
                leaf_sun,
                leaf_mid,
                leaf_shadow,
                0.03,
                rng,
            );
        }
    }

    fn stamp_woodland_pine(&mut self, base: Vec3, rng: &mut Rng) {
        let height = rng.range(11.8, 16.0);
        let h_steps = (height / TREE_VOXEL_SIZE).round() as i32;
        let base_g = world_to_tree_grid(base);
        let tv_trunk = TreeVoxel {
            tile: tiles::WOOD_SIDE,
            is_foliage: false,
            part: TreePart::Trunk,
        };
        let tv_needle = TreeVoxel {
            tile: tiles::PINE_NEEDLES,
            is_foliage: true,
            part: TreePart::Foliage,
        };
        let tv_needle_tip = TreeVoxel {
            tile: tiles::LEAF_EMERALD,
            is_foliage: true,
            part: TreePart::Foliage,
        };

        // 4-5 sturdy conifer root buttresses flaring smoothly from lower trunk into the ground
        let trunk_center = base + Vec3::new(0.25, 0.0, 0.25);
        let root_count = 4 + (rng.next_u32() % 2) as usize;
        let root_phase = rng.range(0.0, std::f32::consts::TAU);
        for i in 0..root_count {
            let ang = root_phase
                + (i as f32) * (std::f32::consts::TAU / root_count as f32)
                + rng.range(-0.22, 0.22);
            let dir = Vec3::new(ang.cos(), 0.0, ang.sin());
            let reach = rng.range(0.72, 1.04);
            self.stamp_branch_tube(
                trunk_center + dir * 0.14 + Vec3::Y * 0.92,
                trunk_center + dir * reach + Vec3::Y * 0.08,
                0.23,
                0.13,
                tiles::WOOD_SIDE,
            );
        }

        // Tall straight conifer spire trunk tapering cleanly toward the leader tip
        for dy in 0..=h_steps {
            let t = dy as f32 / h_steps.max(1) as f32;
            if t < 0.66 {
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

        // Distinct asymmetric drooping whorl boughs separated by real vertical light gaps!
        let whorl_start = 2.85;
        let whorl_span = (height - 4.15).max(5.5);
        let whorls = 6 + (rng.next_u32() % 2) as usize; // 6-7 crisp separated tiers
        let whorl_phase = rng.range(0.0, std::f32::consts::TAU);
        let max_radius = rng.range(2.55, 3.15);

        for tier in 0..whorls {
            let frac = tier as f32 / (whorls - 1) as f32;
            // Slightly wider gaps on lower-mid trunk, tightening naturally near the spire
            let y_tier = base.y + whorl_start + frac.powf(0.95) * whorl_span;
            let tier_r = max_radius * (1.0 - frac * 0.72);
            let spokes: usize = if frac < 0.45 {
                5
            } else if frac < 0.80 {
                5
            } else {
                4
            };
            let base_ang = whorl_phase + (tier as f32) * 2.39996;

            for s in 0..spokes {
                // Occasional subtle wind-sculpted gap on mid-lower whorls for organic asymmetry
                if tier > 0 && tier < whorls - 1 && spokes >= 5 && s == 4 && rng.f32() < 0.24 {
                    continue;
                }
                let ang = base_ang
                    + (s as f32) * (std::f32::consts::TAU / spokes as f32)
                    + rng.range(-0.28, 0.28);
                let dir = Vec3::new(ang.cos(), 0.0, ang.sin());
                let perp = Vec3::new(-ang.sin(), 0.0, ang.cos());

                let spoke_r = tier_r * rng.range(0.76, 1.24);
                let y_attach = y_tier + rng.range(-0.20, 0.22);
                let droop = (0.48 + 0.34 * (1.0 - frac)) * rng.range(0.75, 1.25);
                let tip_lift = (0.16 + 0.14 * frac) * rng.range(0.80, 1.20);

                let p0 = Vec3::new(base.x + 0.25, y_attach + 0.18, base.z + 0.25);
                let p_sag = Vec3::new(base.x + 0.25, y_attach - droop, base.z + 0.25)
                    + dir * (spoke_r * 0.64)
                    + perp * rng.range(-0.18, 0.18);
                let p_tip = Vec3::new(
                    base.x + 0.25,
                    y_attach - droop + tip_lift,
                    base.z + 0.25,
                ) + dir * spoke_r
                    + perp * rng.range(-0.22, 0.22);

                // Exposed dark conifer limb skeleton supporting each drooping bough
                self.stamp_branch_tube(p0, p_sag, 0.13, 0.10, tiles::BRANCH_BARK);
                self.stamp_branch_tube(p_sag, p_sag.lerp(p_tip, 0.65), 0.10, 0.09, tiles::BRANCH_BARK);

                // Sculpted feathery needle sprays along the drooping bough (narrower vertically
                // so clear vertical light windows open between whorls!)
                let spray_steps = 5;
                for k in 1..=spray_steps {
                    let kt = k as f32 / spray_steps as f32;
                    // Quadratic Bezier along p0 -> p_sag -> p_tip for organic drooping-and-upturned curve
                    let omt = 1.0 - kt;
                    let c = p0 * (omt * omt) + p_sag * (2.0 * omt * kt) + p_tip * (kt * kt)
                        + Vec3::Y * 0.14;
                    let rad_len = (0.56 - 0.16 * frac) * (1.10 - 0.36 * kt);
                    let rad_w = rad_len * 0.78;
                    let rad_y = (rad_len * 0.48).max(0.24);
                    let bound = rad_len.max(rad_w);
                    let g_min = world_to_tree_grid(c - Vec3::new(bound, rad_y, bound));
                    let g_max = world_to_tree_grid(c + Vec3::new(bound, rad_y, bound));

                    for gy in g_min.y..=g_max.y {
                        for gz in g_min.z..=g_max.z {
                            for gx in g_min.x..=g_max.x {
                                let wp = (Vec3::new(gx as f32, gy as f32, gz as f32) + 0.5)
                                    * TREE_VOXEL_SIZE;
                                let d = wp - c;
                                let along = d.dot(dir) / rad_len.max(0.22);
                                let across = d.dot(perp) / rad_w.max(0.22);
                                let vert = d.y / rad_y;
                                let dist_sq = along * along + across * across + vert * vert;
                                if dist_sq <= 0.98 {
                                    let cell_h = ((gx.wrapping_mul(73856093))
                                        ^ (gy.wrapping_mul(19349663))
                                        ^ (gz.wrapping_mul(83492791))) as u32;
                                    let tv = if d.y > 0.04 && kt > 0.65 && (cell_h % 4 == 0) {
                                        tv_needle_tip
                                    } else {
                                        tv_needle
                                    };
                                    self.set_tree_voxel(IVec3::new(gx, gy, gz), tv);
                                }
                            }
                        }
                    }
                }
            }
        }

        // Crisp tapering conifer spire leader tip
        let top_whorl_y = base.y + height - 0.95;
        let spire_ang = whorl_phase + 1.1;
        for s in 0..3 {
            let ang = spire_ang + (s as f32) * (std::f32::consts::TAU / 3.0);
            let dir = Vec3::new(ang.cos(), 0.0, ang.sin());
            let tip = Vec3::new(base.x + 0.25, top_whorl_y + 0.15, base.z + 0.25) + dir * 0.72;
            let mid = Vec3::new(base.x + 0.25, top_whorl_y, base.z + 0.25).lerp(tip, 0.55);
            for pt in [mid, tip] {
                let g = world_to_tree_grid(pt);
                self.set_tree_voxel(g, tv_needle);
                self.set_tree_voxel(g + IVec3::Y, tv_needle);
            }
        }

        let spire = world_to_tree_grid(Vec3::new(base.x + 0.25, base.y + height - 0.25, base.z + 0.25));
        for dy in 0..6 {
            let tv = if dy >= 4 { tv_needle_tip } else { tv_needle };
            self.set_tree_voxel(spire + IVec3::new(0, dy, 0), tv);
            if dy < 3 {
                for off in [IVec3::X, IVec3::NEG_X, IVec3::Z, IVec3::NEG_Z] {
                    self.set_tree_voxel(spire + IVec3::new(0, dy, 0) + off, tv_needle);
                }
            }
        }
    }

    /// Lush Golden-Autumn Maple: sweeping `BRANCH_BARK` limbs rising from flared roots and
    /// crowned with warm vibrant `LEAF_AUTUMN` & `LEAF_LIME` flattened horizontal foliage pads.
    fn stamp_gnarled_snag(&mut self, base: Vec3, rng: &mut Rng) {
        let bark = tiles::BRANCH_BARK;
        let trunk_h = rng.range(3.6, 4.7);
        let curve_ang = rng.range(0.0, std::f32::consts::TAU);
        let curve_dir = Vec3::new(curve_ang.cos(), 0.0, curve_ang.sin());
        let curve_perp = Vec3::new(-curve_ang.sin(), 0.0, curve_ang.cos());
        let lean = curve_dir * rng.range(0.22, 0.45);

        // 5 graceful sweeping roots anchoring the maple into the woodland floor
        let root_count = 5;
        let root_phase = rng.range(0.0, std::f32::consts::TAU);
        for i in 0..root_count {
            let ang = root_phase
                + (i as f32) * (std::f32::consts::TAU / root_count as f32)
                + rng.range(-0.24, 0.24);
            let dir = Vec3::new(ang.cos(), 0.0, ang.sin());
            let reach = rng.range(0.92, 1.32);
            let knee = base + dir * (reach * 0.46) + Vec3::Y * rng.range(0.32, 0.48);
            let toe = base + dir * reach + Vec3::Y * 0.08;
            self.stamp_branch_tube(base + dir * 0.18 + Vec3::Y * 0.90, knee, 0.26, 0.18, bark);
            self.stamp_branch_tube(knee, toe, 0.18, 0.12, bark);
        }

        // Flared lower root collar transitioning into a graceful S-curved maple trunk
        self.stamp_branch_tube(base + Vec3::Y * 0.06, base + Vec3::Y * 0.65, 0.56, 0.36, bark);
        let steps = 6;
        let mut prev = base + Vec3::Y * 0.60;
        for s in 1..=steps {
            let t = s as f32 / steps as f32;
            let t_prev = (s - 1) as f32 / steps as f32;
            let y = 0.60 + (trunk_h - 0.60) * t;
            let s_bend = curve_dir * (t * std::f32::consts::PI * 1.4).sin() * 0.20
                + curve_perp * (t * std::f32::consts::PI).sin() * 0.14;
            let next = base + Vec3::Y * y + lean * (t * t) + s_bend;
            let r0 = 0.36 + (0.22 - 0.36) * t_prev;
            let r1 = 0.36 + (0.22 - 0.36) * t;
            self.stamp_branch_tube(prev, next, r0, r1, bark);
            prev = next;
        }
        let crown_base = prev;

        // Warm golden-autumn maple foliage palette (vibrant amber-gold + sunlit lime highlights)
        let leaf_sun = tiles::LEAF_AUTUMN;
        let leaf_mid = tiles::LEAF_LIME;
        let leaf_shadow = tiles::LEAF_AUTUMN;

        // 5-6 sweeping maple boughs lifting warm horizontal autumn crown pads with airy light windows
        let bough_count = 5 + (rng.next_u32() % 2) as usize;
        let bough_phase = rng.range(0.0, std::f32::consts::TAU);
        for b in 0..bough_count {
            let ang = bough_phase
                + (b as f32) * (std::f32::consts::TAU / bough_count as f32)
                + rng.range(-0.24, 0.24);
            let dir = Vec3::new(ang.cos(), 0.0, ang.sin());
            let perp = Vec3::new(-ang.sin(), 0.0, ang.cos());
            let reach = rng.range(2.45, 3.65);
            let rise = rng.range(1.95, 3.05);
            let start = crown_base + Vec3::Y * rng.range(-0.38, 0.16);

            let mid = start
                + dir * (reach * 0.50)
                + perp * rng.range(-0.32, 0.32)
                + Vec3::Y * (rise * 0.48);
            let tip = start + dir * reach + Vec3::Y * rise;
            self.stamp_branch_tube(start, mid, 0.20, 0.14, bark);
            self.stamp_branch_tube(mid, tip, 0.14, 0.10, bark);

            let fork_sign = if b % 2 == 0 { 1.0 } else { -1.0 };
            let fork_ang = ang + fork_sign * rng.range(0.42, 0.76);
            let fork_tip = mid
                + Vec3::new(fork_ang.cos(), 0.0, fork_ang.sin()) * rng.range(1.15, 1.75)
                + Vec3::Y * rng.range(1.05, 1.65);
            self.stamp_branch_tube(mid, fork_tip, 0.13, 0.10, bark);

            let tip_rx = rng.range(1.48, 1.88);
            self.stamp_foliage_pad(
                tip + Vec3::Y * 0.32,
                tip_rx,
                tip_rx * 0.54,
                tip_rx * rng.range(0.86, 1.14),
                leaf_sun,
                leaf_mid,
                leaf_shadow,
                0.05,
                rng,
            );

            let fork_rx = rng.range(1.18, 1.52);
            self.stamp_foliage_pad(
                fork_tip + Vec3::Y * 0.28,
                fork_rx,
                fork_rx * 0.54,
                fork_rx * rng.range(0.86, 1.14),
                leaf_sun,
                leaf_mid,
                tiles::LEAF_EMERALD,
                0.04,
                rng,
            );
        }

        // Ascending central maple limb + warm layered sunlit autumn crown pads
        let leader_top = crown_base
            + curve_perp * rng.range(-0.30, 0.30)
            + Vec3::Y * rng.range(2.25, 2.95);
        self.stamp_branch_tube(crown_base - Vec3::Y * 0.15, leader_top, 0.18, 0.11, bark);

        let crown_rx = rng.range(1.85, 2.25);
        self.stamp_foliage_pad(
            leader_top + Vec3::Y * 0.24,
            crown_rx,
            crown_rx * 0.54,
            crown_rx * rng.range(0.88, 1.12),
            leaf_sun,
            leaf_mid,
            leaf_shadow,
            0.04,
            rng,
        );

        let crest_rx = rng.range(1.22, 1.52);
        self.stamp_foliage_pad(
            leader_top + curve_dir * rng.range(-0.35, 0.35) + Vec3::Y * 1.12,
            crest_rx,
            crest_rx * 0.54,
            crest_rx * rng.range(0.88, 1.12),
            leaf_sun,
            leaf_mid,
            leaf_shadow,
            0.02,
            rng,
        );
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
        emit_flora_instance_geometry(&inst, 15, &mut bucket.vertices, &mut bucket.indices);

        if self.flora_buckets_packed {
            // Live incremental update of just this ONE flora bucket!
            self.patch_flora_bucket(bkey);
        } else {
            // World-gen fast path: append directly so cutout buffers are immediately usable
            let idx_off = self.cutout_indices.len();
            emit_flora_instance_geometry(&inst, 15, &mut self.cutout_vertices, &mut self.cutout_indices);
            let idx_len = self.cutout_indices.len() - idx_off;
            self.flora_plant_idx_slice.insert(id, (idx_off, idx_len));
        }

        inst
    }

    /// Packs all ground flora column buckets tightly into `cutout_vertices`/`cutout_indices`.
    pub fn rebuild_flora_geometry(&mut self) {
        self.rebuild_flora_geometry_with_sky(&|_| 15);
    }

    /// Re-emits and packs all ground flora column buckets with real propagated skylight (L1).
    pub fn rebuild_flora_geometry_with_sky(&mut self, sky_fn: &dyn Fn(IVec3) -> u8) {
        for bucket in self.flora_buckets.values_mut() {
            bucket.vertices.clear();
            bucket.indices.clear();
            for &pid in &bucket.plant_ids {
                if let Some(inst) = self.flora_instances.get(&pid) {
                    let sky = sky_fn(inst.block_cell);
                    emit_flora_instance_geometry(
                        inst,
                        sky,
                        &mut bucket.vertices,
                        &mut bucket.indices,
                    );
                }
            }
        }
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
                    emit_flora_instance_geometry(
                        other,
                        15,
                        &mut bucket.vertices,
                        &mut bucket.indices,
                    );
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

        // Verify zero floating orphan leaf specks across all tree species
        for (&g, &tv) in &props.tree_voxels {
            if tv.is_foliage {
                let connected = FACE_NORMALS
                    .iter()
                    .any(|&n| props.tree_voxels.contains_key(&(g + n)));
                assert!(
                    connected,
                    "Found floating orphan foliage voxel at {g:?} after rebuild_tree_geometry"
                );
            }
        }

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

        // Verify zero floating orphan leaf specks across all tree species
        for (&g, &tv) in &props.tree_voxels {
            if tv.is_foliage {
                let connected = FACE_NORMALS
                    .iter()
                    .any(|&n| props.tree_voxels.contains_key(&(g + n)));
                assert!(
                    connected,
                    "Found floating orphan foliage voxel at {g:?} after rebuild_tree_geometry"
                );
            }
        }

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

    #[test]
    fn all_tree_species_have_lush_botanical_foliage_and_zero_orphans() {
        for (idx, species) in [
            TreeSpecies::GnarledOak,
            TreeSpecies::SlenderBirch,
            TreeSpecies::WoodlandPine,
            TreeSpecies::GnarledSnag,
        ]
        .into_iter()
        .enumerate()
        {
            let mut props = WoodlandPropMesh::default();
            props.add_tree(Vec3::new(0.0, 16.0, 0.0), species, 700 + idx as u64 * 97);
            props.rebuild_tree_geometry();

            let bark_count = props.tree_voxels.values().filter(|v| !v.is_foliage).count();
            let leaf_count = props.tree_voxels.values().filter(|v| v.is_foliage).count();
            assert!(
                bark_count > 40,
                "{species:?} should have sturdy sculpted bark/branches (got {bark_count})"
            );
            assert!(
                leaf_count > 120,
                "{species:?} must be lush and alive with rich foliage (got {leaf_count})"
            );

            if species == TreeSpecies::GnarledSnag {
                let has_autumn = props
                    .tree_voxels
                    .values()
                    .any(|v| v.is_foliage && v.tile == tiles::LEAF_AUTUMN);
                let has_lime = props
                    .tree_voxels
                    .values()
                    .any(|v| v.is_foliage && v.tile == tiles::LEAF_LIME);
                assert!(
                    has_autumn && has_lime,
                    "GnarledSnag (Golden-Autumn Maple) should mix vibrant LEAF_AUTUMN & LEAF_LIME foliage"
                );
            }

            // Zero disconnected floating orphan foliage voxels
            for (&g, &tv) in &props.tree_voxels {
                if tv.is_foliage {
                    let connected = FACE_NORMALS
                        .iter()
                        .any(|&n| props.tree_voxels.contains_key(&(g + n)));
                    assert!(
                        connected,
                        "{species:?} emitted floating orphan foliage voxel at {g:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn prop_regions_cover_all_indices_with_tight_finite_aabbs() {
        let mut props = WoodlandPropMesh::default();
        let positions = [
            Vec3::new(-44.0, 16.0, -40.0),
            Vec3::new(-12.0, 16.0, 14.0),
            Vec3::new(18.0, 16.0, -18.0),
            Vec3::new(42.0, 16.0, 38.0),
        ];
        let species = [
            TreeSpecies::GnarledOak,
            TreeSpecies::SlenderBirch,
            TreeSpecies::WoodlandPine,
            TreeSpecies::GnarledSnag,
        ];
        for (i, (&pos, &sp)) in positions.iter().zip(species.iter()).enumerate() {
            props.add_tree(pos, sp, 1001 + i as u64 * 53);
            props.add_flora_exact(pos + Vec3::new(4.5, 0.0, 3.5), FloraKind::WoodlandFern, 200 + i as u64);
            props.add_flora_exact(pos + Vec3::new(-3.5, 0.0, -2.5), FloraKind::BluebellCluster, 300 + i as u64);
            props.add_flora_exact(pos + Vec3::new(2.0, 0.0, -4.0), FloraKind::GrassTuft, 400 + i as u64);
            props.add_flora_exact(pos + Vec3::new(-2.0, 0.0, 4.0), FloraKind::ForestMushroom, 500 + i as u64);
        }
        props.rebuild_tree_geometry();

        let validate_regions = |regions: &[PropRegionMesh], expected_idx_total: usize, expected_vert_total: usize, label: &str| {
            assert!(
                regions.len() >= 4,
                "Expected >= 4 distinct 32x32m {label} regions across [-44..42], got {}",
                regions.len()
            );
            let mut sum_idx = 0usize;
            let mut sum_vert = 0usize;
            for r in regions {
                assert!(!r.vertices.is_empty() && !r.indices.is_empty());
                assert!(r.min.is_finite() && r.max.is_finite(), "{label} AABB must be finite");
                assert!(
                    r.min.x <= r.max.x && r.min.y <= r.max.y && r.min.z <= r.max.z,
                    "{label} AABB min <= max violated: {:?} vs {:?}",
                    r.min,
                    r.max
                );

                let mut tight_min = Vec3::splat(f32::INFINITY);
                let mut tight_max = Vec3::splat(f32::NEG_INFINITY);
                for v in &r.vertices {
                    let p = Vec3::from_array(v.pos);
                    assert!(p.is_finite());
                    tight_min = tight_min.min(p);
                    tight_max = tight_max.max(p);
                }
                assert!(
                    (r.min - tight_min).length() < 1e-5 && (r.max - tight_max).length() < 1e-5,
                    "{label} region AABB should tightly bound its vertices"
                );
                let vlen = r.vertices.len() as u32;
                assert!(
                    r.indices.iter().all(|&idx| idx < vlen),
                    "{label} region contains out-of-bounds index"
                );
                sum_idx += r.indices.len();
                sum_vert += r.vertices.len();
            }
            assert_eq!(sum_idx, expected_idx_total, "{label} region indices must cover all active indices");
            assert_eq!(sum_vert, expected_vert_total, "{label} region vertices must cover all active vertices");
        };

        let opaque_regions = props.build_opaque_regions();
        validate_regions(
            &opaque_regions,
            props.opaque_indices.len(),
            props.opaque_vertices.len(),
            "opaque",
        );

        let cutout_regions = props.build_cutout_regions();
        validate_regions(
            &cutout_regions,
            props.cutout_indices.len(),
            props.cutout_vertices.len(),
            "cutout",
        );

        // Break one tree cell and one flora plant, then re-verify region coverage matches exact active indices
        let any_tree_cell = *props.tree_cell_index.keys().next().expect("tree cell");
        assert!(props.break_tree_cell(any_tree_cell));
        let any_flora_id = *props.flora_instances.keys().next().expect("flora id");
        assert!(props.break_flora(any_flora_id).is_some());

        let opaque_after = props.build_opaque_regions();
        let active_opaque: usize = opaque_after.iter().map(|r| r.indices.len()).sum();
        assert_eq!(
            active_opaque,
            props.opaque_indices.len() - props.dead_opaque_indices,
            "Opaque regions after break_tree_cell must match exact active indices"
        );
        for r in &opaque_after {
            assert!(r.min.is_finite() && r.max.is_finite());
            let vlen = r.vertices.len() as u32;
            assert!(r.indices.iter().all(|&idx| idx < vlen));
        }

        let cutout_after = props.build_cutout_regions();
        let active_cutout: usize = cutout_after.iter().map(|r| r.indices.len()).sum();
        assert_eq!(
            active_cutout,
            props.cutout_indices.len() - props.dead_cutout_indices,
            "Cutout regions after break_flora must match exact active indices"
        );
        for r in &cutout_after {
            assert!(r.min.is_finite() && r.max.is_finite());
            let vlen = r.vertices.len() as u32;
            assert!(r.indices.iter().all(|&idx| idx < vlen));
        }
    }

    #[test]
    fn l1_roof_overhead_shades_tree_and_flora_vertices() {
        let mut props = WoodlandPropMesh::default();
        props.add_tree(Vec3::new(0.0, 16.0, 0.0), TreeSpecies::GnarledOak, 77);
        props.add_flora_exact(Vec3::new(4.5, 16.0, 4.5), FloraKind::WoodlandFern, 99);
        props.rebuild_tree_geometry();

        // Darken skylight around x=0..6, z=0..6 and verify BOTH tree & flora pack < 15 sky bits
        props.refresh_all_sky(&|cell| {
            if (0..=6).contains(&cell.x) && (0..=6).contains(&cell.z) {
                3
            } else {
                15
            }
        });
        assert!(!props.opaque_vertices.is_empty());
        assert!(!props.cutout_vertices.is_empty());
        let flora_sky = (props.cutout_vertices[0].packed_meta >> 24) & 0xF;
        assert_eq!(flora_sky, 3, "L1: Ground flora cutout vertex must receive sampled skylight 3");

        let min_tree_sky = props
            .opaque_vertices
            .iter()
            .map(|v| (v.packed_meta >> 24) & 0xF)
            .min()
            .unwrap();
        assert_eq!(
            min_tree_sky, 3,
            "L1: Shaded tree bucket micro-voxel vertices must pack sampled skylight 3"
        );
    }
}
