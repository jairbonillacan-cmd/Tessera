use devand_voxel::block::tiles;

/// Crisp artisanal 32x32 PBR voxel texture resolution (6 mip levels: 32 -> 16 -> 8 -> 4 -> 2 -> 1).
pub const TILE_SIZE: usize = 32;

/// Full 3-Channel PBR Texture2DArray Bundle (20 crisp 32x32 artisanal layers each):
/// - `albedo_layers`: sRGB base color + alpha (cutout flora)
/// - `normal_layers`: Linear UNORM tangent-space normal maps derived from per-texel height micro-bevels
/// - `material_layers`: Linear UNORM RGBA -> R=Roughness, G=Metallic, B=Micro-AO, A=Emissive
pub struct PbrTextureSuite {
    pub albedo_layers: Vec<Vec<u8>>,
    pub normal_layers: Vec<Vec<u8>>,
    pub material_layers: Vec<Vec<u8>>,
}

struct TexelPbr {
    rgba: [u8; 4],
    height: f32,    // 0.0..1.0 surface micro-bevel height relief for tangent-space normal generation
    roughness: f32, // 0.0..1.0
    metallic: f32,  // 0.0..1.0
    ao: f32,        // 0.0..1.0 micro cavity occlusion
    emissive: f32,  // 0.0..1.0 self-illumination mask
}

pub fn build_pbr_texture_suite() -> PbrTextureSuite {
    let mut albedo_layers = Vec::with_capacity(tiles::TILE_COUNT);
    let mut normal_layers = Vec::with_capacity(tiles::TILE_COUNT);
    let mut material_layers = Vec::with_capacity(tiles::TILE_COUNT);

    for tile_idx in 0..(tiles::TILE_COUNT as u8) {
        let mut albedo = vec![0u8; TILE_SIZE * TILE_SIZE * 4];
        let mut material = vec![0u8; TILE_SIZE * TILE_SIZE * 4];
        let mut heights = [0.5f32; TILE_SIZE * TILE_SIZE];

        for py in 0..TILE_SIZE {
            for px in 0..TILE_SIZE {
                let t = sample_texel_pbr(tile_idx, px, py);
                let idx = py * TILE_SIZE + px;
                let off = idx * 4;
                albedo[off..off + 4].copy_from_slice(&t.rgba);
                heights[idx] = t.height;
                material[off] = (t.roughness.clamp(0.04, 1.0) * 255.0) as u8;
                material[off + 1] = (t.metallic.clamp(0.0, 1.0) * 255.0) as u8;
                material[off + 2] = (t.ao.clamp(0.2, 1.0) * 255.0) as u8;
                material[off + 3] = (t.emissive.clamp(0.0, 1.0) * 255.0) as u8;
            }
        }

        let normal = compute_normal_map_from_height(&heights, normal_strength_for_tile(tile_idx));
        albedo_layers.push(albedo);
        normal_layers.push(normal);
        material_layers.push(material);
    }

    PbrTextureSuite {
        albedo_layers,
        normal_layers,
        material_layers,
    }
}

fn normal_strength_for_tile(tile: u8) -> f32 {
    match tile {
        tiles::STONE | tiles::MOSSY_STONE => 2.8,
        tiles::WOOD_SIDE | tiles::BRANCH_BARK => 2.4,
        tiles::WOOD_TOP => 1.8,
        tiles::BIRCH_BARK => 1.7,
        tiles::AMBER_LANTERN => 3.2,
        tiles::GRASS_TOP | tiles::GRASS_SIDE | tiles::DIRT | tiles::FOREST_PATH => 1.65,
        tiles::LEAF_EMERALD | tiles::LEAF_AUTUMN | tiles::LEAF_LIME | tiles::PINE_NEEDLES => 1.85,
        _ => 0.45,
    }
}

fn compute_normal_map_from_height(heights: &[f32; TILE_SIZE * TILE_SIZE], strength: f32) -> Vec<u8> {
    let mut out = vec![0u8; TILE_SIZE * TILE_SIZE * 4];
    let sample = |x: isize, y: isize| -> f32 {
        let wx = x.rem_euclid(TILE_SIZE as isize) as usize;
        let wy = y.rem_euclid(TILE_SIZE as isize) as usize;
        heights[wy * TILE_SIZE + wx]
    };

    for y in 0..TILE_SIZE as isize {
        for x in 0..TILE_SIZE as isize {
            // Sobel height gradient with periodic wrap for seamless 32x32 tiling
            let tl = sample(x - 1, y - 1);
            let t = sample(x, y - 1);
            let tr = sample(x + 1, y - 1);
            let l = sample(x - 1, y);
            let r = sample(x + 1, y);
            let bl = sample(x - 1, y + 1);
            let b = sample(x, y + 1);
            let br = sample(x + 1, y + 1);

            let dx = (tr + 2.0 * r + br) - (tl + 2.0 * l + bl);
            let dy = (bl + 2.0 * b + br) - (tl + 2.0 * t + tr);

            let nx = -dx * strength;
            let ny = -dy * strength;
            let nz = 1.0f32;
            let inv_len = 1.0 / (nx * nx + ny * ny + nz * nz).sqrt();

            let off = (y as usize * TILE_SIZE + x as usize) * 4;
            out[off] = (((nx * inv_len) * 0.5 + 0.5).clamp(0.0, 1.0) * 255.0) as u8;
            out[off + 1] = (((ny * inv_len) * 0.5 + 0.5).clamp(0.0, 1.0) * 255.0) as u8;
            out[off + 2] = (((nz * inv_len) * 0.5 + 0.5).clamp(0.0, 1.0) * 255.0) as u8;
            out[off + 3] = 255;
        }
    }
    out
}

#[inline]
fn hash2(x: usize, y: usize, seed: u32) -> u32 {
    let mut h = (x as u32)
        .wrapping_mul(374761393)
        .wrapping_add((y as u32).wrapping_mul(668265263))
        .wrapping_add(seed.wrapping_mul(1442695041));
    h = (h ^ (h >> 13)).wrapping_mul(1274126177);
    h ^ (h >> 16)
}

#[inline]
fn jitter_opaque(base: [u8; 3], delta: i32) -> [u8; 4] {
    [
        (base[0] as i32 + delta).clamp(0, 255) as u8,
        (base[1] as i32 + delta).clamp(0, 255) as u8,
        (base[2] as i32 + delta).clamp(0, 255) as u8,
        255,
    ]
}

fn sample_texel_pbr(tile: u8, x: usize, y: usize) -> TexelPbr {
    let h = hash2(x, y, tile as u32 + 17);
    let n = (h & 0xFF) as i32;
    let nf = n as f32 / 255.0;

    match tile {
        tiles::GRASS_TOP => {
            // Artisanal 32x32 layered woodland moss, directional grass blades & rare fallen birch leaf specks
            let tuft_cell = hash2(x / 3, y / 2, 109);
            let blade_dir = (x + (y / 2)) % 4;
            let is_blade_tip = (tuft_cell % 5 == 0) && blade_dir == 1 && (y % 2 == 0);
            let is_blade_shadow = (tuft_cell % 4 == 2) && blade_dir == 3;
            let is_leaf_speck =
                (hash2(x / 2, y / 2, 223) % 37 == 0) && ((x + y) % 2 == 0 || (h % 3 == 0));

            let (base, height, rough, ao) = if is_leaf_speck {
                ([142, 108, 54], 0.78, 0.78, 0.98)
            } else if is_blade_tip {
                ([98, 126, 56], 0.90, 0.80, 1.0)
            } else if is_blade_shadow {
                ([44, 72, 34], 0.28, 0.94, 0.74)
            } else {
                let cluster = hash2(x / 4, y / 4, 41) % 3;
                match cluster {
                    0 => ([58, 90, 42], 0.56 + nf * 0.20, 0.86, 0.92),
                    1 => ([68, 104, 48], 0.62 + nf * 0.18, 0.84, 0.95),
                    _ => ([52, 82, 38], 0.44 + nf * 0.18, 0.90, 0.86),
                }
            };
            TexelPbr {
                rgba: jitter_opaque(base, (n % 9) - 4),
                height,
                roughness: (rough + nf * 0.08).clamp(0.72, 0.98),
                metallic: 0.0,
                ao,
                emissive: 0.0,
            }
        }
        tiles::GRASS_SIDE => {
            // Crisp scalloped 32x32 overhanging emerald turf blades over layered woodland earth
            let col_wave = (hash2(x / 2, 0, 99) % 5) as usize;
            let fine_jag = (hash2(x, 1, 131) % 3) as usize;
            let fringe = 5 + col_wave + fine_jag; // 5..11 px overhang out of 32
            if y < fringe {
                let mut t = sample_texel_pbr(tiles::GRASS_TOP, x, y);
                let edge_dist = fringe - 1 - y;
                t.height = if edge_dist == 0 { 0.72 } else { 0.88 };
                if edge_dist == 0 {
                    // Shaded curled turf lip
                    t.rgba = jitter_opaque([t.rgba[0], t.rgba[1], t.rgba[2]], -18);
                    t.ao = 0.76;
                } else if y <= 1 {
                    // Sunlit upper turf bevel
                    t.rgba = jitter_opaque([t.rgba[0], t.rgba[1], t.rgba[2]], 10);
                    t.height = 0.94;
                }
                t
            } else {
                let mut t = sample_texel_pbr(tiles::DIRT, x, y);
                if y == fringe {
                    // Crisp dark contact shadow groove tucked beneath the turf overhang
                    t.rgba = jitter_opaque([t.rgba[0], t.rgba[1], t.rgba[2]], -28);
                    t.height = 0.16;
                    t.ao = 0.56;
                } else if y == fringe + 1 {
                    t.rgba = jitter_opaque([t.rgba[0], t.rgba[1], t.rgba[2]], -12);
                    t.ao *= 0.85;
                }
                t
            }
        }
        tiles::DIRT => {
            // Artisanal 32x32 forest loam: earthy clods, root fibers & smooth mineral pebbles
            let clod = hash2(x / 3, y / 3, 55);
            let peb_cell = hash2(x / 4, y / 4, 811);
            let px_in = x % 4;
            let py_in = y % 4;
            let is_pebble = (peb_cell % 11 == 0)
                && (px_in == 1 || px_in == 2)
                && (py_in == 1 || py_in == 2);
            let is_root = (hash2(x / 5, y, 607) % 23 == 0) && ((x + y) % 3 != 0);

            let (base, height, rough, ao) = if is_pebble {
                let hi = px_in == 1 && py_in == 1;
                (
                    if hi { [154, 138, 114] } else { [126, 112, 92] },
                    if hi { 0.90 } else { 0.78 },
                    0.56,
                    1.0,
                )
            } else if is_root {
                ([64, 44, 28], 0.34, 0.92, 0.76)
            } else if (clod % 5 == 0) || n < 44 {
                ([72, 50, 34], 0.26 + nf * 0.14, 0.96, 0.76)
            } else if clod % 5 == 1 || n > 205 {
                ([114, 82, 52], 0.70 + nf * 0.14, 0.86, 0.96)
            } else {
                ([92, 66, 44], 0.48 + nf * 0.18, 0.92, 0.90)
            };
            TexelPbr {
                rgba: jitter_opaque(base, ((h >> 8) % 9) as i32 - 4),
                height,
                roughness: rough,
                metallic: 0.0,
                ao,
                emissive: 0.0,
            }
        }
        tiles::FOREST_PATH => {
            // Rich woodland humus trail with crisp 32x32 golden/ochre fallen leaves, pebbles & twigs
            let lx = x / 3;
            let ly = y / 3;
            let leaf_h = hash2(lx, ly, 313);
            let sub_x = x % 3;
            let sub_y = y % 3;
            let is_leaf = (leaf_h % 7 == 0)
                && !((sub_x == 0 && sub_y == 0) || (sub_x == 2 && sub_y == 2));
            let is_stone = (hash2(x / 4, y / 4, 419) % 13 == 0)
                && (1..=2).contains(&(x % 4))
                && (1..=2).contains(&(y % 4));
            let is_twig = (hash2(x / 4, y, 521) % 31 == 0) && (x % 4 < 3);

            if is_leaf {
                let gold = match leaf_h % 3 {
                    0 => [206, 156, 56], // bright golden birch leaf
                    1 => [164, 108, 44], // warm autumn ochre
                    _ => [138, 78, 36],  // russet oak leaf
                };
                TexelPbr {
                    rgba: jitter_opaque(gold, (n % 9) - 4),
                    height: 0.80,
                    roughness: 0.74,
                    metallic: 0.0,
                    ao: 0.98,
                    emissive: 0.0,
                }
            } else if is_stone {
                TexelPbr {
                    rgba: jitter_opaque([134, 128, 118], (n % 9) - 4),
                    height: 0.86,
                    roughness: 0.52,
                    metallic: 0.03,
                    ao: 0.98,
                    emissive: 0.0,
                }
            } else if is_twig {
                TexelPbr {
                    rgba: jitter_opaque([66, 44, 28], (n % 7) - 3),
                    height: 0.72,
                    roughness: 0.86,
                    metallic: 0.0,
                    ao: 0.88,
                    emissive: 0.0,
                }
            } else {
                let mut t = sample_texel_pbr(tiles::DIRT, x, y);
                t.rgba = jitter_opaque([t.rgba[0], t.rgba[1], t.rgba[2]], -14);
                t
            }
        }
        tiles::STONE | tiles::MOSSY_STONE => {
            // Artisanal 32x32 dressed ashlar stone bricks: 4 courses x 2 staggered 16x8 bricks
            // with recessed mortar joints, crisp micro-bevel highlights, lower chamfers & mineral flecks!
            let row = y / 8;
            let row_shift = (row % 2) * 8;
            let sx = (x + row_shift) % 32;
            let brick_x = sx % 16;
            let brick_y = y % 8;
            let brick_id = hash2(sx / 16, row, 404);
            let tint = ((brick_id % 21) as i32) - 10;

            let is_mortar = brick_y == 7 || brick_x == 15;
            let is_top_bevel = brick_y == 0 && brick_x < 15;
            let is_left_bevel = brick_x == 0 && brick_y < 7;
            let is_bot_chamfer = (brick_y == 6 && brick_x < 15) || (brick_x == 14 && brick_y < 7);
            let chisel_pit = (hash2(x, y, 709) % 23 == 0) && !is_mortar;

            // Velvety creeping moss cushions clinging to mortar & top brick ledges on MOSSY_STONE
            let moss_blob = hash2(x / 3, y / 3, 911);
            let mossy_patch = tile == tiles::MOSSY_STONE
                && ((is_mortar && (hash2(x / 2, y, 919) % 3 != 0))
                    || ((brick_y <= 1 || brick_y >= 5) && (moss_blob % 3 == 0))
                    || (moss_blob % 7 == 0 && (h % 2 == 0)));

            if mossy_patch {
                let lush = (h % 3 == 0) || brick_y == 0;
                TexelPbr {
                    rgba: jitter_opaque(if lush { [58, 94, 44] } else { [42, 70, 34] }, (n % 11) - 5),
                    height: if is_mortar { 0.44 } else { 0.68 + nf * 0.14 },
                    roughness: 0.92,
                    metallic: 0.0,
                    ao: if is_mortar { 0.72 } else { 0.88 },
                    emissive: 0.0,
                }
            } else if is_mortar {
                TexelPbr {
                    rgba: jitter_opaque([34, 40, 48], (n % 9) - 4),
                    height: 0.10,
                    roughness: 0.95,
                    metallic: 0.0,
                    ao: 0.46,
                    emissive: 0.0,
                }
            } else if is_top_bevel || is_left_bevel {
                TexelPbr {
                    rgba: jitter_opaque([118, 126, 138], tint + (n % 7) - 3),
                    height: 0.90,
                    roughness: 0.44 + nf * 0.12,
                    metallic: 0.06,
                    ao: 1.0,
                    emissive: 0.0,
                }
            } else if is_bot_chamfer {
                TexelPbr {
                    rgba: jitter_opaque([66, 74, 84], tint + (n % 9) - 4),
                    height: 0.48,
                    roughness: 0.70 + nf * 0.14,
                    metallic: 0.02,
                    ao: 0.78,
                    emissive: 0.0,
                }
            } else if chisel_pit {
                TexelPbr {
                    rgba: jitter_opaque([64, 70, 80], tint + (n % 7) - 3),
                    height: 0.42,
                    roughness: 0.82,
                    metallic: 0.02,
                    ao: 0.76,
                    emissive: 0.0,
                }
            } else {
                // Fine mineral sparkle flecks in dressed limestone body
                let quartz = (h >> 12) % 31 == 0;
                TexelPbr {
                    rgba: jitter_opaque(
                        if quartz { [112, 118, 126] } else { [88, 96, 108] },
                        tint + (n % 11) - 5,
                    ),
                    height: 0.68 + nf * 0.12,
                    roughness: if quartz { 0.36 } else { 0.56 + nf * 0.18 },
                    metallic: if quartz { 0.08 } else { 0.03 },
                    ao: 0.92,
                    emissive: 0.0,
                }
            }
        }
        tiles::WOOD_TOP => {
            // Artisanal 32x32 cut timber end-grain: rugged bark rim, growth rings, radial checks & pith
            let dx = x as f32 - 15.5;
            let dy = y as f32 - 15.5;
            let dist = (dx * dx + dy * dy).sqrt();
            let ang = dy.atan2(dx);
            let ring_wobble = (ang * 3.0).sin() * 0.45 + (ang * 5.0 + 1.2).cos() * 0.30;
            let r_wob = dist + ring_wobble;
            let outer_bark = x <= 1 || x >= 30 || y <= 1 || y >= 30 || r_wob > 15.2;
            let inner_cambium = !outer_bark && (x == 2 || x == 29 || y == 2 || y == 29 || r_wob > 13.8);
            let radial_check = dist > 2.2
                && dist < 12.5
                && ((ang - 0.65).abs() < 0.055 || (ang + 2.35).abs() < 0.048);

            if outer_bark {
                let furrow = (x + y) % 3 == 0;
                TexelPbr {
                    rgba: jitter_opaque(if furrow { [48, 32, 20] } else { [74, 50, 32] }, (n % 9) - 4),
                    height: if furrow { 0.38 } else { 0.84 },
                    roughness: 0.90,
                    metallic: 0.0,
                    ao: if furrow { 0.66 } else { 0.88 },
                    emissive: 0.0,
                }
            } else if inner_cambium {
                TexelPbr {
                    rgba: jitter_opaque([168, 130, 84], (n % 7) - 3),
                    height: 0.68,
                    roughness: 0.74,
                    metallic: 0.0,
                    ao: 0.96,
                    emissive: 0.0,
                }
            } else if radial_check {
                TexelPbr {
                    rgba: jitter_opaque([78, 50, 28], (n % 7) - 3),
                    height: 0.20,
                    roughness: 0.92,
                    metallic: 0.0,
                    ao: 0.60,
                    emissive: 0.0,
                }
            } else if dist < 2.2 {
                // Dark central pith
                TexelPbr {
                    rgba: jitter_opaque([98, 66, 38], (n % 7) - 3),
                    height: 0.42,
                    roughness: 0.82,
                    metallic: 0.0,
                    ao: 0.80,
                    emissive: 0.0,
                }
            } else {
                let ring_phase = (r_wob * 0.95).fract();
                let is_dark_ring = ring_phase > 0.68;
                let (base, height, rough) = if is_dark_ring {
                    ([118, 82, 48], 0.46, 0.80)
                } else {
                    ([156, 118, 74], 0.64, 0.70)
                };
                TexelPbr {
                    rgba: jitter_opaque(base, (n % 9) - 4),
                    height,
                    roughness: rough + nf * 0.08,
                    metallic: 0.0,
                    ao: if is_dark_ring { 0.86 } else { 0.96 },
                    emissive: 0.0,
                }
            }
        }
        tiles::WOOD_SIDE => {
            // Artisanal 32x32 oak bark with meandering vertical furrows, proud sunlit bark plates & grain!
            let meander = ((y as f32 * 0.24).sin() * 1.3).round() as isize;
            let wx = (x as isize + meander).rem_euclid(32) as usize;
            let deep_furrow = (wx % 8 == 0) || ((wx + (y / 7)) % 13 == 0);
            let sub_fissure = (wx % 4 == 0) && ((hash2(wx / 4, y / 4, 211) % 2) == 0);
            let proud_ridge = (wx % 8 == 2 || wx % 8 == 3) && (n > 50);
            let cross_crack = (hash2(wx / 3, y, 307) % 29 == 0) && !deep_furrow;

            let (base, height, rough, ao) = if deep_furrow {
                ([44, 30, 18], 0.14, 0.95, 0.54)
            } else if sub_fissure || cross_crack {
                ([62, 44, 28], 0.34, 0.90, 0.72)
            } else if proud_ridge {
                ([118, 86, 54], 0.88 + nf * 0.08, 0.74, 1.0)
            } else {
                ([88, 62, 38], 0.58 + nf * 0.14, 0.82, 0.90)
            };
            TexelPbr {
                rgba: jitter_opaque(base, (n % 11) - 5),
                height,
                roughness: (rough + nf * 0.08).clamp(0.68, 0.97),
                metallic: 0.0,
                ao,
                emissive: 0.0,
            }
        }
        tiles::AMBER_LANTERN => {
            // Artisanal 32x32 forged wrought-iron cage + bronze rivets + leaded-glass specular amber panes!
            let outer_edge = x == 0 || x == 31 || y == 0 || y == 31;
            let iron_frame = x <= 2 || x >= 29 || y <= 2 || y >= 29;
            let inner_bevel = !iron_frame && (x == 3 || x == 28 || y == 3 || y == 28);
            let corner_rivet = ((x == 4 || x == 5) || (x == 26 || x == 27))
                && ((y == 4 || y == 5) || (y == 26 || y == 27));
            // Classic artisanal leaded-glass mullion lattice across the amber window
            let mullion_cross = x == 15 || x == 16 || y == 15 || y == 16;
            let mullion_collar = ((x == 14 || x == 17) && (y <= 5 || y >= 26))
                || ((y == 14 || y == 17) && (x <= 5 || x >= 26));

            if iron_frame || mullion_collar {
                let frame = if outer_edge {
                    [18, 22, 30]
                } else if x == 2 || x == 29 || y == 2 || y == 29 {
                    [44, 52, 66] // crisp metallic inner edge highlight
                } else {
                    [30, 36, 46]
                };
                TexelPbr {
                    rgba: jitter_opaque(frame, (n % 7) - 3),
                    height: if outer_edge { 0.86 } else { 0.94 },
                    roughness: 0.24 + nf * 0.08,
                    metallic: 0.92,
                    ao: if outer_edge { 0.82 } else { 0.96 },
                    emissive: 0.0,
                }
            } else if corner_rivet {
                TexelPbr {
                    rgba: jitter_opaque([148, 122, 82], (n % 7) - 3), // warm bronze corner stud
                    height: 1.0,
                    roughness: 0.20,
                    metallic: 0.95,
                    ao: 1.0,
                    emissive: 0.0,
                }
            } else if inner_bevel {
                TexelPbr {
                    rgba: jitter_opaque([24, 28, 36], (n % 5) - 2),
                    height: 0.56,
                    roughness: 0.36,
                    metallic: 0.85,
                    ao: 0.72,
                    emissive: 0.0,
                }
            } else if mullion_cross {
                // Fine leaded-bronze divider between the 4 glowing amber glass panes
                TexelPbr {
                    rgba: jitter_opaque([42, 34, 28], (n % 5) - 2),
                    height: 0.68,
                    roughness: 0.32,
                    metallic: 0.84,
                    ao: 0.86,
                    emissive: 0.04,
                }
            } else {
                // Molten glowing amber glass panes with subtle leaded specular reflection streak!
                let dx = x as f32 - 15.5;
                let dy = y as f32 - 15.5;
                let r = (dx * dx + dy * dy).sqrt();
                let glass_glint = ((x + y) == 19 || (x + y) == 20) && x > 5 && x < 14 && y > 5 && y < 14;
                let (core, em, rough) = if glass_glint {
                    ([255, 250, 220], 0.96, 0.08)
                } else if r < 4.8 {
                    ([255, 246, 200], 1.0, 0.12)
                } else if r < 8.6 {
                    ([255, 196, 72], 0.88, 0.14)
                } else {
                    ([228, 126, 28], 0.64, 0.18)
                };
                TexelPbr {
                    rgba: jitter_opaque(core, (n % 9) - 4),
                    height: 0.26,
                    roughness: rough,
                    metallic: 0.0,
                    ao: 1.0,
                    emissive: em,
                }
            }
        }
        tiles::BRANCH_BARK => {
            let crevice = (x + (y / 2) * 3) % 7 == 0;
            let ridge = (x + (y / 3)) % 7 == 2 && n > 120;
            let (base, height, ao) = if crevice {
                ([44, 30, 20], 0.22, 0.64)
            } else if ridge {
                ([88, 60, 38], 0.84, 1.0)
            } else {
                ([66, 46, 30], 0.56, 0.90)
            };
            TexelPbr {
                rgba: jitter_opaque(base, (n % 9) - 4),
                height,
                roughness: 0.84 + nf * 0.08,
                metallic: 0.0,
                ao,
                emissive: 0.0,
            }
        }
        tiles::BIRCH_BARK => {
            // Artisanal 32x32 papery cream birch bark with crisp charcoal lenticels & peeling edges
            let band = y / 2;
            let strip_seed = hash2(0, band, 777);
            let lent_len = 5 + (strip_seed as usize % 8);
            let lent_x = (x + (strip_seed as usize % 23)) % 32;
            let has_lenticel = (strip_seed % 3 == 0) && (lent_x < lent_len) && (y % 2 == 0 || lent_x > 1 && lent_x + 1 < lent_len);
            let has_peel = (strip_seed % 5 == 1) && (lent_x < lent_len + 4) && (y % 2 == 1);

            if has_lenticel {
                TexelPbr {
                    rgba: jitter_opaque([38, 36, 42], (n % 9) - 4),
                    height: 0.22,
                    roughness: 0.92,
                    metallic: 0.0,
                    ao: 0.66,
                    emissive: 0.0,
                }
            } else if has_peel {
                TexelPbr {
                    rgba: jitter_opaque([168, 162, 154], (n % 7) - 3),
                    height: 0.52,
                    roughness: 0.82,
                    metallic: 0.0,
                    ao: 0.86,
                    emissive: 0.0,
                }
            } else {
                TexelPbr {
                    rgba: jitter_opaque([226, 224, 216], (n % 9) - 4),
                    height: 0.78 + nf * 0.08,
                    roughness: 0.72,
                    metallic: 0.0,
                    ao: 0.98,
                    emissive: 0.0,
                }
            }
        }
        tiles::LEAF_EMERALD => leaf_texel_32([38, 78, 40], [56, 110, 52], [86, 144, 66], x, y, n, nf),
        tiles::LEAF_AUTUMN => leaf_texel_32([160, 108, 28], [210, 158, 44], [244, 204, 78], x, y, n, nf),
        tiles::LEAF_LIME => leaf_texel_32([68, 108, 36], [104, 148, 48], [148, 184, 66], x, y, n, nf),
        tiles::PINE_NEEDLES => leaf_texel_32([24, 52, 36], [38, 76, 50], [58, 102, 64], x, y, n, nf),
        tiles::FLORA_FERN => flora_texel(sample_fern_pixel_32(x, y, n)),
        tiles::FLORA_BLUEBELL => flora_texel(sample_bluebell_pixel_32(x, y, n)),
        tiles::FLORA_MUSHROOM => flora_texel(sample_mushroom_pixel_32(x, y, n)),
        tiles::FLORA_GRASS_TUFT => flora_texel(sample_grass_tuft_pixel_32(x, y, n)),
        tiles::WATER => TexelPbr {
            rgba: [42, 128, 156, 210],
            height: 0.5,
            roughness: 0.05,
            metallic: 0.0,
            ao: 1.0,
            emissive: 0.0,
        },
        _ => TexelPbr {
            rgba: [255, 0, 255, 255],
            height: 0.5,
            roughness: 0.8,
            metallic: 0.0,
            ao: 1.0,
            emissive: 0.0,
        },
    }
}

fn leaf_texel_32(
    dark: [u8; 3],
    mid: [u8; 3],
    bright: [u8; 3],
    x: usize,
    y: usize,
    n: i32,
    nf: f32,
) -> TexelPbr {
    // 32x32 clustered leaf rosettes (3-4px distinct overlapping leaves with shaded gaps & waxy tips!)
    let cell = hash2(x / 3, y / 3, 503);
    let lx = x % 3;
    let ly = y % 3;
    let is_gap = (cell % 5 == 0) && lx == 2 && ly == 2;
    let is_tip = (cell % 4 == 1) && lx == 0 && ly == 0;

    let (base, height, rough, ao) = if is_gap || n < 52 {
        (dark, 0.24, 0.90, 0.70)
    } else if is_tip || n > 196 {
        (bright, 0.88, 0.64, 1.0)
    } else {
        (mid, 0.58 + nf * 0.16, 0.76, 0.92)
    };
    TexelPbr {
        rgba: jitter_opaque(base, (n % 9) - 4),
        height,
        roughness: (rough + nf * 0.10).clamp(0.58, 0.94),
        metallic: 0.0,
        ao,
        emissive: 0.0,
    }
}

fn flora_texel(rgba: [u8; 4]) -> TexelPbr {
    TexelPbr {
        rgba,
        height: if rgba[3] > 0 { 0.78 } else { 0.0 },
        roughness: 0.78,
        metallic: 0.0,
        ao: 1.0,
        emissive: 0.0,
    }
}

fn sample_grass_tuft_pixel_32(x: usize, y: usize, n: i32) -> [u8; 4] {
    // Crisp 32x32 cluster of 9 gracefully arching woodland grass blades
    let cy = (31 - y) as f32;
    let blades: [(f32, f32, f32, f32); 9] = [
        (4.5, -0.22, -0.008, 17.0),
        (7.5, -0.14, -0.005, 22.0),
        (10.5, -0.06, -0.003, 25.0),
        (13.5, 0.02, 0.001, 28.0),
        (16.0, -0.02, -0.002, 26.0),
        (18.5, 0.08, 0.004, 24.0),
        (21.5, 0.14, 0.006, 21.0),
        (24.5, 0.20, 0.007, 18.0),
        (27.0, 0.26, 0.009, 14.0),
    ];
    for &(bx, lean, curve, max_h) in &blades {
        if cy <= max_h {
            let cx = bx + cy * lean + cy * cy * curve;
            let frac_h = cy / max_h;
            let width = (1.65 * (1.0 - frac_h * 0.72)).max(0.55);
            if (x as f32 - cx).abs() < width {
                let base = if frac_h > 0.72 {
                    [114, 156, 62]
                } else if frac_h > 0.35 {
                    [74, 116, 48]
                } else {
                    [42, 74, 34]
                };
                return jitter_opaque(base, (n % 9) - 4);
            }
        }
    }
    [0, 0, 0, 0]
}

fn sample_fern_pixel_32(x: usize, y: usize, n: i32) -> [u8; 4] {
    // Crisp 32x32 pinnate woodland fern with toothed frond leaflets
    let cx = x as f32 - 15.5;
    let cy = 31.0 - y as f32;
    if cy < 1.5 {
        return if cx.abs() < 5.5 {
            jitter_opaque([34, 68, 34], (n % 7) - 3)
        } else {
            [0, 0, 0, 0]
        };
    }

    let notch = ((y % 3) != 0) as i32 as f32;
    let center_stem = cx.abs() < 1.25 && cy < 28.5;
    let center_pinnae =
        cx.abs() < (1.4 + (27.0 - cy).max(0.0) * 0.16 * (0.45 + 0.55 * notch)) && cy < 27.5;

    let left_arc = {
        let d = (cx + cy * 0.44 + 1.0).abs();
        d < (1.6 + 1.1 * notch) && cy < 24.5
    };
    let right_arc = {
        let d = (cx - cy * 0.44 - 1.0).abs();
        d < (1.6 + 1.1 * notch) && cy < 25.5
    };
    let outer_l = {
        let d = (cx + cy * 0.78 + 2.2).abs();
        d < (1.4 + 0.9 * notch) && cy < 17.0
    };
    let outer_r = {
        let d = (cx - cy * 0.78 - 2.2).abs();
        d < (1.4 + 0.9 * notch) && cy < 18.0
    };

    if center_stem || center_pinnae || left_arc || right_arc || outer_l || outer_r {
        let base = if cy > 20.0 {
            [98, 156, 64]
        } else if cy > 10.0 {
            [62, 116, 50]
        } else {
            [38, 76, 38]
        };
        jitter_opaque(base, (n % 9) - 4)
    } else {
        [0, 0, 0, 0]
    }
}

fn sample_bluebell_pixel_32(x: usize, y: usize, n: i32) -> [u8; 4] {
    // Crisp 32x32 arching woodland bluebells with drooping sapphire bells & lance leaves
    let fx = x as f32;
    let fy = y as f32;

    // 5 sculpted bell blossoms (cx, cy, radius_x, radius_y)
    let bells: [(f32, f32, f32, f32); 5] = [
        (10.0, 10.5, 3.0, 3.2),
        (16.0, 7.5, 3.2, 3.4),
        (22.5, 10.0, 3.0, 3.2),
        (7.5, 16.5, 2.4, 2.5),
        (25.0, 16.0, 2.4, 2.5),
    ];
    for &(bx, by, rx, ry) in &bells {
        let dx = (fx - bx) / rx;
        let dy = (fy - by) / ry;
        if dx * dx + dy * dy <= 1.0 && !(dy > 0.55 && dx.abs() < 0.35) {
            let rim = dy > 0.35;
            let hi = dx < -0.15 && dy < 0.15;
            let base = if hi {
                [108, 174, 255]
            } else if rim {
                [76, 138, 246]
            } else {
                [46, 92, 210]
            };
            return jitter_opaque(base, (n % 9) - 4);
        }
    }

    let cy = 31 - y;
    let stem1 = (fx - (10.5 + (31.0 - fy) * -0.05)).abs() < 1.05 && y >= 12;
    let stem2 = (fx - (16.0 + (31.0 - fy) * 0.02)).abs() < 1.10 && y >= 9;
    let stem3 = (fx - (22.0 + (31.0 - fy) * 0.05)).abs() < 1.05 && y >= 12;
    let leaf_l = cy < 13 && ((fx - (13.0 - cy as f32 * 0.55)).abs() < 2.2);
    let leaf_r = cy < 13 && ((fx - (19.0 + cy as f32 * 0.55)).abs() < 2.2);

    if stem1 || stem2 || stem3 || leaf_l || leaf_r {
        let base = if cy > 12 {
            [46, 108, 68]
        } else {
            [30, 74, 50]
        };
        jitter_opaque(base, (n % 7) - 3)
    } else {
        [0, 0, 0, 0]
    }
}

fn sample_mushroom_pixel_32(x: usize, y: usize, n: i32) -> [u8; 4] {
    // Crisp 32x32 Amanita woodland mushroom pair (domed crimson caps, ivory spots, cream gills & stems)
    let fx = x as f32;
    let fy = y as f32;

    // Large mushroom cap centered at (12.0, 18.5)
    let big_cap = {
        let dx = (fx - 12.0) / 7.2;
        let dy = (fy - 19.5) / 6.2;
        fy <= 20.5 && dx * dx + dy * dy <= 1.0
    };
    let big_gills = fy > 20.5 && fy <= 22.0 && (fx - 12.0).abs() <= 5.6;
    let big_stem = fy > 21.5 && (fx - (12.0 + (fy - 22.0) * 0.08)).abs() <= 2.4;

    // Small companion mushroom centered at (23.0, 23.0)
    let small_cap = {
        let dx = (fx - 23.0) / 4.6;
        let dy = (fy - 24.0) / 4.0;
        fy <= 24.5 && dx * dx + dy * dy <= 1.0
    };
    let small_gills = fy > 24.5 && fy <= 25.5 && (fx - 23.0).abs() <= 3.4;
    let small_stem = fy > 25.0 && (fx - 23.0).abs() <= 1.65;

    if big_cap || small_cap {
        let spots: [(f32, f32, f32); 6] = [
            (9.0, 16.5, 1.55),
            (13.5, 15.0, 1.45),
            (16.0, 18.0, 1.40),
            (11.5, 19.0, 1.20),
            (22.0, 22.0, 1.15),
            (25.0, 23.0, 1.00),
        ];
        let is_spot = spots
            .iter()
            .any(|&(sx, sy, sr)| (fx - sx).hypot(fy - sy) <= sr);
        let base = if is_spot {
            [246, 240, 226]
        } else if fy < 16.5 || (small_cap && fy < 22.0) {
            [218, 52, 46] // sunlit crown
        } else {
            [184, 38, 38]
        };
        jitter_opaque(base, (n % 9) - 4)
    } else if big_gills || small_gills {
        jitter_opaque([182, 166, 144], (n % 7) - 3)
    } else if big_stem || small_stem {
        let shaded = (big_stem && fx > 12.8) || (small_stem && fx > 23.5);
        jitter_opaque(if shaded { [196, 184, 166] } else { [224, 214, 196] }, (n % 7) - 3)
    } else {
        [0, 0, 0, 0]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pbr_atlas_builds_crisp_32x32_layers_with_valid_normals() {
        let suite = build_pbr_texture_suite();
        assert_eq!(TILE_SIZE, 32);
        assert_eq!(suite.albedo_layers.len(), tiles::TILE_COUNT);
        assert_eq!(suite.normal_layers.len(), tiles::TILE_COUNT);
        assert_eq!(suite.material_layers.len(), tiles::TILE_COUNT);

        let expected_bytes = TILE_SIZE * TILE_SIZE * 4;
        for tile in 0..tiles::TILE_COUNT {
            assert_eq!(suite.albedo_layers[tile].len(), expected_bytes);
            assert_eq!(suite.normal_layers[tile].len(), expected_bytes);
            assert_eq!(suite.material_layers[tile].len(), expected_bytes);

            // Every tangent-space normal must point outward (+Z > 127)
            for px in suite.normal_layers[tile].chunks_exact(4) {
                assert!(px[2] >= 128, "Invalid normal Z={} on tile {}", px[2], tile);
            }
        }

        // Verify stone bricks & amber lantern carry genuine micro-bevel normal relief (not flat!)
        for &tile in &[tiles::STONE, tiles::WOOD_SIDE, tiles::AMBER_LANTERN] {
            let varied = suite.normal_layers[tile as usize]
                .chunks_exact(4)
                .filter(|px| (px[0] as i32 - 128).abs() > 12 || (px[1] as i32 - 128).abs() > 12)
                .count();
            assert!(
                varied > 40,
                "Expected crisp height-derived normal relief on tile {tile}, got {varied}"
            );
        }
    }
}
