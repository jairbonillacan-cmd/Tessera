use bytemuck::{Pod, Zeroable};

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct CloudVertex {
    pub pos: [f32; 3],
    pub normal: [f32; 3],
    pub height: f32, // 0.0 = flat bottom, 1.0 = sunlit volumetric crown
}

#[derive(Debug, Clone, Copy)]
pub struct CloudLayerSpec {
    pub index: usize,
    pub name: &'static str,
    pub altitude: f32,
    pub tier_heights: [f32; 4], // [empty, low, mid, towering]
    pub cell_size: f32,
    pub grid_half: i32,
    pub freq: f32,
    pub seed_offset: [f32; 2],
    pub drift: [f32; 2],
    pub threshold_lo: f32,
    pub threshold_hi: f32,
}

/// Three synchronized 3D isometric cloud decks spanning the tall `-512..+512` sky:
/// - Layer 0 (y = 74..84): Low airy cumulus -> casts a soft, light dappled shadow (~36%)
/// - Layer 1 (y = 158..184): Mid towering cumulus -> casts a strong, dramatic shadow (~78%)
/// - Layer 2 (y = 308..324): High stratospheric deck -> casts a delicate subtle shadow (~24%)
/// Parameters mirror `shaders/common.slang` 1:1 so 3D cloud geometry, layered ground shadows,
/// and volumetric inside-cloud immersion align with pixel-perfect accuracy!
pub const CLOUD_LAYERS: [CloudLayerSpec; 3] = [
    CloudLayerSpec {
        index: 0,
        name: "Low Cumulus Deck",
        altitude: 74.0,
        tier_heights: [0.0, 3.6, 6.8, 10.0],
        cell_size: 8.0,
        grid_half: 34,
        freq: 0.0145,
        seed_offset: [0.0, 0.0],
        drift: [1.35, 0.42],
        threshold_lo: 0.54,
        threshold_hi: 0.72,
    },
    CloudLayerSpec {
        index: 1,
        name: "Mid Towering Cumulus",
        altitude: 158.0,
        tier_heights: [0.0, 8.5, 16.5, 26.0],
        cell_size: 14.0,
        grid_half: 32,
        freq: 0.0085,
        seed_offset: [73.1, 117.4],
        drift: [2.15, 0.68],
        threshold_lo: 0.51,
        threshold_hi: 0.69,
    },
    CloudLayerSpec {
        index: 2,
        name: "High Cirrocumulus Deck",
        altitude: 308.0,
        tier_heights: [0.0, 5.5, 10.5, 16.0],
        cell_size: 22.0,
        grid_half: 28,
        freq: 0.0055,
        seed_offset: [191.7, 43.2],
        drift: [3.40, 1.05],
        threshold_lo: 0.53,
        threshold_hi: 0.72,
    },
];

pub const CLOUD_ALTITUDE: f32 = CLOUD_LAYERS[0].altitude;
pub const CLOUD_DRIFT_SPEED: f32 = CLOUD_LAYERS[0].drift[0];

fn hash21(px: f32, py: f32) -> f32 {
    let mut x = (px * 123.34).fract();
    let mut y = (py * 456.21).fract();
    if x < 0.0 {
        x += 1.0;
    }
    if y < 0.0 {
        y += 1.0;
    }
    let d = x * (x + 45.32) + y * (y + 45.32);
    x += d;
    y += d;
    let r = (x * y).fract();
    if r < 0.0 { r + 1.0 } else { r }
}

fn value_noise_2d(px: f32, py: f32) -> f32 {
    let ix = px.floor();
    let iy = py.floor();
    let mut fx = px - ix;
    let mut fy = py - iy;
    fx = fx * fx * (3.0 - 2.0 * fx);
    fy = fy * fy * (3.0 - 2.0 * fy);
    let a = hash21(ix, iy);
    let b = hash21(ix + 1.0, iy);
    let c = hash21(ix, iy + 1.0);
    let d = hash21(ix + 1.0, iy + 1.0);
    let ab = a + (b - a) * fx;
    let cd = c + (d - c) * fx;
    ab + (cd - ab) * fy
}

pub fn eval_cloud_layer_density(spec: &CloudLayerSpec, wx: f32, wz: f32) -> f32 {
    let px = wx * spec.freq + spec.seed_offset[0];
    let pz = wz * spec.freq + spec.seed_offset[1];
    let n1 = value_noise_2d(px, pz);
    let n2 = value_noise_2d(px * 2.25 + 19.3, pz * 2.25 + 41.7);
    let d = n1 * 0.68 + n2 * 0.32;
    let t = ((d - spec.threshold_lo) / (spec.threshold_hi - spec.threshold_lo)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Returns which cloud layer (if any) currently encloses `world_pos` (used by HUD & `/pos`).
pub fn cloud_layer_at_pos(world_pos: glam::Vec3, elapsed: f32) -> Option<&'static CloudLayerSpec> {
    for spec in &CLOUD_LAYERS {
        let max_y = spec.altitude + spec.tier_heights[3];
        if world_pos.y >= spec.altitude && world_pos.y <= max_y {
            let cx = world_pos.x - elapsed * spec.drift[0];
            let cz = world_pos.z - elapsed * spec.drift[1];
            let d = eval_cloud_layer_density(spec, cx, cz);
            if d > 0.08 {
                let tier_h = if d > 0.72 {
                    spec.tier_heights[3]
                } else if d > 0.36 {
                    spec.tier_heights[2]
                } else {
                    spec.tier_heights[1]
                };
                if world_pos.y <= spec.altitude + tier_h {
                    return Some(spec);
                }
            }
        }
    }
    None
}

/// Builds a real 3D multi-tiered isometric cloud mesh for a specific `CloudLayerSpec`
/// centered around `(origin_x, origin_z)` with full internal face culling.
pub fn build_3d_cloud_layer_mesh(
    spec: &CloudLayerSpec,
    origin_x: f32,
    origin_z: f32,
) -> (Vec<CloudVertex>, Vec<u32>) {
    let dim = (spec.grid_half * 2) as usize;
    let mut tiers = vec![0u8; dim * dim];

    let snap_x = (origin_x / spec.cell_size).floor() * spec.cell_size;
    let snap_z = (origin_z / spec.cell_size).floor() * spec.cell_size;

    for gz in 0..dim {
        for gx in 0..dim {
            let wx = snap_x + (gx as i32 - spec.grid_half) as f32 * spec.cell_size
                + spec.cell_size * 0.5;
            let wz = snap_z + (gz as i32 - spec.grid_half) as f32 * spec.cell_size
                + spec.cell_size * 0.5;
            let d = eval_cloud_layer_density(spec, wx, wz);
            let tier = if d > 0.72 {
                3
            } else if d > 0.36 {
                2
            } else if d > 0.08 {
                1
            } else {
                0
            };
            tiers[gx + gz * dim] = tier;
        }
    }

    let get_tier = |gx: i32, gz: i32| -> u8 {
        if gx < 0 || gz < 0 || gx >= dim as i32 || gz >= dim as i32 {
            0
        } else {
            tiers[gx as usize + gz as usize * dim]
        }
    };

    let mut vertices = Vec::with_capacity(8192);
    let mut indices = Vec::with_capacity(12288);

    for gz in 0..dim {
        for gx in 0..dim {
            let tier = tiers[gx + gz * dim];
            if tier == 0 {
                continue;
            }
            let x0 = snap_x + (gx as i32 - spec.grid_half) as f32 * spec.cell_size;
            let z0 = snap_z + (gz as i32 - spec.grid_half) as f32 * spec.cell_size;
            let x1 = x0 + spec.cell_size;
            let z1 = z0 + spec.cell_size;
            let y0 = spec.altitude;
            let y1 = spec.altitude + spec.tier_heights[tier as usize];
            let top_h = (tier as f32) / 3.0;

            // Top face (+Y)
            push_quad(
                &mut vertices,
                &mut indices,
                [[x0, y1, z0], [x1, y1, z0], [x1, y1, z1], [x0, y1, z1]],
                [0.0, 1.0, 0.0],
                [top_h, top_h, top_h, top_h],
                true,
            );
            // Bottom face (-Y)
            push_quad(
                &mut vertices,
                &mut indices,
                [[x0, y0, z0], [x1, y0, z0], [x1, y0, z1], [x0, y0, z1]],
                [0.0, -1.0, 0.0],
                [0.0, 0.0, 0.0, 0.0],
                false,
            );

            let neighbors: [(i32, i32, [f32; 3], usize); 4] = [
                (1, 0, [1.0, 0.0, 0.0], 0),
                (-1, 0, [-1.0, 0.0, 0.0], 1),
                (0, 1, [0.0, 0.0, 1.0], 2),
                (0, -1, [0.0, 0.0, -1.0], 3),
            ];
            for (dx, dz, normal, side) in neighbors {
                let nt = get_tier(gx as i32 + dx, gz as i32 + dz);
                if nt >= tier {
                    continue;
                }
                let sy0 = spec.altitude + spec.tier_heights[nt as usize];
                let h0 = (nt as f32) / 3.0;
                let (corners, flip) = match side {
                    0 => ([[x1, sy0, z0], [x1, sy0, z1], [x1, y1, z1], [x1, y1, z0]], true),
                    1 => ([[x0, sy0, z0], [x0, sy0, z1], [x0, y1, z1], [x0, y1, z0]], false),
                    2 => ([[x0, sy0, z1], [x1, sy0, z1], [x1, y1, z1], [x0, y1, z1]], false),
                    _ => ([[x0, sy0, z0], [x1, sy0, z0], [x1, y1, z0], [x0, y1, z0]], true),
                };
                push_quad(
                    &mut vertices,
                    &mut indices,
                    corners,
                    normal,
                    [h0, h0, top_h, top_h],
                    flip,
                );
            }
        }
    }

    (vertices, indices)
}

fn push_quad(
    vertices: &mut Vec<CloudVertex>,
    indices: &mut Vec<u32>,
    corners: [[f32; 3]; 4],
    normal: [f32; 3],
    heights: [f32; 4],
    flip: bool,
) {
    let base = vertices.len() as u32;
    for i in 0..4 {
        vertices.push(CloudVertex {
            pos: corners[i],
            normal,
            height: heights[i],
        });
    }
    let tris = if flip {
        [0, 2, 1, 0, 3, 2]
    } else {
        [0, 1, 2, 0, 2, 3]
    };
    for t in tris {
        indices.push(base + t);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_three_cloud_layers_generate_meshes_and_interior_detection() {
        for spec in &CLOUD_LAYERS {
            let (verts, indices) = build_3d_cloud_layer_mesh(spec, 0.0, 0.0);
            assert!(
                !verts.is_empty() && !indices.is_empty(),
                "Layer {} generated empty cloud mesh!",
                spec.name
            );
        }
        // Find a dense interior coordinate inside Layer 1 (Mid Towering Cumulus) for live visual tests
        let mut found = None;
        'outer: for ix in -20..=20 {
            for iz in -20..=20 {
                let x = ix as f32 * 14.0;
                let z = iz as f32 * 14.0;
                if eval_cloud_layer_density(&CLOUD_LAYERS[1], x, z) > 0.72 {
                    let pos = glam::Vec3::new(x, CLOUD_LAYERS[1].altitude + 10.0, z);
                    if let Some(layer) = cloud_layer_at_pos(pos, 0.0) {
                        if layer.index == 1 {
                            found = Some((x, pos.y, z));
                            break 'outer;
                        }
                    }
                }
            }
        }
        let (fx, fy, fz) = found.expect("Must find dense Layer 1 cloud interior coordinate");
        println!("DENSE_LAYER1_CLOUD_COORD = ({fx:.1}, {fy:.1}, {fz:.1})");
    }
}
