use crate::block::{BlockId, SubVoxelGrid};
use crate::mesher::BlockSampler;
use glam::{IVec3, Vec3};

#[derive(Debug, Clone, Copy)]
pub struct RaycastHit {
    pub block_pos: IVec3,
    pub place_pos: IVec3,
    pub normal: IVec3,
    pub block_id: BlockId,
    pub distance: f32,
    pub hit_point: Vec3,
    pub selection_min: Vec3,
    pub selection_max: Vec3,
}

/// Exact Amanatides & Woo 3D DDA voxel raycaster with sub-voxel AABB precision.
pub fn raycast_world<S: BlockSampler>(
    sampler: &S,
    origin: Vec3,
    direction: Vec3,
    max_distance: f32,
) -> Option<RaycastHit> {
    let dir = direction.normalize_or_zero();
    if dir.length_squared() < 1e-6 {
        return None;
    }

    let mut voxel = origin.floor().as_ivec3();
    let step = IVec3::new(
        if dir.x >= 0.0 { 1 } else { -1 },
        if dir.y >= 0.0 { 1 } else { -1 },
        if dir.z >= 0.0 { 1 } else { -1 },
    );

    let inv = Vec3::new(
        if dir.x.abs() > 1e-7 { 1.0 / dir.x } else { f32::INFINITY },
        if dir.y.abs() > 1e-7 { 1.0 / dir.y } else { f32::INFINITY },
        if dir.z.abs() > 1e-7 { 1.0 / dir.z } else { f32::INFINITY },
    );

    let next_boundary = Vec3::new(
        voxel.x as f32 + if step.x > 0 { 1.0 } else { 0.0 },
        voxel.y as f32 + if step.y > 0 { 1.0 } else { 0.0 },
        voxel.z as f32 + if step.z > 0 { 1.0 } else { 0.0 },
    );

    let mut t_max = Vec3::new(
        if dir.x.abs() > 1e-7 {
            (next_boundary.x - origin.x) * inv.x
        } else {
            f32::INFINITY
        },
        if dir.y.abs() > 1e-7 {
            (next_boundary.y - origin.y) * inv.y
        } else {
            f32::INFINITY
        },
        if dir.z.abs() > 1e-7 {
            (next_boundary.z - origin.z) * inv.z
        } else {
            f32::INFINITY
        },
    );

    let t_delta = Vec3::new(inv.x.abs(), inv.y.abs(), inv.z.abs());

    let mut t = 0.0f32;
    let mut normal = IVec3::ZERO;
    let mut sub_boxes = Vec::with_capacity(32);

    while t <= max_distance {
        let block = sampler.get_block(voxel);
        if block.is_solid() {
            if block.is_subvoxel() {
                if let Some(grid) = SubVoxelGrid::for_block(block, voxel) {
                    sub_boxes.clear();
                    grid.world_aabbs(voxel, &mut sub_boxes);
                    let mut best: Option<(f32, IVec3, Vec3, Vec3)> = None;
                    for &(bmin, bmax) in &sub_boxes {
                        if let Some((hit_t, hit_n)) = ray_aabb(origin, dir, bmin, bmax) {
                            if hit_t <= max_distance
                                && best.map_or(true, |(bt, _, _, _)| hit_t < bt)
                            {
                                best = Some((hit_t, hit_n, bmin, bmax));
                            }
                        }
                    }
                    if let Some((hit_t, hit_n, _, _)) = best {
                        // Show selection box around the combined sub-voxel bounds
                        let (mut smin, mut smax) = (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY));
                        for &(bmin, bmax) in &sub_boxes {
                            smin = smin.min(bmin);
                            smax = smax.max(bmax);
                        }
                        let use_normal = if hit_n != IVec3::ZERO { hit_n } else { normal };
                        return Some(RaycastHit {
                            block_pos: voxel,
                            place_pos: voxel + use_normal,
                            normal: use_normal,
                            block_id: block,
                            distance: hit_t,
                            hit_point: origin + dir * hit_t,
                            selection_min: smin,
                            selection_max: smax,
                        });
                    }
                }
            } else {
                let min = voxel.as_vec3();
                return Some(RaycastHit {
                    block_pos: voxel,
                    place_pos: voxel + normal,
                    normal,
                    block_id: block,
                    distance: t,
                    hit_point: origin + dir * t,
                    selection_min: min,
                    selection_max: min + Vec3::ONE,
                });
            }
        }

        if t_max.x < t_max.y {
            if t_max.x < t_max.z {
                voxel.x += step.x;
                t = t_max.x;
                t_max.x += t_delta.x;
                normal = IVec3::new(-step.x, 0, 0);
            } else {
                voxel.z += step.z;
                t = t_max.z;
                t_max.z += t_delta.z;
                normal = IVec3::new(0, 0, -step.z);
            }
        } else if t_max.y < t_max.z {
            voxel.y += step.y;
            t = t_max.y;
            t_max.y += t_delta.y;
            normal = IVec3::new(0, -step.y, 0);
        } else {
            voxel.z += step.z;
            t = t_max.z;
            t_max.z += t_delta.z;
            normal = IVec3::new(0, 0, -step.z);
        }
    }

    None
}

fn ray_aabb(origin: Vec3, dir: Vec3, min: Vec3, max: Vec3) -> Option<(f32, IVec3)> {
    let mut tmin = 0.0f32;
    let mut tmax = f32::INFINITY;
    let mut hit_normal = IVec3::ZERO;

    for axis in 0..3 {
        let d = dir[axis];
        let o = origin[axis];
        if d.abs() < 1e-7 {
            if o < min[axis] || o > max[axis] {
                return None;
            }
        } else {
            let inv_d = 1.0 / d;
            let mut t1 = (min[axis] - o) * inv_d;
            let mut t2 = (max[axis] - o) * inv_d;
            let mut n = IVec3::ZERO;
            n[axis] = -1;
            if t1 > t2 {
                std::mem::swap(&mut t1, &mut t2);
                n[axis] = 1;
            }
            if t1 > tmin {
                tmin = t1;
                hit_normal = n;
            }
            tmax = tmax.min(t2);
            if tmin > tmax {
                return None;
            }
        }
    }

    Some((tmin, hit_normal))
}
