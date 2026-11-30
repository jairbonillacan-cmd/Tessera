use devand_voxel::block::{tiles, BlockId, SubVoxelGrid, SUBVOXEL_CELL_SIZE, SUBVOXEL_RES};
use devand_voxel::VoxelVertex;
use glam::{IVec3, Mat4, Vec3};

pub const MAX_ACTIVE_CHIPS: usize = 1536;
pub const MAX_CHIP_VERTICES: usize = MAX_ACTIVE_CHIPS * 36;
const CHIP_GRAVITY: f32 = -18.5;
const FOLIAGE_GRAVITY_SCALE: f32 = 0.72;
const SCALE_OUT_WINDOW: f32 = 0.25;
const GROUND_BOUNCE_RESTITUTION: f32 = 0.36;
const GROUND_FRICTION: f32 = 0.65;
const GROUND_TUMBLE_DAMP: f32 = 0.55;
const GROUND_SETTLE_SPEED: f32 = 0.75;

#[derive(Debug, Clone, Copy)]
struct BreakChip {
    pos: Vec3,
    vel: Vec3,
    rot: Vec3,
    rot_vel: Vec3,
    base_half_size: f32,
    age: f32,
    lifetime: f32,
    /// Per-face atlas tile indices matching `VoxelVertex` `normal_idx` order:
    /// `[0: +X, 1: -X, 2: +Y, 3: -Y, 4: +Z, 5: -Z]`.
    face_tiles: [u8; 6],
    sky_light: u8, // 0..=15 packed into VoxelVertex::packed_meta (bits 24..28)
    uv_min: [f32; 2],
    uv_span: f32,
    floor_y: f32,
    restitution: f32,
    density: f32,
    water_surface_y: f32,
    buoyancy_phase: f32,
    on_ground: bool,
    emissive: bool,
    foliage: bool,
    flutter_leaf: bool,
    flutter_phase: f32,
}

impl BreakChip {
    #[inline]
    fn current_half_size(&self) -> f32 {
        let remaining = (self.lifetime - self.age).max(0.0);
        let scale_out = if remaining < SCALE_OUT_WINDOW {
            let t = (remaining / SCALE_OUT_WINDOW).clamp(0.0, 1.0);
            t * t * (3.0 - 2.0 * t)
        } else {
            1.0
        };
        self.base_half_size * scale_out.max(0.01)
    }
}

/// Textured, real-world-lit 3D `3x3x3` sub-voxel block-shatter system with ground bounce.
/// Emits `VoxelVertex` geometry rendered inside Pass 2b via `voxel_pipeline` using the actual
/// 32x32 PBR `Texture2DArray`, real shadows, skylight gating (`sky_light`), and dynamic point lights:
/// - Every shattered full block bursts into 27 textured mini-voxels retaining per-face tiles
///   (e.g., green grass top `+Y`, grass-side overhang `±X/±Z`, warm earth bottom `-Y`) and exact
///   `(ix/3, iy/3)` sub-tile UVs, bouncing and settling cleanly on `floor_y`!
/// - In pitch-dark sealed caves (`sky_light = 0`, no lantern), chunks stay genuinely dark.
/// - Advances strictly on `world_elapsed` delta so pausing freezes shards 100% motionless.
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

    #[inline]
    fn mix_seed(&mut self, world_pos: Vec3) {
        let pos_hash = (world_pos.x.to_bits().wrapping_mul(73_856_093))
            ^ (world_pos.y.to_bits().wrapping_mul(19_349_663))
            ^ (world_pos.z.to_bits().wrapping_mul(83_492_791));
        self.rng_state = self.rng_state.wrapping_add(pos_hash | 1);
        if self.rng_state == 0 {
            self.rng_state = 0xA511_E9B3;
        }
    }

    /// Backwards-compatible 5-arg shatter entry point delegating directly to `spawn_block_shatter_ex`
    /// with default stone restitution (`0.36`).
    pub fn spawn_block_shatter(
        &mut self,
        world_pos: Vec3,
        face_tiles: [u8; 6],
        sky_light: f32,
        is_small: bool,
        floor_y: f32,
    ) {
        self.spawn_block_shatter_ex(
            world_pos,
            BlockId::STONE,
            world_pos.floor().as_ivec3(),
            face_tiles,
            sky_light,
            is_small,
            floor_y,
            GROUND_BOUNCE_RESTITUTION,
        );
    }

    /// Extended shatter entry point delegating to `spawn_block_shatter_fluid` with `block.density()`
    /// and no water surface (`f32::NEG_INFINITY`).
    #[allow(clippy::too_many_arguments)]
    pub fn spawn_block_shatter_ex(
        &mut self,
        world_pos: Vec3,
        block: BlockId,
        block_origin: IVec3,
        face_tiles: [u8; 6],
        sky_light: f32,
        is_small: bool,
        floor_y: f32,
        restitution: f32,
    ) {
        self.spawn_block_shatter_fluid(
            world_pos,
            block,
            block_origin,
            face_tiles,
            sky_light,
            is_small,
            floor_y,
            restitution,
            block.density(),
            f32::NEG_INFINITY,
        );
    }

    /// Spawns fine textured 3D micro-voxel shatter debris with real density-driven fluid buoyancy:
    /// - Full 1m blocks (`!is_small && !block.is_subvoxel()`): `4x4x4 = 64` fine micro-voxels
    ///   (`5.0-7.8 cm`, `uv_span = 0.25`) preserving per-face tiles (`[+X,-X,+Y,-Y,+Z,-Z]`).
    /// - Sculpted composite blocks (`!is_small && block.is_subvoxel()`): exact per-cell fragments
    ///   from `SubVoxelGrid::for_block(block, block_origin)` preserving individual cell materials,
    ///   densities & emission (e.g. `LANTERN_POST` launches stone, mossy stone & glowing amber!).
    /// - Flora / tree / small breaks (`is_small`): `18` tiny micro-voxels (`4.0-6.4 cm`).
    /// - When `water_surface_y.is_finite()`, low-density chips (`density < 0.95`, e.g. wood/foliage)
    ///   float & bob gently at `water_surface_y`, while denser chips (`>= 0.95`, e.g. stone/dirt)
    ///   sink slowly with hydrodynamic drag and damped floor bounce.
    #[allow(clippy::too_many_arguments)]
    pub fn spawn_block_shatter_fluid(
        &mut self,
        world_pos: Vec3,
        block: BlockId,
        block_origin: IVec3,
        face_tiles: [u8; 6],
        sky_light: f32,
        is_small: bool,
        floor_y: f32,
        restitution: f32,
        density: f32,
        water_surface_y: f32,
    ) {
        self.mix_seed(world_pos);

        let rest = restitution.clamp(0.05, 0.75);
        let eff_density = if density > 0.01 { density } else { 1.0 };
        let has_water = water_surface_y.is_finite();
        let sky_u8 = (sky_light.clamp(0.0, 1.0) * 15.0).round() as u8;
        let sanitized_tiles = face_tiles.map(sanitize_chip_tile);
        let emissive = sanitized_tiles.iter().any(|&t| t == tiles::AMBER_LANTERN);
        let foliage = sanitized_tiles.iter().any(|&t| is_foliage_tile(t));

        if is_small {
            // 18 tiny micro-voxels arranged in a crisp 3x3x2 burst (half_size 0.020..=0.032 m)
            let uv_span = 0.25;
            for iy in 0..3usize {
                for iz in 0..2usize {
                    for ix in 0..3usize {
                        if self.chips.len() >= MAX_ACTIVE_CHIPS {
                            self.chips.remove(0);
                        }
                        let offset = Vec3::new(
                            (ix as f32 - 1.0) * 0.16 + self.range(-0.03, 0.03),
                            (iy as f32 - 1.0) * 0.15 + self.range(-0.025, 0.025),
                            (iz as f32 - 0.5) * 0.18 + self.range(-0.03, 0.03),
                        );
                        let radial = Vec3::new(offset.x, 0.0, offset.z).normalize_or_zero();
                        let angle = self.range(0.0, std::f32::consts::TAU);
                        let dir = if radial.length_squared() > 0.01 {
                            (radial * 0.75 + Vec3::new(angle.cos(), 0.0, angle.sin()) * 0.25)
                                .normalize_or_zero()
                        } else {
                            Vec3::new(angle.cos(), 0.0, angle.sin())
                        };
                        let horiz_speed = self.range(0.85, 2.25);
                        let up_speed = self.range(1.55, 3.25) + iy as f32 * 0.30;
                        let half_size = self.range(0.020, 0.032);
                        let lifetime = if has_water {
                            self.range(1.65, 2.30)
                        } else {
                            self.range(0.80, 1.25)
                        };

                        let u0 = (((ix + iz) % 4) as f32 * 0.25).clamp(0.0, 0.75);
                        let v0 = ((3 - iy.min(3)) as f32 * 0.25).clamp(0.0, 0.75);
                        let spawn_pos = Vec3::new(
                            world_pos.x + offset.x,
                            (world_pos.y + offset.y).max(floor_y + half_size),
                            world_pos.z + offset.z,
                        );

                        let rot = Vec3::new(
                            self.range(0.0, std::f32::consts::TAU),
                            self.range(0.0, std::f32::consts::TAU),
                            self.range(0.0, std::f32::consts::TAU),
                        );
                        let rot_vel = Vec3::new(
                            self.range(-12.0, 12.0),
                            self.range(-12.0, 12.0),
                            self.range(-12.0, 12.0),
                        );
                        let buoyancy_phase = self.range(0.0, std::f32::consts::TAU);

                        self.chips.push(BreakChip {
                            pos: spawn_pos,
                            vel: Vec3::new(dir.x * horiz_speed, up_speed, dir.z * horiz_speed),
                            rot,
                            rot_vel,
                            base_half_size: half_size,
                            age: 0.0,
                            lifetime,
                            face_tiles: sanitized_tiles,
                            sky_light: sky_u8,
                            uv_min: [u0, v0],
                            uv_span,
                            floor_y,
                            restitution: rest,
                            density: eff_density,
                            water_surface_y,
                            buoyancy_phase,
                            on_ground: false,
                            emissive,
                            foliage,
                            flutter_leaf: false,
                            flutter_phase: 0.0,
                        });
                    }
                }
            }
            return;
        }

        // Sculpted composite / sub-voxel block: emit per-cell multi-material fragments from SubVoxelGrid!
        if block.is_subvoxel() {
            if let Some(grid) = SubVoxelGrid::for_block(block, block_origin) {
                let mut filled = Vec::with_capacity(64);
                for cy in 0..SUBVOXEL_RES {
                    for cz in 0..SUBVOXEL_RES {
                        for cx in 0..SUBVOXEL_RES {
                            let cell = grid.get(cx, cy, cz);
                            if cell.is_filled() {
                                filled.push((cx, cy, cz, cell));
                            }
                        }
                    }
                }
                if !filled.is_empty() {
                    let uv_span = 0.25;
                    let copies_per_cell: usize = if filled.len() <= 24 { 2 } else { 1 };
                    let mut spawned = 0usize;
                    let max_subvoxel_shards = 64usize;
                    let origin_f = block_origin.as_vec3();

                    for &(cx, cy, cz, cell) in &filled {
                        let cell_tiles: [u8; 6] = [
                            sanitize_chip_tile(cell.tile_for_face(0)),
                            sanitize_chip_tile(cell.tile_for_face(1)),
                            sanitize_chip_tile(cell.tile_for_face(2)),
                            sanitize_chip_tile(cell.tile_for_face(3)),
                            sanitize_chip_tile(cell.tile_for_face(4)),
                            sanitize_chip_tile(cell.tile_for_face(5)),
                        ];
                        let cell_emissive = cell.is_emissive();
                        let cell_foliage = cell.is_foliage();
                        let cell_density = if cell_foliage {
                            0.34
                        } else if matches!(
                            cell,
                            devand_voxel::block::SubVoxelCell::Wood
                                | devand_voxel::block::SubVoxelCell::Bark
                        ) {
                            0.72
                        } else {
                            eff_density.max(1.45)
                        };
                        let cell_center = origin_f
                            + Vec3::new(
                                (cx as f32 + 0.5) * SUBVOXEL_CELL_SIZE,
                                (cy as f32 + 0.5) * SUBVOXEL_CELL_SIZE,
                                (cz as f32 + 0.5) * SUBVOXEL_CELL_SIZE,
                            );

                        for _copy in 0..copies_per_cell {
                            if spawned >= max_subvoxel_shards {
                                break;
                            }
                            if self.chips.len() >= MAX_ACTIVE_CHIPS {
                                self.chips.remove(0);
                            }

                            let jitter = Vec3::new(
                                self.range(-0.045, 0.045),
                                self.range(-0.045, 0.045),
                                self.range(-0.045, 0.045),
                            );
                            let half_size = self.range(0.024, 0.036);
                            let p = cell_center + jitter;
                            let spawn_pos = Vec3::new(p.x, p.y.max(floor_y + half_size), p.z);

                            let rel = spawn_pos - world_pos;
                            let horiz_off = Vec3::new(rel.x, 0.0, rel.z);
                            let angle = self.range(0.0, std::f32::consts::TAU);
                            let radial_dir = if horiz_off.length_squared() > 1e-4 {
                                (horiz_off.normalize() * 0.78
                                    + Vec3::new(angle.cos(), 0.0, angle.sin()) * 0.22)
                                    .normalize_or_zero()
                            } else {
                                Vec3::new(angle.cos(), 0.0, angle.sin())
                            };
                            let radial_mag = horiz_off.length().clamp(0.10, 0.52);
                            let horiz_speed =
                                self.range(1.05, 2.35) * (0.68 + radial_mag * 1.15);
                            let up_speed = self.range(1.65, 3.45) + cy as f32 * 0.42;
                            let lifetime = if has_water {
                                self.range(1.65, 2.35)
                            } else {
                                self.range(0.85, 1.35)
                            };

                            let u0 = (cx as f32 * 0.25).clamp(0.0, 0.75);
                            let v0 = ((3 - cy) as f32 * 0.25).clamp(0.0, 0.75);

                            let rot = Vec3::new(
                                self.range(-0.6, 0.6),
                                self.range(-0.6, 0.6),
                                self.range(-0.6, 0.6),
                            );
                            let rot_vel = Vec3::new(
                                self.range(-11.0, 11.0),
                                self.range(-11.0, 11.0),
                                self.range(-11.0, 11.0),
                            );
                            let buoyancy_phase = self.range(0.0, std::f32::consts::TAU);

                            self.chips.push(BreakChip {
                                pos: spawn_pos,
                                vel: Vec3::new(
                                    radial_dir.x * horiz_speed,
                                    up_speed,
                                    radial_dir.z * horiz_speed,
                                ),
                                rot,
                                rot_vel,
                                base_half_size: half_size,
                                age: 0.0,
                                lifetime,
                                face_tiles: cell_tiles,
                                sky_light: sky_u8,
                                uv_min: [u0, v0],
                                uv_span,
                                floor_y,
                                restitution: rest,
                                density: cell_density,
                                water_surface_y,
                                buoyancy_phase,
                                on_ground: false,
                                emissive: cell_emissive,
                                foliage: cell_foliage,
                                flutter_leaf: false,
                                flutter_phase: 0.0,
                            });
                            spawned += 1;
                        }
                    }
                    return;
                }
            }
        }

        // Full 1m block: structured 4x4x4 = 64 fine micro-voxels spaced in [-0.36..+0.36]^3
        // (`base_half_size = 0.025..=0.039 m`, ~5.0-7.8 cm, exact 0.25 sub-tile UVs!)
        let uv_span = 0.25;
        for iy in 0..4usize {
            for iz in 0..4usize {
                for ix in 0..4usize {
                    if self.chips.len() >= MAX_ACTIVE_CHIPS {
                        self.chips.remove(0);
                    }
                    let base_off = Vec3::new(
                        (ix as f32 - 1.5) * 0.22,
                        (iy as f32 - 1.5) * 0.22,
                        (iz as f32 - 1.5) * 0.22,
                    );
                    let jitter = Vec3::new(
                        self.range(-0.028, 0.028),
                        self.range(-0.028, 0.028),
                        self.range(-0.028, 0.028),
                    );
                    let offset = (base_off + jitter).clamp(Vec3::splat(-0.36), Vec3::splat(0.36));

                    let angle = self.range(0.0, std::f32::consts::TAU);
                    let horiz_off = Vec3::new(offset.x, 0.0, offset.z);
                    let radial_dir = if horiz_off.length_squared() > 1e-4 {
                        (horiz_off.normalize() * 0.80
                            + Vec3::new(angle.cos(), 0.0, angle.sin()) * 0.20)
                            .normalize_or_zero()
                    } else {
                        Vec3::new(angle.cos(), 0.0, angle.sin())
                    };

                    let radial_mag = horiz_off.length().clamp(0.08, 0.52);
                    let horiz_speed = self.range(1.05, 2.40) * (0.68 + radial_mag * 1.18);
                    let up_speed = self.range(1.65, 3.60) + iy as f32 * 0.42;
                    let half_size = self.range(0.025, 0.039);
                    let lifetime = if has_water {
                        if eff_density < 0.95 {
                            self.range(1.85, 2.55)
                        } else {
                            self.range(1.55, 2.15)
                        }
                    } else {
                        self.range(0.85, 1.35)
                    };

                    let u0 = (ix as f32 * 0.25).clamp(0.0, 0.75);
                    let v0 = ((3 - iy) as f32 * 0.25).clamp(0.0, 0.75);

                    let spawn_pos = Vec3::new(
                        world_pos.x + offset.x,
                        (world_pos.y + offset.y).max(floor_y + half_size),
                        world_pos.z + offset.z,
                    );

                    let rot = Vec3::new(
                        self.range(-0.55, 0.55),
                        self.range(-0.55, 0.55),
                        self.range(-0.55, 0.55),
                    );
                    let rot_vel = Vec3::new(
                        self.range(-11.5, 11.5),
                        self.range(-11.5, 11.5),
                        self.range(-11.5, 11.5),
                    );
                    let buoyancy_phase = self.range(0.0, std::f32::consts::TAU);

                    self.chips.push(BreakChip {
                        pos: spawn_pos,
                        vel: Vec3::new(
                            radial_dir.x * horiz_speed,
                            up_speed,
                            radial_dir.z * horiz_speed,
                        ),
                        rot,
                        rot_vel,
                        base_half_size: half_size,
                        age: 0.0,
                        lifetime,
                        face_tiles: sanitized_tiles,
                        sky_light: sky_u8,
                        uv_min: [u0, v0],
                        uv_span,
                        floor_y,
                        restitution: rest,
                        density: eff_density,
                        water_surface_y,
                        buoyancy_phase,
                        on_ground: false,
                        emissive,
                        foliage,
                        flutter_leaf: false,
                        flutter_phase: 0.0,
                    });
                }
            }
        }
    }

    /// Spawns gentle, aerodynamic fluttering 3D leaf wafers descending slowly with sinusoidal wind
    /// sway and banking rotation (when breaking foliage/branches, chopping trunks, or canopy drift).
    pub fn spawn_falling_leaves(
        &mut self,
        world_pos: Vec3,
        tile: u8,
        sky_light: f32,
        floor_y: f32,
        water_surface_y: f32,
        count: usize,
    ) {
        if count == 0 {
            return;
        }
        self.mix_seed(world_pos);
        let sky_u8 = (sky_light.clamp(0.0, 1.0) * 15.0).round() as u8;
        let leaf_tile = sanitize_chip_tile(tile);

        for i in 0..count {
            if self.chips.len() >= MAX_ACTIVE_CHIPS {
                self.chips.remove(0);
            }
            let spread = if count == 1 { 0.14 } else { 0.42 };
            let off = Vec3::new(
                self.range(-spread, spread),
                self.range(-0.14, 0.24),
                self.range(-spread, spread),
            );
            let half_size = self.range(0.048, 0.074);
            let spawn_pos = Vec3::new(
                world_pos.x + off.x,
                (world_pos.y + off.y).max(floor_y + half_size),
                world_pos.z + off.z,
            );
            let ang = self.range(0.0, std::f32::consts::TAU);
            let drift = self.range(0.22, 0.65);
            let vel = Vec3::new(ang.cos() * drift, self.range(-0.45, 0.45), ang.sin() * drift);
            let rot = Vec3::new(
                self.range(-0.35, 0.35),
                self.range(0.0, std::f32::consts::TAU),
                self.range(-0.35, 0.35),
            );
            let u0 = ((i % 4) as f32 * 0.25).clamp(0.0, 0.75);
            let v0 = (((i * 3) % 4) as f32 * 0.25).clamp(0.0, 0.75);
            let rot_vel_y = self.range(-1.6, 1.6);
            let lifetime = self.range(2.8, 4.4);
            let buoyancy_phase = self.range(0.0, std::f32::consts::TAU);
            let flutter_phase = self.range(0.0, std::f32::consts::TAU);

            self.chips.push(BreakChip {
                pos: spawn_pos,
                vel,
                rot,
                rot_vel: Vec3::new(0.0, rot_vel_y, 0.0),
                base_half_size: half_size,
                age: 0.0,
                lifetime,
                face_tiles: [leaf_tile; 6],
                sky_light: sky_u8,
                uv_min: [u0, v0],
                uv_span: 0.25,
                floor_y,
                restitution: 0.04,
                density: 0.38,
                water_surface_y,
                buoyancy_phase,
                on_ground: false,
                emissive: false,
                foliage: true,
                flutter_leaf: true,
                flutter_phase,
            });
        }
    }

    /// Spawns 5 tiny textured strike micro-chips popping off the hit face on each mining strike.
    pub fn spawn_mining_hit_sparks(
        &mut self,
        world_pos: Vec3,
        normal: Vec3,
        face_tiles: [u8; 6],
        sky_light: f32,
    ) {
        self.mix_seed(world_pos);
        let n = if normal.length_squared() > 1e-4 {
            normal.normalize()
        } else {
            Vec3::Y
        };
        let up_ref = if n.y.abs() > 0.9 { Vec3::X } else { Vec3::Y };
        let t1 = n.cross(up_ref).normalize_or_zero();
        let t2 = n.cross(t1).normalize_or_zero();
        let sky_u8 = (sky_light.clamp(0.0, 1.0) * 15.0).round() as u8;
        let sanitized_tiles = face_tiles.map(sanitize_chip_tile);
        let emissive = sanitized_tiles.iter().any(|&t| t == tiles::AMBER_LANTERN);
        let foliage = sanitized_tiles.iter().any(|&t| is_foliage_tile(t));
        let floor_y = (world_pos.y - 1.0).floor();

        for i in 0..5usize {
            if self.chips.len() >= MAX_ACTIVE_CHIPS {
                self.chips.remove(0);
            }
            let half_size = self.range(0.018, 0.028);
            let s1 = self.range(-0.12, 0.12);
            let s2 = self.range(-0.12, 0.12);
            let spawn_pos = world_pos + n * 0.025 + t1 * s1 + t2 * s2;
            let vel = n * self.range(1.25, 2.35)
                + t1 * self.range(-1.15, 1.15)
                + t2 * self.range(-1.15, 1.15)
                + Vec3::Y * self.range(0.85, 1.85);
            let u0 = ((i % 4) as f32 * 0.25).clamp(0.0, 0.75);
            let v0 = (((i * 3) % 4) as f32 * 0.25).clamp(0.0, 0.75);
            let rot = Vec3::new(
                self.range(0.0, std::f32::consts::TAU),
                self.range(0.0, std::f32::consts::TAU),
                self.range(0.0, std::f32::consts::TAU),
            );
            let rot_vel = Vec3::new(
                self.range(-14.0, 14.0),
                self.range(-14.0, 14.0),
                self.range(-14.0, 14.0),
            );
            let lifetime = self.range(0.32, 0.54);
            self.chips.push(BreakChip {
                pos: spawn_pos,
                vel,
                rot,
                rot_vel,
                base_half_size: half_size,
                age: 0.0,
                lifetime,
                face_tiles: sanitized_tiles,
                sky_light: sky_u8,
                uv_min: [u0, v0],
                uv_span: 0.25,
                floor_y,
                restitution: 0.32,
                density: 1.5,
                water_surface_y: f32::NEG_INFINITY,
                buoyancy_phase: 0.0,
                on_ground: false,
                emissive,
                foliage,
                flutter_leaf: false,
                flutter_phase: 0.0,
            });
        }
    }

    /// Backwards-compatible single-tile burst forwarding cleanly into `spawn_block_shatter`.
    pub fn spawn_textured_burst(
        &mut self,
        world_pos: Vec3,
        tile_idx: u32,
        sky_light: f32,
        is_small: bool,
    ) {
        let tile = (tile_idx as usize).min(tiles::TILE_COUNT - 1) as u8;
        self.spawn_block_shatter(world_pos, [tile; 6], sky_light, is_small, world_pos.y - 0.5);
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
        self.spawn_block_shatter(world_pos, [tile; 6], sky_light, is_micro, world_pos.y - 0.5);
    }

    /// Advances active sub-voxels using the monotonic `world_elapsed` clock (delta = 0 while paused!),
    /// applying `-18.5 m/s²` gravity and physical ground bounce + friction settle on `floor_y`.
    pub fn step_to_elapsed(&mut self, world_elapsed: f32) {
        let dt = match self.last_elapsed {
            Some(prev) if world_elapsed >= prev => (world_elapsed - prev).min(0.05),
            _ => 0.0,
        };
        self.last_elapsed = Some(world_elapsed);

        if dt <= 0.0 || self.chips.is_empty() {
            return;
        }

        let air_drag = (-1.15 * dt).exp();
        let water_vel_drag = (-6.2 * dt).exp();
        let water_rot_drag = (-5.0 * dt).exp();
        let water_align = 1.0 - (-6.5 * dt).exp();
        let rest_slide_drag = (-7.5 * dt).exp();

        self.chips.retain_mut(|chip| {
            chip.age += dt;
            if chip.age >= chip.lifetime {
                return false;
            }

            let h = chip.current_half_size();
            let in_water = chip.water_surface_y.is_finite() && (chip.pos.y - h) <= chip.water_surface_y;

            if in_water && chip.density < 0.95 {
                // Buoyant material (WOOD, BRANCH_CLUSTER, flora): hydrodynamic drag + Archimedes
                // lift toward gently bobbing waterline + smooth horizontal resting orientation!
                chip.vel *= water_vel_drag;
                chip.rot_vel *= water_rot_drag;
                let bob = (world_elapsed * 4.0 + chip.buoyancy_phase).sin() * 0.012;
                let target_y =
                    (chip.water_surface_y - chip.base_half_size * 0.25 + bob).max(chip.floor_y + h);
                let buoyancy_acc = ((target_y - chip.pos.y) * 28.0).clamp(-10.0, 18.0);
                chip.vel.y += buoyancy_acc * dt;
                chip.pos += chip.vel * dt;
                if chip.pos.y - h < chip.floor_y {
                    chip.pos.y = chip.floor_y + h;
                    chip.vel.y = chip.vel.y.max(0.0);
                }
                if (chip.pos.y - target_y).abs() < 0.16 {
                    let snap_x = (chip.rot.x / std::f32::consts::FRAC_PI_2).round()
                        * std::f32::consts::FRAC_PI_2;
                    let snap_z = (chip.rot.z / std::f32::consts::FRAC_PI_2).round()
                        * std::f32::consts::FRAC_PI_2;
                    chip.rot.x += (snap_x - chip.rot.x) * water_align;
                    chip.rot.z += (snap_z - chip.rot.z) * water_align;
                }
                chip.rot += chip.rot_vel * dt;
                chip.on_ground = false;
                return true;
            }

            if chip.on_ground {
                chip.vel.x *= rest_slide_drag;
                chip.vel.z *= rest_slide_drag;
                chip.vel.y = 0.0;
                chip.pos.x += chip.vel.x * dt;
                chip.pos.z += chip.vel.z * dt;
                chip.pos.y = chip.floor_y + h;
                chip.rot_vel *= rest_slide_drag;
                chip.rot += chip.rot_vel * dt;
                return true;
            }

            if in_water {
                // Dense submerged material (STONE, DIRT, masonry): viscous drag + reduced gravity
                // + heavily damped floor rebound (`restitution * 0.25`)!
                chip.vel *= water_vel_drag;
                chip.rot_vel *= water_rot_drag;
                let eff_grav =
                    CHIP_GRAVITY * ((chip.density - 1.0) / chip.density.max(0.01)).clamp(0.14, 0.58);
                chip.vel.y += eff_grav * dt;
                chip.pos += chip.vel * dt;
                chip.rot += chip.rot_vel * dt;

                if chip.pos.y - h <= chip.floor_y {
                    chip.pos.y = chip.floor_y + h;
                    if chip.vel.y < 0.0 {
                        let bounce_vy =
                            (-chip.vel.y * (chip.restitution * 0.25).clamp(0.02, 0.25)).max(0.0);
                        chip.vel.x *= GROUND_FRICTION;
                        chip.vel.z *= GROUND_FRICTION;
                        chip.rot_vel *= GROUND_TUMBLE_DAMP;
                        if bounce_vy < GROUND_SETTLE_SPEED {
                            chip.vel.y = 0.0;
                            chip.on_ground = true;
                        } else {
                            chip.vel.y = bounce_vy;
                        }
                    }
                }
                return true;
            }

            if chip.flutter_leaf {
                // Aerodynamic slow leaf descent + sinusoidal wind drift & banking oscillation
                chip.vel.x *= (-1.8 * dt).exp();
                chip.vel.z *= (-1.8 * dt).exp();
                chip.vel.y = (chip.vel.y - 3.2 * dt).max(-1.12);
                let phase = chip.flutter_phase + chip.age * 2.65;
                let sway_x = phase.sin() * 0.44;
                let sway_z = (phase * 0.78 + 1.15).cos() * 0.36;
                chip.pos.x += (chip.vel.x + sway_x) * dt;
                chip.pos.z += (chip.vel.z + sway_z) * dt;
                chip.pos.y += chip.vel.y * dt;
                chip.rot.x = (phase * 1.12).sin() * 0.46;
                chip.rot.z = (phase * 0.84 + 0.90).cos() * 0.50;
                chip.rot.y += chip.rot_vel.y * dt;

                let leaf_h = h * 0.20;
                if chip.pos.y - leaf_h <= chip.floor_y {
                    chip.pos.y = chip.floor_y + leaf_h;
                    chip.vel = Vec3::ZERO;
                    chip.rot.x = 0.0;
                    chip.rot.z = 0.0;
                    chip.rot_vel = Vec3::ZERO;
                    chip.on_ground = true;
                }
                return true;
            }

            chip.vel.x *= air_drag;
            chip.vel.z *= air_drag;
            let gravity = if chip.foliage {
                CHIP_GRAVITY * FOLIAGE_GRAVITY_SCALE
            } else {
                CHIP_GRAVITY
            };
            chip.vel.y += gravity * dt;
            chip.pos += chip.vel * dt;
            chip.rot += chip.rot_vel * dt;

            if chip.pos.y - h <= chip.floor_y {
                chip.pos.y = chip.floor_y + h;
                if chip.vel.y < 0.0 {
                    let bounce_vy = (-chip.vel.y * chip.restitution.clamp(0.05, 0.75)).max(0.0);
                    chip.vel.x *= GROUND_FRICTION;
                    chip.vel.z *= GROUND_FRICTION;
                    chip.rot_vel *= GROUND_TUMBLE_DAMP;
                    if bounce_vy < GROUND_SETTLE_SPEED {
                        chip.vel.y = 0.0;
                        chip.on_ground = true;
                    } else {
                        chip.vel.y = bounce_vy;
                    }
                }
            }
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
            let h = chip.current_half_size();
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
fn sanitize_chip_tile(t: u8) -> u8 {
    let clamped = (t as usize).min(tiles::TILE_COUNT - 1) as u8;
    match clamped {
        tiles::FLORA_MUSHROOM => tiles::FOREST_PATH,
        tiles::FLORA_FERN | tiles::FLORA_GRASS_TUFT => tiles::LEAF_EMERALD,
        tiles::FLORA_BLUEBELL => tiles::LEAF_LIME,
        other => other,
    }
}

#[inline]
fn is_foliage_tile(t: u8) -> bool {
    matches!(
        t,
        tiles::LEAF_EMERALD | tiles::LEAF_AUTUMN | tiles::LEAF_LIME | tiles::PINE_NEEDLES
    )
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
    let (hx, hy, hz) = if chip.flutter_leaf {
        (h * 1.50, h * 0.16, h * 1.22)
    } else {
        (h, h, h)
    };
    let corners = [
        Vec3::new(-hx, -hy, -hz),
        Vec3::new(hx, -hy, -hz),
        Vec3::new(hx, hy, -hz),
        Vec3::new(-hx, hy, -hz),
        Vec3::new(-hx, -hy, hz),
        Vec3::new(hx, -hy, hz),
        Vec3::new(hx, hy, hz),
        Vec3::new(-hx, hy, hz),
    ]
    .map(|p| xf.transform_point3(p).to_array());

    let u0 = chip.uv_min[0];
    let v0 = chip.uv_min[1];
    let u1 = (u0 + chip.uv_span).min(1.0);
    let v1 = (v0 + chip.uv_span).min(1.0);
    let quad_uvs = [[u0, v1], [u1, v1], [u1, v0], [u0, v0]];
    let tri_uv_idx = [0usize, 1, 2, 0, 2, 3];

    // Outward CCW faces matching `voxel_pipeline` (`CullModeFlags::BACK`, `COUNTER_CLOCKWISE`)
    // paired with their canonical `VoxelVertex` local face index (`0:+X, 1:-X, 2:+Y, 3:-Y, 4:+Z, 5:-Z`)
    let faces: [([usize; 6], Vec3, usize); 6] = [
        ([1, 2, 6, 1, 6, 5], Vec3::X, 0),
        ([0, 4, 7, 0, 7, 3], Vec3::NEG_X, 1),
        ([3, 7, 6, 3, 6, 2], Vec3::Y, 2),
        ([0, 1, 5, 0, 5, 4], Vec3::NEG_Y, 3),
        ([4, 5, 6, 4, 6, 7], Vec3::Z, 4),
        ([0, 3, 2, 0, 2, 1], Vec3::NEG_Z, 5),
    ];

    for (indices, local_n, local_face_idx) in faces {
        let world_n = xf.transform_vector3(local_n).normalize_or_zero();
        let normal_idx = nearest_voxel_normal_idx(world_n);
        let tile_idx = chip.face_tiles[local_face_idx];
        let face_emissive = chip.emissive && tile_idx == tiles::AMBER_LANTERN;
        let ao = if normal_idx == 2 { 3 } else { 2 };
        for k in 0..6 {
            out.push(VoxelVertex::with_all(
                corners[indices[k]],
                quad_uvs[tri_uv_idx[k]],
                normal_idx,
                tile_idx,
                ao,
                0.78,
                face_emissive,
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
    use std::collections::HashSet;

    #[test]
    fn textured_voxel_chips_pack_tile_uvs_and_cave_skylight_and_freeze_on_pause() {
        let mut sys = BreakChipSystem::new();
        sys.step_to_elapsed(5.0);

        // Spawn in a pitch-black cave (sky_light = 0.0) breaking STONE (tile 3)
        sys.spawn_textured_burst(
            Vec3::new(-28.5, -287.5, -31.5),
            tiles::STONE as u32,
            0.0,
            false,
        );
        assert_eq!(sys.active_count(), 64);

        sys.step_to_elapsed(5.08);
        let verts_a = sys.build_voxel_vertices();
        assert_eq!(verts_a.len(), 64 * 36);
        for v in &verts_a {
            let tile = (v.packed_meta >> 3) & 255;
            let sky = (v.packed_meta >> 24) & 15;
            assert_eq!(
                tile,
                tiles::STONE as u32,
                "Chip must sample broken block's tile_idx"
            );
            assert_eq!(
                sky, 0,
                "Cave chip must pack sky_light = 0 so it is genuinely dark!"
            );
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

        // Advance past max lifetime (1.35s): all chips expire cleanly
        let mut t = 5.08;
        for _ in 0..45 {
            t += 0.04;
            sys.step_to_elapsed(t);
        }
        assert_eq!(sys.active_count(), 0);
        assert!(sys.build_voxel_vertices().is_empty());

        // Outdoor sunlit wood burst packs full sky_light = 15
        sys.spawn_textured_burst(
            Vec3::new(0.5, 16.5, 0.5),
            tiles::WOOD_SIDE as u32,
            1.0,
            false,
        );
        let sun_verts = sys.build_voxel_vertices();
        assert!(!sun_verts.is_empty());
        assert_eq!(
            (sun_verts[0].packed_meta >> 3) & 255,
            tiles::WOOD_SIDE as u32
        );
        assert_eq!((sun_verts[0].packed_meta >> 24) & 15, 15);
    }

    #[test]
    fn block_shatter_spawns_64_fine_multiface_microvoxels_and_respects_restitution_and_lantern_post() {
        let mut sys = BreakChipSystem::new();
        sys.step_to_elapsed(1.0);

        // 1. Full Grass block -> 4x4x4 = 64 fine micro-voxels (base_half_size <= 0.042, uv_span = 0.25)
        let grass_faces = [
            tiles::GRASS_SIDE,
            tiles::GRASS_SIDE,
            tiles::GRASS_TOP,
            tiles::DIRT,
            tiles::GRASS_SIDE,
            tiles::GRASS_SIDE,
        ];
        let floor_y = 16.0;
        sys.spawn_block_shatter(Vec3::new(4.5, 16.5, 4.5), grass_faces, 1.0, false, floor_y);
        assert_eq!(
            sys.active_count(),
            64,
            "full block must shatter into 4x4x4 = 64 fine micro-voxels"
        );
        for chip in &sys.chips {
            assert!(
                chip.base_half_size <= 0.042 && chip.base_half_size >= 0.024,
                "fine micro-voxel base_half_size out of bounds: {}",
                chip.base_half_size
            );
            assert!((chip.uv_span - 0.25).abs() < 1e-6);
        }

        let verts = sys.build_voxel_vertices();
        assert_eq!(verts.len(), 64 * 36);
        let mut seen_tiles = HashSet::new();
        for v in &verts {
            seen_tiles.insert(((v.packed_meta >> 3) & 255) as u8);
        }
        assert!(seen_tiles.contains(&tiles::GRASS_TOP));
        assert!(seen_tiles.contains(&tiles::GRASS_SIDE));
        assert!(seen_tiles.contains(&tiles::DIRT));

        // Step physics forward and confirm chips bounce & never penetrate below floor_y
        let mut t = 1.0;
        let mut any_settled = false;
        for _ in 0..45 {
            t += 0.02;
            sys.step_to_elapsed(t);
            for chip in &sys.chips {
                let h = chip.current_half_size();
                assert!(
                    chip.pos.y - h >= floor_y - 1e-4,
                    "chip fell below floor_y: pos.y={}, h={}, floor_y={}",
                    chip.pos.y,
                    h,
                    floor_y
                );
                if chip.on_ground {
                    any_settled = true;
                }
            }
        }
        assert!(any_settled, "chips should bounce and settle cleanly onto floor_y");

        // 2. Sculpted LANTERN_POST -> multi-material SubVoxelGrid shatter (stone, mossy stone, emissive amber!)
        sys.clear();
        sys.step_to_elapsed(10.0);
        sys.spawn_block_shatter_ex(
            Vec3::new(2.5, 16.5, 2.5),
            BlockId::LANTERN_POST,
            IVec3::new(2, 16, 2),
            [tiles::STONE; 6],
            0.0, // sealed cave -> sky_light = 0, but AmberCore fragments stay emissive!
            false,
            floor_y,
            0.40,
        );
        assert!(
            sys.active_count() >= 32 && sys.active_count() <= 64,
            "LANTERN_POST should shatter into exact occupied sub-voxels (got {})",
            sys.active_count()
        );
        let post_verts = sys.build_voxel_vertices();
        let mut post_tiles = HashSet::new();
        let mut any_emissive_amber = false;
        let mut any_non_emissive_stone = false;
        for v in &post_verts {
            let tile = ((v.packed_meta >> 3) & 255) as u8;
            let flags = (v.packed_meta >> 21) & 7;
            let sky = (v.packed_meta >> 24) & 15;
            assert_eq!(sky, 0, "cave LANTERN_POST shards must pack sky_light = 0");
            post_tiles.insert(tile);
            if tile == tiles::AMBER_LANTERN && (flags & 1) != 0 {
                any_emissive_amber = true;
            }
            if tile == tiles::STONE && (flags & 1) == 0 {
                any_non_emissive_stone = true;
            }
        }
        assert!(post_tiles.contains(&tiles::STONE));
        assert!(post_tiles.contains(&tiles::MOSSY_STONE));
        assert!(post_tiles.contains(&tiles::AMBER_LANTERN));
        assert!(any_emissive_amber, "LANTERN_POST amber shards must be emissive");
        assert!(any_non_emissive_stone, "LANTERN_POST stone shards must be non-emissive");

        // 3. Material-differentiated bounce restitution: high restitution rebounds faster/higher than low!
        let make_drop_sys = |restitution: f32| {
            let mut s = BreakChipSystem::new();
            s.step_to_elapsed(0.0);
            s.chips.push(BreakChip {
                pos: Vec3::new(0.0, 16.10, 0.0),
                vel: Vec3::new(0.0, -5.0, 0.0),
                rot: Vec3::ZERO,
                rot_vel: Vec3::ZERO,
                base_half_size: 0.03,
                age: 0.0,
                lifetime: 2.0,
                face_tiles: [tiles::STONE; 6],
                sky_light: 15,
                uv_min: [0.0, 0.0],
                uv_span: 0.25,
                floor_y: 16.0,
                restitution,
                density: 2.60,
                water_surface_y: f32::NEG_INFINITY,
                buoyancy_phase: 0.0,
                on_ground: false,
                emissive: false,
                foliage: false,
                flutter_leaf: false,
                flutter_phase: 0.0,
            });
            s
        };
        let mut low_rest = make_drop_sys(0.10);
        let mut high_rest = make_drop_sys(0.68);
        low_rest.step_to_elapsed(0.04);
        high_rest.step_to_elapsed(0.04);
        assert!(
            low_rest.chips[0].on_ground,
            "low-restitution (0.10) soil chip should settle immediately on impact"
        );
        assert!(
            !high_rest.chips[0].on_ground && high_rest.chips[0].vel.y > 2.5,
            "high-restitution (0.68) stone chip should rebound briskly (vy={})",
            high_rest.chips[0].vel.y
        );

        // 4. Small / flora shatter spawns 18 tiny foliage micro-voxels
        sys.clear();
        sys.step_to_elapsed(20.0);
        sys.spawn_block_shatter(
            Vec3::new(1.5, 16.2, 1.5),
            [tiles::FLORA_FERN; 6],
            1.0,
            true,
            floor_y,
        );
        assert_eq!(sys.active_count(), 18);
        assert!(sys.chips.iter().all(|c| c.base_half_size <= 0.033 && c.foliage));
    }

    #[test]
    fn buoyant_wood_chips_float_at_water_surface_while_stone_sinks_slower_than_air() {
        let water_y = 15.88;
        let floor_y = 13.0;

        // 1. WOOD (density = 0.72 < 0.95) shattered above/inside water floats and bobs at water_y!
        let mut wood_sys = BreakChipSystem::new();
        wood_sys.step_to_elapsed(0.0);
        wood_sys.spawn_block_shatter_fluid(
            Vec3::new(0.5, 15.65, 0.5),
            BlockId::WOOD,
            IVec3::new(0, 15, 0),
            [tiles::WOOD_SIDE; 6],
            1.0,
            false,
            floor_y,
            0.30,
            0.72,
            water_y,
        );
        assert_eq!(wood_sys.active_count(), 64);

        let mut t = 0.0;
        for _ in 0..60 {
            t += 0.02; // 1.20 s total
            wood_sys.step_to_elapsed(t);
        }
        assert!(
            !wood_sys.chips.is_empty(),
            "Buoyant wood chips should still be floating visibly after 1.20 s"
        );
        let avg_wood_y: f32 =
            wood_sys.chips.iter().map(|c| c.pos.y).sum::<f32>() / wood_sys.chips.len() as f32;
        assert!(
            (avg_wood_y - water_y).abs() < 0.12,
            "WOOD micro-voxels (density=0.72) must float near water_surface_y={water_y}, got avg_y={avg_wood_y:.3}"
        );
        for c in &wood_sys.chips {
            assert!(
                c.pos.y > floor_y + 1.5,
                "Buoyant wood chip sank toward pond floor: y={:.3}",
                c.pos.y
            );
        }

        // 2. STONE (density = 2.60 >= 0.95) sinks slower in water than in dry air and settles on floor_y!
        let make_stone_drop = |surface_y: f32| {
            let mut s = BreakChipSystem::new();
            s.step_to_elapsed(0.0);
            s.chips.push(BreakChip {
                pos: Vec3::new(0.0, 15.70, 0.0),
                vel: Vec3::ZERO,
                rot: Vec3::ZERO,
                rot_vel: Vec3::ZERO,
                base_half_size: 0.03,
                age: 0.0,
                lifetime: 4.0,
                face_tiles: [tiles::STONE; 6],
                sky_light: 15,
                uv_min: [0.0, 0.0],
                uv_span: 0.25,
                floor_y,
                restitution: 0.44,
                density: 2.60,
                water_surface_y: surface_y,
                buoyancy_phase: 0.0,
                on_ground: false,
                emissive: false,
                foliage: false,
                flutter_leaf: false,
                flutter_phase: 0.0,
            });
            s
        };

        let mut stone_air = make_stone_drop(f32::NEG_INFINITY);
        let mut stone_water = make_stone_drop(water_y);
        let mut t2 = 0.0;
        for _ in 0..25 {
            t2 += 0.02; // 0.50 s
            stone_air.step_to_elapsed(t2);
            stone_water.step_to_elapsed(t2);
        }
        assert!(
            stone_water.chips[0].pos.y > stone_air.chips[0].pos.y + 0.5,
            "STONE must sink noticeably slower in water (y={:.3}) than in dry air (y={:.3})",
            stone_water.chips[0].pos.y,
            stone_air.chips[0].pos.y
        );

        // Continue stepping until submerged stone reaches & settles cleanly on floor_y
        for _ in 0..100 {
            t2 += 0.02; // +2.00 s (2.50 s total)
            stone_water.step_to_elapsed(t2);
        }
        let h = stone_water.chips[0].current_half_size();
        assert!(
            (stone_water.chips[0].pos.y - (floor_y + h)).abs() < 0.02,
            "Dense STONE chip should finish resting on pond floor_y={}, got y={:.3}",
            floor_y + h,
            stone_water.chips[0].pos.y
        );
    }

    #[test]
    fn falling_leaves_flutter_slowly_and_settle_flat() {
        let mut leaves = BreakChipSystem::new();
        leaves.step_to_elapsed(0.0);
        leaves.spawn_falling_leaves(
            Vec3::new(2.0, 21.0, 3.0),
            tiles::LEAF_EMERALD,
            15.0 / 15.0,
            16.0,
            f32::NEG_INFINITY,
            8,
        );
        assert_eq!(leaves.active_count(), 8);

        let y0 = leaves.chips[0].pos.y;
        let mut t = 0.0;
        for _ in 0..20 {
            t += 0.025; // 0.50 s
            leaves.step_to_elapsed(t);
        }
        let y_mid = leaves.chips[0].pos.y;
        assert!(
            y_mid < y0 - 0.15 && y_mid > y0 - 0.90,
            "Fluttering leaf must drift down gently in 0.50s (start={y0:.3}, mid={y_mid:.3})"
        );
        let verts = leaves.build_voxel_vertices();
        assert_eq!(verts.len(), 8 * 36);
    }
}
