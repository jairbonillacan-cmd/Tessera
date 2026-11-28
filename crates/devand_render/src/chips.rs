use devand_voxel::block::tiles;
use devand_voxel::VoxelVertex;
use glam::{Mat4, Vec3};

pub const MAX_ACTIVE_CHIPS: usize = 128;
pub const MAX_CHIP_VERTICES: usize = MAX_ACTIVE_CHIPS * 36;
const CHIP_GRAVITY: f32 = -14.5;

#[derive(Debug, Clone, Copy)]
struct BreakChip {
    pos: Vec3,
    vel: Vec3,
    rot: Vec3,
    rot_vel: Vec3,
    base_half_size: f32,
    age: f32,
    lifetime: f32,
    tile_idx: u8,
    sky_light: u8, // 0..=15 packed into VoxelVertex::packed_meta (bits 24..28)
    uv_min: [f32; 2],
    uv_span: f32,
    emissive: bool,
    foliage: bool,
}

/// Textured, real-world-lit 3D block-break chip burst system.
/// Emits `VoxelVertex` geometry rendered inside Pass 2b via `voxel_pipeline` using the actual
/// 32x32 PBR `Texture2DArray`, real shadows, skylight gating (`sky_light`), and dynamic point lights:
/// - In pitch-dark sealed caves (`sky_light = 0`, no lantern), chips are genuinely dark/invisible!
/// - In sunlight or near an Amber Lantern, chips gleam with the broken block's real 32x32 texture!
/// - Advances strictly on `world_elapsed` delta so pausing freezes chips 100% motionless.
pub struct BreakChipSystem {
    chips: Vec<BreakChip>,
    rng_state: u32,
    last_elapsed: Option<f32>,
}

impl Default for BreakChipSystem {
    fn default() -> Self {
        Self::new()
    }
}

impl BreakChipSystem {
    pub fn new() -> Self {
        Self {
            chips: Vec::with_capacity(MAX_ACTIVE_CHIPS),
            rng_state: 0x5EED_C419,
            last_elapsed: None,
        }
    }

    pub fn clear(&mut self) {
        self.chips.clear();
        self.last_elapsed = None;
    }

    #[inline]
    pub fn active_count(&self) -> usize {
        self.chips.len()
    }

    #[inline]
    fn next_u32(&mut self) -> u32 {
        let mut x = self.rng_state;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.rng_state = x;
        x
    }

    #[inline]
    fn next_f32(&mut self) -> f32 {
        (self.next_u32() & 0x00FF_FFFF) as f32 / 16_777_216.0
    }

    #[inline]
    fn range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.next_f32()
    }

    /// Spawns 12-14 textured 3D voxel chips sampling cropped sub-regions of `tile_idx`
    /// and carrying the exact `sky_light` (`0.0..=1.0`) sampled at the broken block.
    pub fn spawn_textured_burst(
        &mut self,
        world_pos: Vec3,
        tile_idx: u32,
        sky_light: f32,
        is_small: bool,
    ) {
        let pos_hash = (world_pos.x.to_bits().wrapping_mul(73856093))
            ^ (world_pos.y.to_bits().wrapping_mul(19349663))
            ^ (world_pos.z.to_bits().wrapping_mul(83492791));
        self.rng_state = self.rng_state.wrapping_add(pos_hash | 1);
        if self.rng_state == 0 {
            self.rng_state = 0xA511_E9B3;
        }

        let tile = (tile_idx as usize).min(tiles::TILE_COUNT - 1) as u8;
        let sky_u8 = (sky_light.clamp(0.0, 1.0) * 15.0).round() as u8;
        let emissive = tile == tiles::AMBER_LANTERN;
        let foliage = matches!(
            tile,
            tiles::LEAF_EMERALD | tiles::LEAF_AUTUMN | tiles::LEAF_LIME | tiles::PINE_NEEDLES
        );
        // For cutout flora sprites, keep chip UVs centered on the opaque plant body rather than empty corners
        let is_flora_sprite = matches!(
            tile,
            tiles::FLORA_FERN
                | tiles::FLORA_BLUEBELL
                | tiles::FLORA_MUSHROOM
                | tiles::FLORA_GRASS_TUFT
        );

        let count = if is_small { 10 } else { 14 };
        let spread_pos = if is_small { 0.14 } else { 0.34 };

        for _ in 0..count {
            if self.chips.len() >= MAX_ACTIVE_CHIPS {
                self.chips.remove(0);
            }
            let angle = self.range(0.0, std::f32::consts::TAU);
            let horiz_speed = if is_small {
                self.range(0.85, 2.05)
            } else {
                self.range(1.15, 2.85)
            };
            let up_speed = if is_small {
                self.range(1.20, 2.60)
            } else {
                self.range(1.50, 3.40)
            };
            let offset = Vec3::new(
                self.range(-spread_pos, spread_pos),
                self.range(-spread_pos * 0.70, spread_pos * 0.85),
                self.range(-spread_pos, spread_pos),
            );
            let half_size = if is_small {
                self.range(0.024, 0.044)
            } else {
                self.range(0.036, 0.068)
            };
            let lifetime = self.range(0.36, 0.56);
            let rot = Vec3::new(
                self.range(0.0, std::f32::consts::TAU),
                self.range(0.0, std::f32::consts::TAU),
                self.range(0.0, std::f32::consts::TAU),
            );
            let rot_vel = Vec3::new(
                self.range(-10.5, 10.5),
                self.range(-10.5, 10.5),
                self.range(-10.5, 10.5),
            );

            // Random cropped UV patch from the block's 32x32 PBR texture!
            let uv_span = self.range(0.24, 0.42);
            let (u0, v0) = if is_flora_sprite {
                // Sample solid green/stem core region for crisp plant chips
                (self.range(0.30, 0.50), self.range(0.45, 0.65))
            } else {
                let max_origin = (1.0 - uv_span).max(0.05);
                (self.range(0.0, max_origin), self.range(0.0, max_origin))
            };

            self.chips.push(BreakChip {
                pos: world_pos + offset,
                vel: Vec3::new(angle.cos() * horiz_speed, up_speed, angle.sin() * horiz_speed),
                rot,
                rot_vel,
                base_half_size: half_size,
                age: 0.0,
                lifetime,
                tile_idx: if is_flora_sprite {
                    match tile {
                        tiles::FLORA_MUSHROOM => tiles::FOREST_PATH,
                        _ => tiles::LEAF_EMERALD,
                    }
                } else {
                    tile
                },
                sky_light: sky_u8,
                uv_min: [u0, v0],
                uv_span,
                emissive,
                foliage,
            });
        }
    }

    /// Backwards-compatible fallback mapping an RGB color to the closest 32x32 tile index.
    pub fn spawn_legacy_burst(
        &mut self,
        world_pos: Vec3,
        color_rgb: [f32; 3],
        sky_light: f32,
        is_micro: bool,
    ) {
        let tile = infer_tile_from_rgb(color_rgb);
        self.spawn_textured_burst(world_pos, tile as u32, sky_light, is_micro);
    }

    /// Advances active chips using the monotonic `world_elapsed` clock (delta = 0 while paused!).
    pub fn step_to_elapsed(&mut self, world_elapsed: f32) {
        let dt = match self.last_elapsed {
            Some(prev) if world_elapsed >= prev => (world_elapsed - prev).min(0.05),
            _ => 0.0,
        };
        self.last_elapsed = Some(world_elapsed);

        if dt <= 0.0 || self.chips.is_empty() {
            return;
        }

        let drag = (-2.2 * dt).exp();
        self.chips.retain_mut(|chip| {
            chip.age += dt;
            if chip.age >= chip.lifetime {
                return false;
            }
            chip.vel.x *= drag;
            chip.vel.z *= drag;
            chip.vel.y += CHIP_GRAVITY * dt;
            chip.pos += chip.vel * dt;
            chip.rot += chip.rot_vel * dt;
            true
        });
    }

    /// Emits `VoxelVertex` triangles (rendered with `voxel_pipeline` using the 32x32 PBR atlas!).
    pub fn build_voxel_vertices(&self) -> Vec<VoxelVertex> {
        if self.chips.is_empty() {
            return Vec::new();
        }
        let mut out = Vec::with_capacity(self.chips.len() * 36);
        for chip in &self.chips {
            let t = (chip.age / chip.lifetime).clamp(0.0, 1.0);
            let scale_out = if t < 0.65 {
                1.0
            } else {
                1.0 - ((t - 0.65) / 0.35)
            };
            let h = chip.base_half_size * scale_out.max(0.01);
            let xf = Mat4::from_translation(chip.pos)
                * Mat4::from_rotation_y(chip.rot.y)
                * Mat4::from_rotation_x(chip.rot.x)
                * Mat4::from_rotation_z(chip.rot.z);
            push_textured_chip_cube(&mut out, xf, h, chip);
        }
        out
    }
}

#[inline]
fn nearest_voxel_normal_idx(n: Vec3) -> u8 {
    let ax = n.x.abs();
    let ay = n.y.abs();
    let az = n.z.abs();
    if ax >= ay && ax >= az {
        if n.x >= 0.0 { 0 } else { 1 }
    } else if ay >= az {
        if n.y >= 0.0 { 2 } else { 3 }
    } else if n.z >= 0.0 {
        4
    } else {
        5
    }
}

fn push_textured_chip_cube(out: &mut Vec<VoxelVertex>, xf: Mat4, h: f32, chip: &BreakChip) {
    let corners = [
        Vec3::new(-h, -h, -h),
        Vec3::new(h, -h, -h),
        Vec3::new(h, h, -h),
        Vec3::new(-h, h, -h),
        Vec3::new(-h, -h, h),
        Vec3::new(h, -h, h),
        Vec3::new(h, h, h),
        Vec3::new(-h, h, h),
    ]
    .map(|p| xf.transform_point3(p).to_array());

    let u0 = chip.uv_min[0];
    let v0 = chip.uv_min[1];
    let u1 = (u0 + chip.uv_span).min(1.0);
    let v1 = (v0 + chip.uv_span).min(1.0);
    let quad_uvs = [[u0, v1], [u1, v1], [u1, v0], [u0, v0]];
    let tri_uv_idx = [0usize, 1, 2, 0, 2, 3];

    // Outward CCW faces matching `voxel_pipeline` (`CullModeFlags::BACK`, `COUNTER_CLOCKWISE`)
    let faces: [([usize; 6], Vec3); 6] = [
        ([0, 3, 2, 0, 2, 1], Vec3::NEG_Z),
        ([4, 5, 6, 4, 6, 7], Vec3::Z),
        ([0, 1, 5, 0, 5, 4], Vec3::NEG_Y),
        ([3, 7, 6, 3, 6, 2], Vec3::Y),
        ([0, 4, 7, 0, 7, 3], Vec3::NEG_X),
        ([1, 2, 6, 1, 6, 5], Vec3::X),
    ];

    for (indices, local_n) in faces {
        let world_n = xf.transform_vector3(local_n).normalize_or_zero();
        let normal_idx = nearest_voxel_normal_idx(world_n);
        let ao = if normal_idx == 2 { 3 } else { 2 };
        for k in 0..6 {
            out.push(VoxelVertex::with_all(
                corners[indices[k]],
                quad_uvs[tri_uv_idx[k]],
                normal_idx,
                chip.tile_idx,
                ao,
                0.78,
                chip.emissive,
                chip.foliage,
                false,
                chip.sky_light,
            ));
        }
    }
}

fn infer_tile_from_rgb(rgb: [f32; 3]) -> u8 {
    let [r, g, b] = rgb;
    if r > 0.72 && g > 0.42 && b < 0.28 {
        tiles::AMBER_LANTERN
    } else if g > r * 1.15 && g > b * 1.15 {
        tiles::GRASS_TOP
    } else if b > r * 1.25 && b > g * 0.9 {
        tiles::WATER
    } else if (r - g).abs() < 0.08 && (g - b).abs() < 0.08 {
        tiles::STONE
    } else if r > g && g > b {
        tiles::WOOD_SIDE
    } else {
        tiles::DIRT
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn textured_voxel_chips_pack_tile_uvs_and_cave_skylight_and_freeze_on_pause() {
        let mut sys = BreakChipSystem::new();
        sys.step_to_elapsed(5.0);

        // Spawn in a pitch-black cave (sky_light = 0.0) breaking STONE (tile 3)
        sys.spawn_textured_burst(Vec3::new(-28.5, -287.5, -31.5), tiles::STONE as u32, 0.0, false);
        assert_eq!(sys.active_count(), 14);

        sys.step_to_elapsed(5.08);
        let verts_a = sys.build_voxel_vertices();
        assert_eq!(verts_a.len(), 14 * 36);
        for v in &verts_a {
            let tile = (v.packed_meta >> 3) & 255;
            let sky = (v.packed_meta >> 24) & 15;
            assert_eq!(tile, tiles::STONE as u32, "Chip must sample broken block's tile_idx");
            assert_eq!(sky, 0, "Cave chip must pack sky_light = 0 so it is genuinely dark!");
            assert!(v.uv[0] >= 0.0 && v.uv[0] <= 1.0 && v.uv[1] >= 0.0 && v.uv[1] <= 1.0);
        }

        // Frozen world_elapsed (Pause): repeated frames must be bit-identical!
        sys.step_to_elapsed(5.08);
        sys.step_to_elapsed(5.08);
        let verts_b = sys.build_voxel_vertices();
        assert_eq!(verts_a.len(), verts_b.len());
        for (a, b) in verts_a.iter().zip(verts_b.iter()) {
            assert_eq!(a.pos, b.pos);
            assert_eq!(a.uv, b.uv);
            assert_eq!(a.packed_meta, b.packed_meta);
        }

        // Advance past max lifetime (0.56s): all chips expire cleanly
        let mut t = 5.08;
        for _ in 0..20 {
            t += 0.04;
            sys.step_to_elapsed(t);
        }
        assert_eq!(sys.active_count(), 0);
        assert!(sys.build_voxel_vertices().is_empty());

        // Outdoor sunlit wood burst packs full sky_light = 15
        sys.spawn_textured_burst(Vec3::new(0.5, 16.5, 0.5), tiles::WOOD_SIDE as u32, 1.0, false);
        let sun_verts = sys.build_voxel_vertices();
        assert!(!sun_verts.is_empty());
        assert_eq!((sun_verts[0].packed_meta >> 3) & 255, tiles::WOOD_SIDE as u32);
        assert_eq!((sun_verts[0].packed_meta >> 24) & 15, 15);
    }
}
