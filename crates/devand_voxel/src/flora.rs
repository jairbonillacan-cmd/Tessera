use crate::block::tiles;
use crate::mesher::VoxelVertex;
use glam::Vec3;

/// World-space non-1x1x1 sculpted woodland props (multi-species trees, branches, ferns,
/// bluebells, and mushrooms) plus exact sub-meter trunk collision boxes.
#[derive(Debug, Clone, Default)]
pub struct WoodlandPropMesh {
    pub opaque_vertices: Vec<VoxelVertex>,
    pub opaque_indices: Vec<u32>,
    pub cutout_vertices: Vec<VoxelVertex>,
    pub cutout_indices: Vec<u32>,
    pub colliders: Vec<(Vec3, Vec3)>,
}

#[derive(Debug, Clone, Copy)]
pub enum TreeSpecies {
    /// Wide gnarled dark-bark oak with curving sub-voxel branches & airy hanging-tendril canopy (Image 2 left)
    GnarledOak,
    /// Tall slender white-bark birch rising 12-18m with golden autumn / lime crown (Image 2 center/right)
    SlenderBirch,
    /// Tall tapering evergreen conifer with layered needle boughs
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

/// Deterministic fast PRNG for organic varied tree & flora geometry.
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

impl WoodlandPropMesh {
    pub fn clear(&mut self) {
        self.opaque_vertices.clear();
        self.opaque_indices.clear();
        self.cutout_vertices.clear();
        self.cutout_indices.clear();
        self.colliders.clear();
    }

    pub fn add_tree(&mut self, base: Vec3, species: TreeSpecies, seed: u64) {
        let mut rng = Rng::new(seed);
        match species {
            TreeSpecies::GnarledOak => self.build_gnarled_oak(base, &mut rng),
            TreeSpecies::SlenderBirch => self.build_slender_birch(base, &mut rng),
            TreeSpecies::WoodlandPine => self.build_woodland_pine(base, &mut rng),
            TreeSpecies::GnarledSnag => self.build_gnarled_snag(base, &mut rng),
        }
    }

    pub fn add_flora(&mut self, base: Vec3, kind: FloraKind, seed: u64) {
        let mut rng = Rng::new(seed);
        let (tile, scale, height) = match kind {
            FloraKind::GrassTuft => (tiles::FLORA_GRASS_TUFT, rng.range(0.55, 0.88), rng.range(0.42, 0.68)),
            FloraKind::WoodlandFern => (tiles::FLORA_FERN, rng.range(0.62, 0.96), rng.range(0.54, 0.88)),
            FloraKind::BluebellCluster => (tiles::FLORA_BLUEBELL, rng.range(0.48, 0.74), rng.range(0.48, 0.74)),
            FloraKind::ForestMushroom => (tiles::FLORA_MUSHROOM, rng.range(0.32, 0.48), rng.range(0.32, 0.46)),
        };

        let yaw = rng.range(0.0, std::f32::consts::TAU);
        let jitter_x = rng.range(-0.18, 0.18);
        let jitter_z = rng.range(-0.18, 0.18);
        let center = base + Vec3::new(jitter_x, 0.0, jitter_z);

        // Two crossed angled blades (+ optional 3rd diagonal for lush ferns)
        let planes = if matches!(kind, FloraKind::WoodlandFern) { 3 } else { 2 };
        for i in 0..planes {
            let ang = yaw + (i as f32) * (std::f32::consts::PI / planes as f32);
            let dir = Vec3::new(ang.cos(), 0.0, ang.sin()) * (scale * 0.5);
            let tilt = Vec3::new(-ang.sin(), 0.0, ang.cos()) * (if matches!(kind, FloraKind::WoodlandFern) { 0.14 } else { 0.05 });
            let p0 = center - dir;
            let p1 = center + dir;
            let p2 = center + dir + Vec3::Y * height + tilt;
            let p3 = center - dir + Vec3::Y * height + tilt;

            let base_idx = self.cutout_vertices.len() as u32;
            let verts = [
                VoxelVertex::with_flags(p0.to_array(), [0.0, 1.0], 2, tile, 1, 0.85, false, true, true),
                VoxelVertex::with_flags(p1.to_array(), [1.0, 1.0], 2, tile, 1, 0.85, false, true, true),
                VoxelVertex::with_flags(p2.to_array(), [1.0, 0.0], 2, tile, 3, 0.85, false, true, true),
                VoxelVertex::with_flags(p3.to_array(), [0.0, 0.0], 2, tile, 3, 0.85, false, true, true),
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

    fn build_gnarled_oak(&mut self, base: Vec3, rng: &mut Rng) {
        let bark = tiles::BRANCH_BARK;
        let trunk_h = rng.range(3.6, 4.8);
        let lean = Vec3::new(rng.range(-0.35, 0.35), 0.0, rng.range(-0.35, 0.35));

        // Exact collision collider for trunk base (non-1x1x1!)
        self.colliders.push((
            base + Vec3::new(-0.34, 0.0, -0.34),
            base + Vec3::new(0.34, trunk_h + 0.4, 0.34),
        ));

        // Buttress roots flaring out into forest floor
        for i in 0..4 {
            let ang = (i as f32) * std::f32::consts::FRAC_PI_2 + rng.range(-0.25, 0.25);
            let dir = Vec3::new(ang.cos(), 0.0, ang.sin());
            self.push_box_segment(
                base + dir * 0.22 + Vec3::Y * 0.65,
                base + dir * 0.85 + Vec3::Y * 0.02,
                0.22,
                bark,
                0.86,
                false,
                2,
            );
        }

        // Segmented tapering curved trunk
        let steps = 5;
        let mut prev = base;
        for s in 1..=steps {
            let t = s as f32 / steps as f32;
            let next = base
                + Vec3::Y * (trunk_h * t)
                + lean * (t * t)
                + Vec3::new(
                    (t * 4.0).sin() * 0.14,
                    0.0,
                    (t * 3.0).cos() * 0.14,
                );
            let half_w = 0.38 * (1.0 - 0.32 * t);
            self.push_box_segment(prev, next, half_w, bark, 0.86, false, 2);
            prev = next;
        }
        let crown_base = prev;

        // 5-6 gnarled sweeping crooked limbs splitting outward like Image 2's hero oak
        let bough_count = 5 + (rng.next_u32() % 2) as usize;
        let leaf_primary = if rng.f32() < 0.35 {
            tiles::LEAF_AUTUMN
        } else {
            tiles::LEAF_LIME
        };
        let leaf_shadow = tiles::LEAF_EMERALD;

        for b in 0..bough_count {
            let ang = (b as f32) * (std::f32::consts::TAU / bough_count as f32)
                + rng.range(-0.22, 0.22);
            let dir = Vec3::new(ang.cos(), 0.0, ang.sin());
            let reach = rng.range(2.6, 4.1);
            let rise = rng.range(1.9, 3.1);

            let mid = crown_base + dir * (reach * 0.52) + Vec3::Y * (rise * 0.42);
            let tip = crown_base + dir * reach + Vec3::Y * rise;
            self.push_box_segment(crown_base - Vec3::Y * 0.25, mid, 0.20, bark, 0.86, false, 2);
            self.push_box_segment(mid, tip, 0.14, bark, 0.86, false, 2);

            // Secondary sub-twig forking upward
            let fork_ang = ang + rng.range(0.45, 0.85);
            let fork_tip = mid
                + Vec3::new(fork_ang.cos(), 0.0, fork_ang.sin()) * rng.range(1.2, 1.9)
                + Vec3::Y * rng.range(1.1, 1.8);
            self.push_box_segment(mid, fork_tip, 0.11, bark, 0.86, false, 2);

            // Lush billowing micro-voxel leaf clusters (overlapping crown canopy like Image 2!)
            self.push_canopy_cloud(tip, 2.05, 1.35, 32, leaf_primary, leaf_shadow, rng);
            self.push_canopy_cloud(fork_tip, 1.65, 1.15, 22, leaf_primary, leaf_shadow, rng);
        }

        // Rich domed upper woodland crown
        self.push_canopy_cloud(
            crown_base + Vec3::Y * 2.85,
            2.95,
            1.65,
            46,
            leaf_primary,
            leaf_shadow,
            rng,
        );
    }

    fn build_slender_birch(&mut self, base: Vec3, rng: &mut Rng) {
        let bark = tiles::BIRCH_BARK;
        let height = rng.range(11.5, 17.5);
        let radius = rng.range(0.20, 0.28); // Slender ~0.45m birch trunk (NOT 1x1x1!)
        let lean = Vec3::new(rng.range(-0.55, 0.55), 0.0, rng.range(-0.55, 0.55));

        self.colliders.push((
            base + Vec3::new(-radius, 0.0, -radius),
            base + Vec3::new(radius, height * 0.85, radius),
        ));

        let segs = 8;
        let mut prev = base;
        for s in 1..=segs {
            let t = s as f32 / segs as f32;
            let next = base + Vec3::Y * (height * t) + lean * (t * t);
            let hw = radius * (1.0 - 0.42 * t);
            self.push_box_segment(prev, next, hw, bark, 0.78, false, 3);
            prev = next;
        }

        // Tall airy birch crown: mostly golden autumn & warm lime leaves like Image 2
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
            let t = 0.42 + (i as f32 / branch_tiers as f32) * 0.54;
            let attach = base + Vec3::Y * (height * t) + lean * (t * t);
            let ang = (i as f32) * 2.399 + rng.range(-0.35, 0.35); // golden-angle spiral!
            let reach = rng.range(1.25, 2.45) * (1.18 - 0.40 * (t - 0.42));
            let tip = attach
                + Vec3::new(ang.cos(), 0.0, ang.sin()) * reach
                + Vec3::Y * rng.range(0.8, 1.6);
            self.push_box_segment(attach, tip, 0.08, tiles::BRANCH_BARK, 0.85, false, 2);
            self.push_canopy_cloud(tip, 1.65, 1.35, 22, leaf_main, leaf_alt, rng);
        }

        self.push_canopy_cloud(prev + Vec3::Y * 0.7, 2.15, 2.25, 36, leaf_main, leaf_alt, rng);
    }

    fn build_woodland_pine(&mut self, base: Vec3, rng: &mut Rng) {
        let bark = tiles::WOOD_SIDE;
        let height = rng.range(10.5, 15.0);
        let radius = rng.range(0.24, 0.32);

        self.colliders.push((
            base + Vec3::new(-radius, 0.0, -radius),
            base + Vec3::new(radius, height * 0.75, radius),
        ));

        self.push_box_segment(base, base + Vec3::Y * height, radius * 0.85, bark, 0.86, false, 2);

        // Tiered sweeping conifer boughs (fine 0.25-0.38m needle clusters)
        let tiers = 7;
        for tier in 0..tiers {
            let frac = tier as f32 / (tiers - 1) as f32;
            let y = 3.2 + frac * (height - 3.6);
            let tier_r = (1.0 - frac * 0.78) * rng.range(2.2, 2.9);
            let spokes = 5 + ((1.0 - frac) * 3.0) as usize;
            let base_ang = tier as f32 * 0.7;

            for s in 0..spokes {
                let ang = base_ang + (s as f32) * (std::f32::consts::TAU / spokes as f32);
                let dir = Vec3::new(ang.cos(), 0.0, ang.sin());
                let p0 = base + Vec3::Y * (y + 0.35);
                let p1 = base + Vec3::Y * (y - 0.25) + dir * tier_r;
                self.push_box_segment(p0, p1, 0.10, tiles::BRANCH_BARK, 0.86, false, 2);

                // Lush evergreen needle cushions along the bough
                for k in 1..=4 {
                    let kt = k as f32 / 4.0;
                    let c = p0.lerp(p1, kt) + Vec3::Y * 0.16;
                    let sz = (0.58 - 0.14 * frac) * (1.15 - 0.22 * kt);
                    self.push_leaf_voxel(c, Vec3::new(sz * 1.45, sz * 0.92, sz * 1.45), tiles::PINE_NEEDLES, 2);
                }
            }
        }
        self.push_leaf_voxel(
            base + Vec3::Y * (height + 0.35),
            Vec3::new(0.45, 0.85, 0.45),
            tiles::PINE_NEEDLES,
            3,
        );
    }

    fn build_gnarled_snag(&mut self, base: Vec3, rng: &mut Rng) {
        let bark = tiles::BRANCH_BARK;
        let h = rng.range(3.2, 4.6);
        self.colliders.push((
            base + Vec3::new(-0.24, 0.0, -0.24),
            base + Vec3::new(0.24, h, 0.24),
        ));
        let top = base + Vec3::new(rng.range(-0.4, 0.4), h, rng.range(-0.4, 0.4));
        self.push_box_segment(base, top, 0.22, bark, 0.88, false, 2);
        for i in 0..4 {
            let ang = i as f32 * 1.57 + rng.range(-0.3, 0.3);
            let start = base.lerp(top, rng.range(0.55, 0.95));
            let mid = start + Vec3::new(ang.cos(), 0.75, ang.sin()) * rng.range(0.8, 1.4);
            let tip = mid + Vec3::new(ang.cos() * 0.6, 1.1, ang.sin() * 0.6) * rng.range(0.6, 1.1);
            self.push_box_segment(start, mid, 0.11, bark, 0.88, false, 2);
            self.push_box_segment(mid, tip, 0.07, bark, 0.88, false, 2);
        }
    }

    fn push_canopy_cloud(
        &mut self,
        center: Vec3,
        rx: f32,
        ry: f32,
        count: usize,
        primary_tile: u8,
        shadow_tile: u8,
        rng: &mut Rng,
    ) {
        for i in 0..count {
            let theta = rng.range(0.0, std::f32::consts::TAU);
            let r = rng.f32().sqrt();
            let dy = rng.range(-ry * 0.55, ry * 0.72);
            let pos = center
                + Vec3::new(theta.cos() * rx * r, dy, theta.sin() * rx * r);
            // Lush micro-voxel leaf puffs (0.50..0.92m — rich billowing foliage, NOT sparse twigs!)
            let w = rng.range(0.50, 0.92);
            let h = rng.range(0.38, 0.68);
            let tile = if dy < -ry * 0.12 || i % 3 == 0 {
                shadow_tile
            } else {
                primary_tile
            };
            let ao = if dy > 0.15 { 3 } else if dy > -0.25 { 2 } else { 1 };
            self.push_leaf_voxel(pos, Vec3::new(w, h, w), tile, ao);

            // Hanging mossy leaf tendrils (signature silhouette detail in Image 2!)
            if dy < 0.05 && rng.f32() < 0.34 {
                let drop = rng.range(0.42, 0.95);
                self.push_leaf_voxel(
                    pos - Vec3::Y * (drop * 0.55),
                    Vec3::new(0.18, drop, 0.18),
                    shadow_tile,
                    1,
                );
            }
        }
    }

    fn push_box_segment(
        &mut self,
        a: Vec3,
        b: Vec3,
        half_w: f32,
        tile: u8,
        roughness: f32,
        foliage: bool,
        ao: u8,
    ) {
        // Subdivide angled branches into clean axis-aligned stepped micro-segments for authentic voxel silhouette
        let delta = b - a;
        let len = delta.length();
        let pieces = ((len / (half_w * 2.2).max(0.22)).ceil() as usize).clamp(1, 10);
        for i in 0..pieces {
            let t0 = i as f32 / pieces as f32;
            let t1 = (i + 1) as f32 / pieces as f32;
            let p0 = a.lerp(b, t0);
            let p1 = a.lerp(b, t1);
            let min = p0.min(p1) - Vec3::new(half_w, half_w * 0.35, half_w);
            let max = p0.max(p1) + Vec3::new(half_w, half_w * 0.35, half_w);
            self.push_aabb_box(min, max, tile, roughness, foliage, ao);
        }
    }

    fn push_leaf_voxel(&mut self, center: Vec3, size: Vec3, tile: u8, ao: u8) {
        let half = size * 0.5;
        self.push_aabb_box(center - half, center + half, tile, 0.84, true, ao);
    }

    fn push_aabb_box(
        &mut self,
        min: Vec3,
        max: Vec3,
        tile: u8,
        roughness: f32,
        foliage: bool,
        ao: u8,
    ) {
        let sz = max - min;
        let x0 = min.x;
        let y0 = min.y;
        let z0 = min.z;
        let x1 = max.x;
        let y1 = max.y;
        let z1 = max.z;

        let faces: [([[f32; 3]; 4], [[f32; 2]; 4], bool); 6] = [
            // +X
            (
                [[x1, y0, z0], [x1, y0, z1], [x1, y1, z1], [x1, y1, z0]],
                [[0.0, sz.y], [sz.z, sz.y], [sz.z, 0.0], [0.0, 0.0]],
                true,
            ),
            // -X
            (
                [[x0, y0, z0], [x0, y0, z1], [x0, y1, z1], [x0, y1, z0]],
                [[0.0, sz.y], [sz.z, sz.y], [sz.z, 0.0], [0.0, 0.0]],
                false,
            ),
            // +Y
            (
                [[x0, y1, z0], [x1, y1, z0], [x1, y1, z1], [x0, y1, z1]],
                [[0.0, 0.0], [sz.x, 0.0], [sz.x, sz.z], [0.0, sz.z]],
                true,
            ),
            // -Y
            (
                [[x0, y0, z0], [x1, y0, z0], [x1, y0, z1], [x0, y0, z1]],
                [[0.0, 0.0], [sz.x, 0.0], [sz.x, sz.z], [0.0, sz.z]],
                false,
            ),
            // +Z
            (
                [[x0, y0, z1], [x1, y0, z1], [x1, y1, z1], [x0, y1, z1]],
                [[0.0, sz.y], [sz.x, sz.y], [sz.x, 0.0], [0.0, 0.0]],
                false,
            ),
            // -Z
            (
                [[x0, y0, z0], [x1, y0, z0], [x1, y1, z0], [x0, y1, z0]],
                [[sz.x, sz.y], [0.0, sz.y], [0.0, 0.0], [sz.x, 0.0]],
                true,
            ),
        ];

        for (face_idx, (corners, uvs, flip)) in faces.iter().enumerate() {
            let base_idx = self.opaque_vertices.len() as u32;
            let face_ao = if face_idx == 2 {
                ao.min(3)
            } else if face_idx == 3 {
                ao.saturating_sub(1)
            } else {
                ao
            };
            for i in 0..4 {
                self.opaque_vertices.push(VoxelVertex::with_flags(
                    corners[i],
                    uvs[i],
                    face_idx as u8,
                    tile,
                    face_ao,
                    roughness,
                    false,
                    foliage,
                    false,
                ));
            }
            let tris: [u32; 6] = if *flip {
                [0, 2, 1, 0, 3, 2]
            } else {
                [0, 1, 2, 0, 2, 3]
            };
            for t in tris {
                self.opaque_indices.push(base_idx + t);
            }
        }
    }
}
