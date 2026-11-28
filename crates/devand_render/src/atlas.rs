use devand_voxel::block::tiles;

pub const TILE_SIZE: usize = 16;

/// Full 3-Channel PBR Texture2DArray Bundle (20 crisp 16x16 layers each):
/// - `albedo_layers`: sRGB base color + alpha (cutout flora)
/// - `normal_layers`: Linear UNORM tangent-space normal maps derived from per-texel height relief
/// - `material_layers`: Linear UNORM RGBA -> R=Roughness, G=Metallic, B=Micro-AO, A=Emissive
pub struct PbrTextureSuite {
    pub albedo_layers: Vec<Vec<u8>>,
    pub normal_layers: Vec<Vec<u8>>,
    pub material_layers: Vec<Vec<u8>>,
}

struct TexelPbr {
    rgba: [u8; 4],
    height: f32,    // 0.0..1.0 surface relief for tangent-space normal generation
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
        tiles::STONE | tiles::MOSSY_STONE => 2.6,
        tiles::WOOD_SIDE | tiles::BRANCH_BARK => 2.3,
        tiles::BIRCH_BARK => 1.5,
        tiles::AMBER_LANTERN => 3.0,
        tiles::GRASS_TOP | tiles::GRASS_SIDE | tiles::DIRT | tiles::FOREST_PATH => 1.4,
        tiles::LEAF_EMERALD | tiles::LEAF_AUTUMN | tiles::LEAF_LIME | tiles::PINE_NEEDLES => 1.6,
        _ => 0.4,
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
            // Sobel height gradient with periodic wrap for seamless 16x16 tiling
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
            // Natural layered woodland moss & clover turf (earthy & rich, zero harsh neon!)
            let palette = [
                [56, 86, 40],
                [66, 98, 46],
                [76, 110, 52],
                [46, 74, 34],
                [96, 116, 56], // sunlit blade tip
                [132, 102, 54], // fallen golden birch leaf speck
            ];
            let (idx, height, ao) = if (h >> 8) % 21 == 0 {
                (5, 0.72, 0.96)
            } else if (h >> 8) % 9 == 0 {
                (4, 0.85, 1.0)
            } else if (x + y * 3 + (h as usize)) % 5 == 0 {
                (3, 0.30, 0.78)
            } else {
                ((h as usize) % 3, 0.50 + nf * 0.25, 0.92)
            };
            TexelPbr {
                rgba: jitter_opaque(palette[idx], (n % 9) - 4),
                height,
                roughness: 0.86 + nf * 0.10,
                metallic: 0.0,
                ao,
                emissive: 0.0,
            }
        }
        tiles::GRASS_SIDE => {
            let fringe = 3 + (hash2(x, 0, 99) % 4) as usize;
            if y < fringe {
                let mut t = sample_texel_pbr(tiles::GRASS_TOP, x, y);
                t.height = 0.82;
                if y + 1 == fringe {
                    t.rgba = jitter_opaque([t.rgba[0], t.rgba[1], t.rgba[2]], -16);
                    t.ao = 0.78;
                }
                t
            } else {
                let mut t = sample_texel_pbr(tiles::DIRT, x, y);
                if y == fringe {
                    t.rgba = jitter_opaque([t.rgba[0], t.rgba[1], t.rgba[2]], -24);
                    t.height = 0.25;
                    t.ao = 0.65;
                }
                t
            }
        }
        tiles::DIRT => {
            let (base, height, rough, ao) = if n < 48 {
                ([72, 50, 34], 0.28, 0.96, 0.78)
            } else if n < 176 {
                ([92, 66, 44], 0.52, 0.92, 0.92)
            } else if n < 236 {
                ([110, 78, 50], 0.66, 0.88, 0.96)
            } else {
                ([142, 124, 96], 0.82, 0.68, 1.0) // small mineral pebble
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
            // Rich woodland soil speckled with golden & copper fallen leaves (Image 2 foreground!)
            let leaf_hash = hash2(x / 2, y / 2, 313);
            let is_leaf = (leaf_hash % 7 == 0) && ((x + y) % 2 == 0 || (h % 3 == 0));
            let is_twig = (h % 29 == 0) && x > 1 && x < 14;
            if is_leaf {
                let gold = if leaf_hash % 14 == 0 {
                    [202, 152, 54] // bright birch leaf
                } else {
                    [156, 108, 44] // warm ochre leaf
                };
                TexelPbr {
                    rgba: jitter_opaque(gold, (n % 9) - 4),
                    height: 0.78,
                    roughness: 0.78,
                    metallic: 0.0,
                    ao: 0.98,
                    emissive: 0.0,
                }
            } else if is_twig {
                TexelPbr {
                    rgba: jitter_opaque([68, 46, 30], (n % 7) - 3),
                    height: 0.72,
                    roughness: 0.86,
                    metallic: 0.0,
                    ao: 0.90,
                    emissive: 0.0,
                }
            } else {
                let mut t = sample_texel_pbr(tiles::DIRT, x, y);
                // Slightly darker rich woodland humus
                t.rgba = jitter_opaque([t.rgba[0], t.rgba[1], t.rgba[2]], -12);
                t
            }
        }
        tiles::STONE | tiles::MOSSY_STONE => {
            // Chiselled ashlar stone blocks with real recessed mortar bevels & mineral grain
            let row = y / 4;
            let brick_x = (x + (row % 2) * 4) % 8;
            let brick_y = y % 4;
            let is_mortar = brick_y == 3 || brick_x == 7;
            let is_top_bevel = brick_y == 0 && brick_x < 7;
            let is_left_bevel = brick_x == 0 && brick_y < 3;
            let brick_id = hash2((x + (row % 2) * 4) / 8, row, 404);
            let tint = ((brick_id % 19) as i32) - 9;

            let mossy_patch = tile == tiles::MOSSY_STONE
                && ((is_mortar && (h % 3 != 0))
                    || ((brick_y == 0 || brick_y == 2) && (hash2(x / 2, y / 2, 911) % 3 == 0)));

            if mossy_patch {
                TexelPbr {
                    rgba: jitter_opaque([48, 78, 38], (n % 11) - 5),
                    height: 0.62,
                    roughness: 0.92,
                    metallic: 0.0,
                    ao: 0.84,
                    emissive: 0.0,
                }
            } else if is_mortar {
                TexelPbr {
                    rgba: jitter_opaque([38, 43, 50], (n % 9) - 4),
                    height: 0.14,
                    roughness: 0.94,
                    metallic: 0.0,
                    ao: 0.52,
                    emissive: 0.0,
                }
            } else if is_top_bevel || is_left_bevel {
                TexelPbr {
                    rgba: jitter_opaque([112, 120, 130], tint + (n % 7) - 3),
                    height: 0.86,
                    roughness: 0.52 + nf * 0.14,
                    metallic: 0.05,
                    ao: 1.0,
                    emissive: 0.0,
                }
            } else {
                TexelPbr {
                    rgba: jitter_opaque([86, 94, 104], tint + (n % 11) - 5),
                    height: 0.68 + nf * 0.12,
                    roughness: 0.60 + nf * 0.18,
                    metallic: 0.03,
                    ao: 0.92,
                    emissive: 0.0,
                }
            }
        }
        tiles::WOOD_TOP => {
            let dx = x as f32 - 7.5;
            let dy = y as f32 - 7.5;
            let dist = (dx * dx + dy * dy).sqrt();
            if x == 0 || x == 15 || y == 0 || y == 15 {
                TexelPbr {
                    rgba: jitter_opaque([58, 40, 26], (n % 11) - 5),
                    height: 0.78,
                    roughness: 0.90,
                    metallic: 0.0,
                    ao: 0.78,
                    emissive: 0.0,
                }
            } else {
                let ring = ((dist * 1.45) as i32) % 2;
                let (base, height) = if ring == 0 {
                    ([154, 114, 72], 0.58)
                } else {
                    ([126, 88, 52], 0.44)
                };
                TexelPbr {
                    rgba: jitter_opaque(base, (n % 9) - 4),
                    height,
                    roughness: 0.78,
                    metallic: 0.0,
                    ao: 0.92,
                    emissive: 0.0,
                }
            }
        }
        tiles::WOOD_SIDE => {
            let furrow = (x % 4 == 0) || ((x + (y / 5)) % 7 == 0);
            let ridge = (x % 4 == 1) && (n > 80);
            let (base, height, ao) = if furrow {
                ([54, 38, 24], 0.20, 0.64)
            } else if ridge {
                ([114, 82, 52], 0.86, 1.0)
            } else {
                ([86, 60, 38], 0.58, 0.90)
            };
            TexelPbr {
                rgba: jitter_opaque(base, (n % 11) - 5),
                height,
                roughness: 0.84 + nf * 0.10,
                metallic: 0.0,
                ao,
                emissive: 0.0,
            }
        }
        tiles::AMBER_LANTERN => {
            // Forged metallic wrought-iron frame (high metallic, raised height!) + glowing HDR molten amber glass!
            let border = x <= 1 || x >= 14 || y <= 1 || y >= 14;
            let cross_bar = (x == 7 || x == 8) && (y <= 3 || y >= 12)
                || (y == 7 || y == 8) && (x <= 3 || x >= 12);
            let corner_rivet = (x == 2 || x == 13) && (y == 2 || y == 13);

            if border || cross_bar {
                let frame = if x == 0 || y == 0 || x == 15 || y == 15 {
                    [20, 24, 32]
                } else {
                    [36, 42, 54]
                };
                TexelPbr {
                    rgba: jitter_opaque(frame, (n % 7) - 3),
                    height: 0.92,
                    roughness: 0.28,
                    metallic: 0.90,
                    ao: 0.95,
                    emissive: 0.0,
                }
            } else if corner_rivet {
                TexelPbr {
                    rgba: jitter_opaque([112, 118, 134], 0),
                    height: 1.0,
                    roughness: 0.22,
                    metallic: 0.95,
                    ao: 1.0,
                    emissive: 0.0,
                }
            } else {
                let dx = (x as f32 - 7.5).abs();
                let dy = (y as f32 - 7.5).abs();
                let r = (dx * dx + dy * dy).sqrt();
                let (core, em) = if r < 2.6 {
                    ([255, 246, 198], 1.0)
                } else if r < 4.5 {
                    ([255, 194, 68], 0.86)
                } else {
                    ([228, 126, 28], 0.62)
                };
                TexelPbr {
                    rgba: jitter_opaque(core, (n % 9) - 4),
                    height: 0.30,
                    roughness: 0.16,
                    metallic: 0.0,
                    ao: 1.0,
                    emissive: em,
                }
            }
        }
        tiles::BRANCH_BARK => {
            let crevice = (x + y * 2) % 5 == 0;
            let (base, height, ao) = if crevice {
                ([48, 32, 22], 0.26, 0.68)
            } else if n > 185 {
                ([82, 56, 36], 0.78, 1.0)
            } else {
                ([66, 46, 30], 0.56, 0.90)
            };
            TexelPbr {
                rgba: jitter_opaque(base, (n % 9) - 4),
                height,
                roughness: 0.88,
                metallic: 0.0,
                ao,
                emissive: 0.0,
            }
        }
        tiles::BIRCH_BARK => {
            let strip_seed = hash2(0, y, 777);
            let has_lenticel = (strip_seed % 3 == 0)
                && (((x + (strip_seed as usize % 11)) % 16) < (3 + (strip_seed as usize % 4)));
            if has_lenticel {
                TexelPbr {
                    rgba: jitter_opaque([42, 40, 46], (n % 9) - 4),
                    height: 0.28,
                    roughness: 0.90,
                    metallic: 0.0,
                    ao: 0.72,
                    emissive: 0.0,
                }
            } else if (strip_seed % 5 == 1) && (x % 7 == 0) {
                TexelPbr {
                    rgba: jitter_opaque([166, 162, 156], (n % 7) - 3),
                    height: 0.56,
                    roughness: 0.80,
                    metallic: 0.0,
                    ao: 0.88,
                    emissive: 0.0,
                }
            } else {
                TexelPbr {
                    rgba: jitter_opaque([224, 222, 214], (n % 9) - 4),
                    height: 0.74,
                    roughness: 0.74,
                    metallic: 0.0,
                    ao: 0.98,
                    emissive: 0.0,
                }
            }
        }
        tiles::LEAF_EMERALD => leaf_texel([40, 82, 42], [56, 108, 52], [80, 136, 64], n, nf),
        tiles::LEAF_AUTUMN => leaf_texel([166, 114, 30], [208, 158, 44], [238, 198, 72], n, nf),
        tiles::LEAF_LIME => leaf_texel([72, 110, 38], [104, 146, 48], [142, 178, 64], n, nf),
        tiles::PINE_NEEDLES => leaf_texel([26, 56, 38], [38, 76, 50], [56, 98, 62], n, nf),
        tiles::FLORA_FERN => flora_texel(sample_fern_pixel(x, y, n)),
        tiles::FLORA_BLUEBELL => flora_texel(sample_bluebell_pixel(x, y, n)),
        tiles::FLORA_MUSHROOM => flora_texel(sample_mushroom_pixel(x, y, n)),
        tiles::FLORA_GRASS_TUFT => flora_texel(sample_grass_tuft_pixel(x, y, n)),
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

fn leaf_texel(dark: [u8; 3], mid: [u8; 3], bright: [u8; 3], n: i32, nf: f32) -> TexelPbr {
    let (base, height, ao) = if n < 65 {
        (dark, 0.30, 0.76)
    } else if n < 185 {
        (mid, 0.58, 0.92)
    } else {
        (bright, 0.86, 1.0)
    };
    TexelPbr {
        rgba: jitter_opaque(base, (n % 9) - 4),
        height,
        roughness: 0.76 + nf * 0.14,
        metallic: 0.0,
        ao,
        emissive: 0.0,
    }
}

fn flora_texel(rgba: [u8; 4]) -> TexelPbr {
    TexelPbr {
        rgba,
        height: if rgba[3] > 0 { 0.75 } else { 0.0 },
        roughness: 0.80,
        metallic: 0.0,
        ao: 1.0,
        emissive: 0.0,
    }
}

fn sample_grass_tuft_pixel(x: usize, y: usize, n: i32) -> [u8; 4] {
    // Organic cluster of tapered woodland grass blades rising from bottom
    let cy = 15 - y;
    let blades: [(f32, f32, usize); 6] = [
        (2.5, -0.18, 9),
        (5.0, -0.08, 12),
        (7.5, 0.03, 14),
        (9.5, 0.10, 11),
        (11.8, 0.16, 10),
        (13.5, 0.22, 8),
    ];
    for &(bx, lean, max_h) in &blades {
        if cy <= max_h {
            let cx = bx + (cy as f32) * lean;
            let width = if cy > max_h.saturating_sub(3) { 0.65 } else { 1.05 };
            if (x as f32 - cx).abs() < width {
                let base = if cy > 9 {
                    [106, 146, 58]
                } else if cy > 4 {
                    [72, 112, 48]
                } else {
                    [44, 76, 36]
                };
                return jitter_opaque(base, (n % 9) - 4);
            }
        }
    }
    [0, 0, 0, 0]
}

fn sample_fern_pixel(x: usize, y: usize, n: i32) -> [u8; 4] {
    let cx = x as f32 - 7.5;
    let cy = 15.0 - y as f32;
    if cy < 0.5 {
        return if cx.abs() < 3.5 {
            jitter_opaque([36, 70, 36], (n % 7) - 3)
        } else {
            [0, 0, 0, 0]
        };
    }

    let center_hit = cx.abs() < (1.2 + (13.0 - cy).max(0.0) * 0.14)
        && cy < 14.0
        && ((x + y) % 2 == 0 || cx.abs() < 1.1);
    let left_arc = ((cx + cy * 0.42 + 0.6).abs() < 1.35) && cy < 12.0;
    let right_arc = ((cx - cy * 0.42 - 0.6).abs() < 1.35) && cy < 12.5;
    let outer_l = ((cx + cy * 0.72 + 1.4).abs() < 1.15) && cy < 8.5;
    let outer_r = ((cx - cy * 0.72 - 1.4).abs() < 1.15) && cy < 9.0;

    if center_hit || left_arc || right_arc || outer_l || outer_r {
        let base = if cy > 10.0 {
            [92, 148, 62]
        } else if cy > 5.0 {
            [60, 112, 50]
        } else {
            [38, 76, 38]
        };
        jitter_opaque(base, (n % 9) - 4)
    } else {
        [0, 0, 0, 0]
    }
}

fn sample_bluebell_pixel(x: usize, y: usize, n: i32) -> [u8; 4] {
    let petals = [
        (4, 5), (5, 4), (5, 5), (4, 6), (6, 5),
        (10, 4), (11, 4), (11, 5), (12, 5), (10, 6),
        (7, 3), (8, 3), (8, 4), (9, 4), (7, 5),
        (3, 8), (4, 8), (3, 9), (12, 8), (13, 8), (12, 9),
    ];
    for &(px, py) in &petals {
        if x == px && y == py {
            let bright = (x + y) % 2 == 0;
            let base = if bright {
                [76, 142, 250]
            } else {
                [46, 94, 212]
            };
            return jitter_opaque(base, (n % 9) - 4);
        }
    }

    let cy = 15 - y;
    let stem1 = x == 5 && (6..=15).contains(&y);
    let stem2 = x == 8 && (5..=15).contains(&y);
    let stem3 = x == 11 && (6..=15).contains(&y);
    let leaf_l = cy < 6 && x >= 3 && x <= 7 && (x + y) % 2 == 0;
    let leaf_r = cy < 6 && x >= 8 && x <= 13 && (x + y) % 2 == 1;

    if stem1 || stem2 || stem3 || leaf_l || leaf_r {
        let base = if cy > 6 {
            [42, 100, 66]
        } else {
            [28, 70, 50]
        };
        jitter_opaque(base, (n % 7) - 3)
    } else {
        [0, 0, 0, 0]
    }
}

fn sample_mushroom_pixel(x: usize, y: usize, n: i32) -> [u8; 4] {
    let tall_cap = (y == 7 && (4..=8).contains(&x))
        || ((y == 8 || y == 9) && (3..=9).contains(&x))
        || (y == 10 && (4..=8).contains(&x));
    let tall_stem = (11..=15).contains(&y) && (x == 5 || x == 6 || x == 7);

    let small_cap = (y == 10 && (10..=12).contains(&x))
        || (y == 11 && (9..=13).contains(&x));
    let small_stem = (12..=15).contains(&y) && (x == 11 || x == 12);

    if tall_cap || small_cap {
        let spot = (x == 5 && y == 8)
            || (x == 8 && y == 9)
            || (x == 6 && y == 7)
            || (x == 11 && y == 11);
        let base = if spot {
            [244, 238, 224]
        } else {
            [196, 44, 42]
        };
        jitter_opaque(base, (n % 9) - 4)
    } else if tall_stem || small_stem {
        jitter_opaque([216, 206, 188], (n % 7) - 3)
    } else {
        [0, 0, 0, 0]
    }
}
