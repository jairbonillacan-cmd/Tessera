use devand_voxel::BlockSampler;
use glam::{IVec3, Vec3};

#[derive(Debug, Clone, Copy)]
pub struct Aabb {
    pub min: Vec3,
    pub max: Vec3,
}

impl Aabb {
    #[inline]
    pub fn from_feet(feet_pos: Vec3, half_width: f32, height: f32) -> Self {
        Self {
            min: Vec3::new(feet_pos.x - half_width, feet_pos.y, feet_pos.z - half_width),
            max: Vec3::new(
                feet_pos.x + half_width,
                feet_pos.y + height,
                feet_pos.z + half_width,
            ),
        }
    }

    #[inline]
    pub fn expanded(&self, delta: Vec3) -> Self {
        Self {
            min: self.min + delta.min(Vec3::ZERO),
            max: self.max + delta.max(Vec3::ZERO),
        }
    }

    /// Contracts the AABB inward by `eps` on every face, clamping each axis to its midpoint
    /// if `eps` exceeds half the box extent so the resulting AABB is never inverted.
    #[inline]
    pub fn inset(&self, eps: f32) -> Self {
        let mid = (self.min + self.max) * 0.5;
        let min = (self.min + Vec3::splat(eps)).min(mid);
        let max = (self.max - Vec3::splat(eps)).max(mid);
        Self { min, max }
    }

    #[inline]
    pub fn intersects(&self, other: &Self) -> bool {
        self.min.x < other.max.x
            && self.max.x > other.min.x
            && self.min.y < other.max.y
            && self.max.y > other.min.y
            && self.min.z < other.max.z
            && self.max.z > other.min.z
    }

    #[inline]
    pub fn translate(&self, offset: Vec3) -> Self {
        Self {
            min: self.min + offset,
            max: self.max + offset,
        }
    }
}

/// Returns `true` if any solid `(min, max)` collider in `boxes` intrudes more than `2 mm`
/// into `entity_aabb`. Touching flush at `0.0` (e.g. floor beneath feet or adjacent wall)
/// returns `false` so adjacent block placement stays clean while overlapping body/head/feet is blocked.
#[inline]
pub fn would_aabbs_overlap_entity(entity_aabb: Aabb, boxes: &[(Vec3, Vec3)]) -> bool {
    let guarded = entity_aabb.inset(0.002);
    boxes.iter().any(|&(bmin, bmax)| {
        guarded.intersects(&Aabb {
            min: bmin,
            max: bmax,
        })
    })
}

/// Gathers exact solid collision AABBs (full 1m cubes, sculpted composites, and extra props) overlapping `region`.
pub fn collect_world_colliders<S: BlockSampler>(
    sampler: &S,
    region: Aabb,
    out: &mut Vec<Aabb>,
) {
    out.clear();
    let min_b = (region.min - Vec3::splat(0.01)).floor().as_ivec3();
    let max_b = (region.max + Vec3::splat(0.01)).floor().as_ivec3();
    let mut raw = Vec::with_capacity(24);

    for y in min_b.y..=max_b.y {
        for z in min_b.z..=max_b.z {
            for x in min_b.x..=max_b.x {
                let p = IVec3::new(x, y, z);
                let block = sampler.get_block(p);
                if !block.is_solid() {
                    continue;
                }
                raw.clear();
                block.collect_world_colliders(p, &mut raw);
                for &(bmin, bmax) in &raw {
                    out.push(Aabb {
                        min: bmin,
                        max: bmax,
                    });
                }
            }
        }
    }

    // Include non-1x1x1 sculpted prop colliders (slender birch trunks, gnarled oak trunks)
    for &(pmin, pmax) in sampler.extra_colliders() {
        let prop_box = Aabb {
            min: pmin,
            max: pmax,
        };
        if region.intersects(&prop_box) {
            out.push(prop_box);
        }
    }
}

/// Sweeps `mover` along a single axis (0=X, 1=Y, 2=Z) against `colliders`, returning clamped displacement.
pub fn sweep_axis(mover: Aabb, colliders: &[Aabb], axis: usize, delta: f32) -> f32 {
    if delta.abs() < 1e-7 {
        return 0.0;
    }
    let a1 = (axis + 1) % 3;
    let a2 = (axis + 2) % 3;
    let eps = 1e-4;
    let mut clamped = delta;

    for col in colliders {
        // Must strictly overlap on the two perpendicular axes
        if mover.max[a1] <= col.min[a1] + eps || mover.min[a1] >= col.max[a1] - eps {
            continue;
        }
        if mover.max[a2] <= col.min[a2] + eps || mover.min[a2] >= col.max[a2] - eps {
            continue;
        }
        if clamped > 0.0 && mover.max[axis] <= col.min[axis] + eps {
            let gap = col.min[axis] - mover.max[axis];
            let allowed = if gap <= eps {
                0.0
            } else {
                (gap - eps).max(0.0)
            };
            if allowed < clamped {
                clamped = allowed;
            }
        } else if clamped < 0.0 && mover.min[axis] >= col.max[axis] - eps {
            let gap = mover.min[axis] - col.max[axis];
            let allowed = if gap <= eps {
                0.0
            } else {
                -(gap - eps).max(0.0)
            };
            if allowed > clamped {
                clamped = allowed;
            }
        }
    }
    clamped
}
