use bytemuck::{Pod, Zeroable};

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct CloudVertex {
    pub pos: [f32; 3],
    pub normal: [f32; 3],
    pub height: f32, // 0.0 = flat bottom, 1.0 = sunlit volumetric crown
}

pub const CLOUD_ALTITUDE: f32 = 74.0;
pub const CLOUD_DRIFT_SPEED: f32 = 1.6;
pub const CLOUD_CELL_SIZE: f32 = 8.0;
const GRID_HALF: i32 = 34; // 68x68 cells = 544m x 544m real 3D volumetric cloud canopy!

/// Exact CPU mirror of `shaders/common.slang::evalCloudDensityAt` so physical 3D cloud geometry
/// matches the real-time projected cloud shadows on the ground 1:1!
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

fn eval_cloud_density(wx: f32, wz: f32) -> f32 {
    let px = wx * 0.0145;
    let pz = wz * 0.0145;
    let n1 = value_noise_2d(px, pz);
    let n2 = value_noise_2d(px * 2.25 + 19.3, pz * 2.25 + 41.7);
    let d = n1 * 0.68 + n2 * 0.32;
    let t = ((d - 0.50) / (0.68 - 0.50)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Builds a real 3D multi-tiered volumetric/isometric cloud mesh centered around `(origin_x, origin_z)`
/// with internal face culling between neighboring cells.
pub fn build_3d_cloud_mesh(origin_x: f32, origin_z: f32) -> (Vec<CloudVertex>, Vec<u32>) {
    let dim = (GRID_HALF * 2) as usize;
    // Height tiers (0 = empty, 1 = 4.2m slab, 2 = 7.6m puffy cloud, 3 = 10.8m towering crown)
    let mut tiers = vec![0u8; dim * dim];

    let snap_x = (origin_x / CLOUD_CELL_SIZE).floor() * CLOUD_CELL_SIZE;
    let snap_z = (origin_z / CLOUD_CELL_SIZE).floor() * CLOUD_CELL_SIZE;

    for gz in 0..dim {
        for gx in 0..dim {
            let wx = snap_x + (gx as i32 - GRID_HALF) as f32 * CLOUD_CELL_SIZE + CLOUD_CELL_SIZE * 0.5;
            let wz = snap_z + (gz as i32 - GRID_HALF) as f32 * CLOUD_CELL_SIZE + CLOUD_CELL_SIZE * 0.5;
            let d = eval_cloud_density(wx, wz);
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

    let tier_heights = [0.0f32, 4.8, 8.8, 12.8];

    for gz in 0..dim {
        for gx in 0..dim {
            let tier = tiers[gx + gz * dim];
            if tier == 0 {
                continue;
            }
            let x0 = snap_x + (gx as i32 - GRID_HALF) as f32 * CLOUD_CELL_SIZE;
            let z0 = snap_z + (gz as i32 - GRID_HALF) as f32 * CLOUD_CELL_SIZE;
            let x1 = x0 + CLOUD_CELL_SIZE;
            let z1 = z0 + CLOUD_CELL_SIZE;
            let y0 = CLOUD_ALTITUDE;
            let y1 = CLOUD_ALTITUDE + tier_heights[tier as usize];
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

            // Exposed side faces (only emit the vertical band rising above the neighbor's tier!)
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
                let sy0 = CLOUD_ALTITUDE + tier_heights[nt as usize];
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
