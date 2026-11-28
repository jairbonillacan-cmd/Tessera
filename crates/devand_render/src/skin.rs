//! Hand-crafted 64×64 pixel-art Player Skin atlas generator, custom PNG loader/exporter,
//! and UV paint guides for Tessera v2.
//!
//! Layout compatibility:
//! - All core body regions (Head, Hair Overlay, Torso, Right/Left Arm, Right/Left Leg) follow the
//!   standard **64×64 voxel character skin UV layout** (and gracefully auto-pad legacy **64×32**
//!   skins by mirroring limbs into the lower half), so players can import, paint, and export
//!   standard `.png` skins freely!
//! - Unused corners of the 64×64 sheet hold Tessera-specific pixel-art accessory tiles
//!   (`HEAD_BLINK_FACE`, `SCARF_WEAVE`, `HOOD_CLOTH`, `BACKPACK_BODY`, `BACKPACK_SIDE`,
//!   `BACKPACK_BEDROLL`), automatically populated with matching colors even when loading a custom
//!   PNG whose unused corners are transparent.

use devand_core::config::{EyeStyle, HairStyle, OutfitStyle, PlayerSkinConfig};
use std::path::Path;

/// Side length of the square player skin texture in pixels (`64×64` RGBA8 sRGB).
pub const SKIN_SIZE: u32 = 64;

/// Pixel-space rectangle `(x, y, w, h)` inside the `64×64` player skin atlas.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SkinRegion {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

impl SkinRegion {
    pub const fn new(x: u32, y: u32, w: u32, h: u32) -> Self {
        Self { x, y, w, h }
    }

    /// Returns a vertical sub-slice `[py0..py0+ph)` inside this region (pixel offsets from top).
    pub const fn sub_y(self, py0: u32, ph: u32) -> Self {
        Self {
            x: self.x,
            y: self.y + py0,
            w: self.w,
            h: ph,
        }
    }

    /// Converts to normalized `[u0, v0, u1, v1]` with a tiny inward half-subpixel guard so
    /// nearest-neighbor sampling never bleeds across neighboring atlas tiles.
    #[inline]
    pub fn uv_rect(self) -> [f32; 4] {
        let inv = 1.0 / SKIN_SIZE as f32;
        let eps = 0.00045;
        [
            self.x as f32 * inv + eps,
            self.y as f32 * inv + eps,
            (self.x + self.w) as f32 * inv - eps,
            (self.y + self.h) as f32 * inv - eps,
        ]
    }
}

/// Labeled UV pixel rectangle guide for the interactive `64×64` Pixel Painter overlay (`skin_studio.rs`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SkinUvGuide {
    pub label: &'static str,
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

impl SkinUvGuide {
    pub const fn from_region(label: &'static str, r: SkinRegion) -> Self {
        Self {
            label,
            x: r.x,
            y: r.y,
            w: r.w,
            h: r.h,
        }
    }
}

/// Canonical UV regions inside the `64×64` player skin atlas.
pub mod regions {
    use super::SkinRegion;

    // --- Head base (8×8×8 standard voxel layout) ---
    pub const HEAD_TOP: SkinRegion = SkinRegion::new(8, 0, 8, 8);
    pub const HEAD_BOTTOM: SkinRegion = SkinRegion::new(16, 0, 8, 8);
    pub const HEAD_RIGHT: SkinRegion = SkinRegion::new(0, 8, 8, 8);
    pub const HEAD_FRONT: SkinRegion = SkinRegion::new(8, 8, 8, 8);
    pub const HEAD_LEFT: SkinRegion = SkinRegion::new(16, 8, 8, 8);
    pub const HEAD_BACK: SkinRegion = SkinRegion::new(24, 8, 8, 8);

    // --- Head hair / hat overlay (8×8×8 standard layout) ---
    pub const HAIR_TOP: SkinRegion = SkinRegion::new(40, 0, 8, 8);
    pub const HAIR_BOTTOM: SkinRegion = SkinRegion::new(48, 0, 8, 8);
    pub const HAIR_RIGHT: SkinRegion = SkinRegion::new(32, 8, 8, 8);
    pub const HAIR_FRONT: SkinRegion = SkinRegion::new(40, 8, 8, 8);
    pub const HAIR_LEFT: SkinRegion = SkinRegion::new(48, 8, 8, 8);
    pub const HAIR_BACK: SkinRegion = SkinRegion::new(56, 8, 8, 8);

    // --- Torso (8×12×4 standard layout) ---
    pub const TORSO_TOP: SkinRegion = SkinRegion::new(20, 16, 8, 4);
    pub const TORSO_BOTTOM: SkinRegion = SkinRegion::new(28, 16, 8, 4);
    pub const TORSO_RIGHT: SkinRegion = SkinRegion::new(16, 20, 4, 12);
    pub const TORSO_FRONT: SkinRegion = SkinRegion::new(20, 20, 8, 12);
    pub const TORSO_LEFT: SkinRegion = SkinRegion::new(28, 20, 4, 12);
    pub const TORSO_BACK: SkinRegion = SkinRegion::new(32, 20, 8, 12);

    // --- Right Arm (4×12×4 standard layout — also drives First-Person Hand & Sleeve!) ---
    pub const R_ARM_TOP: SkinRegion = SkinRegion::new(44, 16, 4, 4);
    pub const R_ARM_BOTTOM: SkinRegion = SkinRegion::new(48, 16, 4, 4);
    pub const R_ARM_RIGHT: SkinRegion = SkinRegion::new(40, 20, 4, 12);
    pub const R_ARM_FRONT: SkinRegion = SkinRegion::new(44, 20, 4, 12);
    pub const R_ARM_LEFT: SkinRegion = SkinRegion::new(48, 20, 4, 12);
    pub const R_ARM_BACK: SkinRegion = SkinRegion::new(52, 20, 4, 12);

    // --- Left Arm (4×12×4 standard 64×64 lower half) ---
    pub const L_ARM_TOP: SkinRegion = SkinRegion::new(36, 48, 4, 4);
    pub const L_ARM_BOTTOM: SkinRegion = SkinRegion::new(40, 48, 4, 4);
    pub const L_ARM_RIGHT: SkinRegion = SkinRegion::new(32, 52, 4, 12);
    pub const L_ARM_FRONT: SkinRegion = SkinRegion::new(36, 52, 4, 12);
    pub const L_ARM_LEFT: SkinRegion = SkinRegion::new(40, 52, 4, 12);
    pub const L_ARM_BACK: SkinRegion = SkinRegion::new(44, 52, 4, 12);

    // --- Right Leg (4×12×4 standard layout) ---
    pub const R_LEG_TOP: SkinRegion = SkinRegion::new(4, 16, 4, 4);
    pub const R_LEG_BOTTOM: SkinRegion = SkinRegion::new(8, 16, 4, 4);
    pub const R_LEG_RIGHT: SkinRegion = SkinRegion::new(0, 20, 4, 12);
    pub const R_LEG_FRONT: SkinRegion = SkinRegion::new(4, 20, 4, 12);
    pub const R_LEG_LEFT: SkinRegion = SkinRegion::new(8, 20, 4, 12);
    pub const R_LEG_BACK: SkinRegion = SkinRegion::new(12, 20, 4, 12);

    // --- Left Leg (4×12×4 standard 64×64 lower half) ---
    pub const L_LEG_TOP: SkinRegion = SkinRegion::new(20, 48, 4, 4);
    pub const L_LEG_BOTTOM: SkinRegion = SkinRegion::new(24, 48, 4, 4);
    pub const L_LEG_RIGHT: SkinRegion = SkinRegion::new(16, 52, 4, 12);
    pub const L_LEG_FRONT: SkinRegion = SkinRegion::new(20, 52, 4, 12);
    pub const L_LEG_LEFT: SkinRegion = SkinRegion::new(24, 52, 4, 12);
    pub const L_LEG_BACK: SkinRegion = SkinRegion::new(28, 52, 4, 12);

    // --- Tessera v2 Explorer Dedicated Accessory Tiles (unused corners of 64×64!) ---
    pub const HEAD_BLINK_FACE: SkinRegion = SkinRegion::new(0, 0, 8, 8);
    pub const SCARF_WEAVE: SkinRegion = SkinRegion::new(24, 0, 8, 8);
    pub const HOOD_CLOTH: SkinRegion = SkinRegion::new(32, 0, 8, 8);
    pub const BACKPACK_BEDROLL: SkinRegion = SkinRegion::new(56, 0, 8, 8);
    pub const BACKPACK_BODY: SkinRegion = SkinRegion::new(56, 16, 8, 8);
    pub const BACKPACK_SIDE: SkinRegion = SkinRegion::new(56, 24, 8, 8);
    pub const LEATHER_STRAP: SkinRegion = SkinRegion::new(0, 32, 8, 8);
    pub const GLOVE_PALM: SkinRegion = SkinRegion::new(8, 32, 8, 8);
    pub const HAIR_SOLID: SkinRegion = SkinRegion::new(48, 48, 8, 8);
    pub const BRAID_WEAVE: SkinRegion = SkinRegion::new(56, 48, 8, 8);
}

/// UV guide rectangles for Head base + Hair/Hat overlay (matches `avatar.rs` 1:1).
pub const HEAD_UV_GUIDES: &[SkinUvGuide] = &[
    SkinUvGuide::from_region("Head Top", regions::HEAD_TOP),
    SkinUvGuide::from_region("Head Bottom", regions::HEAD_BOTTOM),
    SkinUvGuide::from_region("Head Right", regions::HEAD_RIGHT),
    SkinUvGuide::from_region("Face", regions::HEAD_FRONT),
    SkinUvGuide::from_region("Head Left", regions::HEAD_LEFT),
    SkinUvGuide::from_region("Head Back", regions::HEAD_BACK),
    SkinUvGuide::from_region("Hat Top", regions::HAIR_TOP),
    SkinUvGuide::from_region("Hat Front", regions::HAIR_FRONT),
    SkinUvGuide::from_region("Hat Right", regions::HAIR_RIGHT),
    SkinUvGuide::from_region("Hat Left", regions::HAIR_LEFT),
    SkinUvGuide::from_region("Hat Back", regions::HAIR_BACK),
];

/// UV guide rectangles for Torso + Scarf/Backpack accessories (matches `avatar.rs` 1:1).
pub const TORSO_UV_GUIDES: &[SkinUvGuide] = &[
    SkinUvGuide::from_region("Torso Top", regions::TORSO_TOP),
    SkinUvGuide::from_region("Torso Bottom", regions::TORSO_BOTTOM),
    SkinUvGuide::from_region("Torso Right", regions::TORSO_RIGHT),
    SkinUvGuide::from_region("Torso Front", regions::TORSO_FRONT),
    SkinUvGuide::from_region("Torso Left", regions::TORSO_LEFT),
    SkinUvGuide::from_region("Torso Back", regions::TORSO_BACK),
    SkinUvGuide::from_region("Scarf", regions::SCARF_WEAVE),
    SkinUvGuide::from_region("Pack", regions::BACKPACK_BODY),
];

/// UV guide rectangles for Right & Left Arms (matches `avatar.rs` 3rd-person & 1st-person 1:1).
pub const ARM_UV_GUIDES: &[SkinUvGuide] = &[
    SkinUvGuide::from_region("R Arm Top", regions::R_ARM_TOP),
    SkinUvGuide::from_region("R Hand", regions::R_ARM_BOTTOM),
    SkinUvGuide::from_region("R Arm Out", regions::R_ARM_RIGHT),
    SkinUvGuide::from_region("R Arm Front", regions::R_ARM_FRONT),
    SkinUvGuide::from_region("R Arm In", regions::R_ARM_LEFT),
    SkinUvGuide::from_region("R Arm Back", regions::R_ARM_BACK),
    SkinUvGuide::from_region("L Arm Top", regions::L_ARM_TOP),
    SkinUvGuide::from_region("L Hand", regions::L_ARM_BOTTOM),
    SkinUvGuide::from_region("L Arm In", regions::L_ARM_RIGHT),
    SkinUvGuide::from_region("L Arm Front", regions::L_ARM_FRONT),
    SkinUvGuide::from_region("L Arm Out", regions::L_ARM_LEFT),
    SkinUvGuide::from_region("L Arm Back", regions::L_ARM_BACK),
];

/// UV guide rectangles for Right & Left Legs & Boots (matches `avatar.rs` 1:1).
pub const LEG_UV_GUIDES: &[SkinUvGuide] = &[
    SkinUvGuide::from_region("R Leg Top", regions::R_LEG_TOP),
    SkinUvGuide::from_region("R Sole", regions::R_LEG_BOTTOM),
    SkinUvGuide::from_region("R Leg Out", regions::R_LEG_RIGHT),
    SkinUvGuide::from_region("R Leg Front", regions::R_LEG_FRONT),
    SkinUvGuide::from_region("R Leg In", regions::R_LEG_LEFT),
    SkinUvGuide::from_region("R Leg Back", regions::R_LEG_BACK),
    SkinUvGuide::from_region("L Leg Top", regions::L_LEG_TOP),
    SkinUvGuide::from_region("L Sole", regions::L_LEG_BOTTOM),
    SkinUvGuide::from_region("L Leg In", regions::L_LEG_RIGHT),
    SkinUvGuide::from_region("L Leg Front", regions::L_LEG_FRONT),
    SkinUvGuide::from_region("L Leg Out", regions::L_LEG_LEFT),
    SkinUvGuide::from_region("L Leg Back", regions::L_LEG_BACK),
];

/// Decodes a custom user-supplied PNG skin from raw file bytes into RGBA8 `(w, h, rgba)`.
/// Supports `RGBA`, `RGB`, `GrayscaleAlpha`, and `Grayscale` PNGs (8-bit or 16-bit stripped).
pub fn decode_custom_skin_png(bytes: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().ok()?;
    let buf_size = reader.output_buffer_size()?;
    let mut buf = vec![0u8; buf_size];
    let info = reader.next_frame(&mut buf).ok()?;
    let raw = &buf[..info.buffer_size()];
    let pixel_count = (info.width as usize).checked_mul(info.height as usize)?;

    let rgba = match info.color_type {
        png::ColorType::Rgba => raw.to_vec(),
        png::ColorType::Rgb => {
            let mut out = Vec::with_capacity(pixel_count * 4);
            for c in raw.chunks_exact(3) {
                out.extend_from_slice(&[c[0], c[1], c[2], 255]);
            }
            out
        }
        png::ColorType::GrayscaleAlpha => {
            let mut out = Vec::with_capacity(pixel_count * 4);
            for c in raw.chunks_exact(2) {
                out.extend_from_slice(&[c[0], c[0], c[0], c[1]]);
            }
            out
        }
        png::ColorType::Grayscale => {
            let mut out = Vec::with_capacity(pixel_count * 4);
            for &g in raw {
                out.extend_from_slice(&[g, g, g, 255]);
            }
            out
        }
        _ => return None,
    };
    Some((info.width, info.height, rgba))
}

/// Always synthesizes the procedural `64×64` RGBA8 skin directly from `cfg` (ignoring `custom_skin_path`),
/// used for Builder live preview and the Pixel Painter's "Reset Canvas to Builder" action.
pub fn build_procedural_skin_rgba(cfg: &PlayerSkinConfig) -> Vec<u8> {
    paint_procedural_explorer_skin(cfg).pixels
}

/// Saves a `64×64` RGBA8 skin buffer as a crisp PNG file, creating parent directories automatically.
pub fn save_skin_png(path: &Path, rgba: &[u8]) -> std::io::Result<()> {
    let expected = (SKIN_SIZE * SKIN_SIZE * 4) as usize;
    if rgba.len() != expected {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("Expected {expected} RGBA bytes for 64x64 skin, got {}", rgba.len()),
        ));
    }
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    let file = std::fs::File::create(path)?;
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), SKIN_SIZE, SKIN_SIZE);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder
        .write_header()
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))?;
    writer
        .write_image_data(rgba)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))?;
    Ok(())
}

/// Loads a `64×64` or legacy `64×32` PNG file from disk into normalized `64×64` RGBA8 bytes.
pub fn load_skin_png(path: &Path) -> Option<Vec<u8>> {
    let bytes = std::fs::read(path).ok()?;
    load_and_normalize_custom_skin(&bytes, &PlayerSkinConfig::default())
}

/// Extracts an `8×8` RGBA face portrait (`256` bytes) from a `64×64` skin RGBA buffer by
/// compositing opaque hair/hat overlay pixels (`HAIR_FRONT`) cleanly over `HEAD_FRONT` (`8..16, 8..16`).
pub fn extract_head_preview_rgba(skin_rgba: &[u8]) -> Vec<u8> {
    let mut out = vec![0u8; 8 * 8 * 4];
    if skin_rgba.len() < (SKIN_SIZE * SKIN_SIZE * 4) as usize {
        return out;
    }
    let hf = regions::HEAD_FRONT;
    let ov = regions::HAIR_FRONT;
    for dy in 0..8u32 {
        for dx in 0..8u32 {
            let bi = (((hf.y + dy) * SKIN_SIZE + (hf.x + dx)) * 4) as usize;
            let oi = (((ov.y + dy) * SKIN_SIZE + (ov.x + dx)) * 4) as usize;
            let di = ((dy * 8 + dx) * 4) as usize;
            let oa = skin_rgba[oi + 3];
            if oa >= 128 {
                out[di..di + 4].copy_from_slice(&[
                    skin_rgba[oi],
                    skin_rgba[oi + 1],
                    skin_rgba[oi + 2],
                    255,
                ]);
            } else {
                out[di..di + 4].copy_from_slice(&[
                    skin_rgba[bi],
                    skin_rgba[bi + 1],
                    skin_rgba[bi + 2],
                    255,
                ]);
            }
        }
    }
    out
}

/// Builds the active `64×64` RGBA8 sRGB player skin texture from `PlayerSkinConfig`.
/// Checks `cfg.custom_skin_path` first (falling back smoothly to `build_procedural_skin_rgba(cfg)`).
pub fn build_player_skin_rgba(cfg: &PlayerSkinConfig) -> (u32, u32, Vec<u8>) {
    let trimmed = cfg.custom_skin_path.trim();
    if !trimmed.is_empty() {
        let path = Path::new(trimmed);
        match std::fs::read(path) {
            Ok(bytes) => {
                if let Some(rgba) = load_and_normalize_custom_skin(&bytes, cfg) {
                    return (SKIN_SIZE, SKIN_SIZE, rgba);
                }
                tracing::warn!(
                    path = %path.display(),
                    "Custom player skin PNG could not be decoded as a valid skin; falling back to procedural Explorer skin"
                );
            }
            Err(err) => {
                tracing::warn!(
                    path = %path.display(),
                    error = %err,
                    "Failed to read custom player skin file; falling back to procedural Explorer skin"
                );
            }
        }
    }

    (SKIN_SIZE, SKIN_SIZE, build_procedural_skin_rgba(cfg))
}

fn load_and_normalize_custom_skin(bytes: &[u8], cfg: &PlayerSkinConfig) -> Option<Vec<u8>> {
    let (w, h, src) = decode_custom_skin_png(bytes)?;
    if w == 0 || h == 0 || src.len() < (w as usize * h as usize * 4) {
        return None;
    }

    let mut canvas = paint_procedural_explorer_skin(cfg);

    if w == 64 && h == 64 {
        for y in 0..64u32 {
            for x in 0..64u32 {
                let px = sample_rgba(&src, w, x, y);
                let in_tessera_corner = is_tessera_accessory_corner(x, y);
                if !in_tessera_corner || px[3] >= 128 {
                    canvas.set_rgba(x, y, px);
                }
            }
        }
    } else if w == 64 && h == 32 {
        for y in 0..32u32 {
            for x in 0..64u32 {
                let px = sample_rgba(&src, w, x, y);
                let in_tessera_corner = is_tessera_accessory_corner(x, y);
                if !in_tessera_corner || px[3] >= 128 {
                    canvas.set_rgba(x, y, px);
                }
            }
        }
        copy_region_flip_x(&mut canvas, 0, 16, 16, 48, 16, 16);
        copy_region_flip_x(&mut canvas, 40, 16, 32, 48, 16, 16);
    } else {
        let is_half_height = w >= h * 2;
        let target_h = if is_half_height { 32u32 } else { 64u32 };
        for y in 0..target_h {
            let sy = (y * h) / target_h;
            for x in 0..64u32 {
                let sx = (x * w) / 64;
                let px = sample_rgba(&src, w, sx, sy);
                let in_tessera_corner = is_tessera_accessory_corner(x, y);
                if !in_tessera_corner || px[3] >= 128 {
                    canvas.set_rgba(x, y, px);
                }
            }
        }
        if is_half_height {
            copy_region_flip_x(&mut canvas, 0, 16, 16, 48, 16, 16);
            copy_region_flip_x(&mut canvas, 40, 16, 32, 48, 16, 16);
        }
    }

    synthesize_blink_face_from_head(&mut canvas, EyeStyle::Classic);

    ensure_opaque_region(&mut canvas, regions::HEAD_FRONT, cfg.skin_rgb);
    ensure_opaque_region(&mut canvas, regions::HEAD_LEFT, cfg.skin_rgb);
    ensure_opaque_region(&mut canvas, regions::HEAD_RIGHT, cfg.skin_rgb);
    ensure_opaque_region(&mut canvas, regions::HEAD_BACK, cfg.hair_rgb);
    ensure_opaque_region(&mut canvas, regions::HEAD_TOP, cfg.hair_rgb);
    ensure_opaque_region(&mut canvas, regions::HEAD_BOTTOM, cfg.skin_rgb);

    Some(canvas.pixels)
}

fn is_tessera_accessory_corner(x: u32, y: u32) -> bool {
    let in_rect = |r: SkinRegion| x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h;
    in_rect(regions::HEAD_BLINK_FACE)
        || in_rect(regions::SCARF_WEAVE)
        || in_rect(regions::HOOD_CLOTH)
        || in_rect(regions::BACKPACK_BEDROLL)
        || in_rect(regions::BACKPACK_BODY)
        || in_rect(regions::BACKPACK_SIDE)
        || in_rect(regions::LEATHER_STRAP)
        || in_rect(regions::GLOVE_PALM)
        || in_rect(regions::HAIR_SOLID)
        || in_rect(regions::BRAID_WEAVE)
}

fn sample_rgba(src: &[u8], w: u32, x: u32, y: u32) -> [u8; 4] {
    let i = ((y * w + x) * 4) as usize;
    [src[i], src[i + 1], src[i + 2], src[i + 3]]
}

fn copy_region_flip_x(
    canvas: &mut SkinCanvas,
    sx: u32,
    sy: u32,
    dx: u32,
    dy: u32,
    w: u32,
    h: u32,
) {
    let mut tmp = vec![[0u8; 4]; (w * h) as usize];
    for y in 0..h {
        for x in 0..w {
            tmp[(y * w + x) as usize] = canvas.get_rgba(sx + x, sy + y);
        }
    }
    for y in 0..h {
        for x in 0..w {
            let px = tmp[(y * w + (w - 1 - x)) as usize];
            canvas.set_rgba(dx + x, dy + y, px);
        }
    }
}

fn ensure_opaque_region(canvas: &mut SkinCanvas, r: SkinRegion, fallback: [u8; 3]) {
    for y in r.y..(r.y + r.h) {
        for x in r.x..(r.x + r.w) {
            let px = canvas.get_rgba(x, y);
            if px[3] < 200 {
                canvas.set_rgb(x, y, fallback);
            }
        }
    }
}

fn synthesize_blink_face_from_head(canvas: &mut SkinCanvas, eye_style: EyeStyle) {
    let hf = regions::HEAD_FRONT;
    let bf = regions::HEAD_BLINK_FACE;
    for dy in 0..8u32 {
        for dx in 0..8u32 {
            let px = canvas.get_rgba(hf.x + dx, hf.y + dy);
            canvas.set_rgba(bf.x + dx, bf.y + dy, px);
        }
    }
    if eye_style == EyeStyle::Visor {
        // Visor does not draw flesh eyelids over glass — softly dim the visor reflection instead!
        for dx in 1..7u32 {
            let px = canvas.get_rgba(bf.x + dx, bf.y + 3);
            canvas.set_rgb(bf.x + dx, bf.y + 3, shift_shade([px[0], px[1], px[2]], 0.78, 0.80, 0.84));
        }
        return;
    }
    let skin_ref = canvas.get_rgba(hf.x + 3, hf.y + 4);
    let skin_rgb = [skin_ref[0], skin_ref[1], skin_ref[2]];
    let lid_shade = shift_shade(skin_rgb, 0.84, 0.80, 0.78);
    let lash = shift_shade(skin_rgb, 0.36, 0.30, 0.28);
    for &ex in &[1u32, 2, 5, 6] {
        if eye_style == EyeStyle::Wide {
            canvas.set_rgb(bf.x + ex, bf.y + 2, skin_rgb);
        }
        canvas.set_rgb(bf.x + ex, bf.y + 3, lid_shade);
        canvas.set_rgb(bf.x + ex, bf.y + 4, lash);
    }
}

// ============================================================================
// 64×64 Pixel-Art Canvas & Free-RGB Hue-Shifted Shading Helpers
// ============================================================================

struct SkinCanvas {
    pixels: Vec<u8>,
}

impl SkinCanvas {
    fn new() -> Self {
        Self {
            pixels: vec![0u8; (SKIN_SIZE * SKIN_SIZE * 4) as usize],
        }
    }

    #[inline]
    fn get_rgba(&self, x: u32, y: u32) -> [u8; 4] {
        if x >= SKIN_SIZE || y >= SKIN_SIZE {
            return [0, 0, 0, 0];
        }
        let i = ((y * SKIN_SIZE + x) * 4) as usize;
        [
            self.pixels[i],
            self.pixels[i + 1],
            self.pixels[i + 2],
            self.pixels[i + 3],
        ]
    }

    #[inline]
    fn set_rgba(&mut self, x: u32, y: u32, rgba: [u8; 4]) {
        if x >= SKIN_SIZE || y >= SKIN_SIZE {
            return;
        }
        let i = ((y * SKIN_SIZE + x) * 4) as usize;
        self.pixels[i..i + 4].copy_from_slice(&rgba);
    }

    #[inline]
    fn set_rgb(&mut self, x: u32, y: u32, rgb: [u8; 3]) {
        self.set_rgba(x, y, [rgb[0], rgb[1], rgb[2], 255]);
    }

    fn fill_region(&mut self, r: SkinRegion, rgb: [u8; 3]) {
        for y in r.y..(r.y + r.h) {
            for x in r.x..(r.x + r.w) {
                self.set_rgb(x, y, rgb);
            }
        }
    }

    fn fill_region_rgba(&mut self, r: SkinRegion, rgba: [u8; 4]) {
        for y in r.y..(r.y + r.h) {
            for x in r.x..(r.x + r.w) {
                self.set_rgba(x, y, rgba);
            }
        }
    }
}

#[inline]
fn clamp_u8(v: f32) -> u8 {
    v.round().clamp(0.0, 255.0) as u8
}

/// Hue-shifted pixel-art shading (cooler deeper shadows, slightly warmer sunlit highlights!).
#[inline]
fn shift_shade(rgb: [u8; 3], fr: f32, fg: f32, fb: f32) -> [u8; 3] {
    [
        clamp_u8(rgb[0] as f32 * fr),
        clamp_u8(rgb[1] as f32 * fg),
        clamp_u8(rgb[2] as f32 * fb),
    ]
}

#[inline]
fn lerp_rgb(a: [u8; 3], b: [u8; 3], t: f32) -> [u8; 3] {
    let t = t.clamp(0.0, 1.0);
    [
        clamp_u8(a[0] as f32 + (b[0] as f32 - a[0] as f32) * t),
        clamp_u8(a[1] as f32 + (b[1] as f32 - a[1] as f32) * t),
        clamp_u8(a[2] as f32 + (b[2] as f32 - a[2] as f32) * t),
    ]
}

/// Gently lifts near-black colors slightly so 1px pixel-art folds stay legible without altering hue.
#[inline]
fn lift_floor(rgb: [u8; 3], min_luma: f32) -> [u8; 3] {
    let luma = 0.299 * rgb[0] as f32 + 0.587 * rgb[1] as f32 + 0.114 * rgb[2] as f32;
    if luma < min_luma {
        let boost = min_luma - luma;
        [
            clamp_u8(rgb[0] as f32 + boost * 0.85),
            clamp_u8(rgb[1] as f32 + boost * 0.92),
            clamp_u8(rgb[2] as f32 + boost * 1.00),
        ]
    } else {
        rgb
    }
}

struct Palette {
    skin_hi: [u8; 3],
    skin_mid: [u8; 3],
    skin_shade: [u8; 3],
    skin_blush: [u8; 3],

    hair_hi: [u8; 3],
    hair_mid: [u8; 3],
    hair_shade: [u8; 3],
    hair_dark: [u8; 3],

    eye_hi: [u8; 3],
    eye_mid: [u8; 3],
    eye_dark: [u8; 3],

    tunic_hi: [u8; 3],
    tunic_mid: [u8; 3],
    tunic_shade: [u8; 3],
    tunic_dark: [u8; 3],

    accent: [u8; 3],
    accent_hi: [u8; 3],
    accent_shade: [u8; 3],

    scarf_hi: [u8; 3],
    scarf_mid: [u8; 3],
    scarf_shade: [u8; 3],

    linen_hi: [u8; 3],
    linen_mid: [u8; 3],
    linen_shade: [u8; 3],

    leather_hi: [u8; 3],
    leather_mid: [u8; 3],
    leather_shade: [u8; 3],
    leather_dark: [u8; 3],

    bronze_hi: [u8; 3],
    bronze_mid: [u8; 3],
    bronze_shade: [u8; 3],

    trouser_hi: [u8; 3],
    trouser_mid: [u8; 3],
    trouser_shade: [u8; 3],

    canvas_hi: [u8; 3],
    canvas_mid: [u8; 3],
    canvas_shade: [u8; 3],
}

/// Derives a full hue-shifted pixel-art shading palette directly from `PlayerSkinConfig`'s
/// 8 unlimited custom RGB color channels (`skin_rgb`, `hair_rgb`, `eye_rgb`, `shirt_rgb`,
/// `trim_rgb`, `pants_rgb`, `boots_rgb`, `scarf_rgb`).
fn build_palette(cfg: &PlayerSkinConfig) -> Palette {
    let skin_mid = cfg.skin_rgb;
    let skin_hi = lerp_rgb(skin_mid, [255, 246, 236], 0.18);
    let skin_shade = shift_shade(skin_mid, 0.86, 0.82, 0.80);
    let skin_blush = lerp_rgb(skin_mid, [224, 118, 102], 0.22);

    let hair_mid = cfg.hair_rgb;
    let hair_hi = lerp_rgb(hair_mid, [246, 236, 218], 0.24);
    let hair_shade = shift_shade(hair_mid, 0.76, 0.75, 0.80);
    let hair_dark = shift_shade(hair_mid, 0.56, 0.56, 0.62);

    let eye_mid = cfg.eye_rgb;
    let eye_hi = lerp_rgb(eye_mid, [246, 252, 255], 0.34);
    let eye_dark = shift_shade(eye_mid, 0.42, 0.45, 0.50);

    let tunic_mid = lift_floor(cfg.shirt_rgb, 36.0);
    let tunic_hi = lerp_rgb(tunic_mid, [242, 246, 244], 0.24);
    let tunic_shade = shift_shade(tunic_mid, 0.76, 0.79, 0.84);
    let tunic_dark = shift_shade(tunic_mid, 0.56, 0.60, 0.66);

    let accent = cfg.trim_rgb;
    let accent_hi = lerp_rgb(accent, [252, 250, 244], 0.26);
    let accent_shade = shift_shade(accent, 0.72, 0.74, 0.78);

    let scarf_mid = lift_floor(cfg.scarf_rgb, 34.0);
    let scarf_hi = lerp_rgb(scarf_mid, [248, 244, 236], 0.26);
    let scarf_shade = shift_shade(scarf_mid, 0.72, 0.75, 0.80);

    let trouser_mid = lift_floor(cfg.pants_rgb, 32.0);
    let trouser_hi = lerp_rgb(trouser_mid, [204, 212, 218], 0.18);
    let trouser_shade = shift_shade(trouser_mid, 0.74, 0.76, 0.82);

    let leather_mid = lift_floor(cfg.boots_rgb, 36.0);
    let leather_hi = lerp_rgb(leather_mid, [242, 224, 198], 0.26);
    let leather_shade = shift_shade(leather_mid, 0.74, 0.70, 0.68);
    let leather_dark = shift_shade(leather_mid, 0.50, 0.48, 0.48);

    Palette {
        skin_hi,
        skin_mid,
        skin_shade,
        skin_blush,
        hair_hi,
        hair_mid,
        hair_shade,
        hair_dark,
        eye_hi,
        eye_mid,
        eye_dark,
        tunic_hi,
        tunic_mid,
        tunic_shade,
        tunic_dark,
        accent,
        accent_hi,
        accent_shade,
        scarf_hi,
        scarf_mid,
        scarf_shade,
        linen_hi: [238, 230, 212],
        linen_mid: [216, 204, 180],
        linen_shade: [176, 162, 138],
        leather_hi,
        leather_mid,
        leather_shade,
        leather_dark,
        bronze_hi: [228, 188, 118],
        bronze_mid: [186, 144, 82],
        bronze_shade: [134, 98, 52],
        trouser_hi,
        trouser_mid,
        trouser_shade,
        canvas_hi: [98, 92, 78],
        canvas_mid: [78, 72, 62],
        canvas_shade: [58, 54, 46],
    }
}

fn paint_procedural_explorer_skin(cfg: &PlayerSkinConfig) -> SkinCanvas {
    let mut c = SkinCanvas::new();
    let p = build_palette(cfg);

    paint_head_and_hair(&mut c, &p, cfg.hair_style, cfg.eye_style);
    paint_torso(&mut c, &p, cfg.outfit_style);
    paint_arm(&mut c, &p, cfg.outfit_style, true);
    paint_arm(&mut c, &p, cfg.outfit_style, false);
    paint_leg(&mut c, &p, cfg.outfit_style, true);
    paint_leg(&mut c, &p, cfg.outfit_style, false);
    paint_accessories(&mut c, &p);

    c
}

/// Directional vertical hair strand shading (grouped 2–3 px locks with a soft crown sheen band —
/// completely replaces noisy `% 2` / `% 3` checkerboard dithering!).
#[inline]
fn directional_hair_strand(p: &Palette, dx: u32, dy: u32) -> [u8; 3] {
    if dy == 7 {
        return p.hair_dark;
    }
    // Soft crown highlight ribbon across upper locks (`dy = 1..=2`)
    if (dy == 1 || dy == 2) && matches!(dx, 1 | 2 | 4 | 5) {
        return p.hair_hi;
    }
    // Gentle vertical lock partings at `dx = 0, 3, 6, 7`
    if dx == 0 || dx == 7 {
        return if dy <= 2 { p.hair_mid } else { p.hair_shade };
    }
    if dx == 3 {
        return if dy <= 1 { p.hair_mid } else { p.hair_shade };
    }
    if dx == 6 && dy >= 4 {
        return p.hair_shade;
    }
    if dy == 6 && matches!(dx, 2 | 5) {
        return p.hair_shade;
    }
    p.hair_mid
}

fn paint_head_and_hair(
    c: &mut SkinCanvas,
    p: &Palette,
    style: HairStyle,
    eye_style: EyeStyle,
) {
    // 1. Head Top (smooth grouped crown swirl & directional hair flow — zero checkerboard!)
    let ht = regions::HEAD_TOP;
    for dy in 0..8u32 {
        for dx in 0..8u32 {
            let col = match style {
                HairStyle::None => {
                    if dx == 0 || dx == 7 || dy == 0 || dy == 7 {
                        p.skin_shade
                    } else if (2..=5).contains(&dx) && (2..=5).contains(&dy) {
                        p.skin_hi
                    } else {
                        p.skin_mid
                    }
                }
                HairStyle::Hooded => {
                    if dx == 0 || dx == 7 || dy == 0 || dy == 7 {
                        p.tunic_shade
                    } else if (2..=5).contains(&dx) && (2..=4).contains(&dy) {
                        p.tunic_hi
                    } else {
                        p.tunic_mid
                    }
                }
                HairStyle::Spiky => {
                    if dx == 0 || dx == 7 || dy == 7 {
                        p.hair_shade
                    } else if (1..=3).contains(&dy) && matches!(dx, 1 | 2 | 4 | 5) {
                        p.hair_hi
                    } else if dx == 3 && dy >= 4 {
                        p.hair_shade
                    } else {
                        p.hair_mid
                    }
                }
                _ => {
                    if dy == 0 || dy == 7 || dx == 0 || dx == 7 {
                        p.hair_shade
                    } else if (2..=3).contains(&dy) && (2..=5).contains(&dx) {
                        p.hair_hi
                    } else if dx == 3 && (4..=6).contains(&dy) {
                        p.hair_shade
                    } else {
                        p.hair_mid
                    }
                }
            };
            c.set_rgb(ht.x + dx, ht.y + dy, col);
        }
    }

    // 2. Head Bottom (clean warm skin across dy=0..=5, nape hair shadow only on dy=6..=7)
    let hb = regions::HEAD_BOTTOM;
    for dy in 0..8u32 {
        for dx in 0..8u32 {
            let col = if dy >= 6 && style != HairStyle::None {
                p.hair_dark
            } else if dx == 0 || dx == 7 || dy == 0 {
                p.skin_shade
            } else {
                p.skin_mid
            };
            c.set_rgb(hb.x + dx, hb.y + dy, col);
        }
    }

    // 3. Head Front (8×8 clean, charismatic expressive face — zero snout stain, zero painted glasses!)
    let hf = regions::HEAD_FRONT;
    for dy in 0..8u32 {
        for dx in 0..8u32 {
            let base = if dy == 7 || dx == 0 || dx == 7 {
                p.skin_shade
            } else if dy == 1 && (2..=5).contains(&dx) {
                p.skin_hi
            } else {
                p.skin_mid
            };
            c.set_rgb(hf.x + dx, hf.y + dy, base);
        }
    }

    // Forehead hairline based on HairStyle (clean bare skin for `HairStyle::None`!)
    if style != HairStyle::None {
        for dx in 0..8u32 {
            let fringe = match style {
                HairStyle::Hooded => p.tunic_dark,
                HairStyle::ShortCrop => if (2..=5).contains(&dx) { p.hair_mid } else { p.hair_shade },
                HairStyle::Spiky => {
                    if matches!(dx, 1 | 2 | 5) {
                        p.hair_hi
                    } else if dx == 0 || dx == 7 {
                        p.hair_shade
                    } else {
                        p.hair_mid
                    }
                }
                _ => {
                    if matches!(dx, 2 | 3 | 5) {
                        p.hair_hi
                    } else if dx == 0 || dx == 7 {
                        p.hair_shade
                    } else {
                        p.hair_mid
                    }
                }
            };
            c.set_rgb(hf.x + dx, hf.y, fringe);
        }
    }
    match style {
        HairStyle::None => {}
        HairStyle::Windswept => {
            c.set_rgb(hf.x, hf.y + 1, p.hair_shade);
            c.set_rgb(hf.x + 1, hf.y + 1, p.hair_mid);
            c.set_rgb(hf.x + 2, hf.y + 1, p.hair_hi);
            c.set_rgb(hf.x + 6, hf.y + 1, p.hair_mid);
            c.set_rgb(hf.x + 7, hf.y + 1, p.hair_shade);
            c.set_rgb(hf.x, hf.y + 2, p.hair_shade);
            c.set_rgb(hf.x + 7, hf.y + 2, p.hair_shade);
        }
        HairStyle::Spiky => {
            c.set_rgb(hf.x, hf.y + 1, p.hair_shade);
            c.set_rgb(hf.x + 1, hf.y + 1, p.hair_hi);
            c.set_rgb(hf.x + 2, hf.y + 1, p.hair_mid);
            c.set_rgb(hf.x + 5, hf.y + 1, p.hair_hi);
            c.set_rgb(hf.x + 6, hf.y + 1, p.hair_mid);
            c.set_rgb(hf.x + 7, hf.y + 1, p.hair_shade);
        }
        HairStyle::ShortCrop => {
            c.set_rgb(hf.x, hf.y + 1, p.hair_shade);
            c.set_rgb(hf.x + 7, hf.y + 1, p.hair_shade);
        }
        HairStyle::LongCloak | HairStyle::Braided => {
            for dy in 1..=6u32 {
                let lock = if dy <= 2 {
                    p.hair_mid
                } else if dy <= 5 {
                    p.hair_shade
                } else {
                    p.hair_dark
                };
                c.set_rgb(hf.x, hf.y + dy, lock);
                c.set_rgb(hf.x + 7, hf.y + dy, lock);
            }
            c.set_rgb(hf.x + 1, hf.y + 1, p.hair_mid);
            c.set_rgb(hf.x + 6, hf.y + 1, p.hair_mid);
        }
        HairStyle::Hooded => {
            for dy in 0..8u32 {
                c.set_rgb(hf.x, hf.y + dy, p.tunic_dark);
                c.set_rgb(hf.x + 7, hf.y + dy, p.tunic_dark);
            }
            for dx in 1..7u32 {
                c.set_rgb(hf.x + dx, hf.y + 1, p.skin_shade);
            }
        }
    }

    // Paint eyes according to `EyeStyle`!
    let brow = p.hair_dark;
    let sclera_hi = [244, 245, 242];
    let sclera_lo = [212, 218, 222];
    match eye_style {
        EyeStyle::Classic => {
            for &bx in &[1u32, 2, 5, 6] {
                c.set_rgb(hf.x + bx, hf.y + 2, brow);
            }
            c.set_rgb(hf.x + 1, hf.y + 3, sclera_hi);
            c.set_rgb(hf.x + 1, hf.y + 4, sclera_lo);
            c.set_rgb(hf.x + 2, hf.y + 3, p.eye_dark);
            c.set_rgb(hf.x + 2, hf.y + 4, p.eye_hi);
            c.set_rgb(hf.x + 6, hf.y + 3, sclera_hi);
            c.set_rgb(hf.x + 6, hf.y + 4, sclera_lo);
            c.set_rgb(hf.x + 5, hf.y + 3, p.eye_dark);
            c.set_rgb(hf.x + 5, hf.y + 4, p.eye_hi);
        }
        EyeStyle::Wide => {
            // Luminous expressive 2×3 stylized eyes with crisp specular catchlight!
            c.set_rgb(hf.x + 1, hf.y + 1, brow);
            c.set_rgb(hf.x + 2, hf.y + 1, brow);
            c.set_rgb(hf.x + 5, hf.y + 1, brow);
            c.set_rgb(hf.x + 6, hf.y + 1, brow);

            c.set_rgb(hf.x + 1, hf.y + 2, sclera_hi);
            c.set_rgb(hf.x + 1, hf.y + 3, p.eye_mid);
            c.set_rgb(hf.x + 1, hf.y + 4, sclera_lo);
            c.set_rgb(hf.x + 2, hf.y + 2, p.eye_dark);
            c.set_rgb(hf.x + 2, hf.y + 3, p.eye_hi);
            c.set_rgb(hf.x + 2, hf.y + 4, p.eye_mid);

            c.set_rgb(hf.x + 6, hf.y + 2, sclera_hi);
            c.set_rgb(hf.x + 6, hf.y + 3, p.eye_mid);
            c.set_rgb(hf.x + 6, hf.y + 4, sclera_lo);
            c.set_rgb(hf.x + 5, hf.y + 2, p.eye_dark);
            c.set_rgb(hf.x + 5, hf.y + 3, p.eye_hi);
            c.set_rgb(hf.x + 5, hf.y + 4, p.eye_mid);
        }
        EyeStyle::Determined => {
            // Sharp angled brows + focused eyes preserving the colored iris cleanly on `dy=4`!
            let brow_outer = p.hair_shade;
            let brow_bridge = lerp_rgb(p.skin_mid, p.skin_shade, 0.35);
            c.set_rgb(hf.x + 1, hf.y + 2, brow_outer);
            c.set_rgb(hf.x + 2, hf.y + 2, brow);
            c.set_rgb(hf.x + 3, hf.y + 2, brow_bridge);
            c.set_rgb(hf.x + 4, hf.y + 2, brow_bridge);
            c.set_rgb(hf.x + 5, hf.y + 2, brow);
            c.set_rgb(hf.x + 6, hf.y + 2, brow_outer);

            let lower_sclera = lerp_rgb(sclera_lo, p.skin_mid, 0.30);
            c.set_rgb(hf.x + 1, hf.y + 3, sclera_hi);
            c.set_rgb(hf.x + 2, hf.y + 3, p.eye_dark);
            c.set_rgb(hf.x + 1, hf.y + 4, lower_sclera);
            c.set_rgb(hf.x + 2, hf.y + 4, p.eye_mid);

            c.set_rgb(hf.x + 6, hf.y + 3, sclera_hi);
            c.set_rgb(hf.x + 5, hf.y + 3, p.eye_dark);
            c.set_rgb(hf.x + 6, hf.y + 4, lower_sclera);
            c.set_rgb(hf.x + 5, hf.y + 4, p.eye_mid);
        }
        EyeStyle::Visor => {
            // Sleek shaded goggles / visor band tinted by `eye_rgb` & `trim_rgb`!
            let frame = shift_shade(p.accent, 0.42, 0.45, 0.48);
            for dx in 0..8u32 {
                c.set_rgb(hf.x + dx, hf.y + 2, if dx == 0 || dx == 7 { frame } else { p.accent });
                c.set_rgb(hf.x + dx, hf.y + 4, frame);
            }
            c.set_rgb(hf.x, hf.y + 3, frame);
            c.set_rgb(hf.x + 7, hf.y + 3, frame);
            for dx in 1..7u32 {
                let lens = match dx {
                    1 | 2 => p.eye_hi,
                    3 => lerp_rgb(p.eye_hi, [252, 255, 255], 0.45),
                    4 | 5 => p.eye_mid,
                    _ => p.eye_dark,
                };
                c.set_rgb(hf.x + dx, hf.y + 3, lens);
            }
        }
    }

    // Clean nose bridge (`dx=3` subtle highlight on `dy=3..=4`), soft under-nose tone on `dy=5`,
    // gentle rosy cheeks at `(1,5)` & `(6,5)`, and warm natural mouth on `dy=6` (NO dark 2x2 stain!).
    if eye_style != EyeStyle::Visor {
        c.set_rgb(hf.x + 3, hf.y + 3, p.skin_hi);
        c.set_rgb(hf.x + 4, hf.y + 3, p.skin_mid);
        c.set_rgb(hf.x + 3, hf.y + 4, p.skin_hi);
        c.set_rgb(hf.x + 4, hf.y + 4, p.skin_mid);
    }
    let soft_nose_under = lerp_rgb(p.skin_mid, p.skin_shade, 0.40);
    let soft_cheek = lerp_rgb(p.skin_mid, [238, 148, 134], 0.14);
    let warm_mouth_l = lerp_rgb(p.skin_mid, [188, 112, 100], 0.28);
    let warm_mouth_r = lerp_rgb(p.skin_mid, [196, 116, 102], 0.32);
    c.set_rgb(hf.x + 3, hf.y + 5, soft_nose_under);
    c.set_rgb(hf.x + 4, hf.y + 5, soft_nose_under);
    c.set_rgb(hf.x + 1, hf.y + 5, soft_cheek);
    c.set_rgb(hf.x + 6, hf.y + 5, soft_cheek);
    c.set_rgb(hf.x + 3, hf.y + 6, warm_mouth_l);
    c.set_rgb(hf.x + 4, hf.y + 6, warm_mouth_r);

    // Note: 3D spectacles are rendered cleanly as thin metallic geometry in `avatar.rs`,
    // so we intentionally leave `HEAD_FRONT` and `HEAD_LEFT/RIGHT` free of dark painted glass smudges!
    synthesize_blink_face_from_head(c, eye_style);

    // 4. Head Sides (clean skin + subtle ear contour for `HairStyle::None`; directional hair/hood otherwise)
    for &(reg, face_is_right_edge) in &[(regions::HEAD_RIGHT, true), (regions::HEAD_LEFT, false)] {
        for dy in 0..8u32 {
            for dx in 0..8u32 {
                let toward_face = if face_is_right_edge { dx } else { 7 - dx };
                let col = if style == HairStyle::None {
                    if (toward_face == 4 || toward_face == 5) && (dy == 4 || dy == 5) {
                        if dy == 4 && toward_face == 4 { p.skin_shade } else { p.skin_hi }
                    } else if dy == 7 || toward_face == 0 {
                        p.skin_shade
                    } else {
                        p.skin_mid
                    }
                } else if style == HairStyle::Hooded {
                    if toward_face >= 6 && (2..=6).contains(&dy) {
                        p.tunic_dark
                    } else if (1..=3).contains(&dy) && (2..=5).contains(&toward_face) {
                        p.tunic_hi
                    } else if dy == 7 || toward_face == 0 {
                        p.tunic_shade
                    } else {
                        p.tunic_mid
                    }
                } else {
                    let is_hair = dy <= 2
                        || (toward_face <= 2 && dy <= 6)
                        || (toward_face == 3 && dy <= 4)
                        || (matches!(style, HairStyle::LongCloak | HairStyle::Braided)
                            && toward_face <= 4)
                        || (style == HairStyle::Spiky
                            && ((toward_face <= 3 && dy <= 5) || (toward_face == 4 && dy <= 3)))
                        || (toward_face == 6 && dy == 3);
                    if is_hair {
                        if dy == 1 && (1..=5).contains(&toward_face) {
                            p.hair_hi
                        } else if dy >= 5 || toward_face == 0 || (toward_face == 3 && dy >= 3) {
                            p.hair_shade
                        } else {
                            p.hair_mid
                        }
                    } else if (toward_face == 4 || toward_face == 5) && (dy == 4 || dy == 5) {
                        if dy == 4 && toward_face == 4 { p.skin_shade } else { p.skin_hi }
                    } else if dy == 7 {
                        p.skin_shade
                    } else {
                        p.skin_mid
                    }
                };
                c.set_rgb(reg.x + dx, reg.y + dy, col);
            }
        }
    }

    // 5. Head Back (smooth directional hair strands — zero `% 2`/`% 3`/`% 5` dithering!)
    let hbk = regions::HEAD_BACK;
    for dy in 0..8u32 {
        for dx in 0..8u32 {
            let col = if style == HairStyle::None {
                if dx == 0 || dx == 7 || dy == 7 {
                    p.skin_shade
                } else {
                    p.skin_mid
                }
            } else if style == HairStyle::Hooded {
                if dx == 0 || dx == 7 || dy == 7 {
                    p.tunic_shade
                } else if (2..=5).contains(&dx) && (1..=4).contains(&dy) {
                    p.tunic_hi
                } else {
                    p.tunic_mid
                }
            } else if style == HairStyle::ShortCrop && dy == 7 {
                p.skin_shade
            } else if style == HairStyle::Braided && (3..=4).contains(&dx) && dy >= 2 {
                if dy == 6 {
                    p.leather_hi
                } else if dy == 7 {
                    p.hair_dark
                } else if (dy == 2 && dx == 3) || (dy == 4 && dx == 4) {
                    p.hair_hi
                } else if (dy == 3 && dx == 3) || (dy == 5 && dx == 4) {
                    p.hair_shade
                } else {
                    p.hair_mid
                }
            } else {
                directional_hair_strand(p, dx, dy)
            };
            c.set_rgb(hbk.x + dx, hbk.y + dy, col);
        }
    }

    // 6. Hair Overlay Layer (`x = 32..64, y = 0..16`, fully transparent for `HairStyle::None`!)
    c.fill_region_rgba(regions::HAIR_TOP, [0, 0, 0, 0]);
    c.fill_region_rgba(regions::HAIR_BOTTOM, [0, 0, 0, 0]);
    c.fill_region_rgba(regions::HAIR_FRONT, [0, 0, 0, 0]);
    c.fill_region_rgba(regions::HAIR_BACK, [0, 0, 0, 0]);
    c.fill_region_rgba(regions::HAIR_LEFT, [0, 0, 0, 0]);
    c.fill_region_rgba(regions::HAIR_RIGHT, [0, 0, 0, 0]);

    if style == HairStyle::None {
        return;
    }

    let htop = regions::HAIR_TOP;
    for dy in 0..8u32 {
        for dx in 0..8u32 {
            let col = if style == HairStyle::Hooded {
                if dx == 0 || dx == 7 || dy == 0 || dy == 7 {
                    p.tunic_shade
                } else if (2..=5).contains(&dx) && (2..=4).contains(&dy) {
                    p.tunic_hi
                } else {
                    p.tunic_mid
                }
            } else if dx == 0 || dx == 7 || dy == 0 || dy == 7 {
                p.hair_shade
            } else if (2..=3).contains(&dy) && (2..=5).contains(&dx) {
                p.hair_hi
            } else {
                p.hair_mid
            };
            c.set_rgb(htop.x + dx, htop.y + dy, col);
        }
    }
    let hf_ov = regions::HAIR_FRONT;
    for dx in 0..8u32 {
        let band_h = match style {
            HairStyle::Windswept => [3u32, 3, 2, 2, 1, 2, 3, 2][dx as usize],
            HairStyle::Spiky => [3u32, 2, 3, 1, 2, 3, 2, 3][dx as usize],
            HairStyle::ShortCrop => [2u32, 1, 1, 1, 1, 1, 1, 2][dx as usize],
            HairStyle::LongCloak => [6u32, 2, 2, 1, 1, 2, 2, 6][dx as usize],
            HairStyle::Braided => [5u32, 2, 1, 1, 1, 1, 2, 5][dx as usize],
            HairStyle::Hooded => [7u32, 2, 1, 1, 1, 1, 2, 7][dx as usize],
            HairStyle::None => 0,
        };
        for dy in 0..band_h {
            let col = if style == HairStyle::Hooded {
                if dy == band_h - 1 { p.accent } else { p.tunic_hi }
            } else if dy == 0 && matches!(dx, 1 | 2 | 5 | 6) {
                p.hair_hi
            } else if dy == band_h - 1 {
                p.hair_shade
            } else {
                p.hair_mid
            };
            c.set_rgb(hf_ov.x + dx, hf_ov.y + dy, col);
        }
    }
    let hbk_ov = regions::HAIR_BACK;
    for dy in 0..7u32 {
        for dx in 0..8u32 {
            if style == HairStyle::ShortCrop && dy >= 5 {
                continue;
            }
            let col = if style == HairStyle::Hooded {
                if dy == 6 { p.tunic_shade } else if dy <= 2 && (2..=5).contains(&dx) { p.tunic_hi } else { p.tunic_mid }
            } else {
                directional_hair_strand(p, dx, dy)
            };
            c.set_rgb(hbk_ov.x + dx, hbk_ov.y + dy, col);
        }
    }
    for &(ov, face_right) in &[(regions::HAIR_RIGHT, true), (regions::HAIR_LEFT, false)] {
        for dy in 0..7u32 {
            for dx in 0..8u32 {
                let tf = if face_right { dx } else { 7 - dx };
                let show = if style == HairStyle::Hooded {
                    tf <= 6
                } else {
                    dy <= 2 || (tf <= 3 && dy <= 5) || (style == HairStyle::LongCloak && tf <= 5)
                };
                if show {
                    let col = if style == HairStyle::Hooded {
                        if tf == 6 { p.accent } else if dy <= 2 && tf <= 4 { p.tunic_hi } else { p.tunic_mid }
                    } else if dy == 1 && (1..=5).contains(&tf) {
                        p.hair_hi
                    } else if dy >= 5 || tf == 0 {
                        p.hair_shade
                    } else {
                        p.hair_mid
                    };
                    c.set_rgb(ov.x + dx, ov.y + dy, col);
                }
            }
        }
    }
}

fn paint_torso(c: &mut SkinCanvas, p: &Palette, outfit: OutfitStyle) {
    c.fill_region(regions::TORSO_TOP, p.tunic_hi);
    if outfit != OutfitStyle::MinimalSolid && outfit != OutfitStyle::PlateArmor {
        for dx in 2..6u32 {
            for dy in 1..3u32 {
                c.set_rgb(regions::TORSO_TOP.x + dx, regions::TORSO_TOP.y + dy, p.linen_mid);
            }
        }
    }
    c.fill_region(regions::TORSO_BOTTOM, p.tunic_dark);

    let tf = regions::TORSO_FRONT;
    let tb = regions::TORSO_BACK;

    match outfit {
        OutfitStyle::ExplorerTunic => {
            for dy in 0..12u32 {
                for dx in 0..8u32 {
                    let mut col = if dx == 0 || dx == 7 {
                        p.tunic_shade
                    } else if (dx == 2 || dx == 5) && (2..=7).contains(&dy) {
                        p.tunic_hi
                    } else if dy == 7 || dy == 10 {
                        p.tunic_shade
                    } else {
                        p.tunic_mid
                    };

                    if dy == 0 && (2..=5).contains(&dx) {
                        col = p.linen_hi;
                    } else if dy == 1 && (2..=5).contains(&dx) {
                        col = if dx == 2 || dx == 5 { p.linen_shade } else { p.linen_mid };
                    } else if dy == 2 && (3..=4).contains(&dx) {
                        col = p.linen_mid;
                    } else if dy == 3 && (3..=4).contains(&dx) {
                        col = p.linen_shade;
                    }

                    if (dy == 1 || dy == 2) && (dx == 1 || dx == 6) {
                        col = p.accent;
                    } else if (3..=7).contains(&dy) && (dx == 3 || dx == 4) {
                        col = if dx == 3 { p.accent } else { p.tunic_dark };
                    } else if dy == 11 {
                        col = if dx % 2 == 0 { p.accent_hi } else { p.accent };
                    }

                    let diag = (dx as i32) - (dy as i32);
                    if (1..=8).contains(&dy) && (diag == 0 || diag == 1) {
                        col = if diag == 0 { p.leather_hi } else { p.leather_mid };
                    }
                    if (dx == 4 || dx == 5) && (dy == 4 || dy == 5) {
                        col = if dx == 4 && dy == 4 {
                            p.bronze_hi
                        } else if dx == 5 && dy == 5 {
                            p.bronze_shade
                        } else {
                            p.bronze_mid
                        };
                    }

                    if dy == 8 {
                        col = p.leather_hi;
                    } else if dy == 9 {
                        col = p.leather_shade;
                    }
                    if (dy == 8 || dy == 9) && (dx == 3 || dx == 4) {
                        col = if dy == 8 && dx == 3 {
                            p.bronze_hi
                        } else if dy == 9 && dx == 4 {
                            p.bronze_shade
                        } else {
                            p.bronze_mid
                        };
                    }
                    c.set_rgb(tf.x + dx, tf.y + dy, col);
                }
            }
            for dy in 0..12u32 {
                for dx in 0..8u32 {
                    let mut col = if dx == 0 || dx == 7 {
                        p.tunic_shade
                    } else if dy <= 2 {
                        p.tunic_hi
                    } else if dy == 3 {
                        p.tunic_dark
                    } else if dx == 3 || dx == 4 {
                        p.tunic_shade
                    } else {
                        p.tunic_mid
                    };
                    let diag = (7 - dx as i32) - (dy as i32);
                    if (1..=8).contains(&dy) && (diag == 0 || diag == 1) {
                        col = p.leather_mid;
                    }
                    if dy == 8 {
                        col = p.leather_mid;
                    } else if dy == 9 {
                        col = p.leather_shade;
                    } else if dy == 11 {
                        col = p.accent;
                    }
                    c.set_rgb(tb.x + dx, tb.y + dy, col);
                }
            }
        }
        OutfitStyle::RangerCloak => {
            // Layered forest mantle over shoulders + angled chest sash in `trim_rgb`!
            for dy in 0..12u32 {
                for dx in 0..8u32 {
                    let mut col = if dy <= 3 {
                        // Draped mantle capelet
                        if dy == 3 { p.accent } else if dx == 0 || dx == 7 { p.tunic_dark } else { p.tunic_hi }
                    } else if dx == 0 || dx == 7 {
                        p.tunic_dark
                    } else {
                        p.tunic_shade
                    };
                    // Layered diagonal sash in `trim_rgb`
                    let diag = (dx as i32) + (dy as i32);
                    if (4..=9).contains(&dy) && (diag == 8 || diag == 9) {
                        col = if diag == 8 { p.accent_hi } else { p.accent };
                    }
                    if dy == 8 || dy == 9 {
                        col = if dx == 3 || dx == 4 { p.bronze_hi } else { p.leather_dark };
                    } else if dy == 11 {
                        col = p.accent_shade;
                    }
                    c.set_rgb(tf.x + dx, tf.y + dy, col);
                }
            }
            for dy in 0..12u32 {
                for dx in 0..8u32 {
                    let col = if dy <= 5 {
                        if dy == 5 {
                            p.accent
                        } else if dy <= 2 && (2..=5).contains(&dx) {
                            p.tunic_hi
                        } else {
                            p.tunic_mid
                        }
                    } else if dx == 0 || dx == 7 {
                        p.tunic_dark
                    } else if dy == 11 {
                        p.accent_shade
                    } else {
                        p.tunic_shade
                    };
                    c.set_rgb(tb.x + dx, tb.y + dy, col);
                }
            }
        }
        OutfitStyle::StripedJersey => {
            // Crisp horizontal knit stripes alternating `shirt_rgb` & `trim_rgb`!
            for &(reg, is_front) in &[(tf, true), (tb, false)] {
                for dy in 0..12u32 {
                    for dx in 0..8u32 {
                        let stripe = (dy / 2) % 2 == 1;
                        let mut col = if stripe {
                            if dx == 0 || dx == 7 { p.accent_shade } else if dy % 2 == 0 { p.accent_hi } else { p.accent }
                        } else if dx == 0 || dx == 7 {
                            p.tunic_shade
                        } else if dy % 2 == 0 {
                            p.tunic_hi
                        } else {
                            p.tunic_mid
                        };
                        if is_front && dy == 0 && (2..=5).contains(&dx) {
                            col = p.accent_hi; // crew collar
                        }
                        if dy == 10 {
                            col = p.leather_mid; // clean canvas belt
                        } else if dy == 11 {
                            col = p.tunic_shade;
                        }
                        c.set_rgb(reg.x + dx, reg.y + dy, col);
                    }
                }
            }
        }
        OutfitStyle::PlateArmor => {
            // Shaded riveted breastplate + bright chest ridge + `trim_rgb` crest/filigree!
            for dy in 0..12u32 {
                for dx in 0..8u32 {
                    let mut col = if dx == 0 || dx == 7 || dy == 0 || dy == 11 {
                        p.tunic_dark
                    } else if dx == 1 || dx == 6 {
                        p.tunic_shade
                    } else if dy == 1 || dy == 2 || (dx == 3 && dy <= 6) {
                        p.tunic_hi // forged specular bevel
                    } else {
                        p.tunic_mid
                    };
                    // Rivets & chest crest emblem in `trim_rgb`
                    if (dy == 1 && (dx == 1 || dx == 6)) || (dy == 7 && (dx == 1 || dx == 6)) {
                        col = p.accent_hi;
                    } else if (dy == 3 || dy == 4) && (dx == 3 || dx == 4) {
                        col = if dy == 3 && dx == 3 { p.accent_hi } else { p.accent };
                    } else if dy == 5 && (dx == 3 || dx == 4) {
                        col = p.accent_shade;
                    } else if dy == 8 {
                        col = p.accent; // armored waist fauld trim
                    } else if dy == 9 {
                        col = p.leather_dark;
                    } else if dy == 10 {
                        col = if dx % 2 == 0 { p.tunic_hi } else { p.tunic_shade };
                    }
                    c.set_rgb(tf.x + dx, tf.y + dy, col);
                }
            }
            for dy in 0..12u32 {
                for dx in 0..8u32 {
                    let col = if dx == 0 || dx == 7 || dy == 11 {
                        p.tunic_dark
                    } else if dy == 8 {
                        p.accent
                    } else if dx == 3 || dx == 4 {
                        p.tunic_hi
                    } else if dy == 4 || dy == 9 {
                        p.tunic_shade
                    } else {
                        p.tunic_mid
                    };
                    c.set_rgb(tb.x + dx, tb.y + dy, col);
                }
            }
        }
        OutfitStyle::BotanistApron => {
            // Layered warm linen/trim craft apron over `shirt_rgb` tunic + stitched pocket!
            for dy in 0..12u32 {
                for dx in 0..8u32 {
                    let mut col = if dx == 0 || dx == 7 { p.tunic_shade } else { p.tunic_mid };
                    if dy == 0 && (2..=5).contains(&dx) {
                        col = p.linen_hi;
                    }
                    // Apron shoulder straps (`dx = 2, 5` for `dy = 0..3`)
                    if dy <= 2 && (dx == 2 || dx == 5) {
                        col = p.leather_hi;
                    }
                    // Apron bib & skirt (`dx = 1..=6, dy = 3..=11`)
                    if (3..=11).contains(&dy) && (1..=6).contains(&dx) {
                        col = if dx == 1 || dx == 6 || dy == 11 {
                            p.linen_shade
                        } else if dy == 3 {
                            p.accent
                        } else if dy == 4 {
                            p.linen_hi
                        } else {
                            p.linen_mid
                        };
                    }
                    // Stitched front craft pocket + tucked botanical leaf accent
                    if (6..=9).contains(&dy) && (2..=5).contains(&dx) {
                        col = if dy == 6 {
                            p.leather_hi
                        } else if dy == 9 || dx == 2 || dx == 5 {
                            p.leather_shade
                        } else if dy == 7 && dx == 4 {
                            p.accent_hi // tucked sprig/tool highlight
                        } else {
                            p.leather_mid
                        };
                    }
                    c.set_rgb(tf.x + dx, tf.y + dy, col);
                }
            }
            for dy in 0..12u32 {
                for dx in 0..8u32 {
                    let col = if dy == 7 {
                        p.linen_mid // tied apron bow across back
                    } else if dy == 8 && (3..=4).contains(&dx) {
                        p.linen_hi
                    } else if dx == 0 || dx == 7 {
                        p.tunic_shade
                    } else {
                        p.tunic_mid
                    };
                    c.set_rgb(tb.x + dx, tb.y + dy, col);
                }
            }
        }
        OutfitStyle::MinimalSolid => {
            // Ultra-clean softly shaded solid canvas — ideal for pixel artists!
            for &reg in &[tf, tb] {
                for dy in 0..12u32 {
                    for dx in 0..8u32 {
                        let col = if dx == 0 || dx == 7 || dy == 11 {
                            p.tunic_shade
                        } else if dy == 0 {
                            p.tunic_hi
                        } else {
                            p.tunic_mid
                        };
                        c.set_rgb(reg.x + dx, reg.y + dy, col);
                    }
                }
            }
        }
    }

    // Left & Right Torso Sides (4×12) harmonized to active `OutfitStyle`
    for &(reg, has_satchel) in &[(regions::TORSO_RIGHT, true), (regions::TORSO_LEFT, false)] {
        for dy in 0..12u32 {
            for dx in 0..4u32 {
                let mut col = if outfit == OutfitStyle::StripedJersey && (dy / 2) % 2 == 1 {
                    if dx == 0 || dx == 3 { p.accent_shade } else { p.accent }
                } else if dx == 0 || dx == 3 {
                    p.tunic_shade
                } else {
                    p.tunic_mid
                };
                if outfit != OutfitStyle::MinimalSolid {
                    if dy == 8 {
                        col = if outfit == OutfitStyle::PlateArmor { p.accent } else { p.leather_hi };
                    } else if dy == 9 {
                        col = p.leather_shade;
                    } else if dy == 11 && outfit == OutfitStyle::ExplorerTunic {
                        col = p.accent;
                    }
                    if has_satchel && outfit == OutfitStyle::ExplorerTunic && (9..=11).contains(&dy) && (1..=2).contains(&dx) {
                        col = if dy == 9 { p.bronze_hi } else { p.leather_hi };
                    }
                }
                c.set_rgb(reg.x + dx, reg.y + dy, col);
            }
        }
    }
}

fn paint_arm(c: &mut SkinCanvas, p: &Palette, outfit: OutfitStyle, is_right: bool) {
    let (top, bot, right, front, left, back) = if is_right {
        (
            regions::R_ARM_TOP,
            regions::R_ARM_BOTTOM,
            regions::R_ARM_RIGHT,
            regions::R_ARM_FRONT,
            regions::R_ARM_LEFT,
            regions::R_ARM_BACK,
        )
    } else {
        (
            regions::L_ARM_TOP,
            regions::L_ARM_BOTTOM,
            regions::L_ARM_RIGHT,
            regions::L_ARM_FRONT,
            regions::L_ARM_LEFT,
            regions::L_ARM_BACK,
        )
    };

    for dy in 0..4u32 {
        for dx in 0..4u32 {
            let col = if dx == 0 || dx == 3 || dy == 0 || dy == 3 {
                p.tunic_shade
            } else {
                p.tunic_hi
            };
            c.set_rgb(top.x + dx, top.y + dy, col);
        }
    }

    let finger_tip = lerp_rgb(p.skin_mid, p.skin_shade, 0.20);
    let skin_edge = lerp_rgb(p.skin_mid, p.skin_shade, 0.16);
    let sleeve_sheen = lerp_rgb(p.tunic_mid, p.tunic_hi, 0.45);

    // Bottom of hand (`R_ARM_BOTTOM` / `L_ARM_BOTTOM`): clean warm natural skin tone
    for dy in 0..4u32 {
        for dx in 0..4u32 {
            let col = if dx == 0 || dx == 3 || dy == 0 || dy == 3 {
                skin_edge
            } else {
                p.skin_mid
            };
            c.set_rgb(bot.x + dx, bot.y + dy, col);
        }
    }

    for &(reg, face_kind) in &[(right, 0u8), (front, 1), (left, 2), (back, 3)] {
        let is_outer = (is_right && face_kind == 0) || (!is_right && face_kind == 2);
        let is_inner = (is_right && face_kind == 2) || (!is_right && face_kind == 0);
        for dy in 0..12u32 {
            for dx in 0..4u32 {
                let col = match outfit {
                    OutfitStyle::MinimalSolid => match dy {
                        0..=5 => if dx == 0 || dx == 3 { p.tunic_shade } else { p.tunic_mid },
                        8 => if dx == 1 || dx == 2 { p.skin_hi } else { p.skin_mid },
                        11 => finger_tip,
                        _ => if dx == 0 || dx == 3 { skin_edge } else { p.skin_mid },
                    },
                    OutfitStyle::PlateArmor => match dy {
                        0..=2 => if dx == 1 || dx == 2 { p.tunic_hi } else { p.tunic_shade }, // pauldron
                        3 => p.accent, // pauldron rim
                        4 => if dx == 0 || dx == 3 { p.tunic_dark } else { p.tunic_shade },
                        5 => if dx == 1 || dx == 2 { p.accent_hi } else { p.accent }, // cuff
                        6..=7 => {
                            if is_outer && (dx == 1 || dx == 2) {
                                p.tunic_hi
                            } else if dx == 0 || dx == 3 {
                                p.tunic_dark
                            } else {
                                p.tunic_mid
                            }
                        }
                        // Metal hand-guard plate on dy=8..=9, warm visible fingers on dy=10..=11
                        8..=9 => {
                            if is_inner {
                                if dx == 0 || dx == 3 { skin_edge } else { p.skin_mid }
                            } else if dy == 8 && (dx == 1 || dx == 2) {
                                p.tunic_hi
                            } else if dx == 0 || dx == 3 {
                                p.tunic_dark
                            } else {
                                p.tunic_mid
                            }
                        }
                        10 => if dx == 0 || dx == 3 { skin_edge } else { p.skin_mid },
                        _ => finger_tip,
                    },
                    OutfitStyle::StripedJersey => match dy {
                        0..=4 => {
                            if (dy / 2) % 2 == 1 {
                                if dx == 0 || dx == 3 { p.accent_shade } else { p.accent }
                            } else if dx == 0 || dx == 3 {
                                p.tunic_shade
                            } else {
                                p.tunic_mid
                            }
                        }
                        5 => if dx == 1 || dx == 2 { p.accent_hi } else { p.accent },
                        // Short leather wrist bracer (`dy=6..=7`) + bronze accent on outer edge
                        6 => if dx == 0 || dx == 3 { p.leather_shade } else { p.leather_hi },
                        7 => {
                            if is_outer && (dx == 1 || dx == 2) {
                                p.bronze_hi
                            } else if dx == 0 || dx == 3 {
                                p.leather_shade
                            } else {
                                p.leather_mid
                            }
                        }
                        // Warm bare skin hand & fingers (`dy=8..=11`)
                        8 => if dx == 1 || dx == 2 { p.skin_hi } else { p.skin_mid },
                        9..=10 => if dx == 0 || dx == 3 { skin_edge } else { p.skin_mid },
                        _ => finger_tip,
                    },
                    // ExplorerTunic, RangerCloak, BotanistApron:
                    // Clean sleeve (`0..=4`), folded cuff (`5`), short leather wrist bracer (`6..=7`),
                    // warm bare human hand & fingers (`8..=11`)!
                    _ => match dy {
                        0 => if dx == 0 || dx == 3 { p.tunic_mid } else { p.tunic_hi },
                        1..=3 => {
                            if dx == 0 || dx == 3 {
                                p.tunic_shade
                            } else if dy == 1 {
                                sleeve_sheen
                            } else {
                                p.tunic_mid
                            }
                        }
                        4 => p.tunic_shade,
                        5 => if dx == 1 || dx == 2 { p.accent_hi } else { p.accent },
                        6 => if dx == 0 || dx == 3 { p.leather_shade } else { p.leather_hi },
                        7 => {
                            if is_outer && (dx == 1 || dx == 2) {
                                p.bronze_hi
                            } else if dx == 0 || dx == 3 {
                                p.leather_shade
                            } else {
                                p.leather_mid
                            }
                        }
                        8 => if dx == 1 || dx == 2 { p.skin_hi } else { p.skin_mid },
                        9..=10 => if dx == 0 || dx == 3 { skin_edge } else { p.skin_mid },
                        _ => finger_tip,
                    },
                };
                c.set_rgb(reg.x + dx, reg.y + dy, col);
            }
        }
    }
}

fn paint_leg(c: &mut SkinCanvas, p: &Palette, outfit: OutfitStyle, is_right: bool) {
    let (top, bot, right, front, left, back) = if is_right {
        (
            regions::R_LEG_TOP,
            regions::R_LEG_BOTTOM,
            regions::R_LEG_RIGHT,
            regions::R_LEG_FRONT,
            regions::R_LEG_LEFT,
            regions::R_LEG_BACK,
        )
    } else {
        (
            regions::L_LEG_TOP,
            regions::L_LEG_BOTTOM,
            regions::L_LEG_RIGHT,
            regions::L_LEG_FRONT,
            regions::L_LEG_LEFT,
            regions::L_LEG_BACK,
        )
    };

    c.fill_region(top, p.trouser_shade);
    c.fill_region(bot, p.leather_dark);

    for &(reg, is_front, is_outer) in &[
        (right, false, is_right),
        (front, true, false),
        (left, false, !is_right),
        (back, false, false),
    ] {
        for dy in 0..12u32 {
            for dx in 0..4u32 {
                let col = match outfit {
                    OutfitStyle::MinimalSolid => match dy {
                        0..=7 => if dx == 0 || dx == 3 { p.trouser_shade } else { p.trouser_mid },
                        8..=10 => if dx == 0 || dx == 3 { p.leather_shade } else { p.leather_mid },
                        _ => p.leather_dark,
                    },
                    OutfitStyle::PlateArmor => match dy {
                        0..=4 => if dx == 0 || dx == 3 { p.trouser_shade } else { p.trouser_mid },
                        5 => if is_front && (dx == 1 || dx == 2) { p.accent_hi } else { p.tunic_hi }, // steel knee cop
                        6..=10 => if is_front && dx == 1 { p.tunic_hi } else if dx == 0 || dx == 3 { p.tunic_dark } else { p.tunic_mid },
                        _ => p.tunic_dark,
                    },
                    _ => match dy {
                        0..=3 => {
                            if dx == 0 || dx == 3 {
                                p.trouser_shade
                            } else if dy == 1 && dx == 1 {
                                p.trouser_hi
                            } else {
                                p.trouser_mid
                            }
                        }
                        4..=5 => {
                            if is_front && (dx == 1 || dx == 2) {
                                if dy == 4 { p.leather_hi } else { p.leather_mid }
                            } else if dy == 5 {
                                p.trouser_shade
                            } else {
                                p.trouser_mid
                            }
                        }
                        6 => p.trouser_shade,
                        7 => if dx == 0 || dx == 3 { p.leather_mid } else { p.leather_hi },
                        8..=10 => {
                            if is_front && (dx == 1 || dx == 2) && (dy == 8 || dy == 9) {
                                if (dx + dy) % 2 == 0 { p.linen_mid } else { p.leather_dark }
                            } else if is_outer && dy == 8 && dx == 2 {
                                p.bronze_hi
                            } else if dx == 0 || dx == 3 {
                                p.leather_shade
                            } else {
                                p.leather_mid
                            }
                        }
                        _ => p.leather_dark,
                    },
                };
                c.set_rgb(reg.x + dx, reg.y + dy, col);
            }
        }
    }
}

fn paint_accessories(c: &mut SkinCanvas, p: &Palette) {
    // Clean woven wool scarf (soft knit ribs & fold highlight — zero diagonal `% 3` noise!)
    let sc = regions::SCARF_WEAVE;
    let scarf_rib = lerp_rgb(p.scarf_mid, p.scarf_hi, 0.45);
    for dy in 0..8u32 {
        for dx in 0..8u32 {
            let col = if dy == 6 {
                if dx == 0 || dx == 7 { p.accent } else { p.accent_hi }
            } else if dy == 7 {
                p.scarf_shade
            } else if dy == 0 {
                p.scarf_shade
            } else if dy == 1 || dy == 2 {
                if dx == 2 || dx == 5 { p.scarf_mid } else { p.scarf_hi }
            } else if dx == 2 || dx == 5 {
                scarf_rib
            } else if dy == 5 {
                p.scarf_shade
            } else {
                p.scarf_mid
            };
            c.set_rgb(sc.x + dx, sc.y + dy, col);
        }
    }

    // Clean draped hood cloth (soft upper fold highlight — zero `% 4` scatter!)
    let hc = regions::HOOD_CLOTH;
    for dy in 0..8u32 {
        for dx in 0..8u32 {
            let col = if dy == 0 {
                p.accent
            } else if dx == 0 || dx == 7 || dy == 7 {
                p.tunic_shade
            } else if (dy == 1 || dy == 2) && (2..=5).contains(&dx) {
                p.tunic_hi
            } else {
                p.tunic_mid
            };
            c.set_rgb(hc.x + dx, hc.y + dy, col);
        }
    }

    let br = regions::BACKPACK_BEDROLL;
    for dy in 0..8u32 {
        for dx in 0..8u32 {
            let col = if dx == 2 || dx == 5 {
                if dy == 3 || dy == 4 { p.bronze_hi } else { p.leather_mid }
            } else if dy == 0 || dy == 7 {
                p.linen_shade
            } else if dy == 2 || dy == 3 {
                p.linen_hi
            } else {
                p.linen_mid
            };
            c.set_rgb(br.x + dx, br.y + dy, col);
        }
    }

    // Clean waxed-canvas explorer backpack (soft woven seams — zero `% 3` checkerboard!)
    let bp = regions::BACKPACK_BODY;
    for dy in 0..8u32 {
        for dx in 0..8u32 {
            let mut col = if dy <= 2 {
                if dy == 2 {
                    p.leather_shade
                } else if dy == 0 {
                    p.leather_hi
                } else {
                    p.leather_mid
                }
            } else if dy >= 6 {
                p.leather_dark
            } else if dx == 0 || dx == 7 || dy == 5 {
                p.canvas_shade
            } else if dy == 3 && (1..=6).contains(&dx) {
                p.canvas_hi
            } else {
                p.canvas_mid
            };
            if (dx == 2 || dx == 5) && (1..=6).contains(&dy) {
                col = if dy == 3 { p.bronze_hi } else { p.leather_hi };
            }
            c.set_rgb(bp.x + dx, bp.y + dy, col);
        }
    }

    let bs = regions::BACKPACK_SIDE;
    for dy in 0..8u32 {
        for dx in 0..8u32 {
            let col = if (3..=5).contains(&dy) && (2..=5).contains(&dx) {
                if dy == 3 { p.leather_hi } else { p.leather_mid }
            } else if dy >= 6 {
                p.leather_dark
            } else if dx == 0 || dx == 7 {
                p.canvas_shade
            } else if dy <= 1 {
                p.canvas_hi
            } else {
                p.canvas_mid
            };
            c.set_rgb(bs.x + dx, bs.y + dy, col);
        }
    }

    let ls = regions::LEATHER_STRAP;
    for dy in 0..8u32 {
        for dx in 0..8u32 {
            let col = if dx == 0 || dx == 7 || dy == 0 || dy == 7 {
                p.leather_dark
            } else if dy == 1 || dy == 2 {
                p.leather_hi
            } else if (dx == 3 || dx == 4) && (dy == 3 || dy == 4) {
                p.bronze_hi
            } else {
                p.leather_mid
            };
            c.set_rgb(ls.x + dx, ls.y + dy, col);
        }
    }

    // Warm human palm (`GLOVE_PALM`, 8×8 at `(8, 32)`):
    // Clean, seamless warm human palm with zero dark borders or crease grid lines so both the
    // palm and individual 3D phalanges read smooth, soft, and natural.
    let gp = regions::GLOVE_PALM;
    let palm_base = lerp_rgb(p.skin_mid, p.skin_blush, 0.14);
    let palm_corner_shade = lerp_rgb(p.skin_mid, p.skin_shade, 0.14);
    let palm_soft_hi = lerp_rgb(palm_base, p.skin_hi, 0.35);
    for dy in 0..8u32 {
        for dx in 0..8u32 {
            let col = if dx == 0 && dy == 7 {
                palm_corner_shade
            } else if (1..=3).contains(&dx) && (4..=6).contains(&dy) {
                p.skin_hi // warm lower-left thenar eminence cushion
            } else if (2..=5).contains(&dx) && (1..=2).contains(&dy) {
                palm_soft_hi
            } else {
                palm_base
            };
            c.set_rgb(gp.x + dx, gp.y + dy, col);
        }
    }

    // Directional vertical hair locks for 3D sculpted tufts (`HAIR_SOLID`) — zero checkerboard!
    let hs = regions::HAIR_SOLID;
    for dy in 0..8u32 {
        for dx in 0..8u32 {
            c.set_rgb(hs.x + dx, hs.y + dy, directional_hair_strand(p, dx, dy));
        }
    }

    // Smooth overlapping braided plait texture (`BRAID_WEAVE`) — zero 1px `% 2` noise!
    let bw = regions::BRAID_WEAVE;
    for dy in 0..8u32 {
        for dx in 0..8u32 {
            let col = if dy == 6 {
                p.leather_hi
            } else if dy == 7 {
                p.bronze_hi
            } else if dx == 0 || dx == 7 {
                p.hair_shade
            } else if ((dy / 2) % 2 == 0 && (1..=3).contains(&dx))
                || ((dy / 2) % 2 == 1 && (4..=6).contains(&dx))
            {
                if dy % 2 == 0 { p.hair_hi } else { p.hair_mid }
            } else {
                p.hair_shade
            };
            c.set_rgb(bw.x + dx, bw.y + dy, col);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use devand_core::config::SkinPreset;

    #[test]
    fn all_eight_presets_outfits_eyes_and_free_rgb_generate_distinct_64x64_skins() {
        for &preset in SkinPreset::SELECTABLE {
            let mut cfg = PlayerSkinConfig::default();
            cfg.apply_preset(preset);
            let (w, h, rgba) = build_player_skin_rgba(&cfg);
            assert_eq!((w, h), (SKIN_SIZE, SKIN_SIZE));
            assert_eq!(rgba.len(), (SKIN_SIZE * SKIN_SIZE * 4) as usize);

            let preview = extract_head_preview_rgba(&rgba);
            assert_eq!(preview.len(), 8 * 8 * 4);
            assert!(preview.chunks_exact(4).all(|px| px[3] == 255));
        }

        // Verify arbitrary custom RGB drives the skin directly (ignoring legacy enum swatches!)
        let mut custom = PlayerSkinConfig::default();
        custom.shirt_rgb = [230, 42, 196];
        custom.hair_style = HairStyle::None;
        custom.eye_style = EyeStyle::Visor;
        custom.show_glasses = true;
        let rgba = build_procedural_skin_rgba(&custom);
        // Torso front center pixel (22, 24) should carry high red & blue from custom magenta shirt_rgb!
        let ti = ((24 * SKIN_SIZE + 22) * 4) as usize;
        assert!(
            rgba[ti] > 160 && rgba[ti + 2] > 130 && rgba[ti + 1] < 100,
            "Custom shirt_rgb must drive torso directly, got {:?}",
            &rgba[ti..ti + 3]
        );
        // HairStyle::None leaves HAIR_FRONT overlay fully transparent
        let hi = ((8 * SKIN_SIZE + 40) * 4) as usize;
        assert_eq!(rgba[hi + 3], 0, "HairStyle::None must leave hair overlay transparent");

        // Verify all 6 OutfitStyles produce distinct torso front pixels
        let mut torso_sigs = std::collections::HashSet::new();
        for &os in OutfitStyle::ALL {
            let mut cfg = PlayerSkinConfig::default();
            cfg.outfit_style = os;
            let buf = build_procedural_skin_rgba(&cfg);
            let mut sig = Vec::new();
            for y in 20..32usize {
                for x in 20..28usize {
                    let i = (y * 64 + x) * 4;
                    sig.extend_from_slice(&buf[i..i + 3]);
                }
            }
            torso_sigs.insert(sig);
        }
        assert_eq!(torso_sigs.len(), OutfitStyle::ALL.len());

        // Verify all 4 EyeStyles produce distinct face pixels
        let mut eye_sigs = std::collections::HashSet::new();
        for &es in EyeStyle::ALL {
            let mut cfg = PlayerSkinConfig::default();
            cfg.eye_style = es;
            let buf = build_procedural_skin_rgba(&cfg);
            eye_sigs.insert(extract_head_preview_rgba(&buf));
        }
        assert_eq!(eye_sigs.len(), EyeStyle::ALL.len());
    }

    #[test]
    fn save_and_load_skin_png_roundtrip_and_uv_guides_in_bounds() {
        let mut cfg = PlayerSkinConfig::default();
        cfg.apply_preset(SkinPreset::ArcaneMage);
        let rgba = build_procedural_skin_rgba(&cfg);
        let tmp_path = std::env::temp_dir().join("tessera_test_skin_roundtrip.png");
        save_skin_png(&tmp_path, &rgba).expect("save_skin_png should succeed");
        let loaded = load_skin_png(&tmp_path).expect("load_skin_png should decode saved PNG");
        assert_eq!(loaded.len(), (SKIN_SIZE * SKIN_SIZE * 4) as usize);
        // Core face region matches byte-for-byte
        assert_eq!(extract_head_preview_rgba(&loaded), extract_head_preview_rgba(&rgba));
        let _ = std::fs::remove_file(&tmp_path);

        for list in [HEAD_UV_GUIDES, TORSO_UV_GUIDES, ARM_UV_GUIDES, LEG_UV_GUIDES] {
            assert!(!list.is_empty());
            for g in list {
                assert!(!g.label.is_empty());
                assert!(g.x + g.w <= SKIN_SIZE && g.y + g.h <= SKIN_SIZE);
            }
        }
    }

    #[test]
    fn custom_64x32_legacy_png_decodes_and_auto_pads_to_64x64() {
        let mut png_bytes = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut png_bytes, 64, 32);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder.write_header().unwrap();
            let mut raw = vec![0u8; 64 * 32 * 4];
            for y in 20..32usize {
                for x in 44..48usize {
                    let i = (y * 64 + x) * 4;
                    raw[i..i + 4].copy_from_slice(&[220, 90, 60, 255]);
                }
            }
            for y in 8..16usize {
                for x in 8..16usize {
                    let i = (y * 64 + x) * 4;
                    raw[i..i + 4].copy_from_slice(&[210, 170, 130, 255]);
                }
            }
            writer.write_image_data(&raw).unwrap();
        }

        let cfg = PlayerSkinConfig::default();
        let normalized = load_and_normalize_custom_skin(&png_bytes, &cfg)
            .expect("64x32 PNG should decode and normalize cleanly");
        assert_eq!(normalized.len(), 64 * 64 * 4);
        let li = ((55 * 64 + 41) * 4) as usize;
        assert_eq!(&normalized[li..li + 4], &[220, 90, 60, 255]);
        let bi = ((3 * 64 + 1) * 4) as usize;
        assert_eq!(normalized[bi + 3], 255);
    }

    #[test]
    fn missing_custom_skin_path_falls_back_gracefully_to_procedural_skin() {
        let mut cfg = PlayerSkinConfig::default();
        cfg.custom_skin_path = "nonexistent_skin_that_does_not_exist_999.png".to_string();
        let (w, h, rgba) = build_player_skin_rgba(&cfg);
        assert_eq!((w, h), (64, 64));
        assert_eq!(rgba.len(), 64 * 64 * 4);
    }

    #[test]
    fn default_hand_palm_clean_face_determined_iris_and_no_painted_glasses_smudges() {
        let cfg = PlayerSkinConfig::default();
        let rgba = build_procedural_skin_rgba(&cfg);
        let px = |x: u32, y: u32| -> [u8; 3] {
            let i = ((y * SKIN_SIZE + x) * 4) as usize;
            [rgba[i], rgba[i + 1], rgba[i + 2]]
        };
        let luma = |rgb: [u8; 3]| -> f32 {
            0.299 * rgb[0] as f32 + 0.587 * rgb[1] as f32 + 0.114 * rgb[2] as f32
        };

        // 1. Default bare hand (`R_ARM_FRONT` dy=8..=11) and human palm (`GLOVE_PALM`)
        //    must use smooth, clean luminous warm skin tones with zero dark borders or crease grids.
        let arm_f = regions::R_ARM_FRONT;
        for dy in 8..=11u32 {
            for dx in 0..4u32 {
                let c = px(arm_f.x + dx, arm_f.y + dy);
                assert!(
                    c[0] >= 180 && luma(c) > 165.0,
                    "R_ARM_FRONT ({dx},{dy}) hand/finger pixel must stay clean & luminous, got {c:?}"
                );
            }
        }
        for dy in 9..=10u32 {
            for dx in 1..=2u32 {
                assert_eq!(px(arm_f.x + dx, arm_f.y + dy), cfg.skin_rgb);
            }
        }
        let palm = regions::GLOVE_PALM;
        let mut palm_min_luma = f32::INFINITY;
        let mut palm_max_luma = f32::NEG_INFINITY;
        for dy in 0..8u32 {
            for dx in 0..8u32 {
                let c = px(palm.x + dx, palm.y + dy);
                let l = luma(c);
                palm_min_luma = palm_min_luma.min(l);
                palm_max_luma = palm_max_luma.max(l);
                assert!(
                    c[0] >= 185 && l > 165.0,
                    "GLOVE_PALM ({dx},{dy}) must be smooth warm human skin (no dark borders/lines), got {c:?}"
                );
            }
        }
        assert!(
            palm_max_luma - palm_min_luma <= 28.0,
            "GLOVE_PALM should stay smooth & low-contrast across all 8x8 pixels (spread {:.1})",
            palm_max_luma - palm_min_luma
        );
        let arm_bot = regions::R_ARM_BOTTOM;
        assert_eq!(px(arm_bot.x + 1, arm_bot.y + 1), cfg.skin_rgb);

        // `HEAD_BOTTOM` middle (`dy=1..=5, dx=1..=6`) uses clean bright `skin_mid`
        let hb = regions::HEAD_BOTTOM;
        assert_eq!(px(hb.x + 3, hb.y + 3), cfg.skin_rgb);

        // 2. Clean charismatic face: no dark brown 2x2 snout stain on `dy=5..=6`
        let hf = regions::HEAD_FRONT;
        for dy in 5..=6u32 {
            for dx in 3..=4u32 {
                let c = px(hf.x + dx, hf.y + dy);
                assert!(
                    luma(c) > 155.0,
                    "Face ({dx},{dy}) should remain warm & soft (no dark brown stain), got {c:?}"
                );
            }
        }

        // 3. `EyeStyle::Determined` preserves colored iris on `dy=4` (`(2,4)` and `(5,4)`)
        let mut det = PlayerSkinConfig::default();
        det.eye_style = EyeStyle::Determined;
        det.eye_rgb = [56, 178, 172];
        let det_rgba = build_procedural_skin_rgba(&det);
        let det_px = |x: u32, y: u32| -> [u8; 3] {
            let i = ((y * SKIN_SIZE + x) * 4) as usize;
            [det_rgba[i], det_rgba[i + 1], det_rgba[i + 2]]
        };
        assert_eq!(det_px(hf.x + 2, hf.y + 4), det.eye_rgb);
        assert_eq!(det_px(hf.x + 5, hf.y + 4), det.eye_rgb);

        // 4. `show_glasses == true` must NOT paint `[68, 54, 40]` smudges onto face or head sides
        let mut no_gl = PlayerSkinConfig::default();
        no_gl.show_glasses = false;
        let mut with_gl = PlayerSkinConfig::default();
        with_gl.show_glasses = true;
        let rgba_no_gl = build_procedural_skin_rgba(&no_gl);
        let rgba_with_gl = build_procedural_skin_rgba(&with_gl);
        assert_eq!(
            rgba_no_gl, rgba_with_gl,
            "Glasses are 3D geometry in avatar.rs and must not paint brown smudges over the 64x64 face"
        );
    }
}
