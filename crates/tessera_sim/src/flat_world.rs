use devand_voxel::{
    BlockId, Chunk, ChunkStorage, FloraKind, TreeSpecies, VoxelWorld, WoodlandPropMesh, CHUNK_SIZE,
};
use glam::{IVec3, Vec3};

pub const FLAT_SURFACE_Y: i32 = 16;
pub const WORLD_MIN_Y: i32 = -512;
pub const WORLD_MAX_Y: i32 = 512;
pub const WORLD_MIN_CHUNK_Y: i32 = WORLD_MIN_Y / CHUNK_SIZE as i32; // -16 (covers y = -512..-481)
pub const WORLD_MAX_CHUNK_Y: i32 = WORLD_MAX_Y / CHUNK_SIZE as i32; // 16 (covers y = 512 inclusive!)

/// Generates a crisp layered flat world chunk spanning `y = -512..+512`:
/// - `y = -512..-1`: uniform deep stone strata (instant zero-overhead palette storage until dug!)
/// - `y = 0..11`: stone, `12..14`: dirt, `15`: grass
/// - `y = 16..511`: buildable open sky up to the stratospheric cloud decks
pub fn generate_flat_chunk(coord: IVec3) -> Chunk {
    if coord.y < WORLD_MIN_CHUNK_Y || coord.y > WORLD_MAX_CHUNK_Y {
        return Chunk::new_empty(coord);
    }
    if coord.y < 0 {
        return Chunk {
            coord,
            storage: ChunkStorage::uniform(BlockId::STONE),
            dirty_mesh: true,
            modified: false,
        };
    }
    if coord.y > 0 {
        return Chunk::new_empty(coord);
    }

    let mut chunk = Chunk::new_empty(coord);
    for y in 0..FLAT_SURFACE_Y as usize {
        let block = if y < 12 {
            BlockId::STONE
        } else if y < 15 {
            BlockId::DIRT
        } else {
            BlockId::GRASS
        };
        for z in 0..CHUNK_SIZE {
            for x in 0..CHUNK_SIZE {
                chunk.set(x, y, z, block);
            }
        }
    }
    chunk.dirty_mesh = true;
    chunk.modified = false;
    chunk
}

#[inline]
fn hash_xz(x: i32, z: i32) -> u32 {
    let mut h = (x.wrapping_mul(374761393) ^ z.wrapping_mul(668265263)) as u32;
    h = (h ^ (h >> 13)).wrapping_mul(1274126177);
    h ^ (h >> 16)
}

#[inline]
fn ruin_stone(x: i32, y: i32, z: i32) -> BlockId {
    if hash_xz(x.wrapping_add(y * 17), z.wrapping_sub(y * 13)) % 3 == 0 {
        BlockId::MOSSY_STONE
    } else {
        BlockId::STONE
    }
}

/// Stamps curated Milestone 1 playground landmarks around spawn:
/// 1. Mossy Stone Plaza & Illuminated Archway Pavilion
/// 2. Dark Enclosed Lantern Sanctuary (true 3D skylight interior darkness + warm Amber Lantern bounce!)
/// 3. Sunken Crystal-Clear Woodland Pond with timber dock & submerged glowing Amber Lanterns
/// 4. Organic Forest Leaf-Litter Trails (`FOREST_PATH`) & oak root leaf carpets
/// 5. Sub-Voxel Branch Stepping Stones & Physics/Parkour Test Course
pub fn stamp_playground_structures(world: &mut VoxelWorld) {
    let base_y = FLAT_SURFACE_Y;

    // 1. Stone Plaza & Illuminated Mossy Archway Pavilion
    for x in -5i32..=5 {
        for z in -7i32..=3 {
            let border = x.abs() == 5 || z == -7 || z == 3;
            let block = if border {
                ruin_stone(x, base_y - 1, z)
            } else if (x + z) % 2 == 0 {
                BlockId::FOREST_PATH
            } else {
                ruin_stone(x, base_y - 1, z)
            };
            world.set_block(IVec3::new(x, base_y - 1, z), block, false);
        }
    }

    for &(px, pz) in &[(-4, -6), (4, -6), (-4, 2), (4, 2)] {
        for dy in 0..6 {
            let b = if dy <= 1 {
                BlockId::MOSSY_STONE
            } else {
                ruin_stone(px, base_y + dy, pz)
            };
            world.set_block(IVec3::new(px, base_y + dy, pz), b, false);
        }
        world.set_block(IVec3::new(px, base_y + 6, pz), BlockId::WOOD, false);
    }
    for x in -4..=4 {
        world.set_block(IVec3::new(x, base_y + 6, -6), ruin_stone(x, 6, -6), false);
        world.set_block(IVec3::new(x, base_y + 6, 2), ruin_stone(x, 6, 2), false);
    }
    for z in -6..=2 {
        world.set_block(IVec3::new(-4, base_y + 6, z), BlockId::WOOD, false);
        world.set_block(IVec3::new(4, base_y + 6, z), BlockId::WOOD, false);
    }
    for x in -1..=1 {
        for z in -3..=-1 {
            world.set_block(IVec3::new(x, base_y, z), ruin_stone(x, 0, z), false);
        }
    }
    world.set_block(IVec3::new(0, base_y + 1, -2), BlockId::AMBER_LANTERN, false);
    world.set_block(IVec3::new(-3, base_y + 3, -6), BlockId::AMBER_LANTERN, false);
    world.set_block(IVec3::new(3, base_y + 3, -6), BlockId::AMBER_LANTERN, false);
    world.set_block(IVec3::new(-3, base_y + 3, 2), BlockId::AMBER_LANTERN, false);
    world.set_block(IVec3::new(3, base_y + 3, 2), BlockId::AMBER_LANTERN, false);

    // 2. Dark Enclosed Lantern Sanctuary (East: deep 3D skylight occlusion + glowing Amber Lanterns!)
    let rx0 = 9;
    let rx1 = 17;
    let rz0 = -6;
    let rz1 = 2;
    let rh = 5;
    for y in base_y..=(base_y + rh) {
        for z in rz0..=rz1 {
            for x in rx0..=rx1 {
                let wall = x == rx0 || x == rx1 || z == rz0 || z == rz1 || y == base_y + rh;
                if !wall {
                    continue;
                }
                let doorway = x == rx0 && z >= -3 && z <= -1 && y < base_y + 3;
                if doorway {
                    continue;
                }
                world.set_block(IVec3::new(x, y, z), ruin_stone(x, y, z), false);
            }
        }
    }
    for z in (rz0 + 1)..rz1 {
        for x in (rx0 + 1)..rx1 {
            world.set_block(
                IVec3::new(x, base_y - 1, z),
                ruin_stone(x, base_y - 1, z),
                false,
            );
        }
    }
    // Single dramatic Hero Pedestal Amber Lantern inside the dark sanctuary (moody shadow contrast!)
    world.set_block(IVec3::new(15, base_y, -2), BlockId::MOSSY_STONE, false);
    world.set_block(IVec3::new(15, base_y + 1, -2), BlockId::WOOD, false);
    world.set_block(IVec3::new(15, base_y + 2, -2), BlockId::AMBER_LANTERN, false);

    // 3. Sunken Crystal-Clear Woodland Pond (South-East of Plaza: x = 3..=12, z = 5..=13)
    let pond_cx = 7.5f32;
    let pond_cz = 9.0f32;
    for z in 4i32..=14 {
        for x in 2i32..=13 {
            let dx = (x as f32 + 0.5 - pond_cx) / 4.4;
            let dz = (z as f32 + 0.5 - pond_cz) / 3.8;
            let wobble = ((hash_xz(x, z) % 100) as f32 / 100.0 - 0.5) * 0.16;
            let r2 = dx * dx + dz * dz + wobble;

            if r2 < 0.92 {
                // Carve 2-block-deep pond basin filled with shimmering translucent water
                let depth = if r2 < 0.48 { 3 } else { 2 };
                for d in 1..=depth {
                    world.set_block(IVec3::new(x, base_y - d, z), BlockId::WATER, false);
                }
                let bed_block = if (x + z) % 3 == 0 {
                    BlockId::MOSSY_STONE
                } else {
                    BlockId::DIRT
                };
                world.set_block(IVec3::new(x, base_y - depth - 1, z), bed_block, false);
            } else if r2 < 1.38 {
                // Organic mossy stone & wet forest-loam shoreline rim
                let rim = if hash_xz(x + 3, z - 5) % 2 == 0 {
                    BlockId::MOSSY_STONE
                } else {
                    BlockId::FOREST_PATH
                };
                world.set_block(IVec3::new(x, base_y - 1, z), rim, false);
            }
        }
    }
    // Rustic timber mini-dock stepping out over the pond + warm dock lantern + 2 submerged lanterns!
    for x in 2..=5 {
        world.set_block(IVec3::new(x, base_y - 1, 9), BlockId::WOOD, false);
    }
    world.set_block(IVec3::new(2, base_y, 8), BlockId::WOOD, false);
    world.set_block(IVec3::new(2, base_y + 1, 8), BlockId::AMBER_LANTERN, false);
    world.set_block(IVec3::new(7, base_y - 3, 8), BlockId::AMBER_LANTERN, false);
    world.set_block(IVec3::new(9, base_y - 3, 10), BlockId::AMBER_LANTERN, false);

    // 4. Winding Organic Leaf-Litter Forest Paths (`FOREST_PATH` — Image 2 soil warmth!)
    let mut stamp_path_disc = |cx: i32, cz: i32, radius: f32| {
        let r_ceil = radius.ceil() as i32;
        for dz in -r_ceil..=r_ceil {
            for dx in -r_ceil..=r_ceil {
                let x = cx + dx;
                let z = cz + dz;
                let dist = ((dx * dx + dz * dz) as f32).sqrt();
                let jitter = ((hash_xz(x, z) % 100) as f32 / 100.0) * 0.65;
                if dist + jitter <= radius + 0.35 {
                    let cur = world.get_block(IVec3::new(x, base_y - 1, z));
                    if cur == BlockId::GRASS {
                        world.set_block(IVec3::new(x, base_y - 1, z), BlockId::FOREST_PATH, false);
                    }
                }
            }
        }
    };
    // Path from spawn (0, 11) north to pavilion (0, 3)
    for z in 3..=13 {
        let curve = ((z as f32 * 0.45).sin() * 1.1).round() as i32;
        stamp_path_disc(curve, z, 1.5);
    }
    // Path from pavilion east to dark sanctuary doorway (5..=9, z=-2)
    for x in 5..=9 {
        stamp_path_disc(x, -2, 1.4);
    }
    // Path from pavilion north-west into the Birch & Ancient Oak forest grove
    for i in 0..=18 {
        let t = i as f32 / 18.0;
        let px = (-2.0 - t * 14.0 + (t * 4.5).sin() * 1.6).round() as i32;
        let pz = (-7.0 - t * 11.0).round() as i32;
        stamp_path_disc(px, pz, 1.7);
    }
    // Path from pavilion north-east through the birch clearing
    for i in 0..=14 {
        let t = i as f32 / 14.0;
        let px = (1.0 + t * 10.0 + (t * 3.0).cos() * 1.3).round() as i32;
        let pz = (-8.0 - t * 10.0).round() as i32;
        stamp_path_disc(px, pz, 1.4);
    }
    // Natural fallen leaf-litter carpets underneath the Hero Oaks
    for &(ox, oz) in &[(-12, -6), (-22, -14), (16, 12), (-6, -24)] {
        stamp_path_disc(ox, oz, 3.6);
    }

    // 5. Sub-Voxel Branch Stepping Stones (tests 0.25m sub-voxel rendering & 0.56m step-up)
    for i in 0..4 {
        world.set_block(
            IVec3::new(-9 + i * 2, base_y, 3),
            BlockId::BRANCH_CLUSTER,
            false,
        );
    }

    // 6. Movement & Physics Test Course (South-West: Stairs, Jump Gaps, Sneak Tunnel)
    for step in 0..5 {
        for w in 0..3 {
            for fill_y in 0..=step {
                world.set_block(
                    IVec3::new(-12 + w, base_y + fill_y, 7 + step),
                    ruin_stone(-12 + w, base_y + fill_y, 7 + step),
                    false,
                );
            }
        }
    }
    for z in 12..=14 {
        for x in -12..=-10 {
            world.set_block(IVec3::new(x, base_y + 4, z), BlockId::WOOD, false);
        }
    }
    world.set_block(IVec3::new(-11, base_y + 5, 14), BlockId::AMBER_LANTERN, false);

    for z in 18..=20 {
        for x in -12..=-10 {
            world.set_block(IVec3::new(x, base_y + 4, z), BlockId::STONE, false);
        }
    }
    for z in 25..=27 {
        for x in -12..=-10 {
            world.set_block(IVec3::new(x, base_y + 4, z), BlockId::WOOD, false);
        }
    }
    world.set_block(IVec3::new(-11, base_y + 5, 26), BlockId::AMBER_LANTERN, false);

    for z in 6..=11 {
        world.set_block(IVec3::new(-7, base_y, z), ruin_stone(-7, 0, z), false);
        world.set_block(IVec3::new(-7, base_y + 1, z), ruin_stone(-7, 1, z), false);
        world.set_block(IVec3::new(-7, base_y + 2, z), ruin_stone(-7, 2, z), false);
        world.set_block(IVec3::new(-4, base_y, z), ruin_stone(-4, 0, z), false);
        world.set_block(IVec3::new(-4, base_y + 1, z), ruin_stone(-4, 1, z), false);
        world.set_block(IVec3::new(-4, base_y + 2, z), ruin_stone(-4, 2, z), false);
        world.set_block(IVec3::new(-6, base_y + 2, z), BlockId::WOOD, false);
        world.set_block(IVec3::new(-5, base_y + 2, z), BlockId::WOOD, false);
    }
    world.set_block(IVec3::new(-6, base_y + 1, 8), BlockId::BRANCH_CLUSTER, false);
    world.set_block(IVec3::new(-5, base_y + 1, 8), BlockId::BRANCH_CLUSTER, false);

    // 7. Bold Sculpted Architectural Composite Blocks Showcase (each breaks as ONE whole unit!)
    stamp_composite_showcase(world);
}

/// Stamps tasteful bold architectural composite pieces (`CARVED_PILLAR`, `LANTERN_POST`,
/// `MOSSY_PLINTH`, `STONE_SLAB`, `TIMBER_BEAM`) beside the spawn plaza entrance so players
/// immediately see and interact with large sculpted 1-click-breakable blocks!
pub fn stamp_composite_showcase(world: &mut VoxelWorld) {
    let base_y = FLAT_SURFACE_Y;

    // Subtle stone foundation pavers anchoring the architectural monument
    if world.get_block(IVec3::new(-2, base_y - 1, 5)) == BlockId::GRASS {
        world.set_block(IVec3::new(-2, base_y - 1, 5), BlockId::MOSSY_STONE, false);
    }
    if world.get_block(IVec3::new(-3, base_y - 1, 5)) == BlockId::GRASS {
        world.set_block(IVec3::new(-3, base_y - 1, 5), BlockId::STONE, false);
    }

    // Carved Stone Pillar topped with a glowing Stone Lantern Post (each breaks as 1 whole unit!)
    world.set_block(IVec3::new(-2, base_y, 5), BlockId::CARVED_PILLAR, false);
    world.set_block(IVec3::new(-2, base_y + 1, 5), BlockId::LANTERN_POST, false);

    // Adjacent Mossy Ruin Plinth & walkable 0.5m Carved Stone Slab step
    world.set_block(IVec3::new(-3, base_y, 5), BlockId::MOSSY_PLINTH, false);
    world.set_block(IVec3::new(-3, base_y, 4), BlockId::STONE_SLAB, false);

    // Sturdy Timber Crossbeam corbels framing the plaza entrance archway
    world.set_block(IVec3::new(-3, base_y + 5, 2), BlockId::TIMBER_BEAM, false);
    world.set_block(IVec3::new(3, base_y + 5, 2), BlockId::TIMBER_BEAM, false);
}

/// Builds varied non-1x1x1 sculpted woodland trees (Gnarled Oaks, Tall Slender White Birches,
/// Conifer Pines, Gnarled Snags) and dense 3D woodland ground flora (swaying grass tufts,
/// ferns, cobalt bluebell patches, red-cap mushrooms) — directly inspired by Image 2!
pub fn build_woodland_grove(seed: u64) -> WoodlandPropMesh {
    let mut mesh = WoodlandPropMesh::default();
    let y = FLAT_SURFACE_Y as f32;

    // Hero Gnarled Ancient Oaks framing the clearing (crooked branches & lush backlit canopies)
    let oaks = [
        (-11.5, -5.5),
        (-7.5, -10.5),
        (-22.0, -14.0),
        (16.5, 13.5),
        (-24.0, 16.0),
        (28.0, -16.0),
        (-6.0, -24.0),
        (9.5, -10.5),
    ];
    for (i, &(x, z)) in oaks.iter().enumerate() {
        mesh.add_tree(
            Vec3::new(x, y, z),
            TreeSpecies::GnarledOak,
            seed.wrapping_add(100 + i as u64 * 37),
        );
    }

    // Tall Slender White Birch Grove (0.4-0.55m slender trunks rising 12-18m for golden sun shafts!)
    let birches = [
        (-2.5, -14.0),
        (2.0, -16.5),
        (6.5, -14.5),
        (10.5, -18.0),
        (-7.5, -17.5),
        (14.5, -13.0),
        (20.5, -9.5),
        (23.0, 2.0),
        (21.0, 8.0),
        (-17.0, -11.0),
        (-18.5, 4.0),
        (-16.0, 19.0),
        (8.0, 18.0),
        (12.5, 22.0),
        (-3.0, 23.0),
        (25.0, -4.0),
        (-14.0, -22.0),
        (18.0, -23.0),
        (-0.5, -20.5),
        (4.5, -22.0),
    ];
    for (i, &(x, z)) in birches.iter().enumerate() {
        mesh.add_tree(
            Vec3::new(x, y, z),
            TreeSpecies::SlenderBirch,
            seed.wrapping_add(500 + i as u64 * 53),
        );
    }

    // Towering Woodland Pines in outer ring + distant forest skyline encircling the clearing!
    let pines = [
        (-29.0, -20.0),
        (-28.0, -2.0),
        (-27.0, 24.0),
        (31.0, -22.0),
        (33.0, 6.0),
        (26.0, 22.0),
        (2.0, -29.0),
        (15.0, -29.0),
        (-12.0, -31.0),
        (4.0, 31.0),
        // Deep woodland horizon ring (creates Image-2 layered forest backdrop in all directions!)
        (-36.0, -28.0),
        (-24.0, -35.0),
        (-8.0, -38.0),
        (10.0, -39.0),
        (26.0, -34.0),
        (38.0, -14.0),
        (-38.0, -10.0),
        (-35.0, 12.0),
        (38.0, 18.0),
        (-18.0, -32.0),
    ];
    for (i, &(x, z)) in pines.iter().enumerate() {
        mesh.add_tree(
            Vec3::new(x, y, z),
            TreeSpecies::WoodlandPine,
            seed.wrapping_add(1200 + i as u64 * 71),
        );
    }

    // Distant Slender Birches woven into the outer horizon forest for golden backlit depth
    let outer_birches = [
        (-31.0, -26.0),
        (-19.0, -29.0),
        (-4.0, -33.0),
        (7.0, -33.0),
        (21.0, -29.0),
        (-32.0, -13.0),
        (29.0, -10.0),
        (-28.0, 8.0),
    ];
    for (i, &(x, z)) in outer_birches.iter().enumerate() {
        mesh.add_tree(
            Vec3::new(x, y, z),
            TreeSpecies::SlenderBirch,
            seed.wrapping_add(1700 + i as u64 * 61),
        );
    }

    // Twisted bare snags for organic silhouette variety
    for (i, &(x, z)) in [(-15.5, -1.5), (22.0, -15.5), (-19.0, 12.0)]
        .iter()
        .enumerate()
    {
        mesh.add_tree(
            Vec3::new(x, y, z),
            TreeSpecies::GnarledSnag,
            seed.wrapping_add(2000 + i as u64 * 29),
        );
    }

    // Dense natural woodland floor flora (grass blade tufts, ferns, cobalt bluebells, red mushrooms)
    let mut h = seed ^ 0xA5A5_1234_5678_9ABC;
    let mut next_f = || -> f32 {
        h = h.wrapping_mul(6364136223846793005).wrapping_add(1442695041);
        ((h >> 32) as u32 as f32) / (u32::MAX as f32)
    };

    let is_blocked_for_flora = |fx: f32, fz: f32| -> bool {
        let in_plaza = fx > -6.2 && fx < 6.2 && fz > -8.2 && fz < 4.5;
        let in_sanctuary = fx > 8.0 && fx < 18.2 && fz > -7.2 && fz < 3.2;
        let in_pond = fx > 1.8 && fx < 13.4 && fz > 3.8 && fz < 14.4;
        let in_course = fx > -13.5 && fx < -3.0 && fz > 5.0 && fz < 28.5;
        let near_spawn = (fx - 0.5).abs() < 2.4 && (fz - 10.5).abs() < 2.4;
        let in_micro_showcase = fx > -4.2 && fx < -0.8 && fz > 3.8 && fz < 6.4;
        in_plaza || in_sanctuary || in_pond || in_course || near_spawn || in_micro_showcase
    };

    for i in 0..640u64 {
        let fx = (next_f() * 2.0 - 1.0) * 38.0;
        let fz = (next_f() * 2.0 - 1.0) * 38.0;
        if is_blocked_for_flora(fx, fz) {
            continue;
        }

        let r = next_f();
        let kind = if r < 0.48 {
            FloraKind::GrassTuft
        } else if r < 0.78 {
            FloraKind::WoodlandFern
        } else if r < 0.94 {
            FloraKind::BluebellCluster
        } else {
            FloraKind::ForestMushroom
        };
        mesh.add_flora(Vec3::new(fx, y, fz), kind, seed.wrapping_add(4000 + i * 19));
    }

    // Curated Image-2 style cobalt bluebell & fern clusters framing the Hero Oak & Birch Grove!
    let scenic_patches = [
        (-8.5, -9.5, FloraKind::BluebellCluster),
        (-5.5, -11.5, FloraKind::WoodlandFern),
        (-1.0, -11.5, FloraKind::BluebellCluster),
        (3.5, -12.5, FloraKind::WoodlandFern),
        (7.5, -11.0, FloraKind::BluebellCluster),
        (-13.0, -3.5, FloraKind::ForestMushroom),
        (13.5, 8.5, FloraKind::WoodlandFern),
    ];
    for (p_idx, &(cx, cz, kind)) in scenic_patches.iter().enumerate() {
        for j in 0..8u64 {
            let fx = cx + (next_f() * 2.0 - 1.0) * 2.4;
            let fz = cz + (next_f() * 2.0 - 1.0) * 2.4;
            if !is_blocked_for_flora(fx, fz) {
                mesh.add_flora(
                    Vec3::new(fx, y, fz),
                    kind,
                    seed.wrapping_add(9000 + p_idx as u64 * 97 + j * 13),
                );
            }
        }
    }

    // Build the 100% neighbor-culled, zero-Z-fighting 0.25m tree mesh & exact trunk colliders!
    mesh.rebuild_tree_geometry();
    mesh
}
