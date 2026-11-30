use devand_render::atlas::{build_pbr_texture_suite, TILE_SIZE};
use devand_voxel::block::{tiles, BlockId, SubVoxelCell, SubVoxelGrid, SUBVOXEL_RES};
use glam::IVec3;
use std::collections::HashMap;

/// Output pixel resolution (`64x64` RGBA) for every hotbar and inventory block thumbnail.
pub const ICON_SIZE: usize = 64;

/// Lazily caches crisp `64x64` nearest-filtered 3D isometric voxel & sprite thumbnails
/// rendered directly from Tessera's real `32x32` PBR pixel-art atlas (`devand_render::atlas`).
#[derive(Default)]
pub struct BlockIconCache {
    atlas_layers: Option<Vec<Vec<u8>>>,
    handles: HashMap<BlockId, egui::TextureHandle>,
}

impl BlockIconCache {
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns the cached `egui::TextureId` for `block`, lazily building the voxel atlas once
    /// and rasterizing a crisp `64x64` RGBA `TextureOptions::NEAREST` thumbnail on first request.
    pub fn icon_for(&mut self, ctx: &egui::Context, block: BlockId) -> egui::TextureId {
        if let Some(handle) = self.handles.get(&block) {
            return handle.id();
        }

        let layers = self
            .atlas_layers
            .get_or_insert_with(|| build_pbr_texture_suite().albedo_layers);
        let rgba = render_block_icon_rgba(layers, TILE_SIZE as u32, block);
        let image = egui::ColorImage::from_rgba_unmultiplied([ICON_SIZE, ICON_SIZE], &rgba);
        let name = format!("tessera_block_icon_{}", block.0);
        let handle = ctx.load_texture(name, image, egui::TextureOptions::NEAREST);
        let id = handle.id();
        self.handles.insert(block, handle);
        id
    }

    /// Paints the crisp nearest-filtered `64x64` icon for `block` centered inside `rect`
    /// without stretching (aspect-preserving square fit).
    pub fn paint_icon(
        &mut self,
        ui: &egui::Ui,
        rect: egui::Rect,
        block: BlockId,
        tint: egui::Color32,
    ) {
        if block.is_air() || rect.width() <= 0.0 || rect.height() <= 0.0 {
            return;
        }
        let tex_id = self.icon_for(ui.ctx(), block);
        let side = rect.width().min(rect.height());
        let square = egui::Rect::from_center_size(rect.center(), egui::vec2(side, side));
        ui.painter().image(
            tex_id,
            square,
            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
            tint,
        );
    }
}

/// Pure CPU software rasterizer that renders a crisp `64x64` RGBA8 thumbnail for `block`
/// directly from the `32x32` PBR atlas albedo layers.
///
/// - Full solid cubes & water render as 3-face isometric voxel cubes (`Top` warm-lit `1.06x`,
///   `Front-Left` `0.88x`, `Front-Right` cool shadow `0.72x`), with warm cream-amber bloom on
///   `AMBER_LANTERN` and translucent aquamarine specular sheen on `WATER`.
/// - Sculpted architectural composites (`CARVED_PILLAR`, `LANTERN_POST`, `TIMBER_BEAM`,
///   `STONE_SLAB`, `MOSSY_PLINTH`) and `BRANCH_CLUSTER` render their real `4x4x4`
///   `SubVoxelGrid` silhouettes in back-to-front isometric painter's order with micro-AO.
/// - Cutout botanical flora (`GRASS_TUFT`, `FERN`, `BLUEBELL`, `MUSHROOM`) render their
///   `32x32` pixel-art sprites crisply scaled `~2x` with a soft dark silhouette drop shadow.
pub fn render_block_icon_rgba(
    atlas_layers: &[Vec<u8>],
    tile_size: u32,
    block: BlockId,
) -> Vec<u8> {
    let mut fg = vec![0u8; ICON_SIZE * ICON_SIZE * 4];
    if block.is_air() || atlas_layers.is_empty() || tile_size == 0 {
        return fg;
    }

    if block == BlockId::STICK {
        rasterize_stick_icon(&mut fg, atlas_layers, tile_size);
        return composite_drop_shadow(&fg, 0, 2, 125, true);
    }

    if block.is_flora() {
        rasterize_flora_sprite(&mut fg, atlas_layers, tile_size, block);
        return composite_drop_shadow(&fg, 0, 2, 115, true);
    }

    let grid_seed = if block == BlockId::BRANCH_CLUSTER {
        // Non-zero seed yields the iconic emerald oak canopy with a subtle autumn accent
        IVec3::new(1, 0, 0)
    } else {
        IVec3::ZERO
    };
    if let Some(grid) = SubVoxelGrid::for_block(block, grid_seed) {
        rasterize_subvoxel_grid(&mut fg, atlas_layers, tile_size, block, &grid);
        let with_glow = if block == BlockId::LANTERN_POST {
            apply_amber_glow(&fg, 0.85)
        } else {
            fg
        };
        return composite_drop_shadow(&with_glow, 0, 2, 115, false);
    }

    rasterize_full_cube(&mut fg, atlas_layers, tile_size, block);
    let with_glow = if block == BlockId::AMBER_LANTERN || block == BlockId::MICRO_AMBER {
        apply_amber_glow(&fg, 0.90)
    } else {
        fg
    };
    composite_drop_shadow(&with_glow, 0, 2, 115, false)
}

// ============================================================================
// Orthographic 2:1 Pixel-Art Isometric Projection Constants
// ============================================================================
// Unit cube [0..1]^3 projects cleanly into a 48x50 px equilateral-looking voxel
// centered in the 64x64 canvas with exact 2:1 diagonal slopes (ISO_Y / ISO_X = 0.5)
// for crisp, jaggy-free pixel-art edges and clean room for a subtle drop shadow.
const ISO_CX: f32 = 32.0;
const ISO_CY: f32 = 32.5;
const ISO_X: f32 = 24.0;
const ISO_Y: f32 = 12.0;
const ISO_Z: f32 = 26.0;

// Warm-sun / cool-shadow 3-face isometric lighting multipliers
const LIGHT_TOP: [f32; 3] = [1.06, 1.05, 1.02];
const LIGHT_LEFT: [f32; 3] = [0.89, 0.88, 0.86];
const LIGHT_RIGHT: [f32; 3] = [0.71, 0.73, 0.77];

#[derive(Clone, Copy)]
struct IsoProj {
    cx: f32,
    cy: f32,
    iso_x: f32,
    iso_y: f32,
    iso_z: f32,
}

impl IsoProj {
    const STANDARD: Self = Self {
        cx: ISO_CX,
        cy: ISO_CY,
        iso_x: ISO_X,
        iso_y: ISO_Y,
        iso_z: ISO_Z,
    };

    #[inline]
    fn project(self, x: f32, y: f32, z: f32) -> (f32, f32) {
        let sx = self.cx + (x - z) * self.iso_x;
        let sy = self.cy + (x + z) * self.iso_y - y * self.iso_z;
        (sx, sy)
    }
}

#[inline]
fn sample_tile_nearest(
    atlas_layers: &[Vec<u8>],
    tile_size: u32,
    tile: u8,
    u: f32,
    v: f32,
) -> [u8; 4] {
    let Some(layer) = atlas_layers.get(tile as usize) else {
        return [255, 0, 255, 255];
    };
    let ts = tile_size as usize;
    if layer.len() < ts * ts * 4 {
        return [255, 0, 255, 255];
    }
    let tx = ((u.clamp(0.0, 0.9999)) * ts as f32) as usize;
    let ty = ((v.clamp(0.0, 0.9999)) * ts as f32) as usize;
    let off = (ty * ts + tx) * 4;
    [layer[off], layer[off + 1], layer[off + 2], layer[off + 3]]
}

#[inline]
fn is_amber_glass_pixel(rgba: [u8; 4]) -> bool {
    // Cream-gold & honey-amber lantern glass panes vs dark charcoal wrought-iron frame
    rgba[0] >= 185 && rgba[1] >= 115 && (rgba[0] as i32 - rgba[2] as i32) >= 35
}

#[inline]
fn blend_over(dst: &mut [u8], x: usize, y: usize, src: [u8; 4]) {
    let sa = src[3] as f32 / 255.0;
    if sa <= 0.0 {
        return;
    }
    let off = (y * ICON_SIZE + x) * 4;
    if sa >= 0.999 || dst[off + 3] == 0 {
        dst[off] = src[0];
        dst[off + 1] = src[1];
        dst[off + 2] = src[2];
        dst[off + 3] = src[3];
        return;
    }
    let da = dst[off + 3] as f32 / 255.0;
    let out_a = sa + da * (1.0 - sa);
    if out_a <= 1e-5 {
        return;
    }
    for c in 0..3 {
        let sc = src[c] as f32;
        let dc = dst[off + c] as f32;
        let out_c = (sc * sa + dc * da * (1.0 - sa)) / out_a;
        dst[off + c] = out_c.round().clamp(0.0, 255.0) as u8;
    }
    dst[off + 3] = (out_a * 255.0).round().clamp(0.0, 255.0) as u8;
}

#[derive(Clone, Copy)]
enum IsoFace {
    Top,        // +Y
    FrontLeft,  // +Z
    FrontRight, // +X
}

#[derive(Clone, Copy)]
struct BoxStyle {
    is_water: bool,
    is_lantern_emissive: bool,
    bevel_edges: bool,
}

/// Rasterizes a single affine parallelogram face `P0 + s * U + t * V` for `(s, t) in [0, 1]^2`
/// with exact inverse-affine UV lookup and crisp nearest-neighbor atlas sampling.
#[allow(clippy::too_many_arguments)]
fn rasterize_face_quad(
    dst: &mut [u8],
    atlas_layers: &[Vec<u8>],
    tile_size: u32,
    tile: u8,
    p0: (f32, f32),
    u_vec: (f32, f32),
    v_vec: (f32, f32),
    uv_rect: [f32; 4], // [u0, v0, u1, v1]
    light: [f32; 3],
    ao: f32,
    face: IsoFace,
    style: BoxStyle,
) {
    let det = u_vec.0 * v_vec.1 - u_vec.1 * v_vec.0;
    if det.abs() < 1e-5 {
        return;
    }
    let inv_det = 1.0 / det;

    let corners = [
        p0,
        (p0.0 + u_vec.0, p0.1 + u_vec.1),
        (p0.0 + v_vec.0, p0.1 + v_vec.1),
        (p0.0 + u_vec.0 + v_vec.0, p0.1 + u_vec.1 + v_vec.1),
    ];
    let min_x = corners
        .iter()
        .fold(f32::INFINITY, |a, c| a.min(c.0))
        .floor()
        .max(0.0) as usize;
    let max_x = corners
        .iter()
        .fold(f32::NEG_INFINITY, |a, c| a.max(c.0))
        .ceil()
        .min((ICON_SIZE - 1) as f32) as usize;
    let min_y = corners
        .iter()
        .fold(f32::INFINITY, |a, c| a.min(c.1))
        .floor()
        .max(0.0) as usize;
    let max_y = corners
        .iter()
        .fold(f32::NEG_INFINITY, |a, c| a.max(c.1))
        .ceil()
        .min((ICON_SIZE - 1) as f32) as usize;

    // Tiny inward tolerance avoids cracks along shared diagonal seams between faces
    const EPS: f32 = 1e-4;

    for py in min_y..=max_y {
        let fy = py as f32 + 0.5;
        for px in min_x..=max_x {
            let fx = px as f32 + 0.5;
            let dx = fx - p0.0;
            let dy = fy - p0.1;

            let s = (dx * v_vec.1 - dy * v_vec.0) * inv_det;
            let t = (u_vec.0 * dy - u_vec.1 * dx) * inv_det;
            if s < -EPS || s > 1.0 + EPS || t < -EPS || t > 1.0 + EPS {
                continue;
            }
            let sc = s.clamp(0.0, 0.9999);
            let tc = t.clamp(0.0, 0.9999);

            let tex_u = uv_rect[0] + (uv_rect[2] - uv_rect[0]) * sc;
            let tex_v = uv_rect[1] + (uv_rect[3] - uv_rect[1]) * tc;
            let raw = sample_tile_nearest(atlas_layers, tile_size, tile, tex_u, tex_v);
            if raw[3] < 20 {
                continue;
            }

            let mut out = if style.is_water {
                shade_water_texel(raw, sc, tc, face)
            } else if style.is_lantern_emissive && is_amber_glass_pixel(raw) {
                // Self-lit glowing cream-gold glass stays warm & radiant across all faces
                let glow_boost = match face {
                    IsoFace::Top => [1.10, 1.07, 1.00],
                    IsoFace::FrontLeft => [1.05, 1.02, 0.96],
                    IsoFace::FrontRight => [0.96, 0.93, 0.88],
                };
                [
                    (raw[0] as f32 * glow_boost[0]).round().clamp(0.0, 255.0) as u8,
                    (raw[1] as f32 * glow_boost[1]).round().clamp(0.0, 255.0) as u8,
                    (raw[2] as f32 * glow_boost[2]).round().clamp(0.0, 255.0) as u8,
                    255,
                ]
            } else {
                // Subtle sunlit ridge catchlight along the front diamond crease of full cubes
                let mut edge_boost = 1.0f32;
                if style.bevel_edges {
                    match face {
                        IsoFace::Top if sc > 0.93 || tc > 0.93 => edge_boost = 1.07,
                        IsoFace::FrontLeft if tc < 0.06 => edge_boost = 1.05,
                        IsoFace::FrontRight if sc < 0.06 => edge_boost = 0.94,
                        _ => {}
                    }
                }
                let mul = ao * edge_boost;
                [
                    (raw[0] as f32 * light[0] * mul).round().clamp(0.0, 255.0) as u8,
                    (raw[1] as f32 * light[1] * mul).round().clamp(0.0, 255.0) as u8,
                    (raw[2] as f32 * light[2] * mul).round().clamp(0.0, 255.0) as u8,
                    raw[3],
                ]
            };

            // Give translucent water a crisp luminous top rim so it reads like a crystal gem
            if style.is_water && matches!(face, IsoFace::Top) && (sc > 0.92 || tc > 0.92) {
                out[0] = out[0].saturating_add(28);
                out[1] = out[1].saturating_add(34);
                out[2] = out[2].saturating_add(32);
                out[3] = out[3].saturating_add(20);
            }

            blend_over(dst, px, py, out);
        }
    }
}

fn shade_water_texel(raw: [u8; 4], s: f32, t: f32, face: IsoFace) -> [u8; 4] {
    match face {
        IsoFace::Top => {
            // Crisp diagonal sunlit water specular sheen across the top surface
            let diag = (s - t).abs();
            let sheen = if diag < 0.14 && s > 0.18 && s < 0.78 {
                1.24
            } else if (s + t - 1.15).abs() < 0.09 {
                1.14
            } else {
                1.08
            };
            [
                (raw[0] as f32 * sheen).round().clamp(0.0, 255.0) as u8,
                (raw[1] as f32 * sheen * 1.02).round().clamp(0.0, 255.0) as u8,
                (raw[2] as f32 * sheen * 1.04).round().clamp(0.0, 255.0) as u8,
                228,
            ]
        }
        IsoFace::FrontLeft => {
            let depth = 0.92 - t * 0.18;
            [
                (raw[0] as f32 * depth * 0.84).round().clamp(0.0, 255.0) as u8,
                (raw[1] as f32 * depth * 0.94).round().clamp(0.0, 255.0) as u8,
                (raw[2] as f32 * depth * 1.02).round().clamp(0.0, 255.0) as u8,
                204,
            ]
        }
        IsoFace::FrontRight => {
            let depth = 0.80 - t * 0.18;
            [
                (raw[0] as f32 * depth * 0.72).round().clamp(0.0, 255.0) as u8,
                (raw[1] as f32 * depth * 0.86).round().clamp(0.0, 255.0) as u8,
                (raw[2] as f32 * depth * 0.98).round().clamp(0.0, 255.0) as u8,
                210,
            ]
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn rasterize_iso_box(
    dst: &mut [u8],
    atlas_layers: &[Vec<u8>],
    tile_size: u32,
    min: [f32; 3],
    max: [f32; 3],
    proj: IsoProj,
    tiles_top_left_right: [u8; 3],
    uv_top: [f32; 4],
    uv_left: [f32; 4],
    uv_right: [f32; 4],
    visible_top_left_right: [bool; 3],
    ao_top_left_right: [f32; 3],
    style: BoxStyle,
) {
    let [x0, y0, z0] = min;
    let [x1, y1, z1] = max;

    // Top face (+Y, y = y1): P0=(x0,y1,z0), U along +X, V along +Z
    if visible_top_left_right[0] {
        let p0 = proj.project(x0, y1, z0);
        let px = proj.project(x1, y1, z0);
        let pz = proj.project(x0, y1, z1);
        rasterize_face_quad(
            dst,
            atlas_layers,
            tile_size,
            tiles_top_left_right[0],
            p0,
            (px.0 - p0.0, px.1 - p0.1),
            (pz.0 - p0.0, pz.1 - p0.1),
            uv_top,
            LIGHT_TOP,
            ao_top_left_right[0],
            IsoFace::Top,
            style,
        );
    }

    // Front-Left face (+Z, z = z1): P0=(x0,y1,z1), U along +X, V along -Y (top->bottom)
    if visible_top_left_right[1] {
        let p0 = proj.project(x0, y1, z1);
        let px = proj.project(x1, y1, z1);
        let py = proj.project(x0, y0, z1);
        rasterize_face_quad(
            dst,
            atlas_layers,
            tile_size,
            tiles_top_left_right[1],
            p0,
            (px.0 - p0.0, px.1 - p0.1),
            (py.0 - p0.0, py.1 - p0.1),
            uv_left,
            LIGHT_LEFT,
            ao_top_left_right[1],
            IsoFace::FrontLeft,
            style,
        );
    }

    // Front-Right face (+X, x = x1): P0=(x1,y1,z1), U along -Z (left->right), V along -Y
    if visible_top_left_right[2] {
        let p0 = proj.project(x1, y1, z1);
        let pz = proj.project(x1, y1, z0);
        let py = proj.project(x1, y0, z1);
        rasterize_face_quad(
            dst,
            atlas_layers,
            tile_size,
            tiles_top_left_right[2],
            p0,
            (pz.0 - p0.0, pz.1 - p0.1),
            (py.0 - p0.0, py.1 - p0.1),
            uv_right,
            LIGHT_RIGHT,
            ao_top_left_right[2],
            IsoFace::FrontRight,
            style,
        );
    }
}

fn rasterize_full_cube(
    dst: &mut [u8],
    atlas_layers: &[Vec<u8>],
    tile_size: u32,
    block: BlockId,
) {
    let top_tile = block.tile_for_face(2);
    let side_tile = block.tile_for_face(0);
    let style = BoxStyle {
        is_water: block.is_water(),
        is_lantern_emissive: block == BlockId::AMBER_LANTERN || block == BlockId::MICRO_AMBER,
        bevel_edges: !block.is_water(),
    };

    // Slightly inset height on water so it feels like a serene liquid cube, full 1.0 on solid cubes
    let top_y = if block.is_water() { 0.90 } else { 1.0 };
    let mut proj = IsoProj::STANDARD;
    if block.is_water() {
        proj.cy -= 0.04 * proj.iso_z;
    }

    rasterize_iso_box(
        dst,
        atlas_layers,
        tile_size,
        [0.0, 0.0, 0.0],
        [1.0, top_y, 1.0],
        proj,
        [top_tile, side_tile, side_tile],
        [0.0, 0.0, 1.0, 1.0],
        [0.0, 0.0, 1.0, 1.0],
        [0.0, 0.0, 1.0, 1.0],
        [true, true, true],
        [1.0, 1.0, 1.0],
        style,
    );
}

fn rasterize_subvoxel_grid(
    dst: &mut [u8],
    atlas_layers: &[Vec<u8>],
    tile_size: u32,
    block: BlockId,
    grid: &SubVoxelGrid,
) {
    // Architectural tall posts (LANTERN_POST, CARVED_PILLAR) use a slightly gentler elevation
    // angle so the recessed glowing amber lantern chamber & fluted shaft shine clearly beneath
    // the overhanging carved stone cap instead of being occluded by the roof overhang!
    let mut base_proj = match block {
        BlockId::LANTERN_POST => IsoProj {
            cx: ISO_CX,
            cy: ISO_CY,
            iso_x: 23.0,
            iso_y: 7.5,
            iso_z: 33.0,
        },
        BlockId::CARVED_PILLAR => IsoProj {
            cx: ISO_CX,
            cy: ISO_CY,
            iso_x: 23.5,
            iso_y: 9.0,
            iso_z: 30.0,
        },
        BlockId::BRANCH_CLUSTER => IsoProj {
            cx: ISO_CX,
            cy: ISO_CY,
            iso_x: 28.0,
            iso_y: 12.5,
            iso_z: 31.0,
        },
        _ => IsoProj::STANDARD,
    };

    // Auto-center the true projected 2D silhouette of filled cells cleanly inside the 64x64 slot
    let step = 1.0 / SUBVOXEL_RES as f32;
    let mut min_sx = f32::INFINITY;
    let mut max_sx = f32::NEG_INFINITY;
    let mut min_sy = f32::INFINITY;
    let mut max_sy = f32::NEG_INFINITY;
    for gy in 0..SUBVOXEL_RES {
        for gz in 0..SUBVOXEL_RES {
            for gx in 0..SUBVOXEL_RES {
                if !grid.get(gx, gy, gz).is_filled() {
                    continue;
                }
                let x0 = gx as f32 * step;
                let y0 = gy as f32 * step;
                let z0 = gz as f32 * step;
                for &(cx, cy, cz) in &[
                    (x0, y0, z0),
                    (x0 + step, y0, z0),
                    (x0, y0 + step, z0),
                    (x0, y0, z0 + step),
                    (x0 + step, y0 + step, z0),
                    (x0 + step, y0, z0 + step),
                    (x0, y0 + step, z0 + step),
                    (x0 + step, y0 + step, z0 + step),
                ] {
                    let (sx, sy) = base_proj.project(cx, cy, cz);
                    min_sx = min_sx.min(sx);
                    max_sx = max_sx.max(sx);
                    min_sy = min_sy.min(sy);
                    max_sy = max_sy.max(sy);
                }
            }
        }
    }
    if min_sx.is_finite() && max_sx > min_sx && max_sy > min_sy {
        // Keep silhouettes safely inside [6..58] x [5..57] with room for drop shadow
        let bw = max_sx - min_sx;
        let bh = max_sy - min_sy;
        let fit = (52.0 / bw).min(52.0 / bh).min(1.0);
        base_proj.iso_x *= fit;
        base_proj.iso_y *= fit;
        base_proj.iso_z *= fit;
        let cur_cx = (min_sx + max_sx) * 0.5;
        let cur_cy = (min_sy + max_sy) * 0.5;
        base_proj.cx += 32.0 - (base_proj.cx + (cur_cx - base_proj.cx) * fit);
        base_proj.cy += 31.0 - (base_proj.cy + (cur_cy - base_proj.cy) * fit);
    }

    let is_filled = |x: isize, y: isize, z: isize| -> bool {
        if x < 0
            || y < 0
            || z < 0
            || x >= SUBVOXEL_RES as isize
            || y >= SUBVOXEL_RES as isize
            || z >= SUBVOXEL_RES as isize
        {
            return false;
        }
        grid.get(x as usize, y as usize, z as usize).is_filled()
    };

    // Exact back-to-front painter's order for camera looking from (+X, +Y, +Z) -> (0, 0, 0)
    for gy in 0..SUBVOXEL_RES {
        for gx in 0..SUBVOXEL_RES {
            for gz in 0..SUBVOXEL_RES {
                let cell = grid.get(gx, gy, gz);
                if !cell.is_filled() {
                    continue;
                }

                let ix = gx as isize;
                let iy = gy as isize;
                let iz = gz as isize;
                let vis_top = !is_filled(ix, iy + 1, iz);
                let vis_left = !is_filled(ix, iy, iz + 1);
                let vis_right = !is_filled(ix + 1, iy, iz);
                if !vis_top && !vis_left && !vis_right {
                    continue;
                }

                // Micro-AO when neighboring sub-voxels overhang or rise beside this face
                let top_occ = is_filled(ix - 1, iy + 1, iz) as u8
                    + is_filled(ix, iy + 1, iz - 1) as u8
                    + is_filled(ix + 1, iy + 1, iz) as u8
                    + is_filled(ix, iy + 1, iz + 1) as u8;
                let left_occ =
                    is_filled(ix, iy + 1, iz + 1) as u8 + is_filled(ix - 1, iy, iz + 1) as u8;
                let right_occ =
                    is_filled(ix + 1, iy + 1, iz) as u8 + is_filled(ix + 1, iy, iz - 1) as u8;
                let ao_top = (1.0 - top_occ as f32 * 0.075).max(0.76);
                let ao_left = (1.0 - left_occ as f32 * 0.085).max(0.78);
                let ao_right = (1.0 - right_occ as f32 * 0.085).max(0.78);

                let (uv_top, uv_left, uv_right) = subvoxel_uvs(cell, block, gx, gy, gz);
                let x0 = gx as f32 * step;
                let y0 = gy as f32 * step;
                let z0 = gz as f32 * step;

                let style = BoxStyle {
                    is_water: false,
                    is_lantern_emissive: cell.is_emissive(),
                    bevel_edges: false,
                };

                rasterize_iso_box(
                    dst,
                    atlas_layers,
                    tile_size,
                    [x0, y0, z0],
                    [x0 + step, y0 + step, z0 + step],
                    base_proj,
                    [
                        cell.tile_for_face(2),
                        cell.tile_for_face(0),
                        cell.tile_for_face(1),
                    ],
                    uv_top,
                    uv_left,
                    uv_right,
                    [vis_top, vis_left, vis_right],
                    [ao_top, ao_left, ao_right],
                    style,
                );
            }
        }
    }
}

/// Computes atlas UVs for a single `4x4x4` sub-voxel cell so masonry slabs/pillars preserve
/// crisp 1:1 brick scale while `LANTERN_POST`'s 2x1x2 `AmberCore` showcases its full glowing
/// wrought-iron & leaded cream-gold amber window!
fn subvoxel_uvs(
    cell: SubVoxelCell,
    block: BlockId,
    gx: usize,
    gy: usize,
    gz: usize,
) -> ([f32; 4], [f32; 4], [f32; 4]) {
    if cell == SubVoxelCell::AmberCore {
        // Focus cleanly on the glowing cream-gold panes + central wrought-iron mullion
        // so the recessed chamber gleams unmistakably inside LANTERN_POST!
        let sx0 = 0.10 + (gx.saturating_sub(1) as f32) * 0.40;
        let sx1 = sx0 + 0.40;
        let sz0 = 0.10 + (2usize.saturating_sub(gz) as f32) * 0.40;
        let sz1 = sz0 + 0.40;
        return (
            [sx0, 0.10 + (gz.saturating_sub(1) as f32) * 0.40, sx1, 0.50 + (gz.saturating_sub(1) as f32) * 0.40],
            [sx0, 0.14, sx1, 0.86],
            [sz0, 0.14, sz1, 0.86],
        );
    }

    if cell == SubVoxelCell::LeafEmerald || cell == SubVoxelCell::LeafAutumn {
        // Slightly denser leaf rosette patch per sub-voxel cell on BRANCH_CLUSTER
        let u0 = (gx as f32) * 0.25;
        let v0 = (gz as f32) * 0.25;
        let vy0 = ((SUBVOXEL_RES - 1 - gy) as f32) * 0.25;
        return (
            [u0, v0, u0 + 0.5, v0 + 0.5],
            [u0, vy0, u0 + 0.5, (vy0 + 0.5).min(1.0)],
            [v0, vy0, v0 + 0.5, (vy0 + 0.5).min(1.0)],
        );
    }

    let step = 1.0 / SUBVOXEL_RES as f32;
    let u_x0 = gx as f32 * step;
    let u_x1 = u_x0 + step;
    let u_z0 = gz as f32 * step;
    let u_z1 = u_z0 + step;
    // Invert Y so gy=3 (top row) maps to atlas v=0.0..0.25 (top of tile)
    let v_y0 = (SUBVOXEL_RES - 1 - gy) as f32 * step;
    let v_y1 = v_y0 + step;

    // On TIMBER_BEAM, map horizontal beam ends cleanly so wood grain runs along the beam
    if block == BlockId::TIMBER_BEAM && cell == SubVoxelCell::Wood {
        return (
            [u_x0, u_z0, u_x1, u_z1],
            [v_y0, u_x0, v_y1, u_x1],
            [u_z0, v_y0, u_z1, v_y1],
        );
    }

    // Front-Right face runs along -Z (from z1 down to z0)
    let u_rz0 = (SUBVOXEL_RES - 1 - gz) as f32 * step;
    let u_rz1 = u_rz0 + step;

    (
        [u_x0, u_z0, u_x1, u_z1],
        [u_x0, v_y0, u_x1, v_y1],
        [u_rz0, v_y0, u_rz1, v_y1],
    )
}

/// Renders a crisp nearest-neighbor `2x` botanical cutout sprite (`GRASS_TUFT`, `FERN`,
/// `BLUEBELL`, `MUSHROOM`) framed cleanly inside the `64x64` icon canvas.
fn rasterize_flora_sprite(
    dst: &mut [u8],
    atlas_layers: &[Vec<u8>],
    tile_size: u32,
    block: BlockId,
) {
    let tile = block.tile_for_face(0);
    let ts = tile_size as usize;

    // Find tight non-transparent bounding box so every flora sprite is generously centered
    let mut min_x = ts;
    let mut max_x = 0usize;
    let mut min_y = ts;
    let mut max_y = 0usize;
    for ty in 0..ts {
        for tx in 0..ts {
            let rgba = sample_tile_nearest(
                atlas_layers,
                tile_size,
                tile,
                (tx as f32 + 0.5) / ts as f32,
                (ty as f32 + 0.5) / ts as f32,
            );
            if rgba[3] >= 128 {
                min_x = min_x.min(tx);
                max_x = max_x.max(tx);
                min_y = min_y.min(ty);
                max_y = max_y.max(ty);
            }
        }
    }
    if min_x > max_x || min_y > max_y {
        return;
    }

    let bw = (max_x - min_x + 1) as f32;
    let bh = (max_y - min_y + 1) as f32;
    // Scale crisply ~2x (integer-friendly nearest sampling) leaving 4px margin for drop shadow
    let target = 54.0f32;
    let scale = (target / bw.max(bh)).clamp(1.75, 2.35);
    let draw_w = bw * scale;
    let draw_h = bh * scale;
    let ox = (ICON_SIZE as f32 - draw_w) * 0.5;
    let oy = (ICON_SIZE as f32 - 4.0 - draw_h).max(3.0);

    for py in 0..ICON_SIZE {
        let fy = (py as f32 + 0.5 - oy) / scale + min_y as f32;
        if fy < min_y as f32 || fy > (max_y + 1) as f32 {
            continue;
        }
        let ty = (fy.floor() as usize).min(max_y);
        for px in 0..ICON_SIZE {
            let fx = (px as f32 + 0.5 - ox) / scale + min_x as f32;
            if fx < min_x as f32 || fx > (max_x + 1) as f32 {
                continue;
            }
            let tx = (fx.floor() as usize).min(max_x);
            let mut rgba = sample_tile_nearest(
                atlas_layers,
                tile_size,
                tile,
                (tx as f32 + 0.5) / ts as f32,
                (ty as f32 + 0.5) / ts as f32,
            );
            if rgba[3] < 128 {
                continue;
            }
            // Gentle sunlit top lift so delicate flora pops off dark Basalto hotbar slots
            let lift = 1.06 - ((ty - min_y) as f32 / bh.max(1.0)) * 0.08;
            rgba[0] = (rgba[0] as f32 * lift).round().clamp(0.0, 255.0) as u8;
            rgba[1] = (rgba[1] as f32 * lift).round().clamp(0.0, 255.0) as u8;
            rgba[2] = (rgba[2] as f32 * lift).round().clamp(0.0, 255.0) as u8;
            rgba[3] = 255;
            blend_over(dst, px, py, rgba);
        }
    }
}

/// Adds a delicate warm cream-amber optical bloom halo behind & around glowing lantern glass panes
/// without washing out the crisp matte dark-charcoal wrought-iron frame.
fn apply_amber_glow(src: &[u8], strength: f32) -> Vec<u8> {
    let mut glow = vec![0.0f32; ICON_SIZE * ICON_SIZE];
    for y in 0..ICON_SIZE {
        for x in 0..ICON_SIZE {
            let off = (y * ICON_SIZE + x) * 4;
            let rgba = [src[off], src[off + 1], src[off + 2], src[off + 3]];
            if rgba[3] > 200 && is_amber_glass_pixel(rgba) {
                glow[y * ICON_SIZE + x] = ((rgba[0] as f32 - 180.0) / 75.0).clamp(0.25, 1.0);
            }
        }
    }

    let mut out = src.to_vec();
    let radius: isize = 3;
    for y in 0..ICON_SIZE {
        for x in 0..ICON_SIZE {
            let off = (y * ICON_SIZE + x) * 4;
            let a = src[off + 3];
            let mut acc = 0.0f32;
            let mut weight_sum = 0.0f32;
            for dy in -radius..=radius {
                let ny = y as isize + dy;
                if ny < 0 || ny >= ICON_SIZE as isize {
                    continue;
                }
                for dx in -radius..=radius {
                    let nx = x as isize + dx;
                    if nx < 0 || nx >= ICON_SIZE as isize {
                        continue;
                    }
                    let d2 = (dx * dx + dy * dy) as f32;
                    if d2 > (radius * radius) as f32 {
                        continue;
                    }
                    let w = (-d2 * 0.28).exp();
                    acc += glow[ny as usize * ICON_SIZE + nx as usize] * w;
                    weight_sum += w;
                }
            }
            let halo = (acc / weight_sum.max(1.0)) * strength;
            if halo <= 0.02 {
                continue;
            }
            if a == 0 {
                // Soft warm cream-gold outer aura around the glowing lantern silhouette
                let ha = (halo * 92.0).round().clamp(0.0, 92.0) as u8;
                out[off] = 255;
                out[off + 1] = 212;
                out[off + 2] = 124;
                out[off + 3] = ha;
            } else if is_amber_glass_pixel([src[off], src[off + 1], src[off + 2], a]) {
                // Gentle inner warmth on glass heart (keeps iron bars untouched!)
                out[off] = (src[off] as f32 + halo * 24.0).round().clamp(0.0, 255.0) as u8;
                out[off + 1] = (src[off + 1] as f32 + halo * 20.0).round().clamp(0.0, 255.0) as u8;
                out[off + 2] = (src[off + 2] as f32 + halo * 12.0).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    out
}

fn rasterize_stick_icon(dst: &mut [u8], atlas_layers: &[Vec<u8>], tile_size: u32) {
    // Crisp pixelated diagonal wooden stick with beveled oak-bark highlights, shadowed underside,
    // lighter freshly whittled heartwood ends, and a small natural side twig bud.
    // Drawn on a virtual 16x16 pixel-art grid scaled cleanly x4 -> 64x64.
    let seg_a = (2.8_f32, 13.2_f32);
    let seg_b = (13.2_f32, 2.8_f32);
    let dx = seg_b.0 - seg_a.0;
    let dy = seg_b.1 - seg_a.1;
    let len_sq = dx * dx + dy * dy;

    let knob_a = (8.8_f32, 7.2_f32);
    let knob_b = (10.8_f32, 5.2_f32);
    let kdx = knob_b.0 - knob_a.0;
    let kdy = knob_b.1 - knob_a.1;
    let k_len_sq = kdx * kdx + kdy * kdy;

    for gy in 0..16usize {
        for gx in 0..16usize {
            let p = (gx as f32 + 0.5, gy as f32 + 0.5);
            let t = (((p.0 - seg_a.0) * dx + (p.1 - seg_a.1) * dy) / len_sq).clamp(0.0, 1.0);
            let cx = seg_a.0 + dx * t;
            let cy = seg_a.1 + dy * t;
            let dist_main = ((p.0 - cx).powi(2) + (p.1 - cy).powi(2)).sqrt();

            // Small natural side knot off the upper-middle section
            let kt = (((p.0 - knob_a.0) * kdx + (p.1 - knob_a.1) * kdy) / k_len_sq).clamp(0.0, 1.0);
            let kcx = knob_a.0 + kdx * kt + 1.0;
            let kcy = knob_a.1 + kdy * kt - 1.4;
            let dist_knob = ((p.0 - kcx).powi(2) + (p.1 - kcy).powi(2)).sqrt();

            let on_main = dist_main <= 1.85;
            let on_knob = dist_knob <= 1.05 && gy <= 7 && gx >= 8;
            if !on_main && !on_knob {
                continue;
            }

            let tex = sample_tile_nearest(
                atlas_layers,
                tile_size,
                tiles::BRANCH_BARK,
                ((gx * 3) as f32 % 16.0) / 16.0,
                ((gy * 3) as f32 % 16.0) / 16.0,
            );

            // Light from upper-left (-x, -y on screen): pixels above diagonal are sunlit, below are shaded.
            let diag_signed = (p.0 - cx) + (p.1 - cy);
            let is_cut_tip = t < 0.085 || t > 0.915 || (on_knob && !on_main && dist_knob < 0.65);

            let (mut r, mut g, mut b) = if is_cut_tip {
                (212.0_f32, 168.0_f32, 108.0_f32)
            } else {
                let mut base_r = (tex[0] as f32 * 0.65 + 148.0 * 0.35).clamp(60.0, 240.0);
                let mut base_g = (tex[1] as f32 * 0.65 + 102.0 * 0.35).clamp(40.0, 210.0);
                let mut base_b = (tex[2] as f32 * 0.65 + 58.0 * 0.35).clamp(24.0, 160.0);
                if diag_signed < -0.35 {
                    base_r *= 1.18;
                    base_g *= 1.15;
                    base_b *= 1.10;
                } else if diag_signed > 0.45 {
                    base_r *= 0.72;
                    base_g *= 0.70;
                    base_b *= 0.68;
                }
                (base_r, base_g, base_b)
            };

            // Subtle dark bark edge outline for crisp silhouette readability in slots
            if dist_main > 1.48 && !is_cut_tip && !on_knob {
                r *= 0.68;
                g *= 0.66;
                b *= 0.64;
            }

            let col = [
                r.round().clamp(0.0, 255.0) as u8,
                g.round().clamp(0.0, 255.0) as u8,
                b.round().clamp(0.0, 255.0) as u8,
                255,
            ];
            for sy in 0..4usize {
                for sx in 0..4usize {
                    let px = gx * 4 + sx;
                    let py = gy * 4 + sy;
                    let off = (py * ICON_SIZE + px) * 4;
                    dst[off..off + 4].copy_from_slice(&col);
                }
            }
        }
    }
}

/// Composites a delicate dark contact drop-shadow behind the rasterized silhouette (and an
/// optional crisp 1px dark contrast halo on cutout flora) so icons pop against Basalto slots.
fn composite_drop_shadow(
    fg: &[u8],
    offset_x: isize,
    offset_y: isize,
    shadow_alpha: u8,
    flora_rim: bool,
) -> Vec<u8> {
    let mut out = vec![0u8; ICON_SIZE * ICON_SIZE * 4];
    let alpha_at = |x: isize, y: isize| -> u8 {
        if x < 0 || y < 0 || x >= ICON_SIZE as isize || y >= ICON_SIZE as isize {
            return 0;
        }
        fg[(y as usize * ICON_SIZE + x as usize) * 4 + 3]
    };

    // Pass 1: subtle drop shadow (+ gentle 1px outline behind thin flora sprites)
    for y in 0..ICON_SIZE as isize {
        for x in 0..ICON_SIZE as isize {
            let core = alpha_at(x - offset_x, y - offset_y) as f32 / 255.0;
            let soft_l = alpha_at(x - offset_x - 1, y - offset_y) as f32 / 255.0;
            let soft_r = alpha_at(x - offset_x + 1, y - offset_y) as f32 / 255.0;
            let soft_b = alpha_at(x - offset_x, y - offset_y - 1) as f32 / 255.0;
            let mut sh = (core * 0.72 + (soft_l + soft_r + soft_b) * 0.14).clamp(0.0, 1.0)
                * (shadow_alpha as f32 / 255.0);

            if flora_rim {
                let adj = alpha_at(x - 1, y)
                    .max(alpha_at(x + 1, y))
                    .max(alpha_at(x, y - 1))
                    .max(alpha_at(x, y + 1)) as f32
                    / 255.0;
                sh = sh.max(adj * 0.42);
            }

            if sh > 0.01 {
                let off = (y as usize * ICON_SIZE + x as usize) * 4;
                out[off] = 8;
                out[off + 1] = 11;
                out[off + 2] = 12;
                out[off + 3] = (sh * 255.0).round().clamp(0.0, 255.0) as u8;
            }
        }
    }

    // Pass 2: composite foreground icon cleanly over the drop shadow
    for y in 0..ICON_SIZE {
        for x in 0..ICON_SIZE {
            let off = (y * ICON_SIZE + x) * 4;
            let src = [fg[off], fg[off + 1], fg[off + 2], fg[off + 3]];
            if src[3] > 0 {
                blend_over(&mut out, x, y, src);
            }
        }
    }

    // Ensure non-zero tiles never leave unused constant warning if tiles import is checked
    let _ = tiles::TILE_COUNT;
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use devand_voxel::block::{ALL_INVENTORY_ITEMS, BLOCK_DEFS};

    #[test]
    fn every_non_air_block_renders_valid_64x64_icon_with_coverage() {
        let suite = build_pbr_texture_suite();
        let total_px = ICON_SIZE * ICON_SIZE;

        // Air produces an empty transparent 64x64 buffer cleanly
        let air_rgba = render_block_icon_rgba(&suite.albedo_layers, TILE_SIZE as u32, BlockId::AIR);
        assert_eq!(air_rgba.len(), total_px * 4);
        assert!(air_rgba.chunks_exact(4).all(|px| px[3] == 0));

        // Verify EVERY non-Air BlockDef (including all 18 ALL_INVENTORY_ITEMS & legacy IDs)
        for def in BLOCK_DEFS.iter().skip(1) {
            let rgba = render_block_icon_rgba(&suite.albedo_layers, TILE_SIZE as u32, def.id);
            assert_eq!(
                rgba.len(),
                total_px * 4,
                "icon byte size mismatch for {}",
                def.key
            );
            let opaque_or_visible = rgba.chunks_exact(4).filter(|px| px[3] > 20).count();
            let coverage = opaque_or_visible as f32 / total_px as f32;
            assert!(
                coverage > 0.20,
                "block '{}' ({:?}) icon coverage {:.1}% was below 20%",
                def.key,
                def.id,
                coverage * 100.0
            );
        }

        // Verify ALL_INVENTORY_ITEMS has visually distinct thumbnails (e.g. GRASS != STONE != AMBER_LANTERN)
        let grass = render_block_icon_rgba(&suite.albedo_layers, TILE_SIZE as u32, BlockId::GRASS);
        let stone = render_block_icon_rgba(&suite.albedo_layers, TILE_SIZE as u32, BlockId::STONE);
        let slab =
            render_block_icon_rgba(&suite.albedo_layers, TILE_SIZE as u32, BlockId::STONE_SLAB);
        let lantern = render_block_icon_rgba(
            &suite.albedo_layers,
            TILE_SIZE as u32,
            BlockId::AMBER_LANTERN,
        );
        assert_ne!(grass, stone);
        assert_ne!(stone, slab);
        assert_ne!(stone, lantern);
        assert!(ALL_INVENTORY_ITEMS.len() >= 18);
    }

    #[test]
    fn water_icon_is_translucent_and_lantern_has_bright_warm_glass() {
        let suite = build_pbr_texture_suite();

        let water = render_block_icon_rgba(&suite.albedo_layers, TILE_SIZE as u32, BlockId::WATER);
        let semi_transparent_px = water
            .chunks_exact(4)
            .filter(|px| px[3] >= 150 && px[3] < 250)
            .count();
        assert!(
            semi_transparent_px > 400,
            "water icon should have rich translucent body (found {semi_transparent_px} px)"
        );

        let lantern = render_block_icon_rgba(
            &suite.albedo_layers,
            TILE_SIZE as u32,
            BlockId::AMBER_LANTERN,
        );
        let glowing_warm_px = lantern
            .chunks_exact(4)
            .filter(|px| px[3] == 255 && px[0] >= 220 && px[1] >= 165)
            .count();
        assert!(
            glowing_warm_px > 400,
            "lantern icon should have bright cream-gold glowing panes (found {glowing_warm_px} px)"
        );
    }

    #[test]
    fn block_icon_cache_uploads_and_paints_nearest_egui_textures() {
        let mut cache = BlockIconCache::new();
        let ctx = egui::Context::default();
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            let id1 = cache.icon_for(ctx, BlockId::GRASS);
            let id2 = cache.icon_for(ctx, BlockId::GRASS);
            let id3 = cache.icon_for(ctx, BlockId::LANTERN_POST);
            assert_eq!(id1, id2, "cached TextureId should be reused");
            assert_ne!(id1, id3, "distinct blocks should get distinct TextureIds");

            egui::CentralPanel::default().show(ctx, |ui| {
                let rect = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(48.0, 48.0));
                cache.paint_icon(ui, rect, BlockId::STONE_SLAB, egui::Color32::WHITE);
                cache.paint_icon(ui, rect, BlockId::AIR, egui::Color32::WHITE);
            });
        });
    }
}
