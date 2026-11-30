use std::path::Path;

/// Official **Tessera v2** Brand Palette (`assets/brand/supervivencia-v2/tessera-identidad-visual.png`):
/// - Basalto `#121819` | Pizarra `#273232` | Hueso `#F1E9D6`
/// - Pátina  `#A5D9C2` | Bronce  `#BA9C77` | Brasa `#EF966F`
pub mod colors {
    use egui::Color32;

    pub const BASALTO: Color32 = Color32::from_rgb(0x12, 0x18, 0x19);
    pub const BASALTO_DEEP: Color32 = Color32::from_rgb(0x0B, 0x10, 0x11);
    pub const PIZARRA: Color32 = Color32::from_rgb(0x27, 0x32, 0x32);
    pub const PIZARRA_LIGHT: Color32 = Color32::from_rgb(0x36, 0x45, 0x45);
    pub const HUESO: Color32 = Color32::from_rgb(0xF1, 0xE9, 0xD6);
    pub const HUESO_MUTED: Color32 = Color32::from_rgb(0xA4, 0xA9, 0xA4);
    pub const PATINA: Color32 = Color32::from_rgb(0xA5, 0xD9, 0xC2);
    pub const BRONCE: Color32 = Color32::from_rgb(0xBA, 0x9C, 0x77);
    pub const BRASA: Color32 = Color32::from_rgb(0xEF, 0x96, 0x6F);

    // Official Devand v2 monochrome palette (`devand.net`)
    pub const DEVAND_BG: Color32 = Color32::from_rgb(0x09, 0x09, 0x09);
    pub const DEVAND_TEXT: Color32 = Color32::from_rgb(0xF4, 0xF4, 0xF4);
    pub const DEVAND_MUTED: Color32 = Color32::from_rgb(0xB2, 0xB2, 0xB2);
    pub const DEVAND_RULE: Color32 = Color32::from_rgb(0x32, 0x32, 0x32);
}

/// Decodes a PNG file into raw RGBA8 bytes `(width, height, rgba)`.
pub fn decode_png_rgba(path: &Path) -> Option<(u32, u32, Vec<u8>)> {
    let file = std::fs::File::open(path).ok()?;
    let mut decoder = png::Decoder::new(std::io::BufReader::new(file));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().ok()?;
    let mut buf = vec![0u8; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buf).ok()?;
    let bytes = &buf[..info.buffer_size()];

    let rgba = match info.color_type {
        png::ColorType::Rgba => bytes.to_vec(),
        png::ColorType::Rgb => {
            let mut out = Vec::with_capacity((info.width * info.height * 4) as usize);
            for chunk in bytes.chunks_exact(3) {
                out.extend_from_slice(&[chunk[0], chunk[1], chunk[2], 255]);
            }
            out
        }
        png::ColorType::GrayscaleAlpha => {
            let mut out = Vec::with_capacity((info.width * info.height * 4) as usize);
            for chunk in bytes.chunks_exact(2) {
                out.extend_from_slice(&[chunk[0], chunk[0], chunk[0], chunk[1]]);
            }
            out
        }
        png::ColorType::Grayscale => {
            let mut out = Vec::with_capacity((info.width * info.height * 4) as usize);
            for &g in bytes {
                out.extend_from_slice(&[g, g, g, 255]);
            }
            out
        }
        _ => return None,
    };
    Some((info.width, info.height, rgba))
}

fn downscale_rgba_box(src: &[u8], sw: u32, sh: u32, dw: u32, dh: u32) -> Vec<u8> {
    let mut dst = vec![0u8; (dw * dh * 4) as usize];
    let sx_scale = sw as f32 / dw as f32;
    let sy_scale = sh as f32 / dh as f32;
    for y in 0..dh {
        let y0 = (y as f32 * sy_scale).floor() as u32;
        let y1 = (((y + 1) as f32 * sy_scale).ceil() as u32)
            .min(sh)
            .max(y0 + 1);
        for x in 0..dw {
            let x0 = (x as f32 * sx_scale).floor() as u32;
            let x1 = (((x + 1) as f32 * sx_scale).ceil() as u32)
                .min(sw)
                .max(x0 + 1);
            let mut acc = [0u64; 4];
            let mut count = 0u64;
            for sy in y0..y1 {
                for sx in x0..x1 {
                    let i = ((sy * sw + sx) * 4) as usize;
                    for c in 0..4 {
                        acc[c] += src[i + c] as u64;
                    }
                    count += 1;
                }
            }
            let di = ((y * dw + x) * 4) as usize;
            let div = count.max(1);
            for c in 0..4 {
                dst[di + c] = (acc[c] / div) as u8;
            }
        }
    }
    dst
}

/// Loads the official Tessera v2 window/taskbar icon (`icono-tessera.png`).
pub fn load_tessera_window_icon(assets_dir: &Path) -> Option<winit::window::Icon> {
    let candidates = [
        assets_dir.join("brand/supervivencia-v2/logos/icono-tessera.png"),
        assets_dir.join("brand/tessera-icono.png"),
    ];
    for p in candidates {
        if let Some((w, h, rgba)) = decode_png_rgba(&p) {
            let (fw, fh, data) = if w > 128 || h > 128 {
                (128, 128, downscale_rgba_box(&rgba, w, h, 128, 128))
            } else {
                (w, h, rgba)
            };
            if let Ok(icon) = winit::window::Icon::from_rgba(data, fw, fh) {
                return Some(icon);
            }
        }
    }
    None
}

/// Preloaded official Tessera v2 & Devand v2 brand textures for `egui` rendering.
#[derive(Default)]
pub struct BrandTextures {
    pub loaded: bool,
    pub tessera_imagotipo: Option<(egui::TextureHandle, [f32; 2])>,
    pub tessera_icono: Option<(egui::TextureHandle, [f32; 2])>,
    pub devand_isologo: Option<(egui::TextureHandle, [f32; 2])>,
    pub devand_isotipo: Option<(egui::TextureHandle, [f32; 2])>,
}

impl BrandTextures {
    pub fn ensure_loaded(&mut self, ctx: &egui::Context, assets_dir: &Path) {
        if self.loaded {
            return;
        }
        self.loaded = true;

        let load_tex = |name: &str, rel_paths: &[&str]| -> Option<(egui::TextureHandle, [f32; 2])> {
            for rel in rel_paths {
                let p = assets_dir.join(rel);
                if let Some((w, h, rgba)) = decode_png_rgba(&p) {
                    let color_img =
                        egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba);
                    let handle =
                        ctx.load_texture(name, color_img, egui::TextureOptions::LINEAR);
                    return Some((handle, [w as f32, h as f32]));
                }
            }
            None
        };

        self.tessera_imagotipo = load_tex(
            "tessera_v2_imagotipo",
            &[
                "brand/supervivencia-v2/logos/imagotipo-horizontal.png",
                "brand/supervivencia/logos/imagotipo-horizontal.png",
            ],
        );
        self.tessera_icono = load_tex(
            "tessera_v2_icono",
            &[
                "brand/supervivencia-v2/logos/icono-tessera.png",
                "brand/tessera-icono.png",
            ],
        );
        self.devand_isologo = load_tex(
            "devand_v2_isologo",
            &["brand/devand/devand-isologo-blanco.png"],
        );
        self.devand_isotipo = load_tex(
            "devand_v2_isotipo",
            &["brand/devand/devand-isotipo-blanco.png"],
        );
    }
}
