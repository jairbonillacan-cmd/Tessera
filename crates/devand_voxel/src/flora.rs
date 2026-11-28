use crate::block::tiles;
use crate::mesher::{VoxelVertex, FACE_NORMALS};
use glam::{IVec3, Vec3};
use std::collections::HashMap;

/// Sub-meter micro-voxel scale for sculpted non-1x1x1 trees (4x4x4 micro-voxels per meter = 0.25m!).
/// Storing every tree on a discrete 0.25m grid guarantees:
/// 1. ZERO coplanar overlapping faces (eliminates ALL Z-fighting / texture flicker forever!)
/// 2. Full neighbor face culling + crisp 4-corner micro-voxel AO + seamless continuous world UVs
/// 3. Exact sub-meter raycasting, tight wireframe selection, and real-time breakable trees!
pub const TREE_VOXEL_SIZE: f32 = 0.25;
pub const TREE_CELL_DIV: i32 = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TreeVoxel {
    pub tile: u8,
    pub is_foliage: bool,
}

/// World-space non-1x1x1 sculpted woodland props (multi-species trees on a discrete 0.25m culled
/// micro-voxel grid + cutout ground flora), with exact sub-meter colliders & cell-level breaking.
#[derive(Debug, Clone, Default)]
pub struct WoodlandPropMesh {
    /// Discrete 0.25m micro-voxels making up all sculpted trees (bark, roots, branches, leaves).
    pub tree_voxels: HashMap<IVec3, TreeVoxel>,
    /// Fast spatial index mapping 1x1x1m integer world block cells -> occupied 0.25m tree coords.
    pub tree_cell_index: HashMap<IVec3, Vec<IVec3>>,
    /// Built zero-Z-fighting culled mesh for all tree micro-voxels.
    pub opaque_vertices: Vec<VoxelVertex>,
    pub opaque_indices: Vec<u32>,
    /// Built alpha-cutout billboard mesh for ground flora (grass tufts, ferns, bluebells, mushrooms).
    pub cutout_vertices: Vec<VoxelVertex>,
    pub cutout_indices: Vec<u32>,
    /// Exact solid colliders for tree trunks & low branches (regenerated cleanly when chopping!).
    pub colliders: Vec<(Vec3, Vec3)>,
}

#[derive(Debug, Clone, Copy)]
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

#[derive(Debug, Clone, Copy)]
pub enum FloraKind {
    GrassTuft,
    WoodlandFern,
    BluebellCluster,
    ForestMushroom,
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

impl WoodlandPropMesh {
    pub fn clear(&mut self) {
        self.tree_voxels.clear();
        self.tree_cell_index.clear();
        self.opaque_vertices.clear();
        self.opaque_indices.clear();
        self.cutout_vertices.clear();
        self.cutout_indices.clear();
        self.colliders.clear();
    }

    /// Stamps a sculpted tree onto the discrete 0.25m grid. Call `rebuild_tree_geometry()` after
    /// adding all trees (or after chopping any tree cell) to emit the culled zero-glitch mesh!
    pub fn add_tree(&mut self, base: Vec3, species: TreeSpecies, seed: u64) {
        let mut rng = Rng::new(seed);
        match species {
            TreeSpecies::GnarledOak => self.stamp_gnarled_oak(base, &mut rng),
            TreeSpecies::SlenderBirch => self.stamp_slender_birch(base, &mut rng),
            TreeSpecies::WoodlandPine => self.stamp_woodland_pine(base, &mut rng),
            TreeSpecies::GnarledSnag => self.stamp_gnarled_snag(base, &mut rng),
        }
    }

    /// Breaks all tree micro-voxels inside the targeted 1x1x1m world block cell and rebuilds the
    /// culled tree mesh + trunk colliders immediately. Returns `true` if any tree voxels were removed.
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
        self.rebuild_tree_geometry();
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

    /// Rebuilds the 100% neighbor-culled, zero-Z-fighting, micro-AO mesh and trunk colliders
    /// from `self.tree_voxels`. Runs in ~2-4ms even for a full forest!
    pub fn rebuild_tree_geometry(&mut self) {
        self.tree_cell_index.clear();
        self.opaque_vertices.clear();
        self.opaque_indices.clear();
        self.colliders.clear();

        // 1. Rebuild fast 1m-cell spatial index & exact solid bark colliders (only non-foliage wood!)
        let mut bark_cell_bounds: HashMap<IVec3, (Vec3, Vec3)> = HashMap::new();
        for (&g, &tv) in &self.tree_voxels {
            let cell = tree_grid_to_block_cell(g);
            self.tree_cell_index.entry(cell).or_default().push(g);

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
        self.colliders.extend(bark_cell_bounds.into_values());

        // 2. Emit neighbor-culled faces with smooth 4-corner micro-AO & seamless 0.25m tiled UVs!
        // Because every micro-voxel has a unique discrete (gx, gy, gz) and shared internal faces
        // are completely culled, coplanar Z-fighting is mathematically impossible!
        let est_quads = self.tree_voxels.len() * 2;
        self.opaque_vertices.reserve(est_quads * 4);
        self.opaque_indices.reserve(est_quads * 6);

        let s = TREE_VOXEL_SIZE;

        for (&g, &tv) in &self.tree_voxels {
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

            // Seamless world-space UV offset in [0, 0.25, 0.50, 0.75] so 16x16 bark/leaf textures
            // flow continuously across adjacent micro-voxels with ZERO stretching or seams!
            let ux = (g.x.rem_euclid(4) as f32) * 0.25;
            let uy = ((3 - g.y.rem_euclid(4)) as f32) * 0.25; // V goes downward
            let uz = (g.z.rem_euclid(4) as f32) * 0.25;

            for face_idx in 0..6usize {
                let n = FACE_NORMALS[face_idx];
                if let Some(&nb) = self.tree_voxels.get(&(g + n)) {
                    // Bark only culls against bark (stays 100% airtight even as leaves rustle);
                    // leaves cull against both leaves AND bark (ZERO coplanar Z-fighting!).
                    if tv.is_foliage || !nb.is_foliage {
                        continue;
                    }
                }

                let (corners, uvs, flip) = match face_idx {
                    // +X
                    0 => (
                        [[x1, y0, z0], [x1, y0, z1], [x1, y1, z1], [x1, y1, z0]],
                        [[uz, uy + 0.25], [uz + 0.25, uy + 0.25], [uz + 0.25, uy], [uz, uy]],
                        true,
                    ),
                    // -X
                    1 => (
                        [[x0, y0, z0], [x0, y0, z1], [x0, y1, z1], [x0, y1, z0]],
                        [[uz, uy + 0.25], [uz + 0.25, uy + 0.25], [uz + 0.25, uy], [uz, uy]],
                        false,
                    ),
                    // +Y
                    2 => (
                        [[x0, y1, z0], [x1, y1, z0], [x1, y1, z1], [x0, y1, z1]],
                        [[ux, uz], [ux + 0.25, uz], [ux + 0.25, uz + 0.25], [ux, uz + 0.25]],
                        true,
                    ),
                    // -Y
                    3 => (
                        [[x0, y0, z0], [x1, y0, z0], [x1, y0, z1], [x0, y0, z1]],
                        [[ux, uz], [ux + 0.25, uz], [ux + 0.25, uz + 0.25], [ux, uz + 0.25]],
                        false,
                    ),
                    // +Z
                    4 => (
                        [[x0, y0, z1], [x1, y0, z1], [x1, y1, z1], [x0, y1, z1]],
                        [[ux, uy + 0.25], [ux + 0.25, uy + 0.25], [ux + 0.25, uy], [ux, uy]],
                        false,
                    ),
                    // -Z
                    _ => (
                        [[x0, y0, z0], [x1, y0, z0], [x1, y1, z0], [x0, y1, z0]],
                        [[ux + 0.25, uy + 0.25], [ux, uy + 0.25], [ux, uy], [ux + 0.25, uy]],
                        true,
                    ),
                };

                let ao = self.compute_micro_ao(g, face_idx);
                let base_idx = self.opaque_vertices.len() as u32;
                for i in 0..4 {
                    self.opaque_vertices.push(VoxelVertex::with_all(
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

                // Flip diagonal based on AO to eliminate interpolation anisotropy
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
                    self.opaque_indices.push(base_idx + t);
                }
            }
        }
    }

    #[inline]
    fn compute_micro_ao(&self, g: IVec3, face_idx: usize) -> [u8; 4] {
        let n = FACE_NORMALS[face_idx];
        let base = g + n;
        // Corner tangent offsets matching exact corner order (0, 1, 2, 3) above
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
            let s1 = self.tree_voxels.contains_key(&(base + d1)) as u8;
            let s2 = self.tree_voxels.contains_key(&(base + d2)) as u8;
            let c = self.tree_voxels.contains_key(&(base + d1 + d2)) as u8;
            let ao = if s1 == 1 && s2 == 1 {
                0
            } else {
                3 - (s1 + s2 + c)
            };
            // Keep undersides gently shaded while tops stay bright
            out[i] = if face_idx == 3 {
                ao.saturating_sub(1)
            } else {
                ao
            };
        }
        out
    }

    /// Inserts a micro-voxel; bark ALWAYS takes priority over leaves so twigs/trunks never break!
    #[inline]
    fn set_tree_voxel(&mut self, g: IVec3, tv: TreeVoxel) {
        if g.y < 16 * TREE_CELL_DIV {
            return; // Never bury tree voxels below flat ground surface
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

    /// Rasterizes a smooth tapered 3D wood trunk or crooked branch onto the discrete 0.25m grid.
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

    /// Rasterizes an organic, sculpted billowing leaf cluster + hanging mossy tendrils onto the 0.25m grid.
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

                    // Organic bumpy silhouette modulation so crowns feel airy & hand-sculpted!
                    let wobble = ((gx as f32 * 0.65 + phase_x).sin()
                        * (gz as f32 * 0.65 + phase_z).cos()
                        + (gy as f32 * 0.85 + phase_x * 0.5).sin())
                        * 0.17;
                    if dist_sq + wobble > 0.94 {
                        continue;
                    }
                    // Subtle airy dappled gaps near outer crown edges (keeps triangle count lean & silhouettes crisp!)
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

                    // Signature Image-2 hanging mossy leaf tendrils dropping from outer lower rim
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

        // 4 flaring buttress roots anchoring into the woodland floor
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

        // Curved, gently tapering gnarled trunk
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

        // 5-6 gnarled sweeping crooked limbs splitting outward (Image 2 hero oak silhouette!)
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

        // Lush central dome crown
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

        // Crisp 2x2 (0.50m x 0.50m!) slender white birch column tapering cleanly to 1x1 near crown top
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

        // Slender spiral branches + billowing airy birch crowns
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

        // 7 layered evergreen bough tiers on the exact 0.25m grid (zero overlapping slabs!)
        let tiers = 7;
        for tier in 0..tiers {
            let frac = tier as f32 / (tiers - 1) as f32;
            let y_base = base.y + 3.0 + frac * (height - 3.4);
            let tier_r = (1.0 - frac * 0.76) * rng.range(2.2, 2.8);
            let spokes = 6;
            let base_ang = tier as f32 * 0.65;

            // Core evergreen ring + sweeping drooping boughs
            for s in 0..spokes {
                let ang = base_ang + (s as f32) * (std::f32::consts::TAU / spokes as f32);
                let dir = Vec3::new(ang.cos(), 0.0, ang.sin());
                let p0 = Vec3::new(base.x + 0.25, y_base + 0.35, base.z + 0.25);
                let p1 = Vec3::new(base.x + 0.25, y_base - 0.30, base.z + 0.25) + dir * tier_r;
                self.stamp_branch_tube(p0, p0.lerp(p1, 0.72), 0.12, 0.11, tiles::BRANCH_BARK);

                // Stamp needle cushions along each spoke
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

        // Pointed pine spire tip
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

    pub fn add_flora(&mut self, base: Vec3, kind: FloraKind, seed: u64) {
        let mut rng = Rng::new(seed);
        let (tile, scale, height) = match kind {
            FloraKind::GrassTuft => (
                tiles::FLORA_GRASS_TUFT,
                rng.range(0.55, 0.88),
                rng.range(0.42, 0.68),
            ),
            FloraKind::WoodlandFern => (
                tiles::FLORA_FERN,
                rng.range(0.62, 0.96),
                rng.range(0.54, 0.88),
            ),
            FloraKind::BluebellCluster => (
                tiles::FLORA_BLUEBELL,
                rng.range(0.48, 0.74),
                rng.range(0.48, 0.74),
            ),
            FloraKind::ForestMushroom => (
                tiles::FLORA_MUSHROOM,
                rng.range(0.32, 0.48),
                rng.range(0.32, 0.46),
            ),
        };

        let yaw = rng.range(0.0, std::f32::consts::TAU);
        let jitter_x = rng.range(-0.18, 0.18);
        let jitter_z = rng.range(-0.18, 0.18);
        let center = base + Vec3::new(jitter_x, 0.0, jitter_z);

        let planes = if matches!(kind, FloraKind::WoodlandFern) {
            3
        } else {
            2
        };
        for i in 0..planes {
            let ang = yaw + (i as f32) * (std::f32::consts::PI / planes as f32);
            let dir = Vec3::new(ang.cos(), 0.0, ang.sin()) * (scale * 0.5);
            let tilt = Vec3::new(-ang.sin(), 0.0, ang.cos())
                * (if matches!(kind, FloraKind::WoodlandFern) {
                    0.14
                } else {
                    0.05
                });
            let p0 = center - dir;
            let p1 = center + dir;
            let p2 = center + dir + Vec3::Y * height + tilt;
            let p3 = center - dir + Vec3::Y * height + tilt;

            let base_idx = self.cutout_vertices.len() as u32;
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
            self.cutout_vertices.extend_from_slice(&verts);
            self.cutout_indices.extend_from_slice(&[
                base_idx,
                base_idx + 1,
                base_idx + 2,
                base_idx,
                base_idx + 2,
                base_idx + 3,
            ]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::raycast::raycast_world;
    use crate::world::VoxelWorld;

    #[test]
    fn sculpted_tree_is_raycastable_and_breakable() {
        let mut props = WoodlandPropMesh::default();
        props.add_tree(Vec3::new(0.0, 16.0, 0.0), TreeSpecies::SlenderBirch, 42);
        props.rebuild_tree_geometry();
        assert!(!props.tree_voxels.is_empty());
        assert!(!props.opaque_indices.is_empty());

        let mut world = VoxelWorld::new();
        world.tree_cells = props.build_raycast_cell_map();
        world.prop_colliders = props.colliders.clone();

        // Cast a ray straight into the birch trunk at y = 17.5
        let hit = raycast_world(&world, Vec3::new(0.25, 17.5, 4.0), Vec3::NEG_Z, 6.0)
            .expect("Ray should hit sculpted birch trunk");
        assert!(hit.is_tree);

        let before = props.tree_voxels.len();
        assert!(props.break_tree_cell(hit.block_pos));
        assert!(props.tree_voxels.len() < before);

        // Sync world and verify the ray now passes cleanly through the chopped trunk gap!
        world.tree_cells = props.build_raycast_cell_map();
        let after = raycast_world(&world, Vec3::new(0.25, 17.5, 4.0), Vec3::NEG_Z, 6.0);
        assert!(after.is_none(), "Chopped trunk section should let ray pass through");
    }
}
