use devand_voxel::block::tiles;
use devand_voxel::BlockId;

/// Distinct acoustic material families synthesized by `devand_audio`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(usize)]
pub enum SoundMaterial {
    Grass = 0,
    Dirt = 1,
    Stone = 2,
    Wood = 3,
    Foliage = 4,
    CrystalAmber = 5,
    Water = 6,
}

impl SoundMaterial {
    pub const ALL: [Self; 7] = [
        Self::Grass,
        Self::Dirt,
        Self::Stone,
        Self::Wood,
        Self::Foliage,
        Self::CrystalAmber,
        Self::Water,
    ];

    pub const COUNT: usize = 7;

    /// Maps every `devand_voxel::BlockId` cleanly to its acoustic material profile.
    /// Also infers the right material from `BlockDef` tiles/emission for any newly added
    /// sculpted composite blocks (e.g. pillars, lantern posts, beams, slabs, plinths).
    #[inline]
    pub fn from_block(block: BlockId) -> Self {
        match block {
            BlockId::GRASS | BlockId::MICRO_MOSS => Self::Grass,
            BlockId::DIRT | BlockId::FOREST_PATH => Self::Dirt,
            BlockId::STONE
            | BlockId::MOSSY_STONE
            | BlockId::CARVED_PILLAR
            | BlockId::STONE_SLAB
            | BlockId::MOSSY_PLINTH
            | BlockId::MICRO_STONE
            | BlockId::MICRO_BRICK => Self::Stone,
            BlockId::WOOD | BlockId::TIMBER_BEAM | BlockId::MICRO_OAK | BlockId::STICK => Self::Wood,
            BlockId::BRANCH_CLUSTER
            | BlockId::GRASS_TUFT
            | BlockId::FERN
            | BlockId::BLUEBELL
            | BlockId::MUSHROOM => Self::Foliage,
            BlockId::AMBER_LANTERN | BlockId::LANTERN_POST | BlockId::MICRO_AMBER => {
                Self::CrystalAmber
            }
            BlockId::WATER => Self::Water,
            BlockId::AIR => Self::Dirt,
            other => {
                let def = other.def();
                if def.emission[0] > 0.15 || def.tile_side == tiles::AMBER_LANTERN {
                    Self::CrystalAmber
                } else {
                    match def.tile_side {
                        tiles::STONE | tiles::MOSSY_STONE => Self::Stone,
                        tiles::WOOD_SIDE
                        | tiles::WOOD_TOP
                        | tiles::BRANCH_BARK
                        | tiles::BIRCH_BARK => Self::Wood,
                        tiles::GRASS_TOP | tiles::GRASS_SIDE => Self::Grass,
                        tiles::WATER => Self::Water,
                        tiles::LEAF_EMERALD
                        | tiles::LEAF_AUTUMN
                        | tiles::LEAF_LIME
                        | tiles::PINE_NEEDLES
                        | tiles::FLORA_FERN
                        | tiles::FLORA_BLUEBELL
                        | tiles::FLORA_MUSHROOM
                        | tiles::FLORA_GRASS_TUFT => Self::Foliage,
                        _ => Self::Dirt,
                    }
                }
            }
        }
    }

    #[inline]
    pub const fn index(self) -> usize {
        self as usize
    }
}
