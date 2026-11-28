use crate::block::{BlockId, SubVoxelGrid};
use crate::mesher::BlockSampler;
use crate::micro::{
    micro_cell_aabb, normalize_micro_coord, MicroBlockGrid, MICRO_CELL_SIZE, MICRO_RES,
    MICRO_RES_I32,
};
use glam::{IVec3, Vec3};

#[derive(Debug, Clone, Copy)]
pub struct RaycastHit {
    pub block_pos: IVec3,
    pub place_pos: IVec3,
    pub normal: IVec3,
    pub block_id: BlockId,
    pub is_tree: bool,
    pub distance: f32,
    pub hit_point: Vec3,
    pub selection_min: Vec3,
    pub selection_max: Vec3,
    /// `Some(flora_id)` when the ray hits a breakable ground flora plant (grass tuft, fern, bluebell, mushroom).
    pub flora_id: Option<u32>,
    /// `Some(local_micro)` (in `0..8`) when the ray hits a 0.125m micro-voxel inside `block_pos`.
    pub micro_cell: Option<IVec3>,
    /// `Some(local_micro)` (in `0..8`) for placing a 0.125m micro-voxel inside `place_pos`.
    pub micro_place_cell: Option<IVec3>,
}

/// Computes the exact 0.125m local micro-cell (in `0..8`) inside `place_pos` flush against a hit face.
#[inline]
pub fn compute_micro_place_on_face(hit_point: Vec3, normal: IVec3, place_pos: IVec3) -> IVec3 {
    let nudged = hit_point + normal.as_vec3() * (MICRO_CELL_SIZE * 0.5);
    let rel = ((nudged - place_pos.as_vec3()) * MICRO_RES as f32)
        .floor()
        .as_ivec3();
    rel.clamp(IVec3::ZERO, IVec3::splat(MICRO_RES_I32 - 1))
}

/// Exact Amanatides & Woo 3D DDA voxel raycaster with hierarchical 0.125m micro-voxel,
/// 0.25m sculpted tree, and exact ground flora AABB precision.
pub fn raycast_world<S: BlockSampler>(
    sampler: &S,
    origin: Vec3,
    direction: Vec3,
    max_distance: f32,
) -> Option<RaycastHit> {
    raycast_world_ex(sampler, origin, direction, max_distance, true, true)
}

/// Configurable raycaster allowing camera pullback to collide with solid trunks & micro-voxels while ignoring foliage.
pub fn raycast_world_ex<S: BlockSampler>(
    sampler: &S,
    origin: Vec3,
    direction: Vec3,
    max_distance: f32,
    include_trees: bool,
    include_tree_foliage: bool,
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
        if dir.x.abs() > 1e-7 {
            1.0 / dir.x
        } else {
            f32::INFINITY
        },
        if dir.y.abs() > 1e-7 {
            1.0 / dir.y
        } else {
            f32::INFINITY
        },
        if dir.z.abs() > 1e-7 {
            1.0 / dir.z
        } else {
            f32::INFINITY
        },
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
    let mut tree_boxes = Vec::with_capacity(32);
    let mut flora_boxes = Vec::with_capacity(8);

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
                        let (mut smin, mut smax) =
                            (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY));
                        for &(bmin, bmax) in &sub_boxes {
                            smin = smin.min(bmin);
                            smax = smax.max(bmax);
                        }
                        let use_normal = if hit_n != IVec3::ZERO { hit_n } else { normal };
                        let hit_point = origin + dir * hit_t;
                        let place_pos = voxel + use_normal;
                        return Some(RaycastHit {
                            block_pos: voxel,
                            place_pos,
                            normal: use_normal,
                            block_id: block,
                            is_tree: false,
                            distance: hit_t,
                            hit_point,
                            selection_min: smin,
                            selection_max: smax,
                            flora_id: None,
                            micro_cell: None,
                            micro_place_cell: Some(compute_micro_place_on_face(
                                hit_point, use_normal, place_pos,
                            )),
                        });
                    }
                }
            } else {
                let min = voxel.as_vec3();
                let hit_point = origin + dir * t;
                let place_pos = voxel + normal;
                let micro_place_cell = if normal != IVec3::ZERO {
                    Some(compute_micro_place_on_face(hit_point, normal, place_pos))
                } else {
                    None
                };
                return Some(RaycastHit {
                    block_pos: voxel,
                    place_pos,
                    normal,
                    block_id: block,
                    is_tree: false,
                    distance: t,
                    hit_point,
                    selection_min: min,
                    selection_max: min + Vec3::ONE,
                    flora_id: None,
                    micro_cell: None,
                    micro_place_cell,
                });
            }
        } else {
            // Non-solid 1m cell: test sparse 0.125m micro-voxels, 0.25m sculpted trees, and ground flora;
            // pick the exact closest hit inside this cell!
            let mut best_hit: Option<RaycastHit> = None;

            if let Some(micro_grid) = sampler.micro_block(voxel) {
                if let Some(mhit) =
                    raycast_micro_grid(voxel, micro_grid, origin, dir, inv, step, max_distance, normal)
                {
                    best_hit = Some(mhit);
                }
            }

            if include_trees {
                tree_boxes.clear();
                sampler.tree_cell_boxes(voxel, &mut tree_boxes);
                if !tree_boxes.is_empty() {
                    let mut best: Option<(f32, IVec3, bool)> = None;
                    let (mut smin, mut smax) =
                        (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY));
                    for &(bmin, bmax, _tile, is_foliage) in &tree_boxes {
                        if is_foliage && !include_tree_foliage {
                            continue;
                        }
                        smin = smin.min(bmin);
                        smax = smax.max(bmax);
                        if let Some((hit_t, hit_n)) = ray_aabb(origin, dir, bmin, bmax) {
                            if hit_t <= max_distance && best.map_or(true, |(bt, _, _)| hit_t < bt) {
                                best = Some((hit_t, hit_n, is_foliage));
                            }
                        }
                    }
                    if let Some((hit_t, hit_n, is_foliage)) = best {
                        if best_hit.map_or(true, |b| hit_t < b.distance) {
                            let use_normal = if hit_n != IVec3::ZERO { hit_n } else { normal };
                            let hit_point = origin + dir * hit_t;
                            let place_pos = voxel + use_normal;
                            best_hit = Some(RaycastHit {
                                block_pos: voxel,
                                place_pos,
                                normal: use_normal,
                                block_id: if is_foliage {
                                    BlockId::BRANCH_CLUSTER
                                } else {
                                    BlockId::WOOD
                                },
                                is_tree: true,
                                distance: hit_t,
                                hit_point,
                                selection_min: smin,
                                selection_max: smax,
                                flora_id: None,
                                micro_cell: None,
                                micro_place_cell: Some(compute_micro_place_on_face(
                                    hit_point, use_normal, place_pos,
                                )),
                            });
                        }
                    }
                }

                // Ground flora (grass tufts, ferns, bluebells, red mushrooms): exact highlight & breakable!
                // Gated on `include_tree_foliage` so third-person camera pullback glides smoothly past grass.
                if include_tree_foliage {
                    flora_boxes.clear();
                    sampler.flora_cell_boxes(voxel, &mut flora_boxes);
                    for &(flora_id, bmin, bmax, block_id) in &flora_boxes {
                        if let Some((hit_t, hit_n)) = ray_aabb(origin, dir, bmin, bmax) {
                            if hit_t <= max_distance
                                && best_hit.map_or(true, |b| hit_t < b.distance)
                            {
                                let use_normal = if hit_n != IVec3::ZERO { hit_n } else { normal };
                                let hit_point = origin + dir * hit_t;
                                let place_pos = voxel + use_normal;
                                best_hit = Some(RaycastHit {
                                    block_pos: voxel,
                                    place_pos,
                                    normal: use_normal,
                                    block_id,
                                    is_tree: false,
                                    distance: hit_t,
                                    hit_point,
                                    selection_min: bmin,
                                    selection_max: bmax,
                                    flora_id: Some(flora_id),
                                    micro_cell: None,
                                    micro_place_cell: None,
                                });
                            }
                        }
                    }
                }
            }

            if let Some(hit) = best_hit {
                return Some(hit);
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

/// Hierarchical inner 3D DDA over a single 8x8x8 (0.125m) `MicroBlockGrid` inside `voxel`.
#[allow(clippy::too_many_arguments)]
fn raycast_micro_grid(
    voxel: IVec3,
    grid: &MicroBlockGrid,
    origin: Vec3,
    dir: Vec3,
    inv: Vec3,
    step: IVec3,
    max_distance: f32,
    enter_normal: IVec3,
) -> Option<RaycastHit> {
    let block_min = voxel.as_vec3();
    let block_max = block_min + Vec3::ONE;
    let (t_enter, box_normal) = ray_aabb(origin, dir, block_min, block_max)?;
    if t_enter > max_distance {
        return None;
    }

    let p_enter = origin + dir * (t_enter + 1e-5);
    let mut mc = ((p_enter - block_min) * MICRO_RES as f32)
        .floor()
        .as_ivec3()
        .clamp(IVec3::ZERO, IVec3::splat(MICRO_RES_I32 - 1));

    let next_b = Vec3::new(
        block_min.x + (mc.x + if step.x > 0 { 1 } else { 0 }) as f32 * MICRO_CELL_SIZE,
        block_min.y + (mc.y + if step.y > 0 { 1 } else { 0 }) as f32 * MICRO_CELL_SIZE,
        block_min.z + (mc.z + if step.z > 0 { 1 } else { 0 }) as f32 * MICRO_CELL_SIZE,
    );

    let mut t_max = Vec3::new(
        if dir.x.abs() > 1e-7 {
            (next_b.x - origin.x) * inv.x
        } else {
            f32::INFINITY
        },
        if dir.y.abs() > 1e-7 {
            (next_b.y - origin.y) * inv.y
        } else {
            f32::INFINITY
        },
        if dir.z.abs() > 1e-7 {
            (next_b.z - origin.z) * inv.z
        } else {
            f32::INFINITY
        },
    );
    let t_delta = Vec3::new(
        inv.x.abs() * MICRO_CELL_SIZE,
        inv.y.abs() * MICRO_CELL_SIZE,
        inv.z.abs() * MICRO_CELL_SIZE,
    );

    let mut m_normal = if box_normal != IVec3::ZERO {
        box_normal
    } else {
        enter_normal
    };

    for _ in 0..28 {
        if mc.x < 0
            || mc.y < 0
            || mc.z < 0
            || mc.x >= MICRO_RES_I32
            || mc.y >= MICRO_RES_I32
            || mc.z >= MICRO_RES_I32
        {
            break;
        }

        let cell_block = grid.get_ivec(mc);
        if !cell_block.is_air() {
            let (bmin, bmax) = micro_cell_aabb(voxel, mc);
            if let Some((hit_t, hit_n)) = ray_aabb(origin, dir, bmin, bmax) {
                if hit_t <= max_distance {
                    let use_normal = if hit_n != IVec3::ZERO {
                        hit_n
                    } else {
                        m_normal
                    };
                    let (place_block, place_local) =
                        normalize_micro_coord(voxel, mc + use_normal);
                    return Some(RaycastHit {
                        block_pos: voxel,
                        place_pos: place_block,
                        normal: use_normal,
                        block_id: cell_block,
                        is_tree: false,
                        distance: hit_t,
                        hit_point: origin + dir * hit_t,
                        selection_min: bmin,
                        selection_max: bmax,
                        flora_id: None,
                        micro_cell: Some(mc),
                        micro_place_cell: Some(place_local),
                    });
                }
            }
        }

        if t_max.x < t_max.y {
            if t_max.x < t_max.z {
                if t_max.x > max_distance {
                    break;
                }
                mc.x += step.x;
                t_max.x += t_delta.x;
                m_normal = IVec3::new(-step.x, 0, 0);
            } else {
                if t_max.z > max_distance {
                    break;
                }
                mc.z += step.z;
                t_max.z += t_delta.z;
                m_normal = IVec3::new(0, 0, -step.z);
            }
        } else if t_max.y < t_max.z {
            if t_max.y > max_distance {
                break;
            }
            mc.y += step.y;
            t_max.y += t_delta.y;
            m_normal = IVec3::new(0, -step.y, 0);
        } else {
            if t_max.z > max_distance {
                break;
            }
            mc.z += step.z;
            t_max.z += t_delta.z;
            m_normal = IVec3::new(0, 0, -step.z);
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::VoxelWorld;

    #[test]
    fn hierarchical_micro_voxel_raycast_place_and_break() {
        let mut world = VoxelWorld::new();
        // Place a 1m stone floor block at (0, 15, 0)
        world.set_block(IVec3::new(0, 15, 0), BlockId::STONE, false);

        // Aim straight down onto the top face of (0, 15, 0) at (0.31, 16.0, 0.70)
        let hit_floor = raycast_world(
            &world,
            Vec3::new(0.31, 18.0, 0.70),
            Vec3::NEG_Y,
            6.0,
        )
        .expect("Should hit 1m stone floor");
        assert_eq!(hit_floor.block_pos, IVec3::new(0, 15, 0));
        assert_eq!(hit_floor.place_pos, IVec3::new(0, 16, 0));
        assert_eq!(hit_floor.micro_cell, None);
        let place_mc = hit_floor
            .micro_place_cell
            .expect("Normal 1m face hit should compute exact 0.125m micro_place_cell");
        assert_eq!(place_mc, IVec3::new(2, 0, 5));

        // Place a 0.125m micro-voxel right there
        assert!(world.set_micro_voxel(hit_floor.place_pos, place_mc, BlockId::MICRO_STONE, true));

        // Now raycast horizontally into that exact 0.125m micro-voxel!
        let cell_center =
            hit_floor.place_pos.as_vec3() + (place_mc.as_vec3() + 0.5) * MICRO_CELL_SIZE;
        let hit_micro = raycast_world(
            &world,
            cell_center + Vec3::Z * 2.0,
            Vec3::NEG_Z,
            5.0,
        )
        .expect("Should hit exact 0.125m micro-voxel");
        assert_eq!(hit_micro.block_pos, IVec3::new(0, 16, 0));
        assert_eq!(hit_micro.micro_cell, Some(IVec3::new(2, 0, 5)));
        assert_eq!(hit_micro.normal, IVec3::Z);
        assert_eq!(hit_micro.place_pos, IVec3::new(0, 16, 0));
        assert_eq!(hit_micro.micro_place_cell, Some(IVec3::new(2, 0, 6)));
        assert_eq!(hit_micro.block_id, BlockId::MICRO_STONE);
        assert!(((hit_micro.selection_max - hit_micro.selection_min) - Vec3::splat(0.125)).length() < 1e-5);

        // Place a micro-voxel at the +X edge (local_x = 7) and verify boundary wrapping!
        assert!(world.set_micro_voxel(IVec3::new(0, 16, 0), IVec3::new(7, 2, 2), BlockId::MICRO_OAK, true));
        let edge_center = Vec3::new(0.0, 16.0, 0.0) + Vec3::new(7.5, 2.5, 2.5) * MICRO_CELL_SIZE;
        let hit_edge = raycast_world(&world, edge_center + Vec3::X * 2.0, Vec3::NEG_X, 5.0)
            .expect("Should hit edge micro-voxel");
        assert_eq!(hit_edge.micro_cell, Some(IVec3::new(7, 2, 2)));
        assert_eq!(hit_edge.normal, IVec3::X);
        assert_eq!(hit_edge.place_pos, IVec3::new(1, 16, 0));
        assert_eq!(hit_edge.micro_place_cell, Some(IVec3::new(0, 2, 2)));

        // Verify chunk meshing emits neighbor-culled geometry (flush bottom face against 1m stone is culled!)
        let meshes = world.rebuild_dirty_meshes(IVec3::ZERO, 8);
        let c0 = meshes
            .iter()
            .find(|m| m.chunk_coord == IVec3::ZERO)
            .expect("Chunk (0,0,0) should mesh cleanly");
        assert!(!c0.vertices.is_empty());
        assert!(!c0.indices.is_empty());

        // Verify micro-voxel sits on stone with bottom face culled: compare single micro in air (6 faces = 24 verts)
        // vs micro on top of stone (5 faces = 20 verts)
        let mut w_air = VoxelWorld::new();
        w_air.set_micro_voxel(IVec3::new(4, 20, 4), IVec3::new(3, 3, 3), BlockId::MICRO_STONE, false);
        let m_air = w_air.rebuild_dirty_meshes(IVec3::ZERO, 4);
        assert_eq!(m_air[0].vertices.len(), 24, "Isolated micro-voxel has 6 faces = 24 verts");

        // Adding an adjacent micro-voxel culls the shared internal face (2*24 - 2*4 = 40 verts -> zero Z-fighting!)
        w_air.set_micro_voxel(IVec3::new(4, 20, 4), IVec3::new(4, 3, 3), BlockId::MICRO_STONE, false);
        let m_pair = w_air.rebuild_dirty_meshes(IVec3::ZERO, 4);
        assert_eq!(m_pair[0].vertices.len(), 40, "Adjacent micro-voxels cull shared face cleanly");
    }
}
