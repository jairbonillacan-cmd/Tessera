use devand_voxel::block::tiles;

pub const TILE_SIZE: usize = 32;

const TILE_PIXELS: usize = TILE_SIZE * TILE_SIZE;

/// Returns 32*32 = 1024 row-major texels: (rgba_srgb, height, roughness, metallic, ao, emissive)
pub fn render_tile(tile: u8) -> Option<Vec<([u8; 4], f32, f32, f32, f32, f32)>> {
    let canvas = match tile {
        tiles::GRASS_TOP => paint_grass_top(),
        tiles::GRASS_SIDE => paint_grass_side(),
        tiles::DIRT => paint_dirt(),
        tiles::FOREST_PATH => paint_forest_path(),
        tiles::WATER => paint_water(),
        _ => return None,
    };
    Some(canvas.into_vec())
}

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
    const fn opaque(rgb: [u8; 3], height: f32, roughness: f32, ao: f32) -> Self {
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
    const fn translucent(rgba: [u8; 4], height: f32, roughness: f32, ao: f32) -> Self {
        Self {
            rgba,
            height,
            roughness,
            metallic: 0.0,
            ao,
            emissive: 0.0,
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
    pixels: [Texel; TILE_PIXELS],
}

impl Canvas {
    fn new(fill: Texel) -> Self {
        Self {
            pixels: [fill; TILE_PIXELS],
        }
    }

    #[inline]
    fn wrap(coord: i32) -> usize {
        coord.rem_euclid(TILE_SIZE as i32) as usize
    }

    #[inline]
    fn idx(x: usize, y: usize) -> usize {
        y * TILE_SIZE + x
    }

    #[inline]
    fn get_wrap(&self, x: i32, y: i32) -> Texel {
        self.pixels[Self::idx(Self::wrap(x), Self::wrap(y))]
    }

    #[inline]
    fn set_wrap(&mut self, x: i32, y: i32, texel: Texel) {
        let ix = Self::wrap(x);
        let iy = Self::wrap(y);
        self.pixels[Self::idx(ix, iy)] = texel;
    }

    #[inline]
    fn set_wrap_x(&mut self, x: i32, y: i32, texel: Texel) {
        if (0..TILE_SIZE as i32).contains(&y) {
            let ix = Self::wrap(x);
            self.pixels[Self::idx(ix, y as usize)] = texel;
        }
    }

    /// Stamps a hand-crafted pixel-art cluster with periodic 32x32 wrapping.
    /// Spaces and `.` leave the underlying canvas untouched.
    fn stamp_wrap(
        &mut self,
        ox: i32,
        oy: i32,
        pattern: &[&str],
        map: impl Fn(u8) -> Option<Texel>,
    ) {
        for (dy, row) in pattern.iter().enumerate() {
            for (dx, byte) in row.bytes().enumerate() {
                if byte == b' ' || byte == b'.' {
                    continue;
                }
                if let Some(texel) = map(byte) {
                    self.set_wrap(ox + dx as i32, oy + dy as i32, texel);
                }
            }
        }
    }

    /// Stamps translucent color/roughness/ao while gently kissing the smooth ripple heightfield.
    fn stamp_tint_wrap(
        &mut self,
        ox: i32,
        oy: i32,
        pattern: &[&str],
        map: impl Fn(u8) -> Option<([u8; 4], f32, f32, f32)>,
    ) {
        for (dy, row) in pattern.iter().enumerate() {
            for (dx, byte) in row.bytes().enumerate() {
                if byte == b' ' || byte == b'.' {
                    continue;
                }
                if let Some((rgba, height_bias, roughness, ao)) = map(byte) {
                    let prev = self.get_wrap(ox + dx as i32, oy + dy as i32);
                    let height = (prev.height + height_bias).clamp(0.42, 0.58);
                    self.set_wrap(
                        ox + dx as i32,
                        oy + dy as i32,
                        Texel::translucent(rgba, height, roughness, ao),
                    );
                }
            }
        }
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

// ============================================================================
// SUNLIT ORGANIC PIXEL-ART PALETTES (v0.9.0)
// Harmonious, airy hue-shifted ramps with richer painterly botanical nuance
// and smooth non-repetitive tiling across sweeping meadows and trails.
// ============================================================================

// 1. Airy Sunlit Meadow Turf (matte 0.86..0.95, velvety relief 0.44..0.58)
const GRASS_G0: Texel = Texel::opaque([93, 145, 68], 0.44, 0.95, 0.90); // #5D9144 cool shaded root pocket
const GRASS_G1: Texel = Texel::opaque([102, 156, 70], 0.47, 0.93, 0.93); // #669C46 shaded meadow base
const GRASS_SAGE: Texel = Texel::opaque([104, 159, 82], 0.49, 0.92, 0.95); // #689F52 cool sage-clover nuance
const GRASS_G2: Texel = Texel::opaque([113, 166, 75], 0.51, 0.90, 0.96); // #71A64B primary sunlit meadow
const GRASS_G3: Texel = Texel::opaque([124, 176, 81], 0.54, 0.88, 0.98); // #7CB051 warm sunlit blade swell
const GRASS_G4: Texel = Texel::opaque([135, 185, 87], 0.56, 0.87, 0.99); // #87B957 sunlit blade body
const GRASS_G5: Texel = Texel::opaque([143, 192, 92], 0.58, 0.86, 1.00); // #8FC05C warm oat-grass tip glint
const CLOVER_MID: Texel = Texel::opaque([99, 156, 79], 0.54, 0.89, 0.97);
const CLOVER_HI: Texel = Texel::opaque([136, 188, 90], 0.57, 0.86, 1.00);

// 2. Warm Medium-Light Woodland Earth (soft clay clods + fine mineral pebbles)
const DIRT_D0: Texel = Texel::opaque([132, 99, 73], 0.42, 0.96, 0.87); // #846349 tucked cool-umber hollow
const DIRT_D1: Texel = Texel::opaque([143, 109, 79], 0.46, 0.94, 0.91); // #8F6D4F shaded loam clod
const DIRT_D2: Texel = Texel::opaque([154, 119, 87], 0.50, 0.92, 0.95); // #9A7757 primary warm woodland earth
const DIRT_D3: Texel = Texel::opaque([165, 129, 95], 0.54, 0.90, 0.98); // #A5815F sunlit rounded clod
const DIRT_D4: Texel = Texel::opaque([176, 139, 104], 0.58, 0.88, 1.00); // #B08B68 warm sandy clay crown

// Fine embedded mineral pebbles, grit flecks & pale woodland rootlets for DIRT
const DIRT_PEB_SHAD: Texel = Texel::opaque([141, 121, 101], 0.52, 0.90, 0.93);
const DIRT_PEB_MID: Texel = Texel::opaque([157, 138, 117], 0.56, 0.88, 0.97);
const DIRT_PEB_HI: Texel = Texel::opaque([171, 153, 131], 0.58, 0.86, 1.00);
const DIRT_PEB_OCHRE: Texel = Texel::opaque([169, 138, 103], 0.56, 0.88, 0.98);
const DIRT_GRIT_COOL: Texel = Texel::opaque([147, 132, 114], 0.54, 0.89, 0.96);
const DIRT_ROOT_SOFT: Texel = Texel::opaque([168, 142, 110], 0.52, 0.91, 0.96);
const DIRT_ROOT_DIM: Texel = Texel::opaque([149, 122, 92], 0.49, 0.92, 0.93);

// 3. Calm Warm Sandy-Ochre Packed Forest Trail (fine packed gravel + understated leaves)
const PATH_F0: Texel = Texel::opaque([147, 118, 85], 0.43, 0.94, 0.89); // #937655 soft worn recess
const PATH_F1: Texel = Texel::opaque([158, 128, 93], 0.46, 0.92, 0.93); // #9E805D heel-packed trail earth
const PATH_F2: Texel = Texel::opaque([170, 140, 103], 0.50, 0.90, 0.96); // #AA8C67 primary sandy-ochre path
const PATH_F3: Texel = Texel::opaque([181, 151, 113], 0.54, 0.87, 0.98); // #B59771 sunlit packed clay
const PATH_F4: Texel = Texel::opaque([191, 162, 123], 0.57, 0.85, 1.00); // #BFA27B airy dry sand highlight

// Subtle warm limestone flagstones & fine embedded river gravel for FOREST_PATH
const FLAG_WARM_SHAD: Texel = Texel::opaque([156, 138, 113], 0.52, 0.84, 0.94);
const FLAG_WARM_MID: Texel = Texel::opaque([175, 158, 134], 0.56, 0.80, 0.98);
const FLAG_WARM_HI: Texel = Texel::opaque([189, 173, 149], 0.59, 0.77, 1.00);
const FLAG_SAND_SHAD: Texel = Texel::opaque([152, 137, 117], 0.52, 0.84, 0.94);
const FLAG_SAND_MID: Texel = Texel::opaque([169, 155, 135], 0.56, 0.80, 0.98);
const FLAG_SAND_HI: Texel = Texel::opaque([183, 170, 150], 0.59, 0.77, 1.00);
const PATH_GRAVEL_HI: Texel = Texel::opaque([185, 168, 143], 0.56, 0.82, 0.99);
const PATH_GRAVEL_MID: Texel = Texel::opaque([165, 148, 125], 0.54, 0.85, 0.97);

// Understated warm golden-wheat & soft autumn-honey fallen leaves
const LEAF_WHEAT_SHAD: Texel = Texel::opaque([162, 127, 76], 0.53, 0.88, 0.94);
const LEAF_WHEAT_MID: Texel = Texel::opaque([187, 152, 88], 0.57, 0.85, 0.98);
const LEAF_WHEAT_HI: Texel = Texel::opaque([202, 169, 104], 0.59, 0.83, 1.00);
const LEAF_HONEY_SHAD: Texel = Texel::opaque([154, 114, 74], 0.53, 0.89, 0.94);
const LEAF_HONEY_MID: Texel = Texel::opaque([176, 134, 84], 0.57, 0.86, 0.98);
const LEAF_HONEY_HI: Texel = Texel::opaque([192, 150, 96], 0.59, 0.84, 1.00);

// ============================================================================
// 1. GRASS_TOP — Sunlit Organic Meadow Turf with Rich Painterly Blade Nuance
// ============================================================================

fn paint_grass_top() -> Canvas {
    let mut canvas = Canvas::new(GRASS_G2);

    let grass_palette = |ch: u8| match ch {
        b'0' => Some(GRASS_G0),
        b'1' => Some(GRASS_G1),
        b's' => Some(GRASS_SAGE),
        b'2' => Some(GRASS_G2),
        b'3' => Some(GRASS_G3),
        b'4' => Some(GRASS_G4),
        b'5' => Some(GRASS_G5),
        b'c' => Some(CLOVER_MID),
        b'C' => Some(CLOVER_HI),
        _ => None,
    };

    // Layer 1: Irregular non-grid interlocking meadow cushions (balanced across all 4 quadrants)
    const MEADOW_SHADE_WIDE: [&str; 5] = [
        "..112..",
        ".11s12.",
        "2110112",
        ".11112.",
        "..212..",
    ];
    const MEADOW_SUN_WIDE: [&str; 5] = [
        "..232..",
        ".23332.",
        "2334332",
        ".23332.",
        "..222..",
    ];
    const MEADOW_SAGE_PATCH: [&str; 4] = [
        ".s22.",
        "1ss21",
        ".1s2.",
        "..2..",
    ];

    for &(x, y) in &[
        (0, 2),
        (14, 0),
        (25, 4),
        (5, 11),
        (19, 8),
        (29, 14),
        (3, 20),
        (15, 18),
        (24, 22),
        (10, 27),
        (21, 29),
        (31, 26),
    ] {
        canvas.stamp_wrap(x, y, &MEADOW_SHADE_WIDE, grass_palette);
    }

    for &(x, y) in &[
        (7, 0),
        (19, 3),
        (30, 1),
        (1, 9),
        (12, 12),
        (23, 10),
        (8, 17),
        (20, 16),
        (28, 20),
        (4, 26),
        (16, 25),
        (26, 28),
    ] {
        canvas.stamp_wrap(x, y, &MEADOW_SUN_WIDE, grass_palette);
    }

    // Subtle cool-sage meadow patches adding rich painterly depth without blotching
    for &(x, y) in &[(10, 5), (27, 8), (2, 16), (17, 22), (29, 30)] {
        canvas.stamp_wrap(x, y, &MEADOW_SAGE_PATCH, grass_palette);
    }

    // Layer 2: Varied organic curved grass-blade tufts (gentle 1-2 tone step, rich painterly flow)
    const BLADE_ARCH_R: [&str; 4] = [
        "..45",
        ".342",
        "2321",
        ".12.",
    ];
    const BLADE_ARCH_L: [&str; 4] = [
        "54..",
        "243.",
        "1232",
        ".21.",
    ];
    const BLADE_TWIN: [&str; 3] = [
        "4..3",
        "2323",
        ".101",
    ];
    const BLADE_SOFT_R: [&str; 3] = [
        "..34",
        ".232",
        ".12.",
    ];
    const BLADE_SOFT_L: [&str; 3] = [
        "43..",
        "232.",
        ".21.",
    ];

    // Sparse warm oat-grass sunlit blade arches (4 pairs evenly distributed, never repetitive!)
    for &(x, y) in &[(3, 2), (21, 6), (11, 16), (27, 23)] {
        canvas.stamp_wrap(x, y, &BLADE_ARCH_R, grass_palette);
    }
    for &(x, y) in &[(15, 4), (30, 12), (5, 24), (19, 29)] {
        canvas.stamp_wrap(x, y, &BLADE_ARCH_L, grass_palette);
    }

    for &(x, y) in &[
        (9, 1),
        (25, 2),
        (1, 13),
        (17, 11),
        (29, 17),
        (13, 21),
        (24, 27),
        (1, 29),
    ] {
        canvas.stamp_wrap(x, y, &BLADE_TWIN, grass_palette);
    }

    for &(x, y) in &[
        (7, 7),
        (23, 14),
        (6, 19),
        (17, 25),
        (31, 4),
        (12, 29),
    ] {
        canvas.stamp_wrap(x, y, &BLADE_SOFT_R, grass_palette);
    }

    for &(x, y) in &[
        (13, 8),
        (27, 10),
        (2, 5),
        (15, 14),
        (21, 20),
        (9, 26),
    ] {
        canvas.stamp_wrap(x, y, &BLADE_SOFT_L, grass_palette);
    }

    // Layer 3: Two delicate tucked 3-leaf woodland clover clusters
    const CLOVER_SOFT: [&str; 3] = [
        ".C.",
        "c2c",
        ".1.",
    ];
    canvas.stamp_wrap(6, 12, &CLOVER_SOFT, grass_palette);
    canvas.stamp_wrap(22, 25, &CLOVER_SOFT, grass_palette);

    canvas
}

// ============================================================================
// 2. DIRT — Warm Organic Woodland Earth (Irregular Clods, Fine Pebbles & Roots)
// ============================================================================

fn paint_dirt() -> Canvas {
    let mut canvas = Canvas::new(DIRT_D2);

    let dirt_palette = |ch: u8| match ch {
        b'0' => Some(DIRT_D0),
        b'1' => Some(DIRT_D1),
        b'2' => Some(DIRT_D2),
        b'3' => Some(DIRT_D3),
        b'4' => Some(DIRT_D4),
        b's' => Some(DIRT_PEB_SHAD),
        b'm' => Some(DIRT_PEB_MID),
        b'h' => Some(DIRT_PEB_HI),
        b'w' => Some(DIRT_PEB_OCHRE),
        b'g' => Some(DIRT_GRIT_COOL),
        b'R' => Some(DIRT_ROOT_SOFT),
        b'r' => Some(DIRT_ROOT_DIM),
        _ => None,
    };

    // Layer 1: Irregularly spaced organic rounded earth clods (breaking all diagonal/row alignment!)
    const EARTH_WIDE: [&str; 5] = [
        "..232..",
        ".23332.",
        "2334321",
        ".22221.",
        "..110..",
    ];
    const EARTH_LOW: [&str; 5] = [
        "..121..",
        ".11211.",
        "2110112",
        ".11112.",
        "..212..",
    ];
    const EARTH_TALL: [&str; 5] = [
        ".232.",
        "23432",
        "23321",
        "12211",
        ".10..",
    ];

    for &(x, y) in &[
        (0, 1),
        (13, 0),
        (24, 2),
        (6, 8),
        (19, 6),
        (29, 9),
        (2, 15),
        (14, 13),
        (25, 16),
        (8, 21),
        (21, 19),
        (31, 22),
        (3, 27),
        (16, 26),
        (26, 28),
    ] {
        canvas.stamp_wrap(x, y, &EARTH_WIDE, dirt_palette);
    }

    for &(x, y) in &[
        (8, 2),
        (20, 0),
        (30, 4),
        (1, 9),
        (13, 7),
        (24, 10),
        (7, 15),
        (19, 13),
        (29, 16),
        (3, 21),
        (15, 20),
        (26, 22),
        (10, 27),
        (22, 26),
        (0, 29),
    ] {
        canvas.stamp_wrap(x, y, &EARTH_LOW, dirt_palette);
    }

    for &(x, y) in &[
        (4, 4),
        (16, 4),
        (27, 5),
        (10, 11),
        (22, 11),
        (0, 12),
        (5, 18),
        (17, 17),
        (28, 18),
        (12, 24),
        (23, 24),
        (1, 24),
        (7, 29),
        (19, 30),
    ] {
        canvas.stamp_wrap(x, y, &EARTH_TALL, dirt_palette);
    }

    // Layer 2: Soft foreground clay nuggets for subtle tactile variety
    const CLOD_SOFT: [&str; 3] = [
        ".34.",
        "2332",
        ".11.",
    ];
    for &(x, y) in &[(2, 2), (18, 3), (28, 12), (11, 15), (22, 18), (4, 23), (15, 27), (27, 30)] {
        canvas.stamp_wrap(x, y, &CLOD_SOFT, dirt_palette);
    }

    // Layer 3: Fine soil-dusted mineral pebbles & tiny warm grit specks (low contrast, natural!)
    const PEBBLE_SOFT_3X2: [&str; 3] = [
        "hm.",
        "ms1",
        ".1.",
    ];
    const PEBBLE_WARM_2X2: [&str; 2] = [
        "wm",
        "s1",
    ];
    const PEBBLE_GRIT: [&str; 2] = [
        "hg",
        ".1",
    ];

    canvas.stamp_wrap(14, 3, &PEBBLE_WARM_2X2, dirt_palette);
    canvas.stamp_wrap(25, 12, &PEBBLE_SOFT_3X2, dirt_palette);
    canvas.stamp_wrap(12, 18, &PEBBLE_WARM_2X2, dirt_palette);
    canvas.stamp_wrap(4, 26, &PEBBLE_SOFT_3X2, dirt_palette);
    canvas.stamp_wrap(21, 25, &PEBBLE_GRIT, dirt_palette);
    canvas.stamp_wrap(7, 11, &PEBBLE_GRIT, dirt_palette);
    canvas.stamp_wrap(29, 20, &PEBBLE_GRIT, dirt_palette);

    // Whisper-soft pale woodland rootlets curling gently between clods
    const ROOT_CURVE: [&str; 3] = [
        "R..",
        ".Rr",
        "..r",
    ];
    canvas.stamp_wrap(7, 6, &ROOT_CURVE, dirt_palette);
    canvas.stamp_wrap(20, 15, &ROOT_CURVE, dirt_palette);
    canvas.stamp_wrap(15, 24, &ROOT_CURVE, dirt_palette);

    canvas
}

// ============================================================================
// 3. GRASS_SIDE — Clean, Airy Meadow Overhang Over Exact Matching DIRT
// ============================================================================

fn paint_grass_side() -> Canvas {
    // Exact DIRT base guarantees an invisible, 100% seamless join with DIRT blocks below!
    let mut canvas = paint_dirt();

    // Hand-pixelled 32x10 organic overhanging meadow lip (y = 0..9, wraps x = 31 -> 0):
    // Sunlit top bevel (`4`/`5`), varied sage & emerald overlapping tufts, and gentle curl.
    const GRASS_LIP: [&str; 10] = [
        "34543233454323344332345433233443",
        "33432234433223443322334332234432",
        "23332s233322223332s2233322223322",
        "22322122322112232211223221122321",
        "12221012221101222110122211012211",
        "01210.012210.012210.012210.01210",
        ".010...1210...01210..1210...010.",
        ".......011.....010...0110.......",
        "........0.............01........",
        "......................0.........",
    ];

    let mut overhang = [0usize; TILE_SIZE];
    for x in 0..TILE_SIZE {
        let mut depth = 0usize;
        for (y, row) in GRASS_LIP.iter().enumerate() {
            debug_assert_eq!(row.len(), TILE_SIZE);
            if row.as_bytes()[x] != b'.' {
                depth = y + 1;
            }
        }
        overhang[x] = depth;
    }

    // Pass 1: Gentle, airy soft shadow line beneath the overhanging grass blades
    let soft_lip_shadow = [106, 80, 59];
    let soft_penumbra = [122, 94, 69];

    for (x, &edge) in overhang.iter().enumerate() {
        let xi = x as i32;

        if edge < TILE_SIZE {
            let base = canvas.get_wrap(xi, edge as i32);
            let rgb = lerp_rgb(
                [base.rgba[0], base.rgba[1], base.rgba[2]],
                soft_lip_shadow,
                0.42,
            );
            canvas.set_wrap_x(xi, edge as i32, Texel::opaque(rgb, 0.39, 0.95, 0.78));
        }

        if edge + 1 < TILE_SIZE {
            let base = canvas.get_wrap(xi, (edge + 1) as i32);
            let rgb = lerp_rgb(
                [base.rgba[0], base.rgba[1], base.rgba[2]],
                soft_penumbra,
                0.18,
            );
            canvas.set_wrap_x(
                xi,
                (edge + 1) as i32,
                Texel::opaque(
                    rgb,
                    (base.height - 0.03).max(0.40),
                    (base.roughness + 0.01).min(0.96),
                    (base.ao * 0.93).max(0.80),
                ),
            );
        }
    }

    // Two tiny delicate pale rootlets peeking subtly from under the deepest grass overhang
    canvas.set_wrap_x(8, 9, DIRT_ROOT_DIM);
    canvas.set_wrap_x(8, 10, DIRT_ROOT_SOFT);
    canvas.set_wrap_x(22, 10, DIRT_ROOT_DIM);

    // Pass 2: Paint the clean, organic sunlit overhanging meadow lip
    for (y, row) in GRASS_LIP.iter().enumerate() {
        for (x, ch) in row.bytes().enumerate() {
            if ch == b'.' {
                continue;
            }
            let mut texel = match ch {
                b'0' => GRASS_G0,
                b'1' => GRASS_G1,
                b's' => GRASS_SAGE,
                b'2' => GRASS_G2,
                b'3' => GRASS_G3,
                b'4' => GRASS_G4,
                b'5' => GRASS_G5,
                _ => continue,
            };
            let is_bottom_edge = y + 1 == overhang[x];
            texel.height = if y == 0 {
                if ch == b'5' || ch == b'4' { 0.55 } else { 0.53 }
            } else if is_bottom_edge {
                0.53
            } else {
                (texel.height + 0.05).min(0.61)
            };
            canvas.set_wrap_x(x as i32, y as i32, texel);
        }
    }

    canvas
}

// ============================================================================
// 4. FOREST_PATH — Inviting Warm Sandy-Ochre Packed Trail with Subtle Gravel
// ============================================================================

fn paint_forest_path() -> Canvas {
    let mut canvas = Canvas::new(PATH_F2);

    let path_palette = |ch: u8| match ch {
        b'0' => Some(PATH_F0),
        b'1' => Some(PATH_F1),
        b'2' => Some(PATH_F2),
        b'3' => Some(PATH_F3),
        b'4' => Some(PATH_F4),
        b's' => Some(FLAG_WARM_SHAD),
        b'm' => Some(FLAG_WARM_MID),
        b'h' => Some(FLAG_WARM_HI),
        b'a' => Some(FLAG_SAND_SHAD),
        b'b' => Some(FLAG_SAND_MID),
        b'c' => Some(FLAG_SAND_HI),
        b'v' => Some(PATH_GRAVEL_MID),
        b'V' => Some(PATH_GRAVEL_HI),
        b'g' => Some(LEAF_WHEAT_SHAD),
        b'G' => Some(LEAF_WHEAT_MID),
        b'Y' => Some(LEAF_WHEAT_HI),
        b'r' => Some(LEAF_HONEY_SHAD),
        b'R' => Some(LEAF_HONEY_MID),
        b'O' => Some(LEAF_HONEY_HI),
        _ => None,
    };

    // Layer 1: Broad flowing packed sandy-ochre earth swells & soft irregular worn stretches
    const SAND_SWELL_WIDE: [&str; 6] = [
        "..2332..",
        ".233432.",
        "23344332",
        "23333322",
        ".233322.",
        "..2222..",
    ];
    const WORN_STRETCH_A: [&str; 4] = [
        "..21122.",
        ".2111122",
        "2110112.",
        "..212...",
    ];
    const WORN_STRETCH_B: [&str; 4] = [
        ".2112.",
        "211112",
        ".21012",
        "..22..",
    ];

    for &(x, y) in &[
        (0, 1),
        (13, 0),
        (24, 3),
        (5, 9),
        (18, 7),
        (29, 11),
        (2, 16),
        (14, 15),
        (24, 19),
        (7, 23),
        (19, 25),
        (30, 26),
        (11, 29),
    ] {
        canvas.stamp_wrap(x, y, &SAND_SWELL_WIDE, path_palette);
    }

    for &(x, y) in &[(7, 3), (21, 7), (12, 13), (25, 16), (5, 21), (17, 24)] {
        canvas.stamp_wrap(x, y, &WORN_STRETCH_A, path_palette);
    }
    for &(x, y) in &[(1, 11), (16, 1), (28, 5), (9, 19), (22, 28)] {
        canvas.stamp_wrap(x, y, &WORN_STRETCH_B, path_palette);
    }

    // Layer 2: Subtle low-contrast rounded flagstones & fine packed gravel specks
    const FLAGSTONE_WIDE: [&str; 4] = [
        ".hhm..",
        "hmmms1",
        ".sss0.",
        "..11..",
    ];
    const FLAGSTONE_ROUND: [&str; 4] = [
        ".cc..",
        "cbba1",
        ".aa0.",
        "..1..",
    ];
    const GRAVEL_CLUSTER: [&str; 3] = [
        "Vv.",
        ".1V",
        "v..",
    ];
    const GRAVEL_TINY: [&str; 2] = [
        "Vv",
        ".1",
    ];

    canvas.stamp_wrap(10, 3, &FLAGSTONE_WIDE, path_palette);
    canvas.stamp_wrap(22, 11, &FLAGSTONE_ROUND, path_palette);
    canvas.stamp_wrap(19, 21, &FLAGSTONE_WIDE, path_palette);
    canvas.stamp_wrap(9, 26, &FLAGSTONE_ROUND, path_palette);

    // Fine compacted river-gravel nuance nestled organically along the trail
    canvas.stamp_wrap(5, 14, &GRAVEL_CLUSTER, path_palette);
    canvas.stamp_wrap(16, 10, &GRAVEL_TINY, path_palette);
    canvas.stamp_wrap(27, 17, &GRAVEL_TINY, path_palette);
    canvas.stamp_wrap(3, 27, &GRAVEL_TINY, path_palette);
    canvas.stamp_wrap(15, 29, &GRAVEL_TINY, path_palette);

    // Layer 3: Three tiny understated organic fallen leaves (warm wheat & soft honey)
    const LEAF_SOFT_GOLD: [&str; 3] = [
        "..YG",
        ".YGg",
        "g1..",
    ];
    const LEAF_SOFT_HONEY: [&str; 3] = [
        "OR..",
        ".ORr",
        "..1.",
    ];

    canvas.stamp_wrap(27, 3, &LEAF_SOFT_GOLD, path_palette);
    canvas.stamp_wrap(2, 19, &LEAF_SOFT_HONEY, path_palette);
    canvas.stamp_wrap(26, 26, &LEAF_SOFT_GOLD, path_palette);

    canvas
}

// ============================================================================
// 5. WATER — Clean Luminous Pale Aquamarine-Blue Seamless Ripple Base
// ============================================================================

fn paint_water() -> Canvas {
    // Luminous pale aquamarine-blue palette (alpha 206..234, roughness ~0.08, zero dark pits!)
    const WATER_W0: [u8; 4] = [73, 157, 181, 206]; // #499DB5 calm shallow aqua trough
    const WATER_W1: [u8; 4] = [84, 170, 192, 214]; // #54AAC0 luminous aquamarine body
    const WATER_W2: [u8; 4] = [100, 186, 206, 222]; // #64BACE sunlit pale aqua swell
    const WATER_W3: [u8; 4] = [120, 202, 218, 228]; // #78CADA airy seafoam ripple crest
    const WATER_W4: [u8; 4] = [148, 220, 232, 234]; // #94DCE8 crisp crystalline shimmer

    let mut canvas = Canvas::new(Texel::translucent(WATER_W1, 0.50, 0.08, 0.98));

    // Pass 1: Asymmetric integer-harmonic ripple field -> 100% seamless with zero dark pits!
    let tau = std::f32::consts::TAU;
    for y in 0..TILE_SIZE {
        for x in 0..TILE_SIZE {
            let u = (x as f32 / TILE_SIZE as f32) * tau;
            let v = (y as f32 / TILE_SIZE as f32) * tau;

            let w1 = (u + v * 2.0 + 0.5).sin() * 0.44;
            let w2 = (u * 2.0 - v + 1.9).cos() * 0.38;
            let w3 = (u * 3.0 + v * 2.0 + 0.8).sin() * 0.24;
            let w4 = (v * 3.0 - u + 2.7).cos() * 0.22;
            let swell = ((w1 + w2 + w3 + w4) / 1.28 * 0.5 + 0.5).clamp(0.0, 1.0);

            let height = 0.43 + swell * 0.14;
            let (rgba, roughness, ao) = if swell < 0.22 {
                (WATER_W0, 0.09, 0.96)
            } else if swell < 0.58 {
                (WATER_W1, 0.08, 0.98)
            } else {
                (WATER_W2, 0.08, 1.00)
            };

            canvas.set_wrap(
                x as i32,
                y as i32,
                Texel::translucent(rgba, height, roughness, ao),
            );
        }
    }

    // Pass 2: Flowing translucent aquamarine caustic ribbons & sunlit ripple highlights
    let shimmer_map = |ch: u8| match ch {
        b'2' => Some((WATER_W2, 0.01, 0.08, 0.99)),
        b'3' => Some((WATER_W3, 0.015, 0.08, 1.00)),
        b'4' => Some((WATER_W4, 0.02, 0.07, 1.00)),
        _ => None,
    };

    const RIPPLE_LONG: [&str; 2] = [
        ".3443.",
        "23..32",
    ];
    const RIPPLE_MED: [&str; 2] = [
        ".343.",
        "2...2",
    ];
    const RIPPLE_RIBBON: [&str; 2] = [
        "2332..",
        "..232.",
    ];

    for &(x, y) in &[(0, 6), (16, 9), (26, 15), (7, 21), (20, 26), (3, 30)] {
        canvas.stamp_tint_wrap(x, y, &RIPPLE_RIBBON, shimmer_map);
    }

    canvas.stamp_tint_wrap(3, 2, &RIPPLE_LONG, shimmer_map);
    canvas.stamp_tint_wrap(19, 4, &RIPPLE_MED, shimmer_map);
    canvas.stamp_tint_wrap(29, 10, &RIPPLE_MED, shimmer_map);
    canvas.stamp_tint_wrap(11, 13, &RIPPLE_LONG, shimmer_map);
    canvas.stamp_tint_wrap(23, 18, &RIPPLE_MED, shimmer_map);
    canvas.stamp_tint_wrap(2, 19, &RIPPLE_MED, shimmer_map);
    canvas.stamp_tint_wrap(15, 23, &RIPPLE_LONG, shimmer_map);
    canvas.stamp_tint_wrap(28, 27, &RIPPLE_MED, shimmer_map);
    canvas.stamp_tint_wrap(8, 28, &RIPPLE_MED, shimmer_map);

    canvas
}

#[cfg(test)]
mod tests {
    use super::*;

    const OWNED_TILES: [u8; 5] = [
        tiles::GRASS_TOP,
        tiles::GRASS_SIDE,
        tiles::DIRT,
        tiles::FOREST_PATH,
        tiles::WATER,
    ];

    #[test]
    fn renders_all_five_terrain_tiles_with_exact_1024_texels_and_valid_pbr() {
        for &tile in &OWNED_TILES {
            let texels = render_tile(tile).expect("owned terrain tile must render");
            assert_eq!(texels.len(), TILE_SIZE * TILE_SIZE);

            for &(rgba, height, roughness, metallic, ao, emissive) in &texels {
                assert!((0.0..=1.0).contains(&height), "tile {tile} height={height}");
                assert!(
                    (0.04..=1.0).contains(&roughness),
                    "tile {tile} roughness={roughness}"
                );
                assert!(
                    (0.0..=1.0).contains(&metallic),
                    "tile {tile} metallic={metallic}"
                );
                assert!((0.2..=1.0).contains(&ao), "tile {tile} ao={ao}");
                assert_eq!(emissive, 0.0, "terrain tile {tile} should not emit light");

                if tile == tiles::WATER {
                    assert!(
                        (200..=235).contains(&rgba[3]),
                        "water alpha should stay in 200..=235, got {}",
                        rgba[3]
                    );
                    assert!(
                        (0.06..=0.10).contains(&roughness),
                        "water roughness should stay near 0.08, got {roughness}"
                    );
                } else {
                    assert_eq!(rgba[3], 255, "opaque terrain tile {tile} must have alpha=255");
                }
            }
        }

        // Unowned tiles must cleanly return None
        assert!(render_tile(tiles::STONE).is_none());
        assert!(render_tile(tiles::WOOD_SIDE).is_none());
        assert!(render_tile(tiles::LEAF_EMERALD).is_none());
        assert!(render_tile(tiles::AMBER_LANTERN).is_none());
    }

    #[test]
    fn grass_top_and_dirt_keep_airy_calm_values_and_matte_pbr() {
        let grass = render_tile(tiles::GRASS_TOP).unwrap();
        for &(rgba, height, roughness, metallic, _, _) in &grass {
            assert!((0.44..=0.58).contains(&height), "grass height={height}");
            assert!(
                (0.86..=0.95).contains(&roughness),
                "grass roughness={roughness}"
            );
            assert_eq!(metallic, 0.0);
            // Airy sunlit meadow green (never dark muddy shadows!)
            assert!(rgba[1] >= 140 && rgba[1] <= 196, "grass G={}", rgba[1]);
        }

        let dirt = render_tile(tiles::DIRT).unwrap();
        for &(rgba, height, roughness, metallic, _, _) in &dirt {
            assert!((0.40..=0.60).contains(&height), "dirt height={height}");
            assert!(
                (0.86..=0.96).contains(&roughness),
                "dirt roughness={roughness}"
            );
            assert_eq!(metallic, 0.0);
            // Medium-light warm woodland earth (zero dark muddy coffee brown!)
            assert!(rgba[0] >= 128 && rgba[1] >= 96 && rgba[2] >= 70);
        }
    }

    #[test]
    fn grass_side_matches_dirt_seamlessly_along_lower_half() {
        let dirt = render_tile(tiles::DIRT).unwrap();
        let grass_side = render_tile(tiles::GRASS_SIDE).unwrap();

        for y in 13..TILE_SIZE {
            for x in 0..TILE_SIZE {
                let idx = y * TILE_SIZE + x;
                assert_eq!(
                    grass_side[idx].0, dirt[idx].0,
                    "GRASS_SIDE bottom soil must match DIRT at ({x}, {y})"
                );
            }
        }
    }
}
