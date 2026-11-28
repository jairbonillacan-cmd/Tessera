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

/// Three altitude-smart synchronized 3D volumetric cloud decks spanning the tall `-512..+512` sky:
/// - Layer 0 (y = 112..126): Low Fair-Weather Cumulus -> spacious above trees, soft shadow (~34%),
///   dissolves softly when soaring high above `y > 320`.
/// - Layer 1 (y = 212..246): Mid Towering Cumulus -> majestic multi-tiered crowns & sky-blue undersides,
///   strong dramatic shadow (~74%).
/// - Layer 2 (y = 360..378): High Stratospheric Altocumulus -> delicate high deck sharpening as you climb,
///   subtle shadow (~24%).
/// Parameters mirror `shaders/common.slang` 1:1 so 3D cloud geometry, layered ground shadows,
/// and volumetric inside-cloud mist align with pixel-perfect accuracy!
pub const CLOUD_LAYERS: [CloudLayerSpec; 3] = [
    CloudLayerSpec {
        index: 0,
        name: "Low Fair-Weather Cumulus",
        altitude: 112.0,
        tier_heights: [0.0, 4.5, 9.0, 14.0],
        cell_size: 9.0,
        grid_half: 36,
        freq: 0.0135,
        seed_offset: [0.0, 0.0],
        drift: [1.45, 0.44],
        threshold_lo: 0.54,
        threshold_hi: 0.72,
    },
    CloudLayerSpec {
        index: 1,
        name: "Mid Towering Cumulus",
        altitude: 212.0,
        tier_heights: [0.0, 11.0, 22.0, 34.0],
        cell_size: 15.0,
        grid_half: 34,
        freq: 0.0080,
        seed_offset: [73.1, 117.4],
        drift: [2.25, 0.72],
        threshold_lo: 0.50,
        threshold_hi: 0.68,
    },
    CloudLayerSpec {
        index: 2,
        name: "High Stratospheric Altocumulus",
        altitude: 360.0,
        tier_heights: [0.0, 6.0, 12.0, 18.0],
        cell_size: 24.0,
        grid_half: 30,
        freq: 0.0052,
        seed_offset: [191.7, 43.2],
        drift: [3.60, 1.12],
        threshold_lo: 0.52,
        threshold_hi: 0.71,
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

/// Builds a seamless 3D multi-tiered volumetric cloud mesh for a specific `CloudLayerSpec`
/// centered around `(origin_x, origin_z)` using full **2D greedy merging**:
/// - Bottom underside (`-Y`): merges all occupied cells across the cloud footprint into large seamless quads.
/// - Top crowns (`+Y`): merges adjacent same-tier cells per height tier (`1..=3`) into large seamless quads.
/// - Side faces (`±X`, `±Z`): run-length merges adjacent same-`(neighbor_tier, tier)` spans into long walls.
/// Zero internal grid seams and ~75%+ fewer triangles than naive per-cell emission!
pub fn build_3d_cloud_layer_mesh(
    spec: &CloudLayerSpec,
    origin_x: f32,
    origin_z: f32,
) -> (Vec<CloudVertex>, Vec<u32>) {
    let dim = (spec.grid_half * 2) as usize;
    let mut tiers = vec![0u8; dim * dim];

    let snap_x = (origin_x / spec.cell_size).floor() * spec.cell_size;
    let snap_z = (origin_z / spec.cell_size).floor() * spec.cell_size;
    let origin_grid_x = snap_x - spec.grid_half as f32 * spec.cell_size;
    let origin_grid_z = snap_z - spec.grid_half as f32 * spec.cell_size;

    for gz in 0..dim {
        for gx in 0..dim {
            let wx = origin_grid_x + (gx as f32 + 0.5) * spec.cell_size;
            let wz = origin_grid_z + (gz as f32 + 0.5) * spec.cell_size;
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

    let mut vertices = Vec::with_capacity(2048);
    let mut indices = Vec::with_capacity(3072);
    let mut mask = vec![false; dim * dim];
    let y0 = spec.altitude;

    // -------------------------------------------------------------------------
    // 1. Bottom Underside Faces (-Y): 2D Greedy Merge across ALL occupied cells
    // -------------------------------------------------------------------------
    for i in 0..(dim * dim) {
        mask[i] = tiers[i] > 0;
    }
    greedy_emit_horizontal_plane(
        &mut mask,
        dim,
        origin_grid_x,
        origin_grid_z,
        spec.cell_size,
        y0,
        [0.0, -1.0, 0.0],
        0.0,
        false,
        &mut vertices,
        &mut indices,
    );

    // -------------------------------------------------------------------------
    // 2. Top Crown Faces (+Y): 2D Greedy Merge per height tier (1, 2, 3)
    // -------------------------------------------------------------------------
    for target_tier in 1u8..=3u8 {
        let mut any = false;
        for i in 0..(dim * dim) {
            let hit = tiers[i] == target_tier;
            mask[i] = hit;
            any |= hit;
        }
        if !any {
            continue;
        }
        let y1 = spec.altitude + spec.tier_heights[target_tier as usize];
        let top_h = (target_tier as f32) / 3.0;
        greedy_emit_horizontal_plane(
            &mut mask,
            dim,
            origin_grid_x,
            origin_grid_z,
            spec.cell_size,
            y1,
            [0.0, 1.0, 0.0],
            top_h,
            true,
            &mut vertices,
            &mut indices,
        );
    }

    // -------------------------------------------------------------------------
    // 3. Side Faces (+X, -X, +Z, -Z): Span-Merged per identical (nt, tier) step
    // -------------------------------------------------------------------------
    // +X and -X walls (constant X slice, run merged along +Z)
    for &(dx, normal, flip, x_edge_off) in &[
        (1i32, [1.0, 0.0, 0.0], true, 1usize),
        (-1i32, [-1.0, 0.0, 0.0], false, 0usize),
    ] {
        for gx in 0..dim {
            let x = origin_grid_x + (gx + x_edge_off) as f32 * spec.cell_size;
            let mut gz = 0;
            while gz < dim {
                let tier = tiers[gx + gz * dim];
                let nt = get_tier(gx as i32 + dx, gz as i32);
                if tier == 0 || nt >= tier {
                    gz += 1;
                    continue;
                }
                let mut run = 1;
                while gz + run < dim {
                    let t2 = tiers[gx + (gz + run) * dim];
                    let nt2 = get_tier(gx as i32 + dx, (gz + run) as i32);
                    if t2 == tier && nt2 == nt {
                        run += 1;
                    } else {
                        break;
                    }
                }
                let z0 = origin_grid_z + gz as f32 * spec.cell_size;
                let z1 = z0 + run as f32 * spec.cell_size;
                let sy0 = spec.altitude + spec.tier_heights[nt as usize];
                let y1 = spec.altitude + spec.tier_heights[tier as usize];
                let h0 = (nt as f32) / 3.0;
                let top_h = (tier as f32) / 3.0;
                push_quad(
                    &mut vertices,
                    &mut indices,
                    [[x, sy0, z0], [x, sy0, z1], [x, y1, z1], [x, y1, z0]],
                    normal,
                    [h0, h0, top_h, top_h],
                    flip,
                );
                gz += run;
            }
        }
    }

    // +Z and -Z walls (constant Z slice, run merged along +X)
    for &(dz, normal, flip, z_edge_off) in &[
        (1i32, [0.0, 0.0, 1.0], false, 1usize),
        (-1i32, [0.0, 0.0, -1.0], true, 0usize),
    ] {
        for gz in 0..dim {
            let z = origin_grid_z + (gz + z_edge_off) as f32 * spec.cell_size;
            let mut gx = 0;
            while gx < dim {
                let tier = tiers[gx + gz * dim];
                let nt = get_tier(gx as i32, gz as i32 + dz);
                if tier == 0 || nt >= tier {
                    gx += 1;
                    continue;
                }
                let mut run = 1;
                while gx + run < dim {
                    let t2 = tiers[(gx + run) + gz * dim];
                    let nt2 = get_tier((gx + run) as i32, gz as i32 + dz);
                    if t2 == tier && nt2 == nt {
                        run += 1;
                    } else {
                        break;
                    }
                }
                let x0 = origin_grid_x + gx as f32 * spec.cell_size;
                let x1 = x0 + run as f32 * spec.cell_size;
                let sy0 = spec.altitude + spec.tier_heights[nt as usize];
                let y1 = spec.altitude + spec.tier_heights[tier as usize];
                let h0 = (nt as f32) / 3.0;
                let top_h = (tier as f32) / 3.0;
                push_quad(
                    &mut vertices,
                    &mut indices,
                    [[x0, sy0, z], [x1, sy0, z], [x1, y1, z], [x0, y1, z]],
                    normal,
                    [h0, h0, top_h, top_h],
                    flip,
                );
                gx += run;
            }
        }
    }

    (vertices, indices)
}

#[allow(clippy::too_many_arguments)]
fn greedy_emit_horizontal_plane(
    mask: &mut [bool],
    dim: usize,
    origin_x: f32,
    origin_z: f32,
    cell_size: f32,
    y: f32,
    normal: [f32; 3],
    height: f32,
    flip: bool,
    vertices: &mut Vec<CloudVertex>,
    indices: &mut Vec<u32>,
) {
    let mut gz = 0;
    while gz < dim {
        let mut gx = 0;
        while gx < dim {
            if !mask[gx + gz * dim] {
                gx += 1;
                continue;
            }
            // Expand width along +X
            let mut w = 1;
            while gx + w < dim && mask[(gx + w) + gz * dim] {
                w += 1;
            }
            // Expand height along +Z while the full span [gx..gx+w] is active
            let mut h = 1;
            'grow_z: while gz + h < dim {
                let row = (gz + h) * dim;
                for dx in 0..w {
                    if !mask[(gx + dx) + row] {
                        break 'grow_z;
                    }
                }
                h += 1;
            }
            // Mark merged rectangle consumed
            for dz in 0..h {
                let row = (gz + dz) * dim;
                for dx in 0..w {
                    mask[(gx + dx) + row] = false;
                }
            }
            let x0 = origin_x + gx as f32 * cell_size;
            let z0 = origin_z + gz as f32 * cell_size;
            let x1 = x0 + w as f32 * cell_size;
            let z1 = z0 + h as f32 * cell_size;
            push_quad(
                vertices,
                indices,
                [[x0, y, z0], [x1, y, z0], [x1, y, z1], [x0, y, z1]],
                normal,
                [height; 4],
                flip,
            );
            gx += w;
        }
        gz += 1;
    }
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
    fn all_three_cloud_layers_generate_greedy_meshes_and_interior_detection() {
        for spec in &CLOUD_LAYERS {
            let (verts, indices) = build_3d_cloud_layer_mesh(spec, 0.0, 0.0);
            assert!(
                !verts.is_empty() && !indices.is_empty(),
                "Layer {} generated empty cloud mesh!",
                spec.name
            );
            assert_eq!(indices.len() % 6, 0, "Expected quad index pairs");

            // Verify every triangle's geometric winding normal matches its stored outward normal!
            for tri in indices.chunks_exact(3) {
                let a = glam::Vec3::from_array(verts[tri[0] as usize].pos);
                let b = glam::Vec3::from_array(verts[tri[1] as usize].pos);
                let c = glam::Vec3::from_array(verts[tri[2] as usize].pos);
                let stored_n = glam::Vec3::from_array(verts[tri[0] as usize].normal);
                let geom_n = (b - a).cross(c - a);
                assert!(
                    geom_n.dot(stored_n) > 0.0,
                    "Inward/flipped winding detected on layer {}! stored={stored_n:?}, cross={geom_n:?}",
                    spec.name
                );
            }

            // Count true naive un-merged quads (top + bottom + exposed side quads) to verify greedy reduction!
            let dim = (spec.grid_half * 2) as usize;
            let mut tiers_check = vec![0u8; dim * dim];
            let origin_gx = -(spec.grid_half as f32) * spec.cell_size;
            let origin_gz = -(spec.grid_half as f32) * spec.cell_size;
            for gz in 0..dim {
                for gx in 0..dim {
                    let wx = origin_gx + (gx as f32 + 0.5) * spec.cell_size;
                    let wz = origin_gz + (gz as f32 + 0.5) * spec.cell_size;
                    let d = eval_cloud_layer_density(spec, wx, wz);
                    tiers_check[gx + gz * dim] = if d > 0.72 {
                        3
                    } else if d > 0.36 {
                        2
                    } else if d > 0.08 {
                        1
                    } else {
                        0
                    };
                }
            }
            let get_t = |gx: i32, gz: i32| -> u8 {
                if gx < 0 || gz < 0 || gx >= dim as i32 || gz >= dim as i32 {
                    0
                } else {
                    tiers_check[gx as usize + gz as usize * dim]
                }
            };
            let mut naive_total_quads = 0usize;
            for gz in 0..dim {
                for gx in 0..dim {
                    let t = tiers_check[gx + gz * dim];
                    if t == 0 {
                        continue;
                    }
                    naive_total_quads += 2; // top + bottom
                    for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                        if get_t(gx as i32 + dx, gz as i32 + dz) < t {
                            naive_total_quads += 1;
                        }
                    }
                }
            }
            let greedy_total_quads = indices.len() / 6;
            let reduction_pct = 100.0 * (1.0 - greedy_total_quads as f32 / naive_total_quads as f32);
            println!(
                "Cloud layer '{}': naive={} quads -> greedy={} quads ({:.1}% reduction)",
                spec.name, naive_total_quads, greedy_total_quads, reduction_pct
            );
            assert!(
                greedy_total_quads * 2 < naive_total_quads,
                "Expected greedy merging to cut total quads by >50% on {} (greedy={}, naive={})",
                spec.name,
                greedy_total_quads,
                naive_total_quads
            );
        }

        // Verify altitude specs match Layer 0 (112..126), Layer 1 (212..246), Layer 2 (360..378)
        assert_eq!(CLOUD_LAYERS[0].altitude, 112.0);
        assert_eq!(CLOUD_LAYERS[0].altitude + CLOUD_LAYERS[0].tier_heights[3], 126.0);
        assert_eq!(CLOUD_LAYERS[1].altitude, 212.0);
        assert_eq!(CLOUD_LAYERS[1].altitude + CLOUD_LAYERS[1].tier_heights[3], 246.0);
        assert_eq!(CLOUD_LAYERS[2].altitude, 360.0);
        assert_eq!(CLOUD_LAYERS[2].altitude + CLOUD_LAYERS[2].tier_heights[3], 378.0);

        // Find a dense interior coordinate inside Layer 1 (Mid Towering Cumulus) for live visual tests
        let mut found = None;
        'outer: for ix in -20..=20 {
            for iz in -20..=20 {
                let x = ix as f32 * CLOUD_LAYERS[1].cell_size;
                let z = iz as f32 * CLOUD_LAYERS[1].cell_size;
                if eval_cloud_layer_density(&CLOUD_LAYERS[1], x, z) > 0.72 {
                    let pos = glam::Vec3::new(x, CLOUD_LAYERS[1].altitude + 12.0, z);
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
