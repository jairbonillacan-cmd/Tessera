use glam::{IVec3, Vec3};
use serde::{Deserialize, Serialize};

/// Resolution of a sculpted composite / sub-voxel block along each axis (4x4x4 = 64 chunky 0.25m cells).
pub const SUBVOXEL_RES: usize = 4;
pub const SUBVOXEL_CELL_SIZE: f32 = 1.0 / SUBVOXEL_RES as f32;

/// Inventory & creative catalog categories for blocks and placeable items.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ItemCategory {
    Terrain,
    Building,
    Nature,
    Lighting,
    MicroVoxels,
}

impl ItemCategory {
    pub const ALL: &'static [ItemCategory] = &[
        Self::Terrain,
        Self::Building,
        Self::Nature,
        Self::Lighting,
        Self::MicroVoxels,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Terrain => "Terrain",
            Self::Building => "Building",
            Self::Nature => "Nature",
            Self::Lighting => "Lighting",
            Self::MicroVoxels => "Sculpted",
        }
    }
}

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
    /// Sub-voxel block: gnarled wooden branch with layered leaves (0.25m detail, breaks as 1 block).
    pub const BRANCH_CLUSTER: Self = Self(6);
    /// Translucent animated reflective water block.
    pub const WATER: Self = Self(7);
    /// Rich woodland forest floor with fallen golden leaves (Image 2 path/soil aesthetic).
    pub const FOREST_PATH: Self = Self(8);
    /// Weathered mossy ashlar ruin stone.
    pub const MOSSY_STONE: Self = Self(9);

    // Breakable & placeable ground flora items
    pub const GRASS_TUFT: Self = Self(10);
    pub const FERN: Self = Self(11);
    pub const BLUEBELL: Self = Self(12);
    pub const MUSHROOM: Self = Self(13);

    // Legacy 0.125m micro-voxel IDs kept for backwards compatibility (excluded from Inventory/Hotbar)
    pub const MICRO_STONE: Self = Self(14);
    pub const MICRO_OAK: Self = Self(15);
    pub const MICRO_BRICK: Self = Self(16);
    pub const MICRO_AMBER: Self = Self(17);
    pub const MICRO_MOSS: Self = Self(18);

    // Bold sculpted architectural composite blocks (full 1m footprint, 0.25m-0.5m craft, break as 1 unit!)
    pub const CARVED_PILLAR: Self = Self(19);
    pub const LANTERN_POST: Self = Self(20);
    pub const TIMBER_BEAM: Self = Self(21);
    pub const STONE_SLAB: Self = Self(22);
    pub const MOSSY_PLINTH: Self = Self(23);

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
        BLOCK_DEFS.get(self.0 as usize).unwrap_or(&BLOCK_DEFS[0])
    }

    #[inline]
    pub fn is_solid(self) -> bool {
        self.def().solid
    }

    #[inline]
    pub fn is_opaque_full_cube(self) -> bool {
        let d = self.def();
        d.opaque && !d.subvoxel && !d.is_micro_voxel
    }

    #[inline]
    pub fn is_subvoxel(self) -> bool {
        self.def().subvoxel
    }

    /// Returns `true` for the bold sculpted architectural composite blocks that break as one whole unit.
    #[inline]
    pub fn is_composite(self) -> bool {
        matches!(
            self,
            Self::CARVED_PILLAR
                | Self::LANTERN_POST
                | Self::TIMBER_BEAM
                | Self::STONE_SLAB
                | Self::MOSSY_PLINTH
        )
    }

    #[inline]
    pub fn is_micro_voxel(self) -> bool {
        self.def().is_micro_voxel
    }

    #[inline]
    pub fn is_flora(self) -> bool {
        matches!(
            self,
            Self::GRASS_TUFT | Self::FERN | Self::BLUEBELL | Self::MUSHROOM
        )
    }

    #[inline]
    pub fn category(self) -> ItemCategory {
        self.def().category
    }

    pub fn from_key(key: &str) -> Option<Self> {
        BLOCK_DEFS.iter().find(|d| d.key == key).map(|d| d.id)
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

/// PBR Texture2DArray layer indices (20 crisp 32x32 layers, each with Albedo + Normal + Material maps).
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
    pub category: ItemCategory,
    pub solid: bool,
    pub opaque: bool,
    pub subvoxel: bool,
    pub is_micro_voxel: bool,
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
        category: ItemCategory::Terrain,
        solid: false,
        opaque: false,
        subvoxel: false,
        is_micro_voxel: false,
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
        category: ItemCategory::Terrain,
        solid: true,
        opaque: true,
        subvoxel: false,
        is_micro_voxel: false,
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
        category: ItemCategory::Terrain,
        solid: true,
        opaque: true,
        subvoxel: false,
        is_micro_voxel: false,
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
        category: ItemCategory::Building,
        solid: true,
        opaque: true,
        subvoxel: false,
        is_micro_voxel: false,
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
        category: ItemCategory::Building,
        solid: true,
        opaque: true,
        subvoxel: false,
        is_micro_voxel: false,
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
        category: ItemCategory::Lighting,
        solid: true,
        opaque: true,
        subvoxel: false,
        is_micro_voxel: false,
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
        display_name: "Timber Branch",
        category: ItemCategory::Nature,
        solid: true,
        opaque: false,
        subvoxel: true,
        is_micro_voxel: false,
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
        category: ItemCategory::Terrain,
        solid: false,
        opaque: false,
        subvoxel: false,
        is_micro_voxel: false,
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
        category: ItemCategory::Terrain,
        solid: true,
        opaque: true,
        subvoxel: false,
        is_micro_voxel: false,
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
        category: ItemCategory::Building,
        solid: true,
        opaque: true,
        subvoxel: false,
        is_micro_voxel: false,
        tile_top: tiles::MOSSY_STONE,
        tile_side: tiles::MOSSY_STONE,
        tile_bottom: tiles::STONE,
        roughness: 0.74,
        emission: [0.0, 0.0, 0.0],
        light_radius: 0.0,
        hud_rgb: [96, 118, 92],
    },
    BlockDef {
        id: BlockId::GRASS_TUFT,
        key: "grass_tuft",
        display_name: "Grass Tuft",
        category: ItemCategory::Nature,
        solid: false,
        opaque: false,
        subvoxel: false,
        is_micro_voxel: false,
        tile_top: tiles::FLORA_GRASS_TUFT,
        tile_side: tiles::FLORA_GRASS_TUFT,
        tile_bottom: tiles::FLORA_GRASS_TUFT,
        roughness: 0.85,
        emission: [0.0, 0.0, 0.0],
        light_radius: 0.0,
        hud_rgb: [88, 152, 68],
    },
    BlockDef {
        id: BlockId::FERN,
        key: "fern",
        display_name: "Woodland Fern",
        category: ItemCategory::Nature,
        solid: false,
        opaque: false,
        subvoxel: false,
        is_micro_voxel: false,
        tile_top: tiles::FLORA_FERN,
        tile_side: tiles::FLORA_FERN,
        tile_bottom: tiles::FLORA_FERN,
        roughness: 0.84,
        emission: [0.0, 0.0, 0.0],
        light_radius: 0.0,
        hud_rgb: [58, 128, 66],
    },
    BlockDef {
        id: BlockId::BLUEBELL,
        key: "bluebell",
        display_name: "Cobalt Bluebell",
        category: ItemCategory::Nature,
        solid: false,
        opaque: false,
        subvoxel: false,
        is_micro_voxel: false,
        tile_top: tiles::FLORA_BLUEBELL,
        tile_side: tiles::FLORA_BLUEBELL,
        tile_bottom: tiles::FLORA_BLUEBELL,
        roughness: 0.82,
        emission: [0.0, 0.0, 0.0],
        light_radius: 0.0,
        hud_rgb: [86, 128, 224],
    },
    BlockDef {
        id: BlockId::MUSHROOM,
        key: "mushroom",
        display_name: "Red Mushroom",
        category: ItemCategory::Nature,
        solid: false,
        opaque: false,
        subvoxel: false,
        is_micro_voxel: false,
        tile_top: tiles::FLORA_MUSHROOM,
        tile_side: tiles::FLORA_MUSHROOM,
        tile_bottom: tiles::FLORA_MUSHROOM,
        roughness: 0.78,
        emission: [0.0, 0.0, 0.0],
        light_radius: 0.0,
        hud_rgb: [212, 68, 56],
    },
    // Legacy IDs (14..=18) kept for backwards compatibility; no longer exposed in inventory/hotbar
    BlockDef {
        id: BlockId::MICRO_STONE,
        key: "micro_stone",
        display_name: "Micro Carved Stone",
        category: ItemCategory::MicroVoxels,
        solid: true,
        opaque: false,
        subvoxel: false,
        is_micro_voxel: true,
        tile_top: tiles::STONE,
        tile_side: tiles::STONE,
        tile_bottom: tiles::STONE,
        roughness: 0.66,
        emission: [0.0, 0.0, 0.0],
        light_radius: 0.0,
        hud_rgb: [132, 140, 152],
    },
    BlockDef {
        id: BlockId::MICRO_OAK,
        key: "micro_oak",
        display_name: "Micro Oak Timber",
        category: ItemCategory::MicroVoxels,
        solid: true,
        opaque: false,
        subvoxel: false,
        is_micro_voxel: true,
        tile_top: tiles::WOOD_TOP,
        tile_side: tiles::WOOD_SIDE,
        tile_bottom: tiles::WOOD_TOP,
        roughness: 0.80,
        emission: [0.0, 0.0, 0.0],
        light_radius: 0.0,
        hud_rgb: [142, 98, 62],
    },
    BlockDef {
        id: BlockId::MICRO_BRICK,
        key: "micro_brick",
        display_name: "Micro Ashlar Brick",
        category: ItemCategory::MicroVoxels,
        solid: true,
        opaque: false,
        subvoxel: false,
        is_micro_voxel: true,
        tile_top: tiles::MOSSY_STONE,
        tile_side: tiles::MOSSY_STONE,
        tile_bottom: tiles::STONE,
        roughness: 0.72,
        emission: [0.0, 0.0, 0.0],
        light_radius: 0.0,
        hud_rgb: [110, 124, 108],
    },
    BlockDef {
        id: BlockId::MICRO_AMBER,
        key: "micro_amber",
        display_name: "Micro Amber Crystal",
        category: ItemCategory::MicroVoxels,
        solid: true,
        opaque: false,
        subvoxel: false,
        is_micro_voxel: true,
        tile_top: tiles::AMBER_LANTERN,
        tile_side: tiles::AMBER_LANTERN,
        tile_bottom: tiles::AMBER_LANTERN,
        roughness: 0.24,
        emission: [1.0, 0.56, 0.16],
        light_radius: 7.5,
        hud_rgb: [252, 178, 56],
    },
    BlockDef {
        id: BlockId::MICRO_MOSS,
        key: "micro_moss",
        display_name: "Micro Woodland Moss",
        category: ItemCategory::MicroVoxels,
        solid: true,
        opaque: false,
        subvoxel: false,
        is_micro_voxel: true,
        tile_top: tiles::GRASS_TOP,
        tile_side: tiles::GRASS_TOP,
        tile_bottom: tiles::DIRT,
        roughness: 0.88,
        emission: [0.0, 0.0, 0.0],
        light_radius: 0.0,
        hud_rgb: [74, 126, 58],
    },
    // Bold sculpted architectural composite blocks (19..=23) — full 1m footprint, break as ONE unit!
    BlockDef {
        id: BlockId::CARVED_PILLAR,
        key: "carved_pillar",
        display_name: "Carved Stone Pillar",
        category: ItemCategory::Building,
        solid: true,
        opaque: false,
        subvoxel: true,
        is_micro_voxel: false,
        tile_top: tiles::STONE,
        tile_side: tiles::STONE,
        tile_bottom: tiles::STONE,
        roughness: 0.66,
        emission: [0.0, 0.0, 0.0],
        light_radius: 0.0,
        hud_rgb: [134, 142, 152],
    },
    BlockDef {
        id: BlockId::LANTERN_POST,
        key: "lantern_post",
        display_name: "Stone Lantern Post",
        category: ItemCategory::Lighting,
        solid: true,
        opaque: false,
        subvoxel: true,
        is_micro_voxel: false,
        tile_top: tiles::STONE,
        tile_side: tiles::AMBER_LANTERN,
        tile_bottom: tiles::MOSSY_STONE,
        roughness: 0.44,
        emission: [1.0, 0.56, 0.16],
        light_radius: 14.5,
        hud_rgb: [246, 174, 58],
    },
    BlockDef {
        id: BlockId::TIMBER_BEAM,
        key: "timber_beam",
        display_name: "Timber Crossbeam",
        category: ItemCategory::Building,
        solid: true,
        opaque: false,
        subvoxel: true,
        is_micro_voxel: false,
        tile_top: tiles::WOOD_TOP,
        tile_side: tiles::WOOD_SIDE,
        tile_bottom: tiles::WOOD_TOP,
        roughness: 0.80,
        emission: [0.0, 0.0, 0.0],
        light_radius: 0.0,
        hud_rgb: [140, 98, 60],
    },
    BlockDef {
        id: BlockId::STONE_SLAB,
        key: "stone_slab",
        display_name: "Carved Stone Slab",
        category: ItemCategory::Building,
        solid: true,
        opaque: false,
        subvoxel: true,
        is_micro_voxel: false,
        tile_top: tiles::STONE,
        tile_side: tiles::STONE,
        tile_bottom: tiles::STONE,
        roughness: 0.68,
        emission: [0.0, 0.0, 0.0],
        light_radius: 0.0,
        hud_rgb: [120, 128, 138],
    },
    BlockDef {
        id: BlockId::MOSSY_PLINTH,
        key: "mossy_plinth",
        display_name: "Mossy Ruin Plinth",
        category: ItemCategory::Building,
        solid: true,
        opaque: false,
        subvoxel: true,
        is_micro_voxel: false,
        tile_top: tiles::GRASS_TOP,
        tile_side: tiles::MOSSY_STONE,
        tile_bottom: tiles::STONE,
        roughness: 0.76,
        emission: [0.0, 0.0, 0.0],
        light_radius: 0.0,
        hud_rgb: [94, 126, 86],
    },
];

/// Blocks exposed on the Milestone 1 hotbar (kept backwards-compatible at 6 entries).
pub const HOTBAR_BLOCKS: [BlockId; 6] = [
    BlockId::GRASS,
    BlockId::DIRT,
    BlockId::STONE,
    BlockId::WOOD,
    BlockId::AMBER_LANTERN,
    BlockId::BRANCH_CLUSTER,
];

/// Default 9-slot hotbar spanning terrain, building, lighting (slot 4 = Amber Lantern), water, and sculpted architectural composites.
pub const DEFAULT_HOTBAR_9: [BlockId; 9] = [
    BlockId::GRASS,
    BlockId::STONE,
    BlockId::MOSSY_STONE,
    BlockId::WOOD,
    BlockId::AMBER_LANTERN,
    BlockId::WATER,
    BlockId::STONE_SLAB,
    BlockId::CARVED_PILLAR,
    BlockId::LANTERN_POST,
];

/// Full catalog of every placeable block, ground flora item, and sculpted composite block for the Inventory UI.
pub const ALL_INVENTORY_ITEMS: &[BlockId] = &[
    // Terrain
    BlockId::GRASS,
    BlockId::DIRT,
    BlockId::FOREST_PATH,
    BlockId::WATER,
    // Building & Sculpted Architectural Composites (break as ONE unit!)
    BlockId::STONE,
    BlockId::MOSSY_STONE,
    BlockId::WOOD,
    BlockId::CARVED_PILLAR,
    BlockId::TIMBER_BEAM,
    BlockId::STONE_SLAB,
    BlockId::MOSSY_PLINTH,
    // Nature (including breakable & placeable ground flora)
    BlockId::BRANCH_CLUSTER,
    BlockId::GRASS_TUFT,
    BlockId::FERN,
    BlockId::BLUEBELL,
    BlockId::MUSHROOM,
    // Lighting
    BlockId::AMBER_LANTERN,
    BlockId::LANTERN_POST,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum SubVoxelCell {
    Empty = 0,
    Bark = 1,
    LeafEmerald = 2,
    LeafAutumn = 3,
    Stone = 4,
    MossyStone = 5,
    Wood = 6,
    AmberCore = 7,
    MossCap = 8,
}

impl SubVoxelCell {
    #[inline]
    pub fn is_filled(self) -> bool {
        self != Self::Empty
    }

    #[inline]
    pub fn is_foliage(self) -> bool {
        matches!(self, Self::LeafEmerald | Self::LeafAutumn)
    }

    #[inline]
    pub fn is_emissive(self) -> bool {
        matches!(self, Self::AmberCore)
    }

    #[inline]
    pub fn tile(self) -> u8 {
        self.tile_for_face(0)
    }

    #[inline]
    pub fn tile_for_face(self, face: usize) -> u8 {
        match self {
            Self::Empty => 0,
            Self::Bark => tiles::BRANCH_BARK,
            Self::LeafEmerald => tiles::LEAF_EMERALD,
            Self::LeafAutumn => tiles::LEAF_AUTUMN,
            Self::Stone => tiles::STONE,
            Self::MossyStone => tiles::MOSSY_STONE,
            Self::Wood => match face {
                2 | 3 => tiles::WOOD_TOP,
                _ => tiles::WOOD_SIDE,
            },
            Self::AmberCore => tiles::AMBER_LANTERN,
            Self::MossCap => match face {
                2 => tiles::GRASS_TOP,
                3 => tiles::STONE,
                _ => tiles::MOSSY_STONE,
            },
        }
    }

    #[inline]
    pub fn roughness(self, fallback: f32) -> f32 {
        match self {
            Self::AmberCore => 0.24,
            Self::Stone => 0.66,
            Self::MossyStone => 0.74,
            Self::MossCap => 0.84,
            Self::Wood | Self::Bark => 0.80,
            _ => fallback,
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
        let mut grid = Self {
            cells: [SubVoxelCell::Empty; 64],
        };

        match block {
            BlockId::BRANCH_CLUSTER => {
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
            BlockId::CARVED_PILLAR => {
                // Chunky stepped stone base (y=0) + sturdy 2x2 fluted shaft (y=1..=2) + flared capital (y=3)
                for z in 0..4 {
                    for x in 0..4 {
                        let corner = (x == 0 || x == 3) && (z == 0 || z == 3);
                        grid.set(
                            x,
                            0,
                            z,
                            if corner {
                                SubVoxelCell::MossyStone
                            } else {
                                SubVoxelCell::Stone
                            },
                        );
                        grid.set(
                            x,
                            3,
                            z,
                            if corner {
                                SubVoxelCell::MossyStone
                            } else {
                                SubVoxelCell::Stone
                            },
                        );
                    }
                }
                for y in 1..=2 {
                    for z in 1..=2 {
                        for x in 1..=2 {
                            grid.set(x, y, z, SubVoxelCell::Stone);
                        }
                    }
                }
                Some(grid)
            }
            BlockId::LANTERN_POST => {
                // Chunky ruin stone foot (y=0), carved shaft (y=1), glowing HDR Amber lantern core (y=2),
                // and overhanging carved stone cap (y=3)
                for z in 0..4 {
                    for x in 0..4 {
                        let edge = x == 0 || x == 3 || z == 0 || z == 3;
                        grid.set(
                            x,
                            0,
                            z,
                            if edge {
                                SubVoxelCell::MossyStone
                            } else {
                                SubVoxelCell::Stone
                            },
                        );
                        grid.set(
                            x,
                            3,
                            z,
                            if edge {
                                SubVoxelCell::Stone
                            } else {
                                SubVoxelCell::MossyStone
                            },
                        );
                    }
                }
                for z in 1..=2 {
                    for x in 1..=2 {
                        grid.set(x, 1, z, SubVoxelCell::Stone);
                        grid.set(x, 2, z, SubVoxelCell::AmberCore);
                    }
                }
                Some(grid)
            }
            BlockId::TIMBER_BEAM => {
                // Heavy upper oak lintel beam (y=2..=3, full X x 0.5m Z) + corbel knee brackets (y=1) + cross-tie (y=3)
                for y in 2..=3 {
                    for z in 1..=2 {
                        for x in 0..4 {
                            grid.set(x, y, z, SubVoxelCell::Wood);
                        }
                    }
                }
                for z in 0..4 {
                    for x in 1..=2 {
                        grid.set(x, 3, z, SubVoxelCell::Wood);
                    }
                }
                // Sturdy carved oak end corbels
                for z in 1..=2 {
                    grid.set(0, 1, z, SubVoxelCell::Wood);
                    grid.set(3, 1, z, SubVoxelCell::Wood);
                }
                Some(grid)
            }
            BlockId::STONE_SLAB => {
                // Solid half-height (0.50m) carved stone slab (walkable 1-step rise without jumping!)
                for y in 0..2 {
                    for z in 0..4 {
                        for x in 0..4 {
                            grid.set(x, y, z, SubVoxelCell::Stone);
                        }
                    }
                }
                Some(grid)
            }
            BlockId::MOSSY_PLINTH => {
                // Broad ruin stone base (y=0), chamfered stepped riser (y=1), mossy altar cap (y=2)
                for z in 0..4 {
                    for x in 0..4 {
                        let edge = x == 0 || x == 3 || z == 0 || z == 3;
                        grid.set(
                            x,
                            0,
                            z,
                            if edge {
                                SubVoxelCell::MossyStone
                            } else {
                                SubVoxelCell::Stone
                            },
                        );
                        let corner = (x == 0 || x == 3) && (z == 0 || z == 3);
                        if !corner {
                            grid.set(x, 1, z, SubVoxelCell::Stone);
                        }
                    }
                }
                for z in 1..=2 {
                    for x in 1..=2 {
                        grid.set(x, 2, z, SubVoxelCell::MossCap);
                    }
                }
                Some(grid)
            }
            _ => None,
        }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_inventory_items_have_valid_defs_and_no_tiny_micro_voxels() {
        assert!(!ALL_INVENTORY_ITEMS.is_empty());
        for &id in ALL_INVENTORY_ITEMS {
            let def = id.def();
            assert_eq!(def.id, id, "BlockDef index mismatch for {:?}", id);
            assert!(!def.key.is_empty());
            assert!(!def.display_name.is_empty());
            assert!((def.tile_top as usize) < tiles::TILE_COUNT);
            assert!((def.tile_side as usize) < tiles::TILE_COUNT);
            assert!((def.tile_bottom as usize) < tiles::TILE_COUNT);
            assert_eq!(BlockId::from_key(def.key), Some(id));
            assert!(
                !id.is_micro_voxel(),
                "Tiny 0.125m micro-voxel {:?} must not be in ALL_INVENTORY_ITEMS",
                id
            );
        }

        // Verify all 5 sculpted architectural composite blocks are registered with valid 0.25m grids
        for comp in [
            BlockId::CARVED_PILLAR,
            BlockId::LANTERN_POST,
            BlockId::TIMBER_BEAM,
            BlockId::STONE_SLAB,
            BlockId::MOSSY_PLINTH,
        ] {
            assert!(comp.is_composite());
            assert!(comp.is_subvoxel());
            assert!(!comp.is_micro_voxel());
            assert!(ALL_INVENTORY_ITEMS.contains(&comp));
            let grid = SubVoxelGrid::for_block(comp, IVec3::ZERO)
                .expect("Composite block must produce a sculpted SubVoxelGrid");
            let mut boxes = Vec::new();
            grid.world_aabbs(IVec3::ZERO, &mut boxes);
            assert!(!boxes.is_empty());
        }

        // Preserve slot 4 = AMBER_LANTERN and confirm no tiny micro-voxels in DEFAULT_HOTBAR_9
        assert_eq!(DEFAULT_HOTBAR_9[4], BlockId::AMBER_LANTERN);
        assert!(DEFAULT_HOTBAR_9.iter().all(|b| !b.is_micro_voxel()));

        for flora in [
            BlockId::GRASS_TUFT,
            BlockId::FERN,
            BlockId::BLUEBELL,
            BlockId::MUSHROOM,
        ] {
            assert!(flora.is_flora());
            assert_eq!(flora.category(), ItemCategory::Nature);
            assert!(ALL_INVENTORY_ITEMS.contains(&flora));
        }
    }
}
