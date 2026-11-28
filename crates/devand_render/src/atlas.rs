use crate::{pixel_flora, pixel_masonry, pixel_terrain};
use devand_voxel::block::tiles;

/// Crisp hand-crafted 32x32 indie pixel-art PBR resolution (6 mip levels: 32 -> 16 -> 8 -> 4 -> 2 -> 1).
pub const TILE_SIZE: usize = 32;

/// Full 3-Channel PBR Texture2DArray Bundle (20 hand-crafted 32x32 pixel-art layers each):
/// - `albedo_layers`: sRGB base color + alpha (cutout flora)
/// - `normal_layers`: Linear UNORM tangent-space normal maps derived from gentle per-texel height relief
/// - `material_layers`: Linear UNORM RGBA -> R=Roughness, G=Metallic, B=Micro-AO, A=Emissive
pub struct PbrTextureSuite {
    pub albedo_layers: Vec<Vec<u8>>,
    pub normal_layers: Vec<Vec<u8>>,
    pub material_layers: Vec<Vec<u8>>,
}

/// Dispatches each tile cleanly across the 3 specialized indie pixel-art modules:
/// - `pixel_terrain`: `GRASS_TOP`, `GRASS_SIDE`, `DIRT`, `FOREST_PATH`, `WATER` (5 tiles)
/// - `pixel_masonry`: `STONE`, `MOSSY_STONE`, `WOOD_TOP`, `WOOD_SIDE`, `BRANCH_BARK`, `AMBER_LANTERN` (6 tiles)
/// - `pixel_flora`: `LEAF_EMERALD`, `LEAF_AUTUMN`, `LEAF_LIME`, `PINE_NEEDLES`, `BIRCH_BARK`,
///   `FLORA_GRASS_TUFT`, `FLORA_FERN`, `FLORA_BLUEBELL`, `FLORA_MUSHROOM` (9 tiles)
fn render_pixel_art_tile(tile_idx: u8) -> Vec<([u8; 4], f32, f32, f32, f32, f32)> {
    pixel_terrain::render_tile(tile_idx)
        .or_else(|| pixel_masonry::render_tile(tile_idx))
        .or_else(|| pixel_flora::render_tile(tile_idx))
        .unwrap_or_else(|| panic!("No pixel-art artist registered for tile index {tile_idx}"))
}

pub fn build_pbr_texture_suite() -> PbrTextureSuite {
    let mut albedo_layers = Vec::with_capacity(tiles::TILE_COUNT);
    let mut normal_layers = Vec::with_capacity(tiles::TILE_COUNT);
    let mut material_layers = Vec::with_capacity(tiles::TILE_COUNT);

    for tile_idx in 0..(tiles::TILE_COUNT as u8) {
        let texels = render_pixel_art_tile(tile_idx);
        assert_eq!(
            texels.len(),
            TILE_SIZE * TILE_SIZE,
            "Pixel-art tile {tile_idx} returned {} texels (expected {})",
            texels.len(),
            TILE_SIZE * TILE_SIZE
        );

        let mut albedo = vec![0u8; TILE_SIZE * TILE_SIZE * 4];
        let mut material = vec![0u8; TILE_SIZE * TILE_SIZE * 4];
        let mut heights = [0.5f32; TILE_SIZE * TILE_SIZE];

        for (idx, &(rgba, height, roughness, metallic, ao, emissive)) in texels.iter().enumerate() {
            let off = idx * 4;
            albedo[off..off + 4].copy_from_slice(&rgba);
            heights[idx] = height.clamp(0.0, 1.0);
            material[off] = (roughness.clamp(0.04, 1.0) * 255.0).round() as u8;
            material[off + 1] = (metallic.clamp(0.0, 1.0) * 255.0).round() as u8;
            material[off + 2] = (ao.clamp(0.2, 1.0) * 255.0).round() as u8;
            material[off + 3] = (emissive.clamp(0.0, 1.0) * 255.0).round() as u8;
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

/// Subtle artisanal Sobel normal relief tuned specifically for hand-crafted 32x32 indie pixel art:
/// adds gentle sunlit bevel depth without harsh 2005 bump-map grid lines!
fn normal_strength_for_tile(tile: u8) -> f32 {
    match tile {
        tiles::AMBER_LANTERN => 0.90,
        tiles::STONE | tiles::MOSSY_STONE => 0.68,
        tiles::WOOD_SIDE | tiles::BRANCH_BARK => 0.58,
        tiles::WOOD_TOP => 0.45,
        tiles::GRASS_TOP | tiles::GRASS_SIDE | tiles::DIRT | tiles::FOREST_PATH => 0.38,
        tiles::LEAF_EMERALD
        | tiles::LEAF_AUTUMN
        | tiles::LEAF_LIME
        | tiles::PINE_NEEDLES
        | tiles::BIRCH_BARK => 0.35,
        _ => 0.25,
    }
}

fn compute_normal_map_from_height(
    heights: &[f32; TILE_SIZE * TILE_SIZE],
    strength: f32,
) -> Vec<u8> {
    let mut out = vec![0u8; TILE_SIZE * TILE_SIZE * 4];
    let sample = |x: isize, y: isize| -> f32 {
        let wx = x.rem_euclid(TILE_SIZE as isize) as usize;
        let wy = y.rem_euclid(TILE_SIZE as isize) as usize;
        heights[wy * TILE_SIZE + wx]
    };

    for y in 0..TILE_SIZE as isize {
        for x in 0..TILE_SIZE as isize {
            // Periodic Sobel height gradient for seamless 32x32 tiling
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_20_tiles_have_exact_unique_pixel_art_owner_and_valid_pbr() {
        assert_eq!(pixel_terrain::TILE_SIZE, TILE_SIZE);
        assert_eq!(pixel_masonry::TILE_SIZE, TILE_SIZE);
        assert_eq!(pixel_flora::TILE_SIZE, TILE_SIZE);

        for tile in 0..(tiles::TILE_COUNT as u8) {
            let owners = [
                pixel_terrain::render_tile(tile).is_some(),
                pixel_masonry::render_tile(tile).is_some(),
                pixel_flora::render_tile(tile).is_some(),
            ]
            .into_iter()
            .filter(|&hit| hit)
            .count();
            assert_eq!(
                owners, 1,
                "Tile {tile} must be owned by exactly 1 pixel-art module, found {owners}"
            );
        }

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

            // Every tangent-space normal must point outward (+Z >= 128)
            for px in suite.normal_layers[tile].chunks_exact(4) {
                assert!(px[2] >= 128, "Invalid normal Z={} on tile {}", px[2], tile);
            }
        }

        // Verify stone bricks, oak bark & amber lantern carry genuine micro-bevel normal relief
        for &tile in &[tiles::STONE, tiles::WOOD_SIDE, tiles::AMBER_LANTERN] {
            let varied = suite.normal_layers[tile as usize]
                .chunks_exact(4)
                .filter(|px| (px[0] as i32 - 128).abs() > 10 || (px[1] as i32 - 128).abs() > 10)
                .count();
            assert!(
                varied > 40,
                "Expected crisp height-derived normal relief on tile {tile}, got {varied}"
            );
        }
    }
}
