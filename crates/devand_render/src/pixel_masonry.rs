use devand_voxel::block::tiles;

pub const TILE_SIZE: usize = 32;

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
    #[inline]
    const fn opaque(
        rgb: [u8; 3],
        height: f32,
        roughness: f32,
        metallic: f32,
        ao: f32,
        emissive: f32,
    ) -> Self {
        Self {
            rgba: [rgb[0], rgb[1], rgb[2], 255],
            height,
            roughness,
            metallic,
            ao,
            emissive,
        }
    }

    #[inline]
    fn into_tuple(self) -> ([u8; 4], f32, f32, f32, f32, f32) {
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

struct Canvas {
    pixels: [Texel; TILE_SIZE * TILE_SIZE],
}

impl Canvas {
    fn new() -> Self {
        Self {
            pixels: [Texel::opaque([0, 0, 0], 0.5, 0.85, 0.0, 1.0, 0.0); TILE_SIZE * TILE_SIZE],
        }
    }

    #[inline]
    fn get(&self, x: usize, y: usize) -> Texel {
        self.pixels[y * TILE_SIZE + x]
    }

    #[inline]
    fn set(&mut self, x: usize, y: usize, texel: Texel) {
        self.pixels[y * TILE_SIZE + x] = texel;
    }

    fn into_vec(self) -> Vec<([u8; 4], f32, f32, f32, f32, f32)> {
        self.pixels.into_iter().map(Texel::into_tuple).collect()
    }
}

#[inline]
fn lerp_rgb(a: [u8; 3], b: [u8; 3], t: f32) -> [u8; 3] {
    let t = t.clamp(0.0, 1.0);
    [
        (a[0] as f32 + (b[0] as f32 - a[0] as f32) * t)
            .round()
            .clamp(0.0, 255.0) as u8,
        (a[1] as f32 + (b[1] as f32 - a[1] as f32) * t)
            .round()
            .clamp(0.0, 255.0) as u8,
        (a[2] as f32 + (b[2] as f32 - a[2] as f32) * t)
            .round()
            .clamp(0.0, 255.0) as u8,
    ]
}

#[inline]
fn shift_rgb(rgb: [u8; 3], dr: i16, dg: i16, db: i16) -> [u8; 3] {
    [
        (rgb[0] as i16 + dr).clamp(0, 255) as u8,
        (rgb[1] as i16 + dg).clamp(0, 255) as u8,
        (rgb[2] as i16 + db).clamp(0, 255) as u8,
    ]
}

/// Seamless periodic 2x2-clustered limestone/wood micro-variation (`-2..=+2` RGB)
/// so broad stone and bark faces breathe with natural mineral/fiber nuance and zero static.
#[inline]
fn periodic_micro_grain(x: usize, y: usize, seed: u32) -> i16 {
    let cx = (x / 2) % (TILE_SIZE / 2);
    let cy = (y / 2) % (TILE_SIZE / 2);
    let mut h = (cx as u32)
        .wrapping_mul(374_761_393)
        .wrapping_add((cy as u32).wrapping_mul(668_265_263))
        .wrapping_add(seed.wrapping_mul(1_442_695_041));
    h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
    h ^= h >> 16;
    ((h % 5) as i16) - 2
}

/// Returns 32*32 = 1024 row-major texels: (rgba_srgb, height, roughness, metallic, ao, emissive)
pub fn render_tile(tile: u8) -> Option<Vec<([u8; 4], f32, f32, f32, f32, f32)>> {
    match tile {
        tiles::STONE => Some(render_stone_canvas().into_vec()),
        tiles::MOSSY_STONE => Some(render_mossy_stone_canvas().into_vec()),
        tiles::WOOD_SIDE => Some(render_wood_side_canvas().into_vec()),
        tiles::WOOD_TOP => Some(render_wood_top_canvas().into_vec()),
        tiles::BRANCH_BARK => Some(render_branch_bark_canvas().into_vec()),
        tiles::AMBER_LANTERN => Some(render_amber_lantern_canvas().into_vec()),
        _ => None,
    }
}

// ============================================================================
// 1. STONE & 2. MOSSY_STONE — Calm, Noble Weathered Limestone & Pale Slate
// ============================================================================
// Four generous architectural ashlar courses (mortar rows at y = 7, 15, 23, 31
// align cleanly with 0.25m sub-voxels and 0.5m stone slabs). Each course has
// 2 wide noble hand-dressed limestone blocks (13..17px wide) staggered by 4..8px
// across all 4 courses (including seamless periodic wrap at x=31->0 and y=31->0).
// Soft mid-grey 1px mortar (#727876 — never dark trenches!), subtle calcite flecks,
// natural clustered limestone micro-grain, and gentle height relief (0.38..0.68).
//
// Vertical mortar joints per course:
//   Course 0 (y=0..6):   x = 14, 31  (blocks 0..13 [14px], 15..30 [16px])
//   Course 1 (y=8..14):  x =  6, 20  (block 1A wraps 21..31+0..5 [17px], 7..19 [13px])
//   Course 2 (y=16..22): x = 12, 25  (block 2A wraps 26..31+0..11 [18px], 13..24 [12px])
//   Course 3 (y=24..30): x =  4, 17  (block 3A wraps 18..31+0..3 [18px], 5..16 [12px])
//
// Legend:
//   M = soft mid-grey mortar corner pocket   (#6F7674, h=0.38, r=0.92)
//   m = soft mid-grey 1px mortar joint       (#757B79, h=0.41, r=0.90)
//   d = weathered pale mortar dust           (#828885, h=0.44, r=0.88)
//   H = gentle sunlit top limestone edge     (#C5C9C1, h=0.68, r=0.78)
//   h = soft top-left corner / calcite glint (#BDC1B9, h=0.65, r=0.79)
//   L = sunlit pale limestone cluster        (h=0.63, r=0.80)
//   B = calm core limestone face             (h=0.60, r=0.82)
//   S = soft weathered limestone grain       (h=0.57, r=0.85)
//   C = gentle lower/right stone shoulder    (h=0.54, r=0.87)
//   c = softly rounded corner facet          (h=0.50, r=0.89)
//   p = subtle limestone pore / tool dimple  (h=0.51, r=0.88)
//   k = delicate pale weathered vein         (h=0.48, r=0.89)
const STONE_ART: [&str; TILE_SIZE] = [
    //01234567890123456789012345678901
    "hHHHHHHHHHHLHhmhHHHHHHHHHLHHHHLm", // 00 (C0 gentle sunlit top highlight)
    "HLLLBLLBBLBBBCmHLLBBLBLLBBLLBBCm", // 01
    "HLLBBhLLBBBBSCmHLLBBLLBBBhBLLBCm", // 02 (subtle hand-dressed calcite highlights)
    "HLBBhkBBBSSBSCmHLBBBBpBBSSBBBBcm", // 03 (delicate vein on 0A, soft pore on 0B)
    "HBBBBkBBSSSSSCmHBBBSSBBBSSBSSBCm", // 04
    "HBBSSSSSSSSSSCmHBBSSSSBBSSSSSSCm", // 05
    "hBCCCCCCCCCCCcMhBCCCCCCCCCCCCCcM", // 06 (gentle soft lower shoulder, no dark trench!)
    "mmmmmmMmmmmmmmMmmmmmmMmmmmmmmdmM", // 07 (soft mid-grey 1px mortar row 0)
    "HHHHLhmhHHHHHHHHHHLhmhHHHHHHHHHH", // 08 (C1; 1A wraps 21..31+0..5)
    "BBLBBCmHLLLBBLBLLBBCmHLLBBLBLLBL", // 09
    "LBBBBcmHLLBBhLLBBBBcmHLLBBBBLLBB", // 10
    "BBBSSCmHLBBpBBBSSBBCmHLBBBhkBBBS", // 11 (soft pore on 1B, gentle vein on 1A)
    "BSSSSCmHBBBBSSBBSSSCmHBBBBBkBBSS", // 12
    "SSSSSCmHBBSSSSSSSSSCmHBBSSSSSSSS", // 13
    "CCCCCcMhBCCCCCCCCCCcMhBCCCCCCCCC", // 14
    "mmmmmmMmmmmMmmmmmmmmMmmmmmdmmmmM", // 15 (soft mid-grey 1px mortar row 1)
    "HHHHHHHHHLHhmhHHHHHHHHHLhmhHHHHH", // 16 (C2; 2A wraps 26..31+0..11)
    "BBLBLLBBLLBCmHLLLBBLBBBBCmHLLBBL", // 17
    "BBLLBhBBBBSCmHLLBBhkBBBBCmHLLBBB", // 18 (delicate vein on 2B)
    "BBpBBBSSBBSCmHLBBBBkBBSSCmHLBBBS", // 19 (soft pore on 2A)
    "BBBSSBBSSSSCmHBBBBSSBBSSCmHBBBSS", // 20
    "BSSSSSSSSSSCmHBBSSSSSSSSCmHBBSSS", // 21
    "CCCCCCCCCCCcMhBCCCCCCCCCcMhBCCCC", // 22
    "mmmmMmmmmmmmMmmmmMmmmmmmmMmdmmmm", // 23 (soft mid-grey 1px mortar row 2)
    "HHLhmhHHHHHHHHHLhmhHHHHHHHHHHLHH", // 24 (C3; 3A wraps 18..31+0..3)
    "LBBCmHLLLBBLBBBBCmHLLBBLBLLBBLLB", // 25
    "BBSCmHLLBBBBLLBBCmHLLBBhLLBBBBBL", // 26
    "BBSCmHLBBBhkBBSSCmHLBBBBpBBBSSBB", // 27 (delicate vein on 3B, soft pore on 3A)
    "SSSCmHBBBBBkBBSSCmHBBBSSBBBSSBSS", // 28
    "SSSCmHBBSSSSSSSSCmHBBSSSSSSSSSSS", // 29
    "CCCcMhBCCCCCCCCCcMhBCCCCCCCCCCCC", // 30
    "mmmmMmmmmmmmmmMmdMmmmmmmmmmmmmmM", // 31 (soft mid-grey 1px mortar row 3)
];

#[derive(Clone, Copy)]
enum StoneTone {
    WarmLimestone,
    PaleSlate,
    WarmTravertine,
    WeatheredAshlar,
}

impl StoneTone {
    /// Returns calm, noble medium-light limestone/slate ramp:
    /// [H_top, h_soft, L_lit, B_body, S_grain, C_shoulder]
    /// All body values stay harmoniously within #929896..#C8CBC1.
    fn ramp(self) -> [[u8; 3]; 6] {
        match self {
            Self::WarmLimestone => [
                [199, 202, 194], // #C7CAC2
                [192, 196, 188], // #C0C4BC
                [185, 190, 182], // #B9BEB6
                [175, 180, 173], // #AFB4AD
                [164, 170, 164], // #A4AAA4
                [152, 157, 153], // #989D99
            ],
            Self::PaleSlate => [
                [192, 198, 196], // #C0C6C4
                [185, 192, 190], // #B9C0BE
                [178, 185, 183], // #B2B9B7
                [168, 175, 174], // #A8AFAE
                [157, 164, 164], // #9DA4A4
                [147, 154, 153], // #939A99
            ],
            Self::WarmTravertine => [
                [202, 204, 194], // #CACCC2
                [195, 197, 187], // #C3C5BB
                [188, 191, 181], // #BCBFB5
                [178, 182, 173], // #B2B6AD
                [167, 171, 163], // #A7ABA3
                [155, 159, 153], // #9B9F99
            ],
            Self::WeatheredAshlar => [
                [190, 195, 191], // #BEC3BF
                [183, 188, 185], // #B7BCB9
                [176, 181, 178], // #B0B5B2
                [166, 172, 169], // #A6ACA9
                [156, 162, 159], // #9CA29F
                [146, 152, 150], // #929896
            ],
        }
    }
}

/// Assigns each of the 8 generous dressed blocks a distinct, calm pale stone tone
/// so adjacent courses subtly breathe warm limestone vs cool pale slate with zero checkerboard.
fn stone_block_palette(x: usize, y: usize) -> (StoneTone, [i16; 3]) {
    let course = y / 8;
    match course {
        0 => {
            if x < 14 {
                (StoneTone::WarmLimestone, [0, 0, 0])
            } else {
                (StoneTone::PaleSlate, [-1, 0, 1])
            }
        }
        1 => {
            if (7..20).contains(&x) {
                (StoneTone::WarmTravertine, [1, 0, -1])
            } else {
                // Block 1A wraps x = 21..31 + 0..5
                (StoneTone::WeatheredAshlar, [0, 0, 1])
            }
        }
        2 => {
            if (13..25).contains(&x) {
                (StoneTone::PaleSlate, [0, 1, 1])
            } else {
                // Block 2A wraps x = 26..31 + 0..11
                (StoneTone::WarmLimestone, [1, 1, 0])
            }
        }
        _ => {
            if (5..17).contains(&x) {
                (StoneTone::WeatheredAshlar, [-1, 0, 0])
            } else {
                // Block 3A wraps x = 18..31 + 0..3
                (StoneTone::WarmTravertine, [0, 1, -1])
            }
        }
    }
}

fn render_stone_canvas() -> Canvas {
    let mut canvas = Canvas::new();

    for (y, row) in STONE_ART.iter().enumerate() {
        for (x, ch) in row.bytes().enumerate() {
            let (tone, shift) = stone_block_palette(x, y);
            let ramp = tone.ramp();
            let grain = periodic_micro_grain(x, y, 107);
            let adj_face = |rgb: [u8; 3]| {
                shift_rgb(
                    rgb,
                    shift[0] + grain,
                    shift[1] + grain,
                    shift[2] + (grain / 2),
                )
            };
            let adj_edge = |rgb: [u8; 3]| shift_rgb(rgb, shift[0], shift[1], shift[2]);

            let texel = match ch {
                // Soft mid-grey 1px mortar (#6F7674..#828885 — never pitch black!)
                b'M' => Texel::opaque([111, 118, 116], 0.38, 0.92, 0.0, 0.79, 0.0),
                b'm' => Texel::opaque([117, 123, 121], 0.41, 0.90, 0.0, 0.83, 0.0),
                b'd' => Texel::opaque([130, 136, 133], 0.44, 0.88, 0.0, 0.87, 0.0),

                // Gentle sunlit top limestone highlights (#BDC1B9..#CACCC2)
                b'H' => Texel::opaque(adj_edge(ramp[0]), 0.68, 0.78, 0.0, 1.00, 0.0),
                b'h' => Texel::opaque(adj_edge(ramp[1]), 0.65, 0.79, 0.0, 0.98, 0.0),

                // Calm, cohesive dressed limestone face with organic mineral micro-grain
                b'L' => Texel::opaque(adj_face(ramp[2]), 0.63, 0.80, 0.0, 0.96, 0.0),
                b'B' => Texel::opaque(adj_face(ramp[3]), 0.60, 0.82, 0.0, 0.94, 0.0),
                b'S' => Texel::opaque(adj_face(ramp[4]), 0.57, 0.85, 0.0, 0.91, 0.0),

                // Soft lower/right shoulder & corner softening (still bright & airy!)
                b'C' => Texel::opaque(adj_edge(ramp[5]), 0.54, 0.87, 0.0, 0.88, 0.0),
                b'c' => {
                    Texel::opaque(shift_rgb(adj_edge(ramp[5]), -7, -7, -6), 0.50, 0.89, 0.0, 0.84, 0.0)
                }

                // Subtle low-contrast limestone pores & hairline veins
                b'p' => {
                    Texel::opaque(shift_rgb(adj_edge(ramp[5]), -5, -5, -4), 0.51, 0.88, 0.0, 0.86, 0.0)
                }
                b'k' => Texel::opaque(
                    shift_rgb(adj_edge(ramp[5]), -11, -11, -9),
                    0.48,
                    0.89,
                    0.0,
                    0.83,
                    0.0,
                ),

                _ => Texel::opaque(adj_face(ramp[3]), 0.60, 0.82, 0.0, 0.94, 0.0),
            };
            canvas.set(x, y, texel);
        }
    }

    canvas
}

// Fresh, luminous sunlit sage-emerald moss patches (#5C9247..#8BBC60) tucked
// organically along the calm limestone mortar courses — airy, painterly, and
// strictly seamless at x=31->0 and y=31->0, with ZERO harsh dark outlines!
//
// Legend:
//   . = preserve calm light limestone
//   s = gentle soft moss-blended stone edge (no dark halo!)
//   1 = fresh woodland moss shadow           #5C9247 [ 92, 146, 71] r=0.94
//   2 = bright airy sage-emerald moss        #6DA44F [109, 164, 79] r=0.91
//   3 = luminous sunlit moss swell           #7CB058 [124, 176, 88] r=0.88
//   4 = warm sunlit sage moss cushion tips   #8BBC60 [139, 188, 96] r=0.85
const MOSS_OVERLAY: [&str; TILE_SIZE] = [
    //01234567890123456789012345678901
    "2321........12321........12321.1", // 00 (wraps cleanly from y=31 moss cushions!)
    "12s..........12s..........121s..", // 01
    "..............1............s....", // 02 (soft creeping tendril at x=14)
    ".............12.................", // 03
    "..............1.................", // 04
    "................................", // 05
    "....1232.............1232....121", // 06 (airy sage pillows swelling along y=7 ledge)
    "11.123432111..11...11234321.1232", // 07 (mortar row 0 moss cushions)
    "s..123321s....12....12321s..1221", // 08 (spilling softly over C1 top highlight)
    "....s12s......s......s1s.....s1s", // 09
    ".....1...............1..........", // 10
    ".....12..............12.........", // 11 (creeping along C1 vertical joints x=6, x=20)
    ".....1...............1..........", // 12
    "............121.................", // 13
    ".........1234321..........121...", // 14 (sunlit sage cushion on y=15 shelf)
    "121.11..123443211121..11.1233211", // 15 (mortar row 1)
    "2321s...1233321s..12.....1221s12", // 16 (wraps seamlessly across x=31->0!)
    "s1s......s121s.....s......s1...s", // 17
    "...........12...................", // 18
    "...........1............1.......", // 19 (delicate vertical crevice creep x=12, x=25)
    "........................12......", // 20
    "........................1.......", // 21
    "........123321........12321.....", // 22 (moss cushions perched on y=23 ledge)
    "1121...12344321111...12343211121", // 23 (mortar row 2)
    ".12s....123321s......123321s..s.", // 24 (spilling over C3 top highlight)
    "...1.....s11s.........s121s.....", // 25
    "...12..................1........", // 26 (creeping along C3 joint x=4)
    "...1............................", // 27
    "........................12......", // 28
    "............121........1232.....", // 29
    "121........12332......123432...1", // 30 (building cushions along y=31 shelf)
    "233211...112343211..112344321122", // 31 (mortar row 3 -> wraps cleanly to y=0!)
];

fn render_mossy_stone_canvas() -> Canvas {
    let mut canvas = render_stone_canvas();

    for (y, row) in MOSS_OVERLAY.iter().enumerate() {
        for (x, ch) in row.bytes().enumerate() {
            let mg = periodic_micro_grain(x, y, 211);
            match ch {
                b'.' => {}
                b's' => {
                    // Soft sage-tinted transition on limestone beside moss (zero dark outlines!)
                    let mut base = canvas.get(x, y);
                    let blended = lerp_rgb(
                        [base.rgba[0], base.rgba[1], base.rgba[2]],
                        [124, 156, 102],
                        0.26,
                    );
                    base.rgba = [blended[0], blended[1], blended[2], 255];
                    base.ao = base.ao.min(0.88);
                    base.roughness = (base.roughness + 0.03).clamp(0.82, 0.94);
                    canvas.set(x, y, base);
                }
                b'1' => {
                    let is_mortar_row = y % 8 == 7;
                    canvas.set(
                        x,
                        y,
                        Texel::opaque(
                            shift_rgb([92, 146, 71], mg, mg, mg / 2),
                            if is_mortar_row { 0.52 } else { 0.58 },
                            0.94,
                            0.0,
                            0.84,
                            0.0,
                        ),
                    );
                }
                b'2' => {
                    let is_mortar_row = y % 8 == 7;
                    canvas.set(
                        x,
                        y,
                        Texel::opaque(
                            shift_rgb([109, 164, 79], mg, mg, mg / 2),
                            if is_mortar_row { 0.58 } else { 0.63 },
                            0.91,
                            0.0,
                            0.90,
                            0.0,
                        ),
                    );
                }
                b'3' => {
                    canvas.set(
                        x,
                        y,
                        Texel::opaque(
                            shift_rgb([124, 176, 88], mg, mg, mg / 2),
                            0.67,
                            0.88,
                            0.0,
                            0.95,
                            0.0,
                        ),
                    );
                }
                b'4' => {
                    canvas.set(
                        x,
                        y,
                        Texel::opaque([139, 188, 96], 0.72, 0.85, 0.0, 1.00, 0.0),
                    );
                }
                _ => {}
            }
        }
    }

    canvas
}

// ============================================================================
// 3. WOOD_SIDE — Rich Layered Honey-Oak & Weathered Cedar Bark Plates
// ============================================================================
// Flowing interlocking vertical oak bark plates (#7D5B3E..#A8825C) with layered
// ridge bevels, subtle bark-scale cross-breaks, soft warm-umber furrows (#664931 —
// never pitch-black stripes!), an integrated knot whorl at x=8..11 y=12..16, and
// a subtle warm-sage lichen whisper. Strictly seamless at x=31->0 and y=31->0!
//
// Legend:
//   F = soft warm umber bark furrow            #664931 [102,  73,  49] h=0.40 r=0.94
//   f = gentle bark crease / scale seam        #735439 [115,  84,  57] h=0.46 r=0.91
//   D = shaded cedar bark slope                #805E40 [128,  94,  64] h=0.52 r=0.89
//   B = core warm honey-oak plate              #8E6A49 [142, 106,  73] h=0.58 r=0.86
//   R = sunlit warm cedar ridge                #9C7752 [156, 119,  82] h=0.64 r=0.84
//   H = soft weathered sunlit ridge accent     #A8825C [168, 130,  92] h=0.68 r=0.82
//   k = warm umber knot heart                  #6B4E34 [107,  78,  52] h=0.44 r=0.93
//   w = warm golden-oak knot rim               #9F7A56 [159, 122,  86] h=0.64 r=0.83
//   l = subtle muted olive-bark transition     #8A846A [138, 132, 106] h=0.62 r=0.90
//   L = soft weathered warm-sage lichen fleck  #98987C [152, 152, 124] h=0.65 r=0.88
const WOOD_SIDE_ART: [&str; TILE_SIZE] = [
    //01234567890123456789012345678901
    "fRBBDfFRBBDfFHRBBDDfFRBBDfFHRBBD", // 00 (seam anchors match y=31!)
    "fHRBDfFRBBDfFRBBRBDfFHRBDfFRBBDD", // 01
    "FRBBDFfRBBfDFRBBfDDfFRBBDfFRBBDf", // 02
    "fRBBDFfHRBDfFRBBDfFRRBBDDfFRBBDF", // 03
    "fHRBDFfRBBDFfRBBDFfHRBBDfFFRBBDF", // 04
    "fRBlLffRBBDFfRBBDFfRBBDfFFHRBBDF", // 05 (subtle warm-sage lichen whisper)
    "fRBLlDfHRBDfFRBBDfFRBBDfDFRBBDfF", // 06
    "fRBBBDfRBBDFfHRBDfFRBBfDFHRBBDfF", // 07
    "fRBBDfFRBBDfFRBBDfFHRBDfFRBBDfFR", // 08 (right grain flows smoothly across x=31->0!)
    "fRBBDfFRBBDfFRBBDfFRBBDFfRBBDFfR", // 09
    "fHRBDfFRwRBDfRBBDFfRBBDFfRBBDFfH", // 10 (flowing wood grain parting above knot)
    "fRBBDFfRwwRDfRBBDFfRBBDFfHRBDFfR", // 11
    "fRBBDFfwwkwDfRBBDfFRBBDFfRBBDFfR", // 12 (soft natural knot whorl x=7..11)
    "fHRBDfFwkfkwfRBBDfFHRBDfFRBBDfFR", // 13
    "fRBBDFfwkfkwfHRBDfFRBBDfFRBBfFFR", // 14
    "fRBBDFfRwkwwfRBBDFfRBBDFfRBBDFfR", // 15
    "fRBBfDFRRwwDfRBBDFfRBBDFfHRBDFfR", // 16 (grain closing softly below knot)
    "fRBBDfFFRBBDFfRBDfFRBBDfFRBBDfDF", // 17
    "fHRBDfDFHRBDFfRBDfFRBBDfFRBBDfFf", // 18
    "FRBBDDfFRBBDFfHRDfFHRBDfFRBBDDfF", // 19
    "fRBBBDfFRBBDFfRBDfFRBBDfFRBBBDfF", // 20
    "fHRBBDfFRBBfFFRBDfFRBBDfFHRBBDfF", // 21
    "fFRBBDfFHRBDfFRBDfFRBBDfFFRBBDfF", // 22
    "fFRBBDfFRBBDfFRBDfFRBBBDfFRBBDfF", // 23
    "fFHRBDfFRBBDfFRBDfFRBBDFfFRBBDfF", // 24
    "fFRBBDfFRBBDDfHRDfFRBBDFfFHRBDfF", // 25
    "fFRBBfDFRBBBDfRBDfFHRBDFfFRBBfFF", // 26
    "fFRBBDfFHRBBDfRBDfFRBBDfFFRBBDFf", // 27
    "fFRBBDFfRBBDfFRBDfFRBBDfDFHRBDFf", // 28
    "fFHRBDFfRBBDfFRBDfFRBBDDfFRBBDFf", // 29
    "fRBBDfFFRBBDfFHRBDfFRBBDfFRBBDDf", // 30
    "fRBBDfFRBBDfFHRBBDDfFRBBDfFHRBBD", // 31 (matches y=0 for seamless vertical wrap!)
];

fn render_wood_side_canvas() -> Canvas {
    let mut canvas = Canvas::new();

    for (y, row) in WOOD_SIDE_ART.iter().enumerate() {
        for (x, ch) in row.bytes().enumerate() {
            // Subtle vertical fiber streak variation (grouped 2px vertically, strictly periodic)
            let fiber = periodic_micro_grain(x * 2, y, 313);
            let texel = match ch {
                b'F' => Texel::opaque([102, 73, 49], 0.40, 0.94, 0.0, 0.78, 0.0),
                b'f' => Texel::opaque([115, 84, 57], 0.46, 0.91, 0.0, 0.84, 0.0),
                b'D' => Texel::opaque(
                    shift_rgb([128, 94, 64], fiber, fiber, fiber / 2),
                    0.52,
                    0.89,
                    0.0,
                    0.89,
                    0.0,
                ),
                b'B' => Texel::opaque(
                    shift_rgb([142, 106, 73], fiber, fiber, fiber / 2),
                    0.58,
                    0.86,
                    0.0,
                    0.94,
                    0.0,
                ),
                b'R' => Texel::opaque(
                    shift_rgb([156, 119, 82], fiber, fiber, fiber / 2),
                    0.64,
                    0.84,
                    0.0,
                    0.98,
                    0.0,
                ),
                b'H' => Texel::opaque([168, 130, 92], 0.68, 0.82, 0.0, 1.00, 0.0),
                b'k' => Texel::opaque([107, 78, 52], 0.44, 0.93, 0.0, 0.80, 0.0),
                b'w' => Texel::opaque([159, 122, 86], 0.64, 0.83, 0.0, 0.97, 0.0),
                b'l' => Texel::opaque([138, 132, 106], 0.62, 0.90, 0.0, 0.94, 0.0),
                b'L' => Texel::opaque([152, 152, 124], 0.65, 0.88, 0.0, 0.98, 0.0),
                _ => Texel::opaque([142, 106, 73], 0.58, 0.86, 0.0, 0.94, 0.0),
            };
            canvas.set(x, y, texel);
        }
    }

    canvas
}

// ============================================================================
// 4. WOOD_TOP — Clean, Bright Warm Sawn Timber End-Grain with Medullary Rays
// ============================================================================
// Bright warm honey-cedar heartwood growth rings (#B28F66..#D6B990) and pale
// sunlit sapwood nestled inside a soft warm oak bark collar matching WOOD_SIDE,
// with 3 delicate non-collinear drying checks and faint oak medullary ray wisps.
// Dry matte roughness: 0.78..0.90.
//
// Legend:
//   K = outer warm umber bark crevice    #664931 [102,  73,  49] h=0.44 r=0.90
//   k = outer honey-oak bark collar      #7F5D3F [127,  93,  63] h=0.60 r=0.88
//   b = outer sunlit bark ridge          #987350 [152, 115,  80] h=0.68 r=0.86
//   c = soft warm cambium ring           #8E6B4A [142, 107,  74] h=0.52 r=0.86
//   P = bright sunlit sapwood collar     #D6B990 [214, 185, 144] h=0.64 r=0.78
//   p = warm pale sapwood ring           #CFB086 [207, 176, 134] h=0.62 r=0.79
//   s = soft shaded sapwood              #C5A47A [197, 164, 122] h=0.60 r=0.80
//   E = bright honey heartwood           #C9A97F [201, 169, 127] h=0.60 r=0.80
//   e = warm heartwood earlywood         #BF9E74 [191, 158, 116] h=0.58 r=0.81
//   d = inner warm earlywood             #B5936A [181, 147, 106] h=0.56 r=0.82
//   R = soft latewood growth ring        #AA875E [170, 135,  94] h=0.51 r=0.84
//   r = inner latewood growth ring       #A07D55 [160, 125,  85] h=0.49 r=0.85
//   O = warm central heartwood pith      #94714B [148, 113,  75] h=0.47 r=0.86
//   X = delicate radial drying check     #82603E [130,  96,  62] h=0.40 r=0.89
//   x = warm check highlight lip         #D1B289 [209, 178, 137] h=0.63 r=0.79
const WOOD_TOP_ART: [&str; TILE_SIZE] = [
    //01234567890123456789012345678901
    "KkKkbKkkbKkKkbkkKkbKkkbKkKkbkkKK", // 00 (soft warm oak bark collar)
    "kKbkkkkkKkbkkkkkbkkkkkKkbkkkkkKk", // 01
    "KbkkkccccccPPPPPpppppcccccckkkKk", // 02 (cambium -> bright sapwood ring)
    "kkccPPPPPPPPpppppPPPPPppppcckkKk", // 03
    "kccPPPPRRRRRRRRRRRRRRRRppppcckkk", // 04
    "kcPPPRREEEEEEEEEEEEEEEEERRppcckK", // 05
    "kcPPRREEERRRReeeeeeRRRREEERppckk", // 06
    "bcPPREERReeeeRRRRRReeeeRREERpckk", // 07
    "kcPRREEReeeRRdddddRReeeRREERsckb", // 08
    "kcPRREReeeRddrrrrddReeeRREERsckk", // 09
    "kcPREReeRddrrddddrrddReXxeERsckk", // 10 (delicate radial check #1 upper-right)
    "KcPREeeRdrrddrrrddrrdeXxeEERsckK", // 11
    "kcPREeRdrddrrddddrrddXxeERERsckk", // 12
    "bcPREeRdrdrddOOOOdrdXxeEReERsckk", // 13
    "kcPREeRdrdrdOOOOOdrXxdEReeERsckb", // 14
    "kcPREeRdrdrdOOOOOdrddRReeeERsckk", // 15 (warm central heartwood pith)
    "kcPREeRdrdXxdOOOOdrrddReeeERsckk", // 16 (delicate radial check #2 left-down)
    "kcPREeRdXxxddrrddrrddXdeeeERsckk", // 17 (delicate radial check #3 down-right)
    "bcPREeXxxRddrrrrdddrdXdeeeERsckK", // 18
    "kcPRXxxeeRddddddddrrrXdeeeERsckk", // 19
    "kcPXxEReeeRRddddddRddrXdeEERsckk", // 20
    "KcPRREEReeeRRRRRRRReeRddXERssckb", // 21
    "kcPPRREEReeeeRRRRReeeeRREERssckk", // 22
    "kcPPPRREEERRREEEEEERRRREEERssckk", // 23
    "bcPPPRREEEEEEEEEEEEEEEERRRsssckK", // 24
    "kcPPPPRRRREEEEEEEEEEEERRRssssckk", // 25
    "kccppppPRRRRRRRRRRRRRRRssssscckk", // 26
    "kkccppppppppssssssssssssssscckkk", // 27
    "KkkkcccppppppsssssssssssccckkkkK", // 28
    "kKbkkkkcccccccccccccccccckkkkkKk", // 29
    "KkKkbkkkkKkbkkkkkKkbkkkkkKkbkkbK", // 30
    "KKkbkkKkbKkkbKkKkbkkKkbKkkbKkKkb", // 31 (matches y=0 bark rhythm)
];

fn render_wood_top_canvas() -> Canvas {
    let mut canvas = Canvas::new();

    for (y, row) in WOOD_TOP_ART.iter().enumerate() {
        for (x, ch) in row.bytes().enumerate() {
            // Delicate faint radial oak medullary ray wisp on heartwood rings
            let dx = x as f32 - 15.5;
            let dy = y as f32 - 15.5;
            let dist = (dx * dx + dy * dy).sqrt();
            let ray = if (4.0..=11.5).contains(&dist) {
                let ang = dy.atan2(dx);
                let ray_wave = (ang * 7.0 + 0.4).sin().abs();
                if ray_wave > 0.96 { 4i16 } else { 0i16 }
            } else {
                0
            };

            let texel = match ch {
                b'K' => Texel::opaque([102, 73, 49], 0.44, 0.90, 0.0, 0.80, 0.0),
                b'k' => Texel::opaque([127, 93, 63], 0.60, 0.88, 0.0, 0.90, 0.0),
                b'b' => Texel::opaque([152, 115, 80], 0.68, 0.86, 0.0, 0.96, 0.0),
                b'c' => Texel::opaque([142, 107, 74], 0.52, 0.86, 0.0, 0.88, 0.0),
                b'P' => Texel::opaque([214, 185, 144], 0.64, 0.78, 0.0, 1.00, 0.0),
                b'p' => Texel::opaque([207, 176, 134], 0.62, 0.79, 0.0, 0.98, 0.0),
                b's' => Texel::opaque([197, 164, 122], 0.60, 0.80, 0.0, 0.95, 0.0),
                b'E' => {
                    Texel::opaque(shift_rgb([201, 169, 127], ray, ray, ray / 2), 0.60, 0.80, 0.0, 0.97, 0.0)
                }
                b'e' => {
                    Texel::opaque(shift_rgb([191, 158, 116], ray, ray, ray / 2), 0.58, 0.81, 0.0, 0.95, 0.0)
                }
                b'd' => {
                    Texel::opaque(shift_rgb([181, 147, 106], ray, ray, ray / 2), 0.56, 0.82, 0.0, 0.93, 0.0)
                }
                b'R' => Texel::opaque([170, 135, 94], 0.51, 0.84, 0.0, 0.90, 0.0),
                b'r' => Texel::opaque([160, 125, 85], 0.49, 0.85, 0.0, 0.88, 0.0),
                b'O' => Texel::opaque([148, 113, 75], 0.47, 0.86, 0.0, 0.85, 0.0),
                b'X' => Texel::opaque([130, 96, 62], 0.40, 0.89, 0.0, 0.78, 0.0),
                b'x' => Texel::opaque([209, 178, 137], 0.63, 0.79, 0.0, 0.99, 0.0),
                _ => Texel::opaque([191, 158, 116], 0.58, 0.81, 0.0, 0.95, 0.0),
            };
            canvas.set(x, y, texel);
        }
    }

    canvas
}

// ============================================================================
// 5. BRANCH_BARK — Calm Weathered Honey-Oak Limb & Timber Crossbeam Grain
// ============================================================================
// Finer, soft, low-contrast flowing honey-oak & weathered cedar grain plates
// (#7F5D3F..#A8825C) with gentle warm-umber furrows (#684B32 — zero dark stripes!)
// matching both sculpted tree limbs and TIMBER_BEAM crossbeams.
// Strictly seamless wrap, gentle height relief (0.42..0.68), matte 0.80..0.92.
const BRANCH_BARK_ART: [&str; TILE_SIZE] = [
    //01234567890123456789012345678901
    "fRBBDfRBDFHBBDFRBBDfRBDFRBBDFRBD", // 00 (varied flowing grain anchors match y=31!)
    "fHBBDfRBDFRBBDfRBBDfHRDfRBBDFHBD", // 01
    "fRBBDfHBDFRBBDFfRBDfRBDfHRBDFRBD", // 02
    "FRBBfFRBDfRBBDFfHBDfRBDfRBBDFRBD", // 03
    "fRBDfFRBDfRBBDFfRBDFRBDfRBBfFRBD", // 04
    "fHRDfFRBDfHRBDFfRBDfHBDFRBDfFRBD", // 05
    "fRBDfFHRDfRBBDFfRBDfRBDfRBDfFHRD", // 06
    "fRBDfFRBDfRBBfFfRBDfRBDfHBDfFRBD", // 07
    "fRBDfFRBDfRBBDfFRBDfRBDfRBDfFRBD", // 08
    "fHBDfFRBDfRBBDfFRwRfRBDfRBDfFRBD", // 09 (gentle grain parting above branch knot)
    "fRBDfFHRDfRBBDfFRwwfRBDfRBDfFHBD", // 10
    "fRBDfFRBDfHRBDfFwwkwRBDfHBDfFRBD", // 11 (soft branch-scar knot x=16..20)
    "FRBDfFRBDfRBBDFfwkfkwBDfRBDfFRBD", // 12
    "fRBDfFRBDfRBBDFfwwkwRBDfRBDfFRBD", // 13
    "fHRDfFRBDfRBBDFfRwwfRBDfRBDfFRBD", // 14 (grain rejoining smoothly below knot)
    "fRBDfFRBDfRBBDfFRwRfRBDfHBDfFRBD", // 15
    "fRBDfFHRDfRBBfFfRBDfHBDFRBDfFHRD", // 16
    "fRBDfFRBDfRBBDfFRBDfRBDfRBDfFRBD", // 17
    "fRBDFfRBDfHRBDfFRBDfRBDfRBDfFRBD", // 18
    "fHBDFfRBDfRBBDFfRBDfRBDfRBDfFRBD", // 19
    "fRBDFfHBDfRBBDFfHBDfRBDfHBDfFRBD", // 20
    "FRBDFfRBDFRBBDFfRBDfHRDfRBDfFHBD", // 21
    "fRBDfFRBDFRBBDFfRBDFRBDfRBDfFRBD", // 22
    "fRBDfFRBDFHRBDFfRBDFRBDfRBBfFRBD", // 23
    "fHRDfFRBDFRBBDFfRBDFRBDfRBBDfRBD", // 24
    "fRBDfFHRDFRBBDFfRBDFHBDfRBBDfHBD", // 25
    "fRBDfFRBDFRBBfFfRBDFRBDfHRBDfRBD", // 26
    "fRBDfFRBDFRBBDfFRBDFRBDfRBBDfRBD", // 27
    "fRBBDfRBDfRBBDfFRBDFRBDfRBBDfRBD", // 28
    "fHBBDfRBDfHRBDfFRBDfRBDfRBBDfHBD", // 29
    "fRBBDfHBDFRBBDfFRBDfHRDfRBBDfRBD", // 30
    "fRBBDfRBDFHBBDFRBBDfRBDFRBBDFRBD", // 31 (matches y=0 for seamless vertical wrap!)
];

fn render_branch_bark_canvas() -> Canvas {
    let mut canvas = Canvas::new();

    for (y, row) in BRANCH_BARK_ART.iter().enumerate() {
        for (x, ch) in row.bytes().enumerate() {
            let fiber = periodic_micro_grain(x * 2, y, 419);
            let texel = match ch {
                b'F' => Texel::opaque([104, 75, 50], 0.42, 0.92, 0.0, 0.80, 0.0),
                b'f' => Texel::opaque([117, 86, 59], 0.48, 0.89, 0.0, 0.85, 0.0),
                b'D' => Texel::opaque(
                    shift_rgb([130, 96, 66], fiber, fiber, fiber / 2),
                    0.53,
                    0.87,
                    0.0,
                    0.90,
                    0.0,
                ),
                b'B' => Texel::opaque(
                    shift_rgb([144, 108, 75], fiber, fiber, fiber / 2),
                    0.58,
                    0.85,
                    0.0,
                    0.94,
                    0.0,
                ),
                b'R' => Texel::opaque(
                    shift_rgb([157, 120, 84], fiber, fiber, fiber / 2),
                    0.64,
                    0.82,
                    0.0,
                    0.98,
                    0.0,
                ),
                b'H' => Texel::opaque([168, 130, 92], 0.68, 0.80, 0.0, 1.00, 0.0),
                b'k' => Texel::opaque([118, 87, 59], 0.48, 0.90, 0.0, 0.85, 0.0),
                b'w' => Texel::opaque([160, 123, 87], 0.64, 0.82, 0.0, 0.97, 0.0),
                _ => Texel::opaque([144, 108, 75], 0.58, 0.85, 0.0, 0.94, 0.0),
            };
            canvas.set(x, y, texel);
        }
    }

    canvas
}

// ============================================================================
// 6. AMBER_LANTERN — Matte Dark-Charcoal Wrought Iron & Cream-Gold Amber Glass
// ============================================================================
// Refined matte dark-charcoal wrought-iron frame (#303538..#464C50, metallic 0.75,
// roughness 0.42, emissive 0.0) with understated antique bronze corner studs,
// delicate 2px iron mullion crossbars, and clean, warm luminous cream-gold amber
// glass panes (emissive strictly 0.25..0.85 focused cleanly in the center panes!).
const AMBER_LANTERN_ART: [&str; TILE_SIZE] = [
    //01234567890123456789012345678901
    "IIIIIIIIIIIIIIIIIIIIIIIIIIIIIIII", // 00 (outer charcoal iron rim)
    "IsisssisssisisssisisssisisssisiI", // 01 (refined hammered wrought iron)
    "IsVvwwwwwwwwwwdmndwwwwwwwwwwVviI", // 02 (symmetric bronze studs + mullion collar)
    "Isvud001111122dmnd221111100dvuiI", // 03
    "Iiw00112222223mn3222222211000wiI", // 04
    "Iiw01223345334mn4333333322100wiI", // 05 (soft blown-glass upper-left highlight)
    "Iiw12234544444mn4444444332210wiI", // 06
    "Iiw12344445555mn5555444433210wiI", // 07
    "Iiw12334455555mn5555544433210wiI", // 08
    "Iiw12344555666mn6665554443210wiI", // 09
    "Iiw22344556666mn6666555443221wiI", // 10
    "Iiw23345566677mn7766655443321wiI", // 11
    "Iiw23445566777mn7776655544321wiI", // 12
    "Iiw23455667776mn6777665544321wiI", // 13
    "Iid3345566676dmnd676665544332diI", // 14 (delicate center hub collar)
    "IimmmmmmmmmmmmVummmmmmmmmmmmmmiI", // 15 (delicate 2px iron crossbar + bronze pin)
    "IinnnnnnnnnnnnvunnnnnnnnnnnnnniI", // 16
    "Iid3345566676dmnd676665544332diI", // 17
    "Iiw23455667776mn6777665544321wiI", // 18
    "Iiw23445566777mn7776655544321wiI", // 19
    "Iiw23345566677mn7766655443321wiI", // 20
    "Iiw22344556666mn6666555443221wiI", // 21
    "Iiw12344555666mn6665554443210wiI", // 22
    "Iiw12334455555mn5555544433210wiI", // 23
    "Iiw12334445555mn5555444454210wiI", // 24 (subtle reflected warm sheen lower-right)
    "Iiw12233444444mn4444444542210wiI", // 25
    "Iiw01223333334mn4333333322100wiI", // 26
    "Iiw00112222223mn3222222211000wiI", // 27
    "Iivud001111122dmnd221111100dvuiI", // 28
    "IiVvwwwwwwwwwwdmndwwwwwwwwwwVviI", // 29
    "IiiisiiisiiiisiiisiiiisiiiisiiiI", // 30
    "IIIIIIIIIIIIIIIIIIIIIIIIIIIIIIII", // 31
];

fn render_amber_lantern_canvas() -> Canvas {
    let mut canvas = Canvas::new();

    for (y, row) in AMBER_LANTERN_ART.iter().enumerate() {
        for (x, ch) in row.bytes().enumerate() {
            let texel = match ch {
                // Refined matte dark-charcoal wrought iron (#303538..#464C50, metallic 0.75, roughness 0.42, emissive 0.0)
                b'I' => Texel::opaque([48, 53, 56], 0.72, 0.42, 0.75, 0.84, 0.0),
                b'i' => Texel::opaque([59, 64, 68], 0.78, 0.42, 0.75, 0.92, 0.0),
                b's' => Texel::opaque([70, 76, 80], 0.82, 0.42, 0.75, 1.00, 0.0),
                b'w' => Texel::opaque([74, 73, 71], 0.74, 0.42, 0.75, 0.90, 0.0),
                b'd' => Texel::opaque([53, 58, 62], 0.68, 0.42, 0.75, 0.82, 0.0),
                b'm' => Texel::opaque([67, 73, 77], 0.68, 0.42, 0.75, 0.92, 0.0),
                b'n' => Texel::opaque([51, 56, 60], 0.64, 0.42, 0.75, 0.84, 0.0),

                // Understated antique bronze corner studs & center cross-pin (zero emissive)
                b'V' => Texel::opaque([158, 130, 94], 0.84, 0.42, 0.75, 1.00, 0.0),
                b'v' => Texel::opaque([124, 101, 73], 0.80, 0.42, 0.75, 0.94, 0.0),
                b'u' => Texel::opaque([93, 76, 56], 0.76, 0.42, 0.75, 0.86, 0.0),

                // Clean warm luminous cream-gold amber glass panes (emissive 0.25..0.85)
                b'0' => Texel::opaque([202, 134, 62], 0.34, 0.22, 0.0, 0.90, 0.25),
                b'1' => Texel::opaque([219, 155, 76], 0.35, 0.20, 0.0, 0.93, 0.34),
                b'2' => Texel::opaque([232, 178, 94], 0.36, 0.18, 0.0, 0.95, 0.44),
                b'3' => Texel::opaque([242, 198, 115], 0.37, 0.16, 0.0, 0.97, 0.55),
                b'4' => Texel::opaque([249, 217, 140], 0.38, 0.15, 0.0, 0.98, 0.66),
                b'5' => Texel::opaque([253, 232, 170], 0.39, 0.14, 0.0, 1.00, 0.76),
                b'6' => Texel::opaque([255, 243, 200], 0.40, 0.13, 0.0, 1.00, 0.82),
                b'7' => Texel::opaque([255, 249, 224], 0.40, 0.12, 0.0, 1.00, 0.85),

                _ => Texel::opaque([59, 64, 68], 0.76, 0.42, 0.75, 0.90, 0.0),
            };
            canvas.set(x, y, texel);
        }
    }

    canvas
}

#[cfg(test)]
mod tests {
    use super::*;

    const OWNED_TILES: [u8; 6] = [
        tiles::STONE,
        tiles::MOSSY_STONE,
        tiles::WOOD_SIDE,
        tiles::WOOD_TOP,
        tiles::BRANCH_BARK,
        tiles::AMBER_LANTERN,
    ];

    #[test]
    fn all_art_grids_are_exact_32x32() {
        for (name, grid) in [
            ("STONE_ART", &STONE_ART),
            ("MOSS_OVERLAY", &MOSS_OVERLAY),
            ("WOOD_SIDE_ART", &WOOD_SIDE_ART),
            ("WOOD_TOP_ART", &WOOD_TOP_ART),
            ("BRANCH_BARK_ART", &BRANCH_BARK_ART),
            ("AMBER_LANTERN_ART", &AMBER_LANTERN_ART),
        ] {
            assert_eq!(grid.len(), TILE_SIZE, "{name} height mismatch");
            for (y, row) in grid.iter().enumerate() {
                assert_eq!(
                    row.len(),
                    TILE_SIZE,
                    "{name} row {y} width was {} (expected 32)",
                    row.len()
                );
            }
        }
    }

    #[test]
    fn render_tile_contract_and_bounds() {
        for tile in 0..(tiles::TILE_COUNT as u8) {
            let res = render_tile(tile);
            if OWNED_TILES.contains(&tile) {
                let data = res.expect("owned tile must return Some");
                assert_eq!(data.len(), TILE_SIZE * TILE_SIZE);
                for &(rgba, h, r, m, ao, em) in &data {
                    assert_eq!(rgba[3], 255, "masonry/wood/lantern tiles must be opaque");
                    assert!((0.0..=1.0).contains(&h), "height out of bounds: {h}");
                    assert!((0.04..=1.0).contains(&r), "roughness out of bounds: {r}");
                    assert!((0.0..=1.0).contains(&m), "metallic out of bounds: {m}");
                    assert!((0.2..=1.0).contains(&ao), "ao out of bounds: {ao}");
                    assert!((0.0..=1.0).contains(&em), "emissive out of bounds: {em}");
                }
            } else {
                assert!(res.is_none(), "non-owned tile {tile} must return None");
            }
        }
    }

    #[test]
    fn pbr_material_ranges_match_art_direction() {
        // STONE: calm medium-light limestone, soft mid-grey mortar (no dark trenches!),
        // gentle height 0.38..0.68, dry matte roughness 0.78..0.92, metallic 0.0
        for &(rgba, h, r, m, _, em) in &render_tile(tiles::STONE).unwrap() {
            assert!(
                rgba[0] >= 105 && rgba[1] >= 110 && rgba[2] >= 110,
                "stone texel too dark (no black mortar trenches!): {rgba:?}"
            );
            assert!((0.38..=0.68).contains(&h), "stone height {h}");
            assert!((0.78..=0.92).contains(&r), "stone roughness {r}");
            assert_eq!(m, 0.0);
            assert_eq!(em, 0.0);
        }

        // MOSSY_STONE: same calm limestone + luminous sage-emerald moss (0.84..0.96)
        let mossy = render_tile(tiles::MOSSY_STONE).unwrap();
        let mut moss_count = 0usize;
        for (idx, &(rgba, _, r, m, _, em)) in mossy.iter().enumerate() {
            let x = idx % TILE_SIZE;
            let y = idx / TILE_SIZE;
            let ch = MOSS_OVERLAY[y].as_bytes()[x];
            if matches!(ch, b'1' | b'2' | b'3' | b'4') {
                moss_count += 1;
                assert!(rgba[1] >= 142, "moss must stay fresh & luminous: {rgba:?}");
                assert!((0.84..=0.96).contains(&r), "moss roughness {r}");
            } else {
                assert!((0.78..=0.94).contains(&r), "mossy stone roughness {r}");
            }
            assert_eq!(m, 0.0);
            assert_eq!(em, 0.0);
        }
        assert!(moss_count >= 160, "mossy stone should have lush sage coverage");

        // WOOD_SIDE: warm honey-oak & cedar, soft umber furrows (never pitch black!), matte 0.82..0.94
        for &(rgba, h, r, m, _, em) in &render_tile(tiles::WOOD_SIDE).unwrap() {
            assert!(rgba[0] >= 100, "wood_side furrow too dark: {rgba:?}");
            assert!((0.40..=0.68).contains(&h), "wood_side height {h}");
            assert!((0.82..=0.94).contains(&r), "wood_side roughness {r}");
            assert_eq!(m, 0.0);
            assert_eq!(em, 0.0);
        }

        // WOOD_TOP: clean bright warm sawn timber end-grain, matte 0.78..0.90
        for &(rgba, h, r, m, _, em) in &render_tile(tiles::WOOD_TOP).unwrap() {
            assert!(rgba[0] >= 100, "wood_top too dark: {rgba:?}");
            assert!((0.40..=0.68).contains(&h), "wood_top height {h}");
            assert!((0.78..=0.90).contains(&r), "wood_top roughness {r}");
            assert_eq!(m, 0.0);
            assert_eq!(em, 0.0);
        }

        // BRANCH_BARK: calm warm honey-oak grain, matte 0.80..0.92
        for &(rgba, h, r, m, _, em) in &render_tile(tiles::BRANCH_BARK).unwrap() {
            assert!(rgba[0] >= 100, "branch_bark furrow too dark: {rgba:?}");
            assert!((0.42..=0.68).contains(&h), "branch_bark height {h}");
            assert!((0.80..=0.92).contains(&r), "branch_bark roughness {r}");
            assert_eq!(m, 0.0);
            assert_eq!(em, 0.0);
        }

        // AMBER_LANTERN: refined dark-charcoal wrought iron (metallic 0.75, roughness 0.42, emissive 0.0);
        // cream-gold amber glass panes (metallic 0.0, emissive 0.25..0.85)
        let lantern = render_tile(tiles::AMBER_LANTERN).unwrap();
        let mut iron_count = 0usize;
        let mut glass_count = 0usize;
        for (idx, &(_, _, r, m, _, em)) in lantern.iter().enumerate() {
            let x = idx % TILE_SIZE;
            let y = idx / TILE_SIZE;
            let ch = AMBER_LANTERN_ART[y].as_bytes()[x];
            if (b'0'..=b'7').contains(&ch) {
                glass_count += 1;
                assert_eq!(m, 0.0, "glass must be non-metallic");
                assert!((0.25..=0.85).contains(&em), "glass emissive {em}");
            } else {
                iron_count += 1;
                assert!((r - 0.42).abs() < 1e-5, "iron roughness {r}");
                assert!((m - 0.75).abs() < 1e-5, "iron metallic {m}");
                assert_eq!(em, 0.0, "iron/mullions must have zero emissive");
            }
        }
        assert!(iron_count > 300 && glass_count > 450);
    }

    #[test]
    fn seamless_vertical_edge_continuity() {
        assert_eq!(WOOD_SIDE_ART[0], WOOD_SIDE_ART[TILE_SIZE - 1]);
        assert_eq!(BRANCH_BARK_ART[0], BRANCH_BARK_ART[TILE_SIZE - 1]);
    }
}
