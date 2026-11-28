//! Hand-crafted 32x32 indie pixel-art generator for Tessera's foliage, birch bark,
//! and alpha-cutout woodland botanical sprites.
//!
//! Covers every flora & foliage tile in `devand_voxel::block::tiles`:
//! - `LEAF_EMERALD` (8)
//! - `LEAF_AUTUMN` (9)
//! - `BIRCH_BARK` (10)
//! - `PINE_NEEDLES` (11)
//! - `LEAF_LIME` (12)
//! - `FLORA_FERN` (13)
//! - `FLORA_BLUEBELL` (14)
//! - `FLORA_MUSHROOM` (15)
//! - `FLORA_GRASS_TUFT` (18)

use devand_voxel::block::tiles;

pub const TILE_SIZE: usize = 32;

/// Single PBR texel tuple matching the atlas integration contract:
/// `(rgba_srgb, height, roughness, metallic, ao, emissive)`.
type TexelTuple = ([u8; 4], f32, f32, f32, f32, f32);

/// Returns 32*32 = 1024 row-major texels: (rgba_srgb, height, roughness, metallic, ao, emissive)
pub fn render_tile(tile: u8) -> Option<Vec<TexelTuple>> {
    let canvas = match tile {
        tiles::LEAF_EMERALD => paint_leaf_emerald(),
        tiles::LEAF_AUTUMN => paint_leaf_autumn(),
        tiles::LEAF_LIME => paint_leaf_lime(),
        tiles::PINE_NEEDLES => paint_pine_needles(),
        tiles::BIRCH_BARK => paint_birch_bark(),
        tiles::FLORA_GRASS_TUFT => paint_grass_tuft(),
        tiles::FLORA_FERN => paint_woodland_fern(),
        tiles::FLORA_BLUEBELL => paint_bluebell_cluster(),
        tiles::FLORA_MUSHROOM => paint_forest_mushroom(),
        _ => return None,
    };
    Some(canvas.into_vec())
}

// ============================================================================
// 2D 32x32 Pixel-Art Canvas & Palette Primitives
// ============================================================================

#[derive(Clone, Copy)]
struct Texel {
    rgba: [u8; 4],
    height: f32,
    roughness: f32,
    metallic: f32,
    ao: f32,
    emissive: f32,
}

impl Texel {
    const TRANSPARENT: Self = Self {
        rgba: [0, 0, 0, 0],
        height: 0.0,
        roughness: 0.85,
        metallic: 0.0,
        ao: 1.0,
        emissive: 0.0,
    };

    #[inline]
    const fn matte(rgb: [u8; 3], height: f32, roughness: f32, ao: f32) -> Self {
        Self {
            rgba: [rgb[0], rgb[1], rgb[2], 255],
            height,
            roughness,
            metallic: 0.0,
            ao,
            emissive: 0.0,
        }
    }

    #[inline]
    fn to_tuple(self) -> TexelTuple {
        (
            self.rgba,
            self.height,
            self.roughness,
            self.metallic,
            self.ao,
            self.emissive,
        )
    }
}

struct Canvas32 {
    pixels: [Texel; TILE_SIZE * TILE_SIZE],
}

impl Canvas32 {
    fn filled(texel: Texel) -> Self {
        Self {
            pixels: [texel; TILE_SIZE * TILE_SIZE],
        }
    }

    fn transparent() -> Self {
        Self {
            pixels: [Texel::TRANSPARENT; TILE_SIZE * TILE_SIZE],
        }
    }

    #[inline]
    fn set_wrap(&mut self, x: i32, y: i32, texel: Texel) {
        let wx = x.rem_euclid(TILE_SIZE as i32) as usize;
        let wy = y.rem_euclid(TILE_SIZE as i32) as usize;
        self.pixels[wy * TILE_SIZE + wx] = texel;
    }

    #[inline]
    fn set_clamped(&mut self, x: i32, y: i32, texel: Texel) {
        if (0..TILE_SIZE as i32).contains(&x) && (0..TILE_SIZE as i32).contains(&y) {
            self.pixels[y as usize * TILE_SIZE + x as usize] = texel;
        }
    }

    /// Stamps an ASCII pixel-art cluster with seamless periodic wrap on the 32x32 torus.
    fn stamp_wrap(
        &mut self,
        ox: i32,
        oy: i32,
        mask: &[&str],
        mut map_char: impl FnMut(u8) -> Option<Texel>,
    ) {
        for (dy, row) in mask.iter().enumerate() {
            for (dx, &ch) in row.as_bytes().iter().enumerate() {
                if let Some(t) = map_char(ch) {
                    self.set_wrap(ox + dx as i32, oy + dy as i32, t);
                }
            }
        }
    }

    /// Stamps a full 32x32 pixel-art grid with strict non-wrapping bounds for cutout sprites.
    fn paint_sprite_grid(
        &mut self,
        grid: &[&str; TILE_SIZE],
        mut map_char: impl FnMut(u8) -> Option<Texel>,
    ) {
        for (y, row) in grid.iter().enumerate() {
            let bytes = row.as_bytes();
            debug_assert_eq!(bytes.len(), TILE_SIZE);
            for (x, &ch) in bytes.iter().enumerate() {
                if let Some(t) = map_char(ch) {
                    self.set_clamped(x as i32, y as i32, t);
                }
            }
        }
    }

    /// Dilates opaque RGB colors into immediate transparent border pixels (keeping `alpha == 0`)
    /// so linear minification and mipmapping never bleed dark halos around cutout flora.
    fn bleed_cutout_rgb(&mut self, passes: usize) {
        let mut occupied = [false; TILE_SIZE * TILE_SIZE];
        for i in 0..self.pixels.len() {
            occupied[i] = self.pixels[i].rgba[3] == 255;
        }

        for _ in 0..passes {
            let src_pixels = self.pixels;
            let src_occ = occupied;
            for y in 0..TILE_SIZE as i32 {
                for x in 0..TILE_SIZE as i32 {
                    let idx = y as usize * TILE_SIZE + x as usize;
                    if src_occ[idx] {
                        continue;
                    }
                    let mut r_sum = 0u32;
                    let mut g_sum = 0u32;
                    let mut b_sum = 0u32;
                    let mut count = 0u32;
                    for dy in -1..=1 {
                        for dx in -1..=1 {
                            if dx == 0 && dy == 0 {
                                continue;
                            }
                            let nx = x + dx;
                            let ny = y + dy;
                            if (0..TILE_SIZE as i32).contains(&nx)
                                && (0..TILE_SIZE as i32).contains(&ny)
                            {
                                let nidx = ny as usize * TILE_SIZE + nx as usize;
                                if src_occ[nidx] {
                                    let p = src_pixels[nidx].rgba;
                                    r_sum += p[0] as u32;
                                    g_sum += p[1] as u32;
                                    b_sum += p[2] as u32;
                                    count += 1;
                                }
                            }
                        }
                    }
                    if count > 0 {
                        self.pixels[idx].rgba = [
                            (r_sum / count) as u8,
                            (g_sum / count) as u8,
                            (b_sum / count) as u8,
                            0,
                        ];
                        occupied[idx] = true;
                    }
                }
            }
        }
    }

    fn into_vec(self) -> Vec<TexelTuple> {
        let mut out = Vec::with_capacity(TILE_SIZE * TILE_SIZE);
        for t in self.pixels {
            out.push(t.to_tuple());
        }
        out
    }
}

// ============================================================================
// Broad, Multi-Depth Sunlit Deciduous & Conifer Leaf-Cluster Pixel Stamps
// ============================================================================

/// 6-tone hue-shifted luminous foliage palette with gentle local contrast.
#[derive(Clone, Copy)]
struct FoliagePalette {
    d0: Texel, // soft shaded canopy pocket (airy, never black)
    d1: Texel, // shaded under-leaf cushion
    s: Texel,  // soft lower leaf tone
    m: Texel,  // luminous sunlit midtone body
    l: Texel,  // bright upper sunlit leaf face
    h: Texel,  // warm sunlit crown rim & tips
}

#[derive(Clone, Copy)]
enum LeafDepth {
    Back,
    Mid,
    Front,
}

impl FoliagePalette {
    #[inline]
    fn map_stamp_char(self, ch: u8, depth: LeafDepth) -> Option<Texel> {
        match (depth, ch) {
            (_, b'.') => None,
            // Back layer: soft shaded leaf cushions filling depth cleanly
            (LeafDepth::Back, b'd') => Some(self.d0),
            (LeafDepth::Back, b's') => Some(self.d1),
            (LeafDepth::Back, b'm') => Some(self.d1),
            (LeafDepth::Back, b'l') => Some(self.s),
            (LeafDepth::Back, b'h') => Some(self.m),
            // Mid layer: broad interlocking sunlit midtone clusters
            (LeafDepth::Mid, b'd') => Some(self.d1),
            (LeafDepth::Mid, b's') => Some(self.s),
            (LeafDepth::Mid, b'm') => Some(self.m),
            (LeafDepth::Mid, b'l') => Some(self.l),
            (LeafDepth::Mid, b'h') => Some(self.l),
            // Front layer: airy sun-kissed foliage puffs with warm top-left glow
            (LeafDepth::Front, b'd') => Some(self.s),
            (LeafDepth::Front, b's') => Some(self.m),
            (LeafDepth::Front, b'm') => Some(self.m),
            (LeafDepth::Front, b'l') => Some(self.l),
            (LeafDepth::Front, b'h') => Some(self.h),
            _ => None,
        }
    }
}

// Broad, painterly, interlocking deciduous canopy puffs (7-9 px silhouettes with gentle shading)
const STAMP_PUFF_WIDE: &[&str] = &[
    "..hllmm..",
    ".hllmmml.",
    "hllmmmmms",
    "llmmmmmsd",
    ".smmmmms.",
    "..dsmms..",
];

const STAMP_PUFF_SOFT: &[&str] = &[
    "..hllm..",
    ".hllmml.",
    "hllmmmms",
    "lmmmmmsd",
    ".smmmms.",
    "..dssm..",
];

const STAMP_PUFF_SWEEP_L: &[&str] = &[
    "...hllm.",
    "..hllmml",
    ".hllmmms",
    "llmmmmms",
    ".smmmmsd",
    "..dss...",
];

const STAMP_PUFF_SWEEP_R: &[&str] = &[
    ".hllm...",
    "hllmml..",
    "llmmmms.",
    ".smmmmms",
    ".dsmmmsd",
    "...dss..",
];

const STAMP_PUFF_TWIN: &[&str] = &[
    ".hll..hl.",
    "hllmmlmml",
    "llmmmmmmms",
    ".smm.smms",
    "..ds..ds.",
];

const STAMP_PUFF_CROWN: &[&str] = &[
    ".hll..",
    "hllmm.",
    "lmmmms",
    ".smmsd",
    "..ds..",
];

// Airier spring birch-canopy clusters for LEAF_LIME
const STAMP_BIRCH_PUFF: &[&str] = &[
    "..hll.h.",
    ".hllmlml",
    "hllmmmms",
    ".lmmmmms",
    "..smmsd.",
];

const STAMP_BIRCH_BOUGH: &[&str] = &[
    ".hllm..",
    "hllmml.",
    "lmmmmms",
    ".smmmsd",
    "..dss..",
];

const STAMP_BIRCH_TUFT: &[&str] = &[
    ".hll.",
    "hllms",
    "lmmsd",
    ".ds..",
];

// Sweeping alpine spruce / conifer bough shingles for PINE_NEEDLES
const STAMP_PINE_SWEEP_L: &[&str] = &[
    "....hllm.",
    "..hllmlms",
    ".hllmmmsd",
    "hllmmmsd.",
    "lmmms.sd.",
    ".ds..ds..",
];

const STAMP_PINE_SWEEP_R: &[&str] = &[
    ".hllm....",
    "hllmlms..",
    "llmmmmms.",
    ".dsmmmmsd",
    ".ds.smms.",
    "..ds..ds.",
];

const STAMP_PINE_LAYER: &[&str] = &[
    "..h.hll..",
    ".hllmlml.",
    "hllmmmmms",
    "lmmmsmsmd",
    ".d.dsm.d.",
];

const STAMP_PINE_SPRIG: &[&str] = &[
    ".h.hll.",
    "hllmlms",
    "lmmmsmd",
    ".d..ds.",
];

fn stamp_foliage(
    canvas: &mut Canvas32,
    palette: FoliagePalette,
    depth: LeafDepth,
    x: i32,
    y: i32,
    stamp: &[&str],
) {
    canvas.stamp_wrap(x, y, stamp, |ch| palette.map_stamp_char(ch, depth));
}

// ============================================================================
// 1. LEAF_EMERALD — Multi-Depth Sunlit Woodland Emerald & Warm Olive Canopy
// ============================================================================

fn paint_leaf_emerald() -> Canvas32 {
    // Primary airy sunlit woodland emerald (#3E7836 -> #6AAE4A -> #98D064)
    let emerald_pal = FoliagePalette {
        d0: Texel::matte([58, 114, 56], 0.34, 0.88, 0.78),
        d1: Texel::matte([76, 140, 62], 0.44, 0.86, 0.85),
        s: Texel::matte([90, 156, 68], 0.54, 0.84, 0.90),
        m: Texel::matte([106, 174, 74], 0.64, 0.81, 0.95),
        l: Texel::matte([130, 192, 84], 0.74, 0.79, 0.98),
        h: Texel::matte([154, 208, 100], 0.82, 0.76, 1.00),
    };

    // Harmonious warm dappled-sunlight olive-emerald accent (~30% of boughs for painterly depth)
    let sunlit_pal = FoliagePalette {
        d0: Texel::matte([64, 118, 54], 0.34, 0.88, 0.78),
        d1: Texel::matte([84, 144, 60], 0.44, 0.86, 0.86),
        s: Texel::matte([100, 162, 66], 0.54, 0.84, 0.91),
        m: Texel::matte([118, 180, 74], 0.64, 0.81, 0.96),
        l: Texel::matte([142, 200, 88], 0.74, 0.78, 0.98),
        h: Texel::matte([168, 218, 108], 0.84, 0.75, 1.00),
    };

    let mut c = Canvas32::filled(emerald_pal.d0);

    // Back canopy cushions: fills depth smoothly with zero murky crevices
    let back_clusters: &[(i32, i32, &[&str], bool)] = &[
        (0, 0, STAMP_PUFF_WIDE, false),
        (9, 1, STAMP_PUFF_SWEEP_L, true),
        (18, 0, STAMP_PUFF_WIDE, false),
        (27, 2, STAMP_PUFF_SOFT, false),
        (3, 7, STAMP_PUFF_SWEEP_R, false),
        (13, 8, STAMP_PUFF_WIDE, true),
        (22, 7, STAMP_PUFF_SWEEP_L, false),
        (29, 9, STAMP_PUFF_TWIN, true),
        (1, 14, STAMP_PUFF_WIDE, false),
        (10, 15, STAMP_PUFF_SOFT, false),
        (19, 14, STAMP_PUFF_SWEEP_R, true),
        (27, 16, STAMP_PUFF_WIDE, false),
        (4, 22, STAMP_PUFF_SWEEP_L, true),
        (14, 21, STAMP_PUFF_WIDE, false),
        (23, 22, STAMP_PUFF_SOFT, false),
        (0, 27, STAMP_PUFF_TWIN, false),
        (9, 27, STAMP_PUFF_WIDE, true),
        (20, 28, STAMP_PUFF_SWEEP_R, false),
        (28, 27, STAMP_PUFF_SOFT, false),
    ];
    for &(x, y, stamp, warm) in back_clusters {
        let pal = if warm { sunlit_pal } else { emerald_pal };
        stamp_foliage(&mut c, pal, LeafDepth::Back, x, y, stamp);
    }

    // Mid interlocking painterly clusters bridging all 4 edges cleanly
    let mid_clusters: &[(i32, i32, &[&str], bool)] = &[
        (2, 1, STAMP_PUFF_SOFT, false),
        (12, 0, STAMP_PUFF_TWIN, true),
        (21, 2, STAMP_PUFF_SWEEP_L, false),
        (29, 1, STAMP_PUFF_SOFT, false),
        (6, 7, STAMP_PUFF_WIDE, true),
        (16, 8, STAMP_PUFF_SWEEP_R, false),
        (25, 8, STAMP_PUFF_SOFT, false),
        (0, 12, STAMP_PUFF_SWEEP_R, false),
        (9, 13, STAMP_PUFF_WIDE, false),
        (19, 13, STAMP_PUFF_TWIN, true),
        (28, 14, STAMP_PUFF_SWEEP_L, false),
        (3, 19, STAMP_PUFF_WIDE, true),
        (13, 19, STAMP_PUFF_SWEEP_L, false),
        (22, 20, STAMP_PUFF_WIDE, false),
        (30, 21, STAMP_PUFF_CROWN, true),
        (7, 26, STAMP_PUFF_SWEEP_R, false),
        (17, 25, STAMP_PUFF_SOFT, true),
        (26, 26, STAMP_PUFF_TWIN, false),
        (0, 29, STAMP_PUFF_SOFT, false),
    ];
    for &(x, y, stamp, warm) in mid_clusters {
        let pal = if warm { sunlit_pal } else { emerald_pal };
        stamp_foliage(&mut c, pal, LeafDepth::Mid, x, y, stamp);
    }

    // Sun-kissed foreground foliage puffs with gentle dappled sunlight tips
    let front_clusters: &[(i32, i32, &[&str], bool)] = &[
        (0, 3, STAMP_PUFF_SWEEP_L, false),
        (11, 2, STAMP_PUFF_SOFT, true),
        (22, 1, STAMP_PUFF_CROWN, false),
        (28, 5, STAMP_PUFF_SWEEP_R, false),
        (5, 10, STAMP_PUFF_SOFT, false),
        (17, 10, STAMP_PUFF_SWEEP_L, true),
        (25, 12, STAMP_PUFF_CROWN, false),
        (1, 16, STAMP_PUFF_SOFT, true),
        (12, 17, STAMP_PUFF_SWEEP_R, false),
        (21, 17, STAMP_PUFF_SOFT, false),
        (29, 19, STAMP_PUFF_CROWN, false),
        (5, 24, STAMP_PUFF_CROWN, false),
        (15, 24, STAMP_PUFF_SWEEP_L, true),
        (25, 24, STAMP_PUFF_SOFT, false),
        (9, 29, STAMP_PUFF_CROWN, true),
        (20, 29, STAMP_PUFF_SWEEP_R, false),
    ];
    for &(x, y, stamp, warm) in front_clusters {
        let pal = if warm { sunlit_pal } else { emerald_pal };
        stamp_foliage(&mut c, pal, LeafDepth::Front, x, y, stamp);
    }

    // Soft cool-jade canopy breathers + crisp 1px sunlit leaf catchlights
    let soft_pockets: &[(i32, i32)] = &[
        (9, 1),
        (20, 7),
        (31, 12),
        (11, 16),
        (24, 18),
        (3, 24),
        (15, 30),
    ];
    for &(x, y) in soft_pockets {
        c.set_wrap(x, y, emerald_pal.d0);
        c.set_wrap(x + 1, y, emerald_pal.d1);
    }
    let sun_flecks: &[(i32, i32)] = &[(13, 3), (20, 11), (3, 17), (18, 25)];
    for &(x, y) in sun_flecks {
        c.set_wrap(x, y, sunlit_pal.h);
    }

    c
}

// ============================================================================
// 2. LEAF_AUTUMN — Radiant Warm Golden-Amber & Sunlit Birch-Gold Canopy
// ============================================================================

fn paint_leaf_autumn() -> Canvas32 {
    // Joyful, luminous sunlit aspen/birch gold (#B07A2E shadow -> #D49E3E mid -> #F2D06A tips)
    let gold_pal = FoliagePalette {
        d0: Texel::matte([156, 104, 38], 0.34, 0.88, 0.78),
        d1: Texel::matte([178, 124, 46], 0.44, 0.86, 0.85),
        s: Texel::matte([196, 142, 54], 0.54, 0.84, 0.90),
        m: Texel::matte([214, 160, 62], 0.64, 0.81, 0.95),
        l: Texel::matte([230, 184, 80], 0.74, 0.79, 0.98),
        h: Texel::matte([242, 208, 106], 0.83, 0.76, 1.00),
    };

    // Warm sunlit honey-apricot companion puffs (~28% of canopy for rich golden depth)
    let honey_pal = FoliagePalette {
        d0: Texel::matte([156, 100, 38], 0.34, 0.88, 0.78),
        d1: Texel::matte([176, 112, 44], 0.44, 0.86, 0.85),
        s: Texel::matte([194, 128, 52], 0.54, 0.84, 0.90),
        m: Texel::matte([212, 146, 60], 0.64, 0.81, 0.95),
        l: Texel::matte([228, 168, 76], 0.74, 0.79, 0.98),
        h: Texel::matte([242, 194, 100], 0.83, 0.76, 1.00),
    };

    let mut c = Canvas32::filled(gold_pal.d0);

    // Back sunlit amber-gold cushions (distinct layout from LEAF_EMERALD)
    let back_clusters: &[(i32, i32, &[&str], bool)] = &[
        (1, 0, STAMP_PUFF_WIDE, false),
        (11, 1, STAMP_PUFF_SWEEP_R, true),
        (20, 0, STAMP_PUFF_WIDE, false),
        (29, 1, STAMP_PUFF_SOFT, false),
        (0, 7, STAMP_PUFF_SOFT, true),
        (8, 8, STAMP_PUFF_WIDE, false),
        (17, 7, STAMP_PUFF_SWEEP_L, false),
        (26, 8, STAMP_PUFF_WIDE, true),
        (3, 14, STAMP_PUFF_SWEEP_R, false),
        (13, 15, STAMP_PUFF_WIDE, false),
        (22, 14, STAMP_PUFF_SOFT, true),
        (30, 15, STAMP_PUFF_TWIN, false),
        (1, 21, STAMP_PUFF_WIDE, true),
        (10, 22, STAMP_PUFF_SWEEP_L, false),
        (19, 21, STAMP_PUFF_WIDE, false),
        (28, 22, STAMP_PUFF_SOFT, true),
        (4, 27, STAMP_PUFF_SOFT, false),
        (14, 28, STAMP_PUFF_WIDE, true),
        (23, 27, STAMP_PUFF_SWEEP_R, false),
    ];
    for &(x, y, stamp, honey) in back_clusters {
        let pal = if honey { honey_pal } else { gold_pal };
        stamp_foliage(&mut c, pal, LeafDepth::Back, x, y, stamp);
    }

    // Mid radiant birch-gold overlapping clusters
    let mid_clusters: &[(i32, i32, &[&str], bool)] = &[
        (4, 1, STAMP_PUFF_SOFT, false),
        (14, 0, STAMP_PUFF_SWEEP_L, true),
        (24, 1, STAMP_PUFF_TWIN, false),
        (0, 8, STAMP_PUFF_SWEEP_R, false),
        (10, 9, STAMP_PUFF_SOFT, true),
        (19, 8, STAMP_PUFF_WIDE, false),
        (29, 9, STAMP_PUFF_SWEEP_L, false),
        (5, 15, STAMP_PUFF_WIDE, false),
        (15, 16, STAMP_PUFF_SOFT, true),
        (24, 15, STAMP_PUFF_SWEEP_R, false),
        (1, 22, STAMP_PUFF_TWIN, false),
        (11, 23, STAMP_PUFF_WIDE, true),
        (21, 22, STAMP_PUFF_SOFT, false),
        (29, 23, STAMP_PUFF_SWEEP_L, false),
        (6, 28, STAMP_PUFF_SWEEP_R, false),
        (17, 29, STAMP_PUFF_SOFT, true),
        (26, 28, STAMP_PUFF_WIDE, false),
    ];
    for &(x, y, stamp, honey) in mid_clusters {
        let pal = if honey { honey_pal } else { gold_pal };
        stamp_foliage(&mut c, pal, LeafDepth::Mid, x, y, stamp);
    }

    // Sunlit foreground golden-aspen crowns glowing with warm light
    let front_clusters: &[(i32, i32, &[&str], bool)] = &[
        (0, 2, STAMP_PUFF_SOFT, false),
        (10, 3, STAMP_PUFF_SWEEP_R, true),
        (20, 2, STAMP_PUFF_SOFT, false),
        (29, 4, STAMP_PUFF_CROWN, false),
        (4, 10, STAMP_PUFF_SWEEP_L, false),
        (14, 11, STAMP_PUFF_SOFT, false),
        (24, 11, STAMP_PUFF_SWEEP_R, true),
        (0, 17, STAMP_PUFF_CROWN, true),
        (9, 18, STAMP_PUFF_SOFT, false),
        (19, 17, STAMP_PUFF_SWEEP_L, false),
        (28, 18, STAMP_PUFF_SOFT, false),
        (4, 25, STAMP_PUFF_SOFT, false),
        (14, 25, STAMP_PUFF_CROWN, true),
        (23, 25, STAMP_PUFF_SWEEP_R, false),
        (10, 30, STAMP_PUFF_CROWN, false),
        (29, 30, STAMP_PUFF_CROWN, false),
    ];
    for &(x, y, stamp, honey) in front_clusters {
        let pal = if honey { honey_pal } else { gold_pal };
        stamp_foliage(&mut c, pal, LeafDepth::Front, x, y, stamp);
    }

    // Gentle warm-amber canopy breathers + sunlit gold crown glints
    let soft_pockets: &[(i32, i32)] = &[
        (8, 1),
        (18, 7),
        (28, 13),
        (12, 17),
        (22, 23),
        (2, 29),
    ];
    for &(x, y) in soft_pockets {
        c.set_wrap(x, y, gold_pal.d0);
        c.set_wrap(x + 1, y, gold_pal.d1);
    }
    let gold_flecks: &[(i32, i32)] = &[(2, 3), (22, 3), (11, 19), (6, 26)];
    for &(x, y) in gold_flecks {
        c.set_wrap(x, y, gold_pal.h);
    }

    c
}

// ============================================================================
// 3. LEAF_LIME — Fresh, Bright Spring Birch Canopy Green
// ============================================================================

fn paint_leaf_lime() -> Canvas32 {
    // Primary bright spring birch canopy (#6AA844 -> #8DC454 -> #B8E070)
    let spring_pal = FoliagePalette {
        d0: Texel::matte([90, 152, 62], 0.34, 0.87, 0.80),
        d1: Texel::matte([106, 168, 68], 0.44, 0.85, 0.86),
        s: Texel::matte([124, 182, 76], 0.54, 0.83, 0.91),
        m: Texel::matte([142, 198, 84], 0.64, 0.80, 0.95),
        l: Texel::matte([164, 212, 96], 0.74, 0.78, 0.98),
        h: Texel::matte([184, 224, 112], 0.82, 0.76, 1.00),
    };

    // Tender sunlit young-shoot birch accent (~28% of puffs for fresh breezy shimmer)
    let tender_pal = FoliagePalette {
        d0: Texel::matte([96, 158, 64], 0.34, 0.87, 0.80),
        d1: Texel::matte([114, 174, 70], 0.44, 0.85, 0.87),
        s: Texel::matte([134, 190, 78], 0.54, 0.83, 0.92),
        m: Texel::matte([154, 206, 90], 0.64, 0.80, 0.96),
        l: Texel::matte([176, 220, 104], 0.74, 0.78, 0.99),
        h: Texel::matte([196, 232, 120], 0.84, 0.75, 1.00),
    };

    let mut c = Canvas32::filled(spring_pal.d0);

    let back_clusters: &[(i32, i32, &[&str], bool)] = &[
        (0, 1, STAMP_BIRCH_PUFF, false),
        (10, 0, STAMP_BIRCH_BOUGH, true),
        (19, 2, STAMP_BIRCH_PUFF, false),
        (28, 0, STAMP_BIRCH_BOUGH, false),
        (4, 7, STAMP_BIRCH_BOUGH, false),
        (13, 8, STAMP_BIRCH_PUFF, true),
        (24, 7, STAMP_BIRCH_BOUGH, false),
        (1, 14, STAMP_BIRCH_PUFF, true),
        (11, 13, STAMP_BIRCH_BOUGH, false),
        (18, 15, STAMP_BIRCH_PUFF, false),
        (27, 13, STAMP_BIRCH_PUFF, true),
        (5, 20, STAMP_BIRCH_PUFF, false),
        (15, 21, STAMP_BIRCH_BOUGH, true),
        (25, 20, STAMP_BIRCH_BOUGH, false),
        (0, 26, STAMP_BIRCH_BOUGH, false),
        (9, 27, STAMP_BIRCH_PUFF, false),
        (20, 26, STAMP_BIRCH_BOUGH, true),
        (28, 28, STAMP_BIRCH_PUFF, false),
    ];
    for &(x, y, stamp, tender) in back_clusters {
        let pal = if tender { tender_pal } else { spring_pal };
        stamp_foliage(&mut c, pal, LeafDepth::Back, x, y, stamp);
    }

    let mid_clusters: &[(i32, i32, &[&str], bool)] = &[
        (3, 0, STAMP_BIRCH_BOUGH, false),
        (14, 2, STAMP_BIRCH_PUFF, true),
        (24, 1, STAMP_BIRCH_BOUGH, false),
        (0, 8, STAMP_BIRCH_BOUGH, false),
        (9, 6, STAMP_BIRCH_TUFT, true),
        (19, 9, STAMP_BIRCH_PUFF, false),
        (29, 7, STAMP_BIRCH_BOUGH, false),
        (5, 13, STAMP_BIRCH_PUFF, true),
        (15, 14, STAMP_BIRCH_BOUGH, false),
        (23, 15, STAMP_BIRCH_BOUGH, false),
        (30, 16, STAMP_BIRCH_TUFT, true),
        (1, 20, STAMP_BIRCH_BOUGH, false),
        (11, 19, STAMP_BIRCH_PUFF, false),
        (21, 21, STAMP_BIRCH_BOUGH, true),
        (29, 22, STAMP_BIRCH_TUFT, false),
        (4, 26, STAMP_BIRCH_PUFF, true),
        (14, 28, STAMP_BIRCH_BOUGH, false),
        (23, 27, STAMP_BIRCH_PUFF, false),
    ];
    for &(x, y, stamp, tender) in mid_clusters {
        let pal = if tender { tender_pal } else { spring_pal };
        stamp_foliage(&mut c, pal, LeafDepth::Mid, x, y, stamp);
    }

    let front_clusters: &[(i32, i32, &[&str], bool)] = &[
        (1, 2, STAMP_BIRCH_BOUGH, false),
        (12, 1, STAMP_BIRCH_TUFT, true),
        (21, 4, STAMP_BIRCH_BOUGH, false),
        (29, 2, STAMP_BIRCH_TUFT, false),
        (7, 9, STAMP_BIRCH_BOUGH, true),
        (17, 7, STAMP_BIRCH_TUFT, false),
        (26, 10, STAMP_BIRCH_BOUGH, false),
        (2, 16, STAMP_BIRCH_BOUGH, false),
        (13, 16, STAMP_BIRCH_BOUGH, true),
        (22, 18, STAMP_BIRCH_TUFT, false),
        (30, 14, STAMP_BIRCH_TUFT, false),
        (7, 22, STAMP_BIRCH_TUFT, true),
        (16, 23, STAMP_BIRCH_BOUGH, false),
        (26, 24, STAMP_BIRCH_BOUGH, true),
        (1, 29, STAMP_BIRCH_TUFT, false),
        (11, 28, STAMP_BIRCH_TUFT, false),
        (21, 29, STAMP_BIRCH_BOUGH, true),
    ];
    for &(x, y, stamp, tender) in front_clusters {
        let pal = if tender { tender_pal } else { spring_pal };
        stamp_foliage(&mut c, pal, LeafDepth::Front, x, y, stamp);
    }

    let soft_pockets: &[(i32, i32)] = &[
        (9, 2),
        (20, 8),
        (0, 13),
        (12, 15),
        (27, 19),
        (6, 26),
        (18, 30),
    ];
    for &(x, y) in soft_pockets {
        c.set_wrap(x, y, spring_pal.d0);
        c.set_wrap(x + 1, y, spring_pal.d1);
    }

    c
}

// ============================================================================
// 4. PINE_NEEDLES — Crisp Alpine Evergreen & Cool Blue-Spruce Conifer Boughs
// ============================================================================

fn paint_pine_needles() -> Canvas32 {
    // Primary alpine evergreen spruce (#366844 -> #4E8857 -> #76AA72)
    let pine_pal = FoliagePalette {
        d0: Texel::matte([42, 86, 58], 0.32, 0.89, 0.76),
        d1: Texel::matte([54, 106, 68], 0.43, 0.87, 0.84),
        s: Texel::matte([66, 121, 78], 0.54, 0.85, 0.90),
        m: Texel::matte([78, 136, 87], 0.64, 0.82, 0.95),
        l: Texel::matte([98, 152, 100], 0.74, 0.79, 0.98),
        h: Texel::matte([118, 170, 114], 0.82, 0.77, 1.00),
    };

    // Cool glaucous Nordic blue-spruce companion sprays (~30% of boughs for crisp mountain realism)
    let spruce_pal = FoliagePalette {
        d0: Texel::matte([44, 88, 70], 0.32, 0.89, 0.76),
        d1: Texel::matte([56, 108, 82], 0.43, 0.87, 0.84),
        s: Texel::matte([68, 124, 92], 0.54, 0.85, 0.90),
        m: Texel::matte([80, 140, 104], 0.64, 0.82, 0.95),
        l: Texel::matte([100, 158, 118], 0.74, 0.79, 0.98),
        h: Texel::matte([122, 176, 134], 0.83, 0.77, 1.00),
    };

    let mut c = Canvas32::filled(pine_pal.d0);

    let back_boughs: &[(i32, i32, &[&str], bool)] = &[
        (0, 0, STAMP_PINE_SWEEP_L, false),
        (10, 0, STAMP_PINE_SWEEP_R, true),
        (20, 1, STAMP_PINE_LAYER, false),
        (28, 0, STAMP_PINE_SWEEP_L, false),
        (4, 6, STAMP_PINE_SWEEP_R, false),
        (14, 7, STAMP_PINE_SWEEP_L, true),
        (24, 6, STAMP_PINE_SWEEP_R, false),
        (0, 12, STAMP_PINE_LAYER, true),
        (9, 13, STAMP_PINE_SWEEP_L, false),
        (19, 12, STAMP_PINE_SWEEP_R, false),
        (28, 13, STAMP_PINE_LAYER, true),
        (5, 19, STAMP_PINE_SWEEP_L, false),
        (15, 19, STAMP_PINE_LAYER, false),
        (24, 18, STAMP_PINE_SWEEP_L, true),
        (1, 25, STAMP_PINE_SWEEP_R, false),
        (11, 25, STAMP_PINE_SWEEP_L, true),
        (21, 26, STAMP_PINE_SWEEP_R, false),
        (29, 25, STAMP_PINE_LAYER, false),
        (6, 29, STAMP_PINE_LAYER, true),
        (17, 29, STAMP_PINE_SWEEP_L, false),
        (26, 30, STAMP_PINE_SWEEP_R, false),
    ];
    for &(x, y, stamp, cool) in back_boughs {
        let pal = if cool { spruce_pal } else { pine_pal };
        stamp_foliage(&mut c, pal, LeafDepth::Back, x, y, stamp);
    }

    let mid_boughs: &[(i32, i32, &[&str], bool)] = &[
        (2, 1, STAMP_PINE_SWEEP_R, false),
        (13, 0, STAMP_PINE_SWEEP_L, true),
        (23, 1, STAMP_PINE_SWEEP_R, false),
        (0, 7, STAMP_PINE_SWEEP_L, false),
        (9, 7, STAMP_PINE_LAYER, true),
        (18, 8, STAMP_PINE_SWEEP_R, false),
        (27, 7, STAMP_PINE_SWEEP_L, false),
        (4, 14, STAMP_PINE_SWEEP_R, true),
        (14, 14, STAMP_PINE_SWEEP_L, false),
        (23, 14, STAMP_PINE_LAYER, false),
        (0, 20, STAMP_PINE_SWEEP_R, false),
        (10, 21, STAMP_PINE_SWEEP_L, true),
        (19, 20, STAMP_PINE_SWEEP_R, false),
        (28, 21, STAMP_PINE_SPRIG, true),
        (4, 26, STAMP_PINE_LAYER, false),
        (14, 27, STAMP_PINE_SWEEP_R, true),
        (24, 26, STAMP_PINE_SWEEP_L, false),
        (0, 30, STAMP_PINE_SPRIG, false),
        (11, 30, STAMP_PINE_LAYER, false),
        (21, 30, STAMP_PINE_SPRIG, true),
    ];
    for &(x, y, stamp, cool) in mid_boughs {
        let pal = if cool { spruce_pal } else { pine_pal };
        stamp_foliage(&mut c, pal, LeafDepth::Mid, x, y, stamp);
    }

    let front_boughs: &[(i32, i32, &[&str], bool)] = &[
        (0, 2, STAMP_PINE_SWEEP_L, false),
        (11, 2, STAMP_PINE_LAYER, true),
        (21, 3, STAMP_PINE_SWEEP_R, false),
        (5, 9, STAMP_PINE_SWEEP_L, false),
        (15, 9, STAMP_PINE_SWEEP_R, true),
        (25, 10, STAMP_PINE_LAYER, false),
        (1, 16, STAMP_PINE_LAYER, false),
        (11, 16, STAMP_PINE_SWEEP_R, false),
        (21, 16, STAMP_PINE_SWEEP_L, true),
        (29, 17, STAMP_PINE_SPRIG, false),
        (6, 23, STAMP_PINE_SWEEP_R, true),
        (16, 23, STAMP_PINE_SWEEP_L, false),
        (26, 23, STAMP_PINE_LAYER, false),
        (2, 29, STAMP_PINE_SWEEP_R, false),
        (13, 29, STAMP_PINE_SWEEP_L, true),
        (23, 29, STAMP_PINE_SPRIG, false),
    ];
    for &(x, y, stamp, cool) in front_boughs {
        let pal = if cool { spruce_pal } else { pine_pal };
        stamp_foliage(&mut c, pal, LeafDepth::Front, x, y, stamp);
    }

    let shadows: &[(i32, i32)] = &[
        (9, 1),
        (20, 7),
        (31, 13),
        (10, 15),
        (24, 21),
        (4, 27),
        (19, 28),
    ];
    for &(x, y) in shadows {
        c.set_wrap(x, y, pine_pal.d0);
        c.set_wrap(x + 1, y, spruce_pal.d1);
    }

    c
}

// ============================================================================
// 5. BIRCH_BARK — Crisp Airy Warm Ivory-Cream Bark & Spaced Slate Lenticels
// ============================================================================

fn paint_birch_bark() -> Canvas32 {
    // Crisp, airy warm ivory-cream papery bark (#DEDAD0..#EFECE2) with soft slate-charcoal marks
    let ivory_hi = Texel::matte([239, 236, 226], 0.70, 0.76, 0.99);
    let ivory_mid = Texel::matte([231, 227, 217], 0.66, 0.78, 0.97);
    let ivory_low = Texel::matte([222, 218, 208], 0.62, 0.80, 0.95);
    let peel_hi = Texel::matte([204, 199, 189], 0.56, 0.83, 0.91);
    let peel_mid = Texel::matte([180, 175, 165], 0.50, 0.85, 0.87);
    let inner_tan = Texel::matte([184, 166, 146], 0.48, 0.86, 0.85);
    let slate_soft = Texel::matte([124, 125, 126], 0.44, 0.88, 0.80);
    let slate_dark = Texel::matte([84, 87, 90], 0.38, 0.90, 0.72);
    let knot_core = Texel::matte([66, 68, 71], 0.34, 0.92, 0.66);

    let mut c = Canvas32::filled(ivory_mid);

    // 1) Calm horizontal papery ivory strata (seamless across y=0/31 and x=0/31)
    let row_tones: [u8; TILE_SIZE] = [
        1, 2, 2, 1, 1, 0, 1, 2,
        1, 1, 0, 1, 2, 2, 1, 1,
        2, 2, 1, 0, 1, 1, 2, 1,
        0, 1, 2, 2, 1, 1, 0, 1,
    ];
    for y in 0..TILE_SIZE {
        for x in 0..TILE_SIZE {
            let wave = ((x + (y * 3) / 2) % 16) as i32;
            let shift = if wave < 5 {
                1i8
            } else if wave > 13 {
                -1i8
            } else {
                0i8
            };
            let tone = (row_tones[y] as i8 + shift).clamp(0, 2);
            let tex = match tone {
                0 => ivory_low,
                1 => ivory_mid,
                _ => ivory_hi,
            };
            c.set_wrap(x as i32, y as i32, tex);
        }
    }

    // 2) Subtle pale-grey papery peeling bands with warm sunlit curled upper rim
    let peel_bands: &[(i32, i32, i32, bool)] = &[
        (2, 3, 12, true),
        (19, 6, 10, false),
        (15, 14, 13, false),
        (0, 19, 12, true),
        (18, 23, 11, false),
        (6, 28, 12, true),
    ];
    for &(sx, y, len, shaded) in peel_bands {
        for dx in 0..len {
            let is_end = dx == 0 || dx == len - 1;
            c.set_wrap(sx + dx, y - 1, ivory_hi);
            c.set_wrap(
                sx + dx,
                y,
                if is_end {
                    ivory_low
                } else if shaded && dx > 1 && dx < len - 2 {
                    peel_mid
                } else {
                    peel_hi
                },
            );
            if shaded && dx >= 2 && dx < len - 2 {
                c.set_wrap(sx + dx, y + 1, peel_hi);
            }
        }
    }

    // 3) Calmly spaced, soft slate-charcoal horizontal lenticels (clean & refined)
    let lenticels: &[(i32, i32, i32, bool)] = &[
        (5, 2, 5, false),
        (21, 4, 6, false),
        (14, 7, 7, true),
        (29, 9, 5, false),
        (23, 15, 6, false),
        (3, 18, 7, true),
        (27, 21, 5, false),
        (12, 25, 6, false),
        (16, 30, 6, false),
    ];
    for &(sx, y, len, thick) in lenticels {
        for dx in 0..len {
            let is_tip = dx == 0 || dx == len - 1;
            c.set_wrap(sx + dx, y - 1, ivory_hi);
            c.set_wrap(sx + dx, y, if is_tip { slate_soft } else { slate_dark });
            if thick && dx >= 2 && dx <= len - 3 {
                c.set_wrap(sx + dx, y + 1, slate_soft);
                c.set_wrap(sx + dx, y + 2, peel_hi);
            } else if !is_tip {
                c.set_wrap(sx + dx, y + 1, peel_hi);
            }
        }
    }

    // 4) Two refined hand-pixelled slate-charcoal birch knots with warm papery cheeks
    let primary_knot: &[&str] = &[
        "..ppppp..",
        ".psccssp.",
        "sccKKKcts",
        ".psccspp.",
        "..ppppp..",
    ];
    c.stamp_wrap(7, 10, primary_knot, |ch| match ch {
        b'.' => None,
        b'p' => Some(peel_hi),
        b's' => Some(slate_soft),
        b'c' => Some(slate_dark),
        b'K' => Some(knot_core),
        b't' => Some(inner_tan),
        _ => None,
    });

    let secondary_knot: &[&str] = &[
        ".ppppp.",
        "psccsp.",
        "scKKtp.",
        ".ppppp.",
    ];
    c.stamp_wrap(21, 24, secondary_knot, |ch| match ch {
        b'.' => None,
        b'p' => Some(peel_hi),
        b's' => Some(slate_soft),
        b'c' => Some(slate_dark),
        b'K' => Some(knot_core),
        b't' => Some(inner_tan),
        _ => None,
    });

    c
}

// ============================================================================
// 6. FLORA_GRASS_TUFT — Bright Sunlit Arching Meadow Grass Blades (Alpha Cutout)
// ============================================================================

fn paint_grass_tuft() -> Canvas32 {
    // 32x32 hand-drawn pixel-art woodland grass cluster (y=0 top, y=31 rooted base).
    // Luminous meadow-green blades with delicate golden-sage seedhead tips!
    #[rustfmt::skip]
    const GRID: [&str; TILE_SIZE] = [
        "................................", // 00
        "................................", // 01
        "................................", // 02
        "................................", // 03
        "..................gg............", // 04
        ".................hl.............", // 05
        ".......hh.......lm..............", // 06
        "........hl......m........gg.....", // 07
        "........lm.....lm.......lh......", // 08
        ".........m.....m........l.......", // 09
        ".........lm....m.......lm.......", // 10
        "..hh......m...lm.......m........", // 11
        "...hl.....m...m.......lm....hh..", // 12
        "...lm.....lm..m.......m....lh...", // 13
        "....m......m.lm..hh..lm....l....", // 14
        "....lm.....m.m..hl...m....lm....", // 15
        ".....m.....m.m..l....m....m.....", // 16
        ".....lm...dm.m..lm..dm...lm.....", // 17
        ".hh...m....m.m..m...m....m......", // 18
        "..hl..lm...m.dm.m...m...dm...hh.", // 19
        "..lm...m...m..m.lm..m...m...lh..", // 20
        "...m...dm..m..m..m.dm...m...l...", // 21
        "...lm...m.dm..m..m..m..dm..lm...", // 22
        "....m...mh.m..dm.m..mh..m..m....", // 23
        "....dm..ml.m...m.m.dmlh.m..m....", // 24
        ".....m..m..dm..m.m.m..l.m.dm....", // 25
        ".....dm.m.m.m..mdm.m..m.m.m.....", // 26
        "......m.dmdmdm.mdm.mdmdmdm......", // 27
        "......dmdmdmdmdmdmdmdmdmd.......", // 28
        ".......dbddmddmddmddmddb........", // 29
        "........bbbbddbbddbbddb.........", // 30
        ".........bbbbbbbbbbbbb..........", // 31
    ];

    let base = Texel::matte([70, 125, 56], 0.48, 0.87, 0.80);
    let dark = Texel::matte([88, 146, 62], 0.58, 0.84, 0.88);
    let mid = Texel::matte([108, 170, 72], 0.70, 0.81, 0.94);
    let lit = Texel::matte([134, 192, 86], 0.80, 0.78, 0.98);
    let tip = Texel::matte([162, 214, 106], 0.88, 0.76, 1.00);
    let seed = Texel::matte([186, 218, 118], 0.91, 0.75, 1.00);

    let mut c = Canvas32::transparent();
    c.paint_sprite_grid(&GRID, |ch| match ch {
        b'.' => None,
        b'b' => Some(base),
        b'd' => Some(dark),
        b'm' => Some(mid),
        b'l' => Some(lit),
        b'h' => Some(tip),
        b'g' => Some(seed),
        _ => None,
    });
    c.bleed_cutout_rgb(2);
    c
}

// ============================================================================
// 7. FLORA_FERN — Sunlit Arching Woodland Fern Fronds with Crisp Pinnae
// ============================================================================

fn paint_woodland_fern() -> Canvas32 {
    // 32x32 hand-drawn pixel-art woodland fern rosette:
    // 5 arching fronds with crisp symmetrical toothed pinnae leaflets in bright woodland green!
    #[rustfmt::skip]
    const GRID: [&str; TILE_SIZE] = [
        "................................", // 00
        "................................", // 01
        "................................", // 02
        "................h...............", // 03
        "...............hlh..............", // 04
        "...............lkl..............", // 05
        ".............h.mkm.h............", // 06
        "............hlmlklmlh...........", // 07
        "....h........m.mkm.m.......h....", // 08
        "...hlh.....hlmlmkmllh.....hlh...", // 09
        "....kl......d.mmkmm.d.....lk....", // 10
        "..hlklh....lm.mmkmm.ml...hlklh..", // 11
        "...mkml...hlmmmkmmmmlh...lmkm...", // 12
        "..hmklmh...d.dmmkmmd.d..hmlkmh..", // 13
        "....mklmh...lm.mkm.ml..hmlkm....", // 14
        "...hmkml...hlmmmkmmmlh..lmkmh...", // 15
        "....dklmh...d.dmkmd.d..hmlkd....", // 16
        ".h...mklm....dmmkmmd...mlkm...h.", // 17
        "hlh..dklmh....dmkm....hmlkd..hlh", // 18
        ".lk...mklm....mmkmm...mlkm...kl.", // 19
        "hlklh.dkml...dmmkmmd..lmkd.hlklh", // 20
        ".mklm..mklm...dmkmd..mlkm..mlkm.", // 21
        "..dklm.ddkl...mmkmm..lkdd.mlkd..", // 22
        "..hmkml.dmkd..dmkmd.dkmd.lmkmh..", // 23
        "...dklm..dkm..dmkm..mkd..mlkd...", // 24
        "....dkml..dkm.dmkm.mkd..lmkd....", // 25
        ".....dkm...dkmdmkmdkd...mkd.....", // 26
        "......dkd...dkdkdkkd...dkd......", // 27
        ".......dkd...dkkkkd...dkd.......", // 28
        "........ddkd.dkkkkd.dkdd........", // 29
        "..........ddkkkkkkkkdd..........", // 30
        "............kkkkkkkk............", // 31
    ];

    let stem = Texel::matte([60, 116, 58], 0.52, 0.86, 0.80);
    let dark = Texel::matte([79, 142, 66], 0.62, 0.83, 0.88);
    let mid = Texel::matte([104, 168, 76], 0.72, 0.80, 0.94);
    let lit = Texel::matte([132, 194, 88], 0.80, 0.77, 0.98);
    let tip = Texel::matte([164, 216, 108], 0.89, 0.75, 1.00);

    let mut c = Canvas32::transparent();
    c.paint_sprite_grid(&GRID, |ch| match ch {
        b'.' => None,
        b'k' => Some(stem),
        b'd' => Some(dark),
        b'm' => Some(mid),
        b'l' => Some(lit),
        b'h' => Some(tip),
        _ => None,
    });
    c.bleed_cutout_rgb(2);
    c
}

// ============================================================================
// 8. FLORA_BLUEBELL — Bright Periwinkle-Sky Nodding Woodland Bluebells
// ============================================================================

fn paint_bluebell_cluster() -> Canvas32 {
    // 32x32 hand-drawn pixel-art woodland bluebells:
    // Fresh sunlit arching stems & lance leaves crowned with crisp nodding periwinkle-sky bells
    // and subtle warm cream stamen glints peeking from the lower flared petals!
    #[rustfmt::skip]
    const GRID: [&str; TILE_SIZE] = [
        "................................", // 00
        "................................", // 01
        "................................", // 02
        "................................", // 03
        "..............sss...............", // 04
        ".............s...ss.............", // 05
        "............s.....ss............", // 06
        ".......ss...s....ubbu...........", // 07
        "......s..s..s...uwbbu...........", // 08
        ".....ss...s.s...ubbbu...........", // 09
        "....ubbu..s.s..pvbpvbp..........", // 10
        "...uwbbu..s.s..p..y..p.ss.......", // 11
        "...ubbbu..s.ss..........ss......", // 12
        "..pvbpvbp.s..ss..........ss.....", // 13
        "..p..y..p.s.ubbu........ubbu....", // 14
        "..........suwbbu.......uwbbu....", // 15
        ".......ss.subbbu.......ubbbu....", // 16
        "......ubbuspvbpvbp....pvbpvbp...", // 17
        ".....uwbbusp..v..p.ss.p..y..p...", // 18
        ".....ubbbus...s...s.ss..........", // 19
        "....pvbvp.s...s..ubbu.s..e......", // 20
        "....p.v.p.s...s.uwbbu.s.es......", // 21
        "...e......s...s.ubbbu.sesg......", // 22
        "...es.....s...spvbvp..sesg......", // 23
        "....es....s...sp.v.p..esg.......", // 24
        "....esg...s..s...s...esg........", // 25
        ".....esg..s..s...s..esg.........", // 26
        "......esg.g..s..s..esg..........", // 27
        ".......esgg..g..s.esg...........", // 28
        "........gsg.gsg.gsg.............", // 29
        ".........ggggggggg..............", // 30
        "..........ggggggg...............", // 31
    ];

    let leaf_dark = Texel::matte([66, 122, 72], 0.50, 0.86, 0.80);
    let stem = Texel::matte([88, 152, 86], 0.64, 0.82, 0.90);
    let leaf_lit = Texel::matte([124, 184, 102], 0.74, 0.79, 0.97);

    let bell_throat = Texel::matte([96, 128, 218], 0.64, 0.81, 0.84);
    let bell_shade = Texel::matte([118, 154, 238], 0.76, 0.78, 0.92);
    let bell_mid = Texel::matte([140, 178, 248], 0.84, 0.75, 0.97);
    let petal_tip = Texel::matte([184, 212, 255], 0.90, 0.72, 1.00);
    let dew_hi = Texel::matte([218, 234, 255], 0.94, 0.70, 1.00);
    let stamen = Texel::matte([242, 230, 180], 0.88, 0.76, 1.00);

    let mut c = Canvas32::transparent();
    c.paint_sprite_grid(&GRID, |ch| match ch {
        b'.' => None,
        b'g' => Some(leaf_dark),
        b's' => Some(stem),
        b'e' => Some(leaf_lit),
        b'v' => Some(bell_throat),
        b'u' => Some(bell_shade),
        b'b' => Some(bell_mid),
        b'p' => Some(petal_tip),
        b'w' => Some(dew_hi),
        b'y' => Some(stamen),
        _ => None,
    });
    c.bleed_cutout_rgb(2);
    c
}

// ============================================================================
// 9. FLORA_MUSHROOM — Charming Sunlit Terracotta-Red Toadstool Cluster
// ============================================================================

fn paint_forest_mushroom() -> Canvas32 {
    // 32x32 hand-drawn pixel-art toadstool trio:
    // Tall hero toadstool + medium right companion + tiny front-left button cap,
    // luminous cream stems, warm terracotta-red rounded caps, crisp warm-ivory spots!
    #[rustfmt::skip]
    const GRID: [&str; TILE_SIZE] = [
        "................................", // 00
        "................................", // 01
        "................................", // 02
        "................................", // 03
        "................................", // 04
        "................................", // 05
        "................................", // 06
        "................................", // 07
        "..........oollll................", // 08
        "........oolllwwllr..............", // 09
        ".......olllllwwlrrr.............", // 10
        "......ollwwllllrrrcr............", // 11
        ".....olllwwllrrrrccrk...........", // 12
        ".....lllrllrrrrrrrkkr...........", // 13
        ".....llrllrwwrrrrrkkk...........", // 14
        ".....lrrllrwwrrrcrkkk...........", // 15
        "......rrkrrrrrrrcckk....ooll....", // 16
        ".......kkkkkkkkkkkk...oolwwlr...", // 17
        "........gdgdgdgdgd...olllwwrrk..", // 18
        "...........ittt......llrrrrrrk..", // 19
        "...........isst.....llrwwrrckk..", // 20
        "..........iisstt.....rkkkcckk...", // 21
        "...........isst.......gdgdgd....", // 22
        "....oll....isst.........itt.....", // 23
        "...olwwr...isst.........ist.....", // 24
        "..ollwwrk..isst........isst.....", // 25
        "..lrrrrkk..isst........isst.....", // 26
        "...kkkkk...isstt.......isst.....", // 27
        "....gdg...iisstt.......isstt....", // 28
        "....ist...iisstt......iisstt....", // 29
        "...mistm..missttmm...mmissttm...", // 30
        "...nissn..nnssssnn...nnssssnn...", // 31
    ];

    let cap_dark = Texel::matte([168, 60, 52], 0.60, 0.81, 0.78);
    let cap_mid = Texel::matte([206, 78, 62], 0.74, 0.76, 0.90);
    let cap_lit = Texel::matte([228, 108, 78], 0.84, 0.72, 0.97);
    let cap_crest = Texel::matte([240, 140, 102], 0.90, 0.70, 1.00);

    let spot_bright = Texel::matte([246, 240, 226], 0.90, 0.76, 1.00);
    let spot_shade = Texel::matte([222, 212, 192], 0.80, 0.80, 0.92);

    let gills_hi = Texel::matte([194, 174, 150], 0.54, 0.86, 0.78);
    let gills_lo = Texel::matte([168, 148, 126], 0.48, 0.88, 0.70);
    let stem_shade = Texel::matte([206, 187, 162], 0.64, 0.83, 0.84);
    let stem_mid = Texel::matte([228, 214, 190], 0.74, 0.79, 0.93);
    let stem_lit = Texel::matte([242, 232, 212], 0.82, 0.76, 0.99);

    let moss_lit = Texel::matte([102, 158, 72], 0.52, 0.86, 0.86);
    let moss_dark = Texel::matte([76, 130, 60], 0.44, 0.88, 0.78);

    let mut c = Canvas32::transparent();
    c.paint_sprite_grid(&GRID, |ch| match ch {
        b'.' => None,
        b'k' => Some(cap_dark),
        b'r' => Some(cap_mid),
        b'l' => Some(cap_lit),
        b'o' => Some(cap_crest),
        b'w' => Some(spot_bright),
        b'c' => Some(spot_shade),
        b'g' => Some(gills_hi),
        b'd' => Some(gills_lo),
        b't' => Some(stem_shade),
        b's' => Some(stem_mid),
        b'i' => Some(stem_lit),
        b'm' => Some(moss_lit),
        b'n' => Some(moss_dark),
        _ => None,
    });
    c.bleed_cutout_rgb(2);
    c
}

// ============================================================================
// Unit Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    const OPAQUE_FLORA_TILES: [u8; 5] = [
        tiles::LEAF_EMERALD,
        tiles::LEAF_AUTUMN,
        tiles::LEAF_LIME,
        tiles::PINE_NEEDLES,
        tiles::BIRCH_BARK,
    ];

    const CUTOUT_FLORA_TILES: [u8; 4] = [
        tiles::FLORA_GRASS_TUFT,
        tiles::FLORA_FERN,
        tiles::FLORA_BLUEBELL,
        tiles::FLORA_MUSHROOM,
    ];

    #[test]
    fn renders_exact_owned_tile_set_with_1024_texels() {
        for tile in 0..(tiles::TILE_COUNT as u8) {
            let owned = OPAQUE_FLORA_TILES.contains(&tile) || CUTOUT_FLORA_TILES.contains(&tile);
            let res = render_tile(tile);
            if owned {
                let data = res.unwrap_or_else(|| panic!("Expected tile {tile} to be rendered"));
                assert_eq!(data.len(), TILE_SIZE * TILE_SIZE);
                for &(rgba, h, r, m, ao, em) in &data {
                    assert!(h.is_finite() && (0.0..=1.0).contains(&h));
                    assert!(r.is_finite() && (0.50..=1.0).contains(&r));
                    assert_eq!(m, 0.0);
                    assert!(ao.is_finite() && (0.40..=1.0).contains(&ao));
                    assert_eq!(em, 0.0);
                    assert!(rgba[3] == 0 || rgba[3] == 255);
                }
            } else {
                assert!(res.is_none(), "Unexpected tile {tile} handled by pixel_flora");
            }
        }
    }

    #[test]
    fn opaque_tiles_are_fully_opaque_airy_and_matte() {
        for tile in OPAQUE_FLORA_TILES {
            let data = render_tile(tile).unwrap();
            let mut luma_sum = 0.0f32;
            for &(rgba, _, r, _, _, _) in &data {
                assert_eq!(rgba[3], 255, "Opaque tile {tile} had non-255 alpha");
                assert!(
                    (0.74..=0.95).contains(&r),
                    "Tile {tile} roughness out of matte range: {r}"
                );
                if tile == tiles::BIRCH_BARK {
                    // Airy warm ivory-cream (#DEDAD0..#EFECE2) — never blinding #FFFFFF
                    assert!(rgba[0] <= 242 && rgba[1] <= 240 && rgba[2] <= 232);
                }
                luma_sum +=
                    0.2126 * rgba[0] as f32 + 0.7152 * rgba[1] as f32 + 0.0722 * rgba[2] as f32;
            }
            let avg_luma = luma_sum / (TILE_SIZE * TILE_SIZE) as f32;
            assert!(
                avg_luma >= 105.0,
                "Opaque tile {tile} avg sRGB luma {avg_luma:.1} is too dark/gloomy!"
            );
        }
    }

    #[test]
    fn cutout_sprites_have_strict_binary_alpha_and_grounded_base() {
        for tile in CUTOUT_FLORA_TILES {
            let data = render_tile(tile).unwrap();
            let solid_count = data.iter().filter(|t| t.0[3] == 255).count();
            let transparent_count = data.iter().filter(|t| t.0[3] == 0).count();
            assert_eq!(solid_count + transparent_count, TILE_SIZE * TILE_SIZE);
            assert!(
                solid_count > 120 && solid_count < 760,
                "Cutout tile {tile} solid pixel count {solid_count} looks unbalanced"
            );
            let bottom_solid = (0..TILE_SIZE)
                .filter(|&x| data[(TILE_SIZE - 1) * TILE_SIZE + x].0[3] == 255)
                .count();
            assert!(
                bottom_solid >= 4,
                "Cutout tile {tile} is not grounded on y=31"
            );
            let top_solid = (0..TILE_SIZE).filter(|&x| data[x].0[3] == 255).count();
            assert_eq!(top_solid, 0, "Cutout tile {tile} clips top border y=0");
        }
    }
}
