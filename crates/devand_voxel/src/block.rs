use glam::{IVec3, Vec3};
use serde::{Deserialize, Serialize};

/// Resolution of a sub-voxel block along each axis (4x4x4 = 64 micro-voxels of 0.25m).
pub const SUBVOXEL_RES: usize = 4;
pub const SUBVOXEL_CELL_SIZE: f32 = 1.0 / SUBVOXEL_RES as f32;

/// Compact block identifier. Scales cleanly to 65,535 block types.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct BlockId(pub u16);

impl BlockId {
    pub const AIR: Self = Self(0);
    pub const GRASS: Self = Self(1);
    pub const DIRT: Self = Self(2);
    pub const STONE: Self = Self(3);
    pub const WOOD: Self = Self(4);
    pub const AMBER_LANTERN: Self = Self(5);
    /// Sub-voxel block: gnarled wooden branch with layered micro-voxel leaves (0.25m detail).
    pub const BRANCH_CLUSTER: Self = Self(6);
    /// Translucent animated reflective water block.
    pub const WATER: Self = Self(7);
    /// Rich woodland forest floor with fallen golden leaves (Image 2 path/soil aesthetic).
    pub const FOREST_PATH: Self = Self(8);
    /// Weathered mossy ashlar ruin stone.
    pub const MOSSY_STONE: Self = Self(9);

    #[inline]
    pub fn is_air(self) -> bool {
        self == Self::AIR
    }

    #[inline]
    pub fn is_water(self) -> bool {
        self == Self::WATER
    }

    #[inline]
    pub fn def(self) -> &'static BlockDef {
        BLOCK_DEFS
            .get(self.0 as usize)
            .unwrap_or(&BLOCK_DEFS[0])
    }

    #[inline]
    pub fn is_solid(self) -> bool {
        self.def().solid
    }

    #[inline]
    pub fn is_opaque_full_cube(self) -> bool {
        let d = self.def();
        d.opaque && !d.subvoxel
    }

    #[inline]
    pub fn is_subvoxel(self) -> bool {
        self.def().subvoxel
    }

    #[inline]
    pub fn tile_for_face(self, face: usize) -> u8 {
        let d = self.def();
        match face {
            2 => d.tile_top,
            3 => d.tile_bottom,
            _ => d.tile_side,
        }
    }
}

/// PBR Texture2DArray layer indices (20 crisp 16x16 layers, each with Albedo + Normal + Material maps).
pub mod tiles {
    pub const GRASS_TOP: u8 = 0;
    pub const GRASS_SIDE: u8 = 1;
    pub const DIRT: u8 = 2;
    pub const STONE: u8 = 3;
    pub const WOOD_TOP: u8 = 4;
    pub const WOOD_SIDE: u8 = 5;
    pub const AMBER_LANTERN: u8 = 6;
    pub const BRANCH_BARK: u8 = 7;
    pub const LEAF_EMERALD: u8 = 8;
    pub const LEAF_AUTUMN: u8 = 9;
    pub const BIRCH_BARK: u8 = 10;
    pub const PINE_NEEDLES: u8 = 11;
    pub const LEAF_LIME: u8 = 12;
    pub const FLORA_FERN: u8 = 13;
    pub const FLORA_BLUEBELL: u8 = 14;
    pub const FLORA_MUSHROOM: u8 = 15;
    pub const FOREST_PATH: u8 = 16;
    pub const MOSSY_STONE: u8 = 17;
    pub const FLORA_GRASS_TUFT: u8 = 18;
    pub const WATER: u8 = 19;
    pub const TILE_COUNT: usize = 20;
}

#[derive(Debug, Clone, Copy)]
pub struct BlockDef {
    pub id: BlockId,
    pub key: &'static str,
    pub display_name: &'static str,
    pub solid: bool,
    pub opaque: bool,
    pub subvoxel: bool,
    pub tile_top: u8,
    pub tile_side: u8,
    pub tile_bottom: u8,
    pub roughness: f32,
    pub emission: [f32; 3],
    pub light_radius: f32,
    pub hud_rgb: [u8; 3],
}

pub const BLOCK_DEFS: &[BlockDef] = &[
    BlockDef {
        id: BlockId::AIR,
        key: "air",
        display_name: "Air",
        solid: false,
        opaque: false,
        subvoxel: false,
        tile_top: 0,
        tile_side: 0,
        tile_bottom: 0,
        roughness: 1.0,
        emission: [0.0, 0.0, 0.0],
        light_radius: 0.0,
        hud_rgb: [0, 0, 0],
    },
    BlockDef {
        id: BlockId::GRASS,
        key: "grass",
        display_name: "Woodland Grass",
        solid: true,
        opaque: true,
        subvoxel: false,
        tile_top: tiles::GRASS_TOP,
        tile_side: tiles::GRASS_SIDE,
        tile_bottom: tiles::DIRT,
        roughness: 0.88,
        emission: [0.0, 0.0, 0.0],
        light_radius: 0.0,
        hud_rgb: [76, 128, 62],
    },
    BlockDef {
        id: BlockId::DIRT,
        key: "dirt",
        display_name: "Forest Loam",
        solid: true,
        opaque: true,
        subvoxel: false,
        tile_top: tiles::DIRT,
        tile_side: tiles::DIRT,
        tile_bottom: tiles::DIRT,
        roughness: 0.94,
        emission: [0.0, 0.0, 0.0],
        light_radius: 0.0,
        hud_rgb: [112, 78, 52],
    },
    BlockDef {
        id: BlockId::STONE,
        key: "stone",
        display_name: "Carved Stone",
        solid: true,
        opaque: true,
        subvoxel: false,
        tile_top: tiles::STONE,
        tile_side: tiles::STONE,
        tile_bottom: tiles::STONE,
        roughness: 0.68,
        emission: [0.0, 0.0, 0.0],
        light_radius: 0.0,
        hud_rgb: [122, 130, 140],
    },
    BlockDef {
        id: BlockId::WOOD,
        key: "wood",
        display_name: "Timber Log",
        solid: true,
        opaque: true,
        subvoxel: false,
        tile_top: tiles::WOOD_TOP,
        tile_side: tiles::WOOD_SIDE,
        tile_bottom: tiles::WOOD_TOP,
        roughness: 0.82,
        emission: [0.0, 0.0, 0.0],
        light_radius: 0.0,
        hud_rgb: [132, 92, 58],
    },
    BlockDef {
        id: BlockId::AMBER_LANTERN,
        key: "amber_lantern",
        display_name: "Amber Lantern",
        solid: true,
        opaque: true,
        subvoxel: false,
        tile_top: tiles::AMBER_LANTERN,
        tile_side: tiles::AMBER_LANTERN,
        tile_bottom: tiles::AMBER_LANTERN,
        roughness: 0.30,
        emission: [1.0, 0.56, 0.16],
        light_radius: 15.5,
        hud_rgb: [248, 168, 44],
    },
    BlockDef {
        id: BlockId::BRANCH_CLUSTER,
        key: "branch_cluster",
        display_name: "Timber Branch (Sub-Voxel)",
        solid: true,
        opaque: false,
        subvoxel: true,
        tile_top: tiles::LEAF_EMERALD,
        tile_side: tiles::BRANCH_BARK,
        tile_bottom: tiles::BRANCH_BARK,
        roughness: 0.84,
        emission: [0.0, 0.0, 0.0],
        light_radius: 0.0,
        hud_rgb: [72, 134, 76],
    },
    BlockDef {
        id: BlockId::WATER,
        key: "water",
        display_name: "Clear Water",
        solid: false,
        opaque: false,
        subvoxel: false,
        tile_top: tiles::WATER,
        tile_side: tiles::WATER,
        tile_bottom: tiles::WATER,
        roughness: 0.06,
        emission: [0.0, 0.0, 0.0],
        light_radius: 0.0,
        hud_rgb: [46, 136, 178],
    },
    BlockDef {
        id: BlockId::FOREST_PATH,
        key: "forest_path",
        display_name: "Leaf-Litter Path",
        solid: true,
        opaque: true,
        subvoxel: false,
        tile_top: tiles::FOREST_PATH,
        tile_side: tiles::DIRT,
        tile_bottom: tiles::DIRT,
        roughness: 0.90,
        emission: [0.0, 0.0, 0.0],
        light_radius: 0.0,
        hud_rgb: [134, 96, 52],
    },
    BlockDef {
        id: BlockId::MOSSY_STONE,
        key: "mossy_stone",
        display_name: "Mossy Ruin Stone",
        solid: true,
        opaque: true,
        subvoxel: false,
        tile_top: tiles::MOSSY_STONE,
        tile_side: tiles::MOSSY_STONE,
        tile_bottom: tiles::STONE,
        roughness: 0.74,
        emission: [0.0, 0.0, 0.0],
        light_radius: 0.0,
        hud_rgb: [96, 118, 92],
    },
];

/// Blocks exposed on the Milestone 1 hotbar (5 handcrafted core blocks + 1 sub-voxel piece).
pub const HOTBAR_BLOCKS: [BlockId; 6] = [
    BlockId::GRASS,
    BlockId::DIRT,
    BlockId::STONE,
    BlockId::WOOD,
    BlockId::AMBER_LANTERN,
    BlockId::BRANCH_CLUSTER,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum SubVoxelCell {
    Empty = 0,
    Bark = 1,
    LeafEmerald = 2,
    LeafAutumn = 3,
}

impl SubVoxelCell {
    #[inline]
    pub fn is_filled(self) -> bool {
        self != Self::Empty
    }

    #[inline]
    pub fn tile(self) -> u8 {
        match self {
            Self::Empty => 0,
            Self::Bark => tiles::BRANCH_BARK,
            Self::LeafEmerald => tiles::LEAF_EMERALD,
            Self::LeafAutumn => tiles::LEAF_AUTUMN,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct SubVoxelGrid {
    pub cells: [SubVoxelCell; SUBVOXEL_RES * SUBVOXEL_RES * SUBVOXEL_RES],
}

impl SubVoxelGrid {
    #[inline]
    pub fn index(x: usize, y: usize, z: usize) -> usize {
        x + SUBVOXEL_RES * (z + SUBVOXEL_RES * y)
    }

    #[inline]
    pub fn get(&self, x: usize, y: usize, z: usize) -> SubVoxelCell {
        self.cells[Self::index(x, y, z)]
    }

    #[inline]
    pub fn set(&mut self, x: usize, y: usize, z: usize, cell: SubVoxelCell) {
        self.cells[Self::index(x, y, z)] = cell;
    }

    pub fn for_block(block: BlockId, world_pos: IVec3) -> Option<Self> {
        if block != BlockId::BRANCH_CLUSTER {
            return None;
        }
        let mut grid = Self {
            cells: [SubVoxelCell::Empty; 64],
        };

        let hash = ((world_pos.x.wrapping_mul(73856093))
            ^ (world_pos.y.wrapping_mul(19349663))
            ^ (world_pos.z.wrapping_mul(83492791))) as u32;
        let autumn_accent = (hash & 3) == 0;
        let primary_leaf = if autumn_accent {
            SubVoxelCell::LeafAutumn
        } else {
            SubVoxelCell::LeafEmerald
        };
        let secondary_leaf = if autumn_accent {
            SubVoxelCell::LeafEmerald
        } else {
            SubVoxelCell::LeafAutumn
        };

        for y in 0..3 {
            grid.set(1, y, 1, SubVoxelCell::Bark);
        }
        grid.set(2, 1, 1, SubVoxelCell::Bark);
        grid.set(2, 2, 2, SubVoxelCell::Bark);
        grid.set(0, 2, 1, SubVoxelCell::Bark);

        let leaf_coords = [
            (1, 3, 1),
            (2, 3, 1),
            (1, 3, 2),
            (2, 3, 2),
            (0, 3, 1),
            (3, 2, 1),
            (2, 2, 0),
            (1, 2, 2),
            (3, 2, 2),
        ];
        for (i, &(x, y, z)) in leaf_coords.iter().enumerate() {
            let cell = if (i + (hash as usize)) % 5 == 0 {
                secondary_leaf
            } else {
                primary_leaf
            };
            grid.set(x, y, z, cell);
        }

        Some(grid)
    }

    pub fn world_aabbs(&self, block_pos: IVec3, out: &mut Vec<(Vec3, Vec3)>) {
        let base = block_pos.as_vec3();
        for y in 0..SUBVOXEL_RES {
            for z in 0..SUBVOXEL_RES {
                for x in 0..SUBVOXEL_RES {
                    if self.get(x, y, z).is_filled() {
                        let min = base
                            + Vec3::new(
                                x as f32 * SUBVOXEL_CELL_SIZE,
                                y as f32 * SUBVOXEL_CELL_SIZE,
                                z as f32 * SUBVOXEL_CELL_SIZE,
                            );
                        let max = min + Vec3::splat(SUBVOXEL_CELL_SIZE);
                        out.push((min, max));
                    }
                }
            }
        }
    }
}
