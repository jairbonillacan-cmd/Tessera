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
/// - `y = 16..512`: buildable open sky up to the stratospheric cloud decks
pub fn generate_flat_chunk(coord: IVec3) -> Chunk {
    if coord.y < WORLD_MIN_CHUNK_Y || coord.y > WORLD_MAX_CHUNK_Y {
        return Chunk::new_empty(coord);
    }
    if coord.y < 0 {
        return Chunk {
            coord,
            storage: ChunkStorage::uniform(BlockId::STONE),
            fluid: None,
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

/// Stamps curated woodland clearing landmarks around spawn using ONLY existing blocks:
/// 1. Mossy Stone Plaza & Illuminated Archway Pavilion (with grounded Timber Crossbeam lantern corbels)
/// 2. Dark Enclosed Lantern Sanctuary (true 3D skylight interior darkness + warm Amber Lantern bounce!)
/// 3. Sunken 3-Block-Deep Crystal-Clear Woodland Pond with grounded timber pier, slabs & submerged lanterns
/// 4. Organic Cobblestone & Forest Leaf-Litter Trails linking pavilion, spawn, pier, sanctuary & grove
/// 5. Grounded Ancient Ruin Arch & Stepped Stone Bridge (zero awkward floating test platforms!)
/// 6. Bold Sculpted Architectural Composite Showcase (`CARVED_PILLAR`, `LANTERN_POST`, `MOSSY_PLINTH`, `STONE_SLAB`, `TIMBER_BEAM`)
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
    // Central carved altar dais with subtle stone slab approaches & warm focal Amber Lantern
    for x in -1..=1 {
        for z in -3..=-1 {
            world.set_block(IVec3::new(x, base_y, z), ruin_stone(x, 0, z), false);
        }
    }
    world.set_block(IVec3::new(0, base_y + 1, -2), BlockId::AMBER_LANTERN, false);
    // Grounded timber corbel brackets right under the stone arch lintels supporting the 4 pavilion Amber Lanterns
    for &(lx, lz) in &[(-3, -6), (3, -6), (-3, 2), (3, 2)] {
        world.set_block(IVec3::new(lx, base_y + 5, lz), BlockId::TIMBER_BEAM, false);
        world.set_block(IVec3::new(lx, base_y + 4, lz), BlockId::AMBER_LANTERN, false);
    }
    // Subtle carved stone slab border benches framing the north/south pavilion edges
    for x in [-2, 2] {
        world.set_block(IVec3::new(x, base_y, -6), BlockId::STONE_SLAB, false);
    }

    // 2. Gothic Woodland Stone & Timber Sanctuary (East: x = 8..=18, z = -7..=3, zero overlap on z >= 4 pond!)
    // Preserves the airtight dark stone chamber (x = 9..=17, z = -6..=2, y = base_y..=base_y + 5) & west doorway
    // so interior skylight stays deeply moody (< 0.35), while articulating exterior buttresses, blind arches,
    // an entrance portico, and a stepped pitched gable roof with overhanging timber ridgepole & lantern finial!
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
                let doorway = x == rx0 && (-3..=-1).contains(&z) && y < base_y + 3;
                if doorway {
                    continue;
                }
                world.set_block(IVec3::new(x, y, z), ruin_stone(x, y, z), false);
            }
        }
    }
    // Weathered stone foundation & sanctuary floor
    for z in (rz0 - 1)..=(rz1 + 1) {
        for x in (rx0 - 1)..=(rx1 + 1) {
            let inside = x > rx0 && x < rx1 && z > rz0 && z < rz1;
            let on_footing = x == rx0 - 1 || x == rx1 + 1 || z == rz0 - 1 || z == rz1 + 1;
            if inside || on_footing {
                world.set_block(
                    IVec3::new(x, base_y - 1, z),
                    ruin_stone(x, base_y - 1, z),
                    false,
                );
            }
        }
    }
    // North (z = -7) & South (z = 3) exterior buttresses: Mossy Plinth footings + Carved Pillars + Timber eave brackets
    for &bx in &[9, 13, 17] {
        for &bz in &[-7, 3] {
            world.set_block(IVec3::new(bx, base_y, bz), BlockId::MOSSY_PLINTH, false);
            for dy in 1..=4 {
                world.set_block(IVec3::new(bx, base_y + dy, bz), BlockId::CARVED_PILLAR, false);
            }
            world.set_block(IVec3::new(bx, base_y + 5, bz), BlockId::TIMBER_BEAM, false);
        }
    }
    // Continuous stone sill base & drip-molding cornice across North (z = -7) & South (z = 3) wall bays
    for &bz in &[-7, 3] {
        for &bx in &[10, 11, 12, 14, 15, 16] {
            world.set_block(IVec3::new(bx, base_y, bz), BlockId::STONE_SLAB, false);
            world.set_block(IVec3::new(bx, base_y + 5, bz), BlockId::STONE_SLAB, false);
        }
    }
    // East apse buttresses (x = 18, z = -5, 1) + continuous stone base sill & cornice across z = -4..=0
    for &bz in &[-5, 1] {
        world.set_block(IVec3::new(18, base_y, bz), BlockId::MOSSY_PLINTH, false);
        for dy in 1..=4 {
            world.set_block(IVec3::new(18, base_y + dy, bz), BlockId::CARVED_PILLAR, false);
        }
        world.set_block(IVec3::new(18, base_y + 5, bz), BlockId::TIMBER_BEAM, false);
    }
    for bz in -4..=0 {
        let base_b = if bz == -2 {
            BlockId::MOSSY_PLINTH
        } else {
            BlockId::STONE_SLAB
        };
        world.set_block(IVec3::new(18, base_y, bz), base_b, false);
        world.set_block(IVec3::new(18, base_y + 5, bz), BlockId::STONE_SLAB, false);
    }

    // Grand West Entrance Portico (x = 8, z = -4..=0): twin Carved Pillar columns + Timber header + flanking Lantern Posts
    for &pz in &[-4, 0] {
        for dy in 0..=2 {
            world.set_block(IVec3::new(8, base_y + dy, pz), BlockId::CARVED_PILLAR, false);
        }
    }
    for pz in -4..=0 {
        world.set_block(IVec3::new(8, base_y + 3, pz), BlockId::TIMBER_BEAM, false);
    }
    for &lz in &[-5, 1] {
        world.set_block(IVec3::new(8, base_y, lz), BlockId::MOSSY_PLINTH, false);
        world.set_block(IVec3::new(8, base_y + 1, lz), BlockId::LANTERN_POST, false);
    }

    // Master-crafted flush Pitched Stepped Gable Roof (x = 9..=17, y = base_y + 6..=base_y + 8, ridge at z = -2)
    // with zero floating eave clutter and a proud projecting WOOD central ridge beam at x = 8..=18!
    // Tier 1 (y = base_y + 6, z = -6..=2)
    for x in 9..=17 {
        for z in -6..=2 {
            let block = if z == -6 || z == 2 {
                BlockId::STONE_SLAB
            } else {
                ruin_stone(x, 6, z)
            };
            world.set_block(IVec3::new(x, base_y + 6, z), block, false);
        }
    }
    // Tier 2 (y = base_y + 7, z = -5..=1)
    for x in 9..=17 {
        for z in -5..=1 {
            let block = if z == -5 || z == 1 {
                BlockId::STONE_SLAB
            } else {
                ruin_stone(x, 7, z)
            };
            world.set_block(IVec3::new(x, base_y + 7, z), block, false);
        }
    }
    // Tier 3 (y = base_y + 8, z = -4..=0) + sleek projecting WOOD central ridge beam (x = 8..=18, z = -2)
    for x in 9..=17 {
        for z in -4..=0 {
            let block = if z == -2 {
                BlockId::WOOD
            } else if z == -4 || z == 0 {
                BlockId::STONE_SLAB
            } else {
                ruin_stone(x, 8, z)
            };
            world.set_block(IVec3::new(x, base_y + 8, z), block, false);
        }
    }
    world.set_block(IVec3::new(8, base_y + 8, -2), BlockId::WOOD, false);
    world.set_block(IVec3::new(18, base_y + 8, -2), BlockId::WOOD, false);
    // Crowning western gable apex Lantern Post + weathered stone ridge caps along the crest
    world.set_block(IVec3::new(9, base_y + 9, -2), BlockId::LANTERN_POST, false);
    for x in 10..=17 {
        world.set_block(IVec3::new(x, base_y + 9, -2), BlockId::STONE_SLAB, false);
    }

    // Dramatic Hero Pedestal Amber Lantern inside the dark sanctuary
    world.set_block(IVec3::new(15, base_y, -2), BlockId::MOSSY_PLINTH, false);
    world.set_block(IVec3::new(15, base_y + 1, -2), BlockId::CARVED_PILLAR, false);
    world.set_block(IVec3::new(15, base_y + 2, -2), BlockId::AMBER_LANTERN, false);

    // 3. Sunken 3-Block-Deep Crystal-Clear Woodland Pond (South-East of Plaza: x = 2..=13, z = 4..=14)
    let pond_cx = 7.5f32;
    let pond_cz = 9.0f32;
    for z in 4i32..=14 {
        for x in 2i32..=13 {
            let dx = (x as f32 + 0.5 - pond_cx) / 4.5;
            let dz = (z as f32 + 0.5 - pond_cz) / 3.9;
            let wobble = ((hash_xz(x, z) % 100) as f32 / 100.0 - 0.5) * 0.14;
            let r2 = dx * dx + dz * dz + wobble;

            if r2 < 0.96 {
                // Generous 3-block-deep swimming basin (y = 13..=15) stepping up smoothly at the rim
                let depth = if r2 < 0.72 { 3 } else { 2 };
                for d in 1..=depth {
                    let is_pier_cell = z == 9
                        && ((d == 1 && (2..=5).contains(&x))
                            || ((d == 2 || d == 3) && (x == 3 || x == 5)));
                    if !is_pier_cell {
                        let mass = devand_voxel::fluid::FLUID_MAX_LEVEL
                            + ((d as u8 - 1) * devand_voxel::fluid::FLUID_COMP_PER_BLOCK);
                        world.set_fluid_mass(IVec3::new(x, base_y - d, z), mass, false);
                    }
                }
                let bed_block = if (x + z) % 3 == 0 {
                    BlockId::MOSSY_STONE
                } else if (x * 3 + z) % 5 == 0 {
                    BlockId::STONE
                } else {
                    BlockId::DIRT
                };
                world.set_block(IVec3::new(x, base_y - depth - 1, z), bed_block, false);
            } else if r2 < 1.42 {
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
    // Grounded rustic timber pier stepping out over the pond (with real submerged wood pilings!)
    for x in 2..=5 {
        world.set_block(IVec3::new(x, base_y - 1, 9), BlockId::WOOD, false);
    }
    for d in 2..=3 {
        world.set_block(IVec3::new(3, base_y - d, 9), BlockId::WOOD, false);
        world.set_block(IVec3::new(5, base_y - d, 9), BlockId::WOOD, false);
    }
    // Warm Stone Lantern Post at pier entry + waterfront stone slab sitting stones + far-bank plinth lantern
    world.set_block(IVec3::new(2, base_y, 8), BlockId::LANTERN_POST, false);
    world.set_block(IVec3::new(3, base_y, 5), BlockId::STONE_SLAB, false);
    world.set_block(IVec3::new(4, base_y, 5), BlockId::STONE_SLAB, false);
    world.set_block(IVec3::new(12, base_y, 11), BlockId::MOSSY_PLINTH, false);
    world.set_block(IVec3::new(12, base_y + 1, 11), BlockId::LANTERN_POST, false);
    // 3 glowing submerged Amber Lanterns illuminating underwater caustics across the deep 3-block basin!
    world.set_block(IVec3::new(7, base_y - 4, 8), BlockId::AMBER_LANTERN, false);
    world.set_block(IVec3::new(9, base_y - 4, 10), BlockId::AMBER_LANTERN, false);
    world.set_block(IVec3::new(6, base_y - 4, 11), BlockId::AMBER_LANTERN, false);

    // 4. Winding Organic Leaf-Litter & Cobblestone Stepping Trails (`FOREST_PATH` + weathered stone pavers)
    let mut stamp_path_disc = |cx: i32, cz: i32, radius: f32, with_pavers: bool| {
        let r_ceil = radius.ceil() as i32;
        for dz in -r_ceil..=r_ceil {
            for dx in -r_ceil..=r_ceil {
                let x = cx + dx;
                let z = cz + dz;
                let dist = ((dx * dx + dz * dz) as f32).sqrt();
                let jitter = ((hash_xz(x, z) % 100) as f32 / 100.0) * 0.60;
                if dist + jitter <= radius + 0.32 {
                    let cur = world.get_block(IVec3::new(x, base_y - 1, z));
                    if cur == BlockId::GRASS {
                        let mat = if with_pavers && dist < 1.15 && hash_xz(x * 7, z * 11) % 4 == 0 {
                            ruin_stone(x, base_y - 1, z)
                        } else {
                            BlockId::FOREST_PATH
                        };
                        world.set_block(IVec3::new(x, base_y - 1, z), mat, false);
                    }
                }
            }
        }
    };
    // Main stepped woodland trail from spawn (0, 11) north to pavilion (0, 3)
    for z in 3..=13 {
        let curve = ((z as f32 * 0.45).sin() * 0.9).round() as i32;
        stamp_path_disc(curve, z, 1.5, true);
    }
    // Natural stone-stepped transition from spawn/plaza east directly to the timber pier (x = 0..=2, z = 8..=10)
    for x in 0..=2 {
        stamp_path_disc(x, 9, 1.35, true);
    }
    // Path from pavilion east to dark sanctuary doorway (5..=9, z=-2)
    for x in 5..=9 {
        stamp_path_disc(x, -2, 1.45, true);
    }
    // Path from pavilion south-west to the grounded Ancient Ruin Arch & Stone Bridge
    for i in 0..=7 {
        let px = -3 - i;
        let pz = 4 + (i / 2);
        stamp_path_disc(px, pz, 1.35, true);
    }
    // Path from pavilion north-west into the Birch & Ancient Oak forest grove
    for i in 0..=18 {
        let t = i as f32 / 18.0;
        let px = (-2.0 - t * 14.0 + (t * 4.5).sin() * 1.6).round() as i32;
        let pz = (-7.0 - t * 11.0).round() as i32;
        stamp_path_disc(px, pz, 1.7, false);
    }
    // Path from pavilion north-east through the birch clearing
    for i in 0..=14 {
        let t = i as f32 / 14.0;
        let px = (1.0 + t * 10.0 + (t * 3.0).cos() * 1.3).round() as i32;
        let pz = (-8.0 - t * 10.0).round() as i32;
        stamp_path_disc(px, pz, 1.4, false);
    }
    // Natural fallen leaf-litter carpets underneath the Hero Oaks
    for &(ox, oz) in &[(-12, -6), (-22, -14), (16, 12), (-6, -24)] {
        stamp_path_disc(ox, oz, 3.6, false);
    }

    // 5. Natural Fallen Woodland Branch Accents beside the western trail
    world.set_block(IVec3::new(-7, base_y, 3), BlockId::BRANCH_CLUSTER, false);
    world.set_block(IVec3::new(-9, base_y, 3), BlockId::BRANCH_CLUSTER, false);

    // 6. Grounded Ancient Ruin Arch & Stepped Stone Bridge (South-West: x = -11..=-7, z = 6..=16)
    // Replaces floating random mid-air test blocks with one cohesive, 100% grounded architectural landmark!
    // Pave subtle weathered footpath running underneath & around the bridge
    for z in 6..=16 {
        for x in -11..=-7 {
            if hash_xz(x * 3, z * 5) % 2 == 0 {
                world.set_block(IVec3::new(x, base_y - 1, z), BlockId::FOREST_PATH, false);
            } else {
                world.set_block(
                    IVec3::new(x, base_y - 1, z),
                    ruin_stone(x, base_y - 1, z),
                    false,
                );
            }
        }
    }
    // North stepped ascent (z = 6..=8) & South stepped descent (z = 14..=16) across x = -10..=-8
    for x in -10..=-8 {
        // Low 0.5m slab approaches (walkable smooth step-up!)
        world.set_block(IVec3::new(x, base_y, 6), BlockId::STONE_SLAB, false);
        world.set_block(IVec3::new(x, base_y, 7), ruin_stone(x, 0, 7), false);
        world.set_block(IVec3::new(x, base_y, 8), ruin_stone(x, 0, 8), false);
        world.set_block(IVec3::new(x, base_y + 1, 8), BlockId::STONE_SLAB, false);

        world.set_block(IVec3::new(x, base_y, 14), ruin_stone(x, 0, 14), false);
        world.set_block(IVec3::new(x, base_y + 1, 14), BlockId::STONE_SLAB, false);
        world.set_block(IVec3::new(x, base_y, 15), ruin_stone(x, 0, 15), false);
        world.set_block(IVec3::new(x, base_y, 16), BlockId::STONE_SLAB, false);
    }
    // Sturdy grounded bridge abutments & arched span (z = 9..=13) with open underpass at z = 10..=12!
    for x in -10..=-8 {
        for dy in 0..=1 {
            world.set_block(IVec3::new(x, base_y + dy, 9), ruin_stone(x, dy, 9), false);
            world.set_block(IVec3::new(x, base_y + dy, 13), ruin_stone(x, dy, 13), false);
        }
        // Solid stone & timber bridge deck across the central arch (y = base_y + 2)
        for z in 9..=13 {
            let deck = if x == -9 && (10..=12).contains(&z) {
                BlockId::WOOD
            } else {
                ruin_stone(x, 2, z)
            };
            world.set_block(IVec3::new(x, base_y + 2, z), deck, false);
        }
    }
    // Carved Stone Pillar arch supports & Timber Crossbeam brackets under the bridge span
    for &(px, pz) in &[(-11, 9), (-7, 9), (-11, 13), (-7, 13)] {
        world.set_block(IVec3::new(px, base_y, pz), BlockId::CARVED_PILLAR, false);
        world.set_block(IVec3::new(px, base_y + 1, pz), BlockId::CARVED_PILLAR, false);
        world.set_block(IVec3::new(px, base_y + 2, pz), BlockId::MOSSY_STONE, false);
        world.set_block(IVec3::new(px, base_y + 3, pz), BlockId::LANTERN_POST, false);
    }
    // Low stone slab parapet rail along the center of the bridge span + crossbeam lintels
    for z in 10..=12 {
        world.set_block(IVec3::new(-11, base_y + 2, z), BlockId::TIMBER_BEAM, false);
        world.set_block(IVec3::new(-7, base_y + 2, z), BlockId::TIMBER_BEAM, false);
    }
    // Weathered mossy ruin plinth bollards welcoming travelers onto the bridge
    world.set_block(IVec3::new(-11, base_y, 7), BlockId::MOSSY_PLINTH, false);
    world.set_block(IVec3::new(-7, base_y, 7), BlockId::MOSSY_PLINTH, false);
    world.set_block(IVec3::new(-11, base_y, 15), BlockId::MOSSY_PLINTH, false);
    world.set_block(IVec3::new(-7, base_y, 15), BlockId::MOSSY_PLINTH, false);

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
/// Conifer Pines, Golden-Autumn Maples) and dense 3D woodland ground flora anchored directly to
/// the flat ground plane (`FLAT_SURFACE_Y`).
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

    // Towering Woodland Pines framing the flat clearing horizon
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

    // Lush Golden-Autumn Maples (`GnarledSnag` botanical redesign) framing clearing, pond & ruin bridge!
    for (i, &(x, z)) in [
        (-15.5, -1.5),
        (22.0, -15.5),
        (-19.0, 12.0),
        (14.5, 5.5),
        (-15.5, 14.5),
        (15.5, -9.5),
    ]
    .iter()
    .enumerate()
    {
        mesh.add_tree(
            Vec3::new(x, y, z),
            TreeSpecies::GnarledSnag,
            seed.wrapping_add(2000 + i as u64 * 29),
        );
    }

    let mut h = seed ^ 0xA5A5_1234_5678_9ABC;
    let mut next_f = || -> f32 {
        h = h.wrapping_mul(6364136223846793005).wrapping_add(1442695041);
        ((h >> 32) as u32 as f32) / (u32::MAX as f32)
    };

    let is_blocked_for_flora = |fx: f32, fz: f32| -> bool {
        let in_plaza = fx > -6.2 && fx < 6.2 && fz > -8.2 && fz < 4.4;
        let in_sanctuary = fx > 7.2 && fx < 18.8 && fz > -7.8 && fz < 3.8;
        let in_pond_water = {
            let dx = (fx - 7.5) / 4.5;
            let dz = (fz - 9.0) / 3.9;
            dx * dx + dz * dz < 1.06
        };
        let in_pier = fx > 1.4 && fx < 6.0 && fz > 7.6 && fz < 10.4;
        let in_bridge = fx > -12.2 && fx < -6.0 && fz > 5.2 && fz < 17.2;
        let near_spawn = (fx - 0.5).abs() < 2.2 && (fz - 10.5).abs() < 2.2;
        let in_composite_showcase = fx > -4.2 && fx < -0.8 && fz > 3.6 && fz < 6.4;
        in_plaza
            || in_sanctuary
            || in_pond_water
            || in_pier
            || in_bridge
            || near_spawn
            || in_composite_showcase
    };

    // Dense natural woodland floor flora across the clearing & immediate fringes
    for i in 0..560u64 {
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

    // Natural ecological flora rings tucked around Hero Oak buttress roots (ferns, grass & red mushrooms!)
    for (o_idx, &(ox, oz)) in oaks.iter().enumerate() {
        for j in 0..7u64 {
            let ang = (j as f32) * (std::f32::consts::TAU / 7.0) + next_f() * 0.55;
            let rad = 1.45 + next_f() * 1.45;
            let fx = ox + ang.cos() * rad;
            let fz = oz + ang.sin() * rad;
            if is_blocked_for_flora(fx, fz) {
                continue;
            }
            let kind = match j % 4 {
                0 | 1 => FloraKind::WoodlandFern,
                2 => FloraKind::ForestMushroom,
                _ => FloraKind::GrassTuft,
            };
            mesh.add_flora(
                Vec3::new(fx, y, fz),
                kind,
                seed.wrapping_add(6500 + o_idx as u64 * 83 + j * 17),
            );
        }
    }

    // Lush waterfront fern, bluebell & grass tufts framing the woodland pond banks
    for j in 0..22u64 {
        let ang = (j as f32) * (std::f32::consts::TAU / 22.0) + next_f() * 0.16;
        let rad_scale = 1.12 + next_f() * 0.28;
        let fx = 7.5 + ang.cos() * 4.5 * rad_scale;
        let fz = 9.0 + ang.sin() * 3.9 * rad_scale;
        if is_blocked_for_flora(fx, fz) {
            continue;
        }
        let kind = match j % 5 {
            0 | 2 => FloraKind::WoodlandFern,
            1 | 3 => FloraKind::GrassTuft,
            _ => FloraKind::BluebellCluster,
        };
        mesh.add_flora(Vec3::new(fx, y, fz), kind, seed.wrapping_add(7800 + j * 23));
    }

    // Curated scenic bluebell, fern & mushroom patches framing the Birch Grove, Ruin Bridge & Stones!
    let scenic_patches = [
        (-8.5, -9.5, FloraKind::BluebellCluster),
        (-5.5, -11.5, FloraKind::WoodlandFern),
        (-1.0, -11.5, FloraKind::BluebellCluster),
        (3.5, -12.5, FloraKind::WoodlandFern),
        (7.5, -11.0, FloraKind::BluebellCluster),
        (-13.0, -3.5, FloraKind::ForestMushroom),
        (-13.0, 11.0, FloraKind::WoodlandFern),
        (-5.2, 12.0, FloraKind::BluebellCluster),
        (13.5, 8.5, FloraKind::WoodlandFern),
    ];
    for (p_idx, &(cx, cz, kind)) in scenic_patches.iter().enumerate() {
        for j in 0..7u64 {
            let fx = cx + (next_f() * 2.0 - 1.0) * 2.2;
            let fz = cz + (next_f() * 2.0 - 1.0) * 2.2;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flat_world_is_uniformly_flat_at_16_everywhere() {
        for (cx, cz) in [(0, 0), (-4, -4), (5, 5)] {
            let sub = generate_flat_chunk(IVec3::new(cx, -1, cz));
            assert_eq!(sub.get(0, 0, 0), BlockId::STONE);
            assert_eq!(sub.get(31, 31, 31), BlockId::STONE);

            let ground = generate_flat_chunk(IVec3::new(cx, 0, cz));
            for &(lx, lz) in &[(0usize, 0usize), (15, 16), (31, 31)] {
                for ly in 0..12 {
                    assert_eq!(ground.get(lx, ly, lz), BlockId::STONE);
                }
                for ly in 12..15 {
                    assert_eq!(ground.get(lx, ly, lz), BlockId::DIRT);
                }
                assert_eq!(ground.get(lx, 15, lz), BlockId::GRASS);
                for ly in 16..CHUNK_SIZE {
                    assert!(ground.get(lx, ly, lz).is_air());
                }
            }

            assert!(generate_flat_chunk(IVec3::new(cx, 1, cz)).storage.is_empty());
        }
        assert!(generate_flat_chunk(IVec3::new(0, 2, -4)).storage.is_empty());
    }

    #[test]
    fn gothic_sanctuary_keeps_dark_interior_and_stays_clear_of_pond() {
        let mut world = VoxelWorld::new();
        for cz in -1..=1 {
            for cx in -1..=1 {
                world.insert_chunk(generate_flat_chunk(IVec3::new(cx, 0, cz)));
            }
        }
        stamp_playground_structures(&mut world);

        // Dark interior skylight invariant preserved
        let interior_sky = world.sample_sky_light_at(Vec3::new(15.5, 19.5, -4.5));
        assert!(
            interior_sky < 0.35,
            "Gothic sanctuary interior must remain deeply dark (got {interior_sky})"
        );

        // Pitched gable roof + flush stonework + projecting ridgepole + western apex Lantern Post
        assert_eq!(world.get_block(IVec3::new(9, FLAT_SURFACE_Y + 9, -2)), BlockId::LANTERN_POST);
        assert_eq!(world.get_block(IVec3::new(8, FLAT_SURFACE_Y + 8, -2)), BlockId::WOOD);
        assert_eq!(world.get_block(IVec3::new(18, FLAT_SURFACE_Y + 8, -2)), BlockId::WOOD);
        assert_eq!(world.get_block(IVec3::new(8, FLAT_SURFACE_Y + 3, -2)), BlockId::TIMBER_BEAM);
        assert_eq!(world.get_block(IVec3::new(9, FLAT_SURFACE_Y + 2, -7)), BlockId::CARVED_PILLAR);
        assert_eq!(world.get_block(IVec3::new(18, FLAT_SURFACE_Y, -5)), BlockId::MOSSY_PLINTH);
        // Continuous drip-molding cornice & zero floating eave / gable-face blocks
        assert_eq!(world.get_block(IVec3::new(11, FLAT_SURFACE_Y + 5, -7)), BlockId::STONE_SLAB);
        assert_eq!(world.get_block(IVec3::new(18, FLAT_SURFACE_Y + 5, -2)), BlockId::STONE_SLAB);
        assert!(world.get_block(IVec3::new(11, FLAT_SURFACE_Y + 4, -7)).is_air());
        assert!(world.get_block(IVec3::new(15, FLAT_SURFACE_Y + 4, 3)).is_air());
        assert!(world.get_block(IVec3::new(18, FLAT_SURFACE_Y + 4, -2)).is_air());
        assert!(world.get_block(IVec3::new(8, FLAT_SURFACE_Y + 6, -2)).is_air());
        assert!(world.get_block(IVec3::new(8, FLAT_SURFACE_Y + 7, -2)).is_air());

        // Zero sanctuary blocks encroaching onto z >= 4 pond area above ground
        for x in 8..=18 {
            assert!(
                world.get_block(IVec3::new(x, FLAT_SURFACE_Y, 4)).is_air(),
                "Sanctuary must not encroach onto z=4 pond boundary at x={x}"
            );
        }
    }
}
