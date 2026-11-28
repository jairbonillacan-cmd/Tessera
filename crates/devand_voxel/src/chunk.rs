use crate::block::BlockId;
use glam::IVec3;

pub const CHUNK_SIZE: usize = 32;
pub const CHUNK_AREA: usize = CHUNK_SIZE * CHUNK_SIZE;
pub const CHUNK_VOLUME: usize = CHUNK_SIZE * CHUNK_SIZE * CHUNK_SIZE;

/// Palette-compressed 32x32x32 voxel storage.
/// Homogeneous chunks (all air or all stone) occupy zero block payload bytes.
#[derive(Debug, Clone)]
pub enum ChunkStorage {
    Uniform(BlockId),
    Paletted {
        palette: Vec<BlockId>,
        bits_per_entry: u8,
        data: Vec<u64>,
    },
}

impl ChunkStorage {
    pub fn uniform(block: BlockId) -> Self {
        Self::Uniform(block)
    }

    #[inline]
    pub fn index(x: usize, y: usize, z: usize) -> usize {
        x + CHUNK_SIZE * (z + CHUNK_SIZE * y)
    }

    #[inline]
    pub fn get(&self, x: usize, y: usize, z: usize) -> BlockId {
        match self {
            Self::Uniform(b) => *b,
            Self::Paletted {
                palette,
                bits_per_entry,
                data,
            } => {
                let idx = Self::index(x, y, z);
                let bpe = *bits_per_entry as usize;
                let entries_per_word = 64 / bpe;
                let word_idx = idx / entries_per_word;
                let bit_offset = (idx % entries_per_word) * bpe;
                let mask = (1u64 << bpe) - 1;
                let pal_idx = ((data[word_idx] >> bit_offset) & mask) as usize;
                palette.get(pal_idx).copied().unwrap_or(BlockId::AIR)
            }
        }
    }

    pub fn set(&mut self, x: usize, y: usize, z: usize, block: BlockId) -> bool {
        if self.get(x, y, z) == block {
            return false;
        }
        match self {
            Self::Uniform(current) => {
                let old = *current;
                let palette = vec![old, block];
                let bpe = 4u8; // Start at 4 bits/entry (up to 16 block types = 16 KB/chunk)
                let entries_per_word = 64 / bpe as usize;
                let words = CHUNK_VOLUME.div_ceil(entries_per_word);
                let mut data = vec![0u64; words];
                let idx = Self::index(x, y, z);
                let word_idx = idx / entries_per_word;
                let bit_offset = (idx % entries_per_word) * bpe as usize;
                data[word_idx] |= 1u64 << bit_offset;
                *self = Self::Paletted {
                    palette,
                    bits_per_entry: bpe,
                    data,
                };
                true
            }
            Self::Paletted {
                palette,
                bits_per_entry,
                data,
            } => {
                let pal_idx = if let Some(pos) = palette.iter().position(|&b| b == block) {
                    pos
                } else {
                    let next_idx = palette.len();
                    let max_entries = 1usize << (*bits_per_entry as usize);
                    if next_idx >= max_entries {
                        let new_bpe = if *bits_per_entry < 8 { 8 } else { 16 };
                        Self::repack(data, *bits_per_entry, new_bpe);
                        *bits_per_entry = new_bpe;
                    }
                    palette.push(block);
                    next_idx
                };

                let idx = Self::index(x, y, z);
                let bpe = *bits_per_entry as usize;
                let entries_per_word = 64 / bpe;
                let word_idx = idx / entries_per_word;
                let bit_offset = (idx % entries_per_word) * bpe;
                let mask = (1u64 << bpe) - 1;
                data[word_idx] =
                    (data[word_idx] & !(mask << bit_offset)) | ((pal_idx as u64) << bit_offset);
                true
            }
        }
    }

    fn repack(data: &mut Vec<u64>, old_bpe: u8, new_bpe: u8) {
        let old_b = old_bpe as usize;
        let new_b = new_bpe as usize;
        let old_epw = 64 / old_b;
        let new_epw = 64 / new_b;
        let old_mask = (1u64 << old_b) - 1;
        let mut new_data = vec![0u64; CHUNK_VOLUME.div_ceil(new_epw)];

        for idx in 0..CHUNK_VOLUME {
            let val = (data[idx / old_epw] >> ((idx % old_epw) * old_b)) & old_mask;
            let dst_word = idx / new_epw;
            let dst_bit = (idx % new_epw) * new_b;
            new_data[dst_word] |= val << dst_bit;
        }
        *data = new_data;
    }

    /// Expands to dense `Vec<BlockId>` for serialization or fast bulk operations.
    pub fn to_dense(&self) -> Vec<BlockId> {
        let mut out = vec![BlockId::AIR; CHUNK_VOLUME];
        match self {
            Self::Uniform(b) => out.fill(*b),
            Self::Paletted {
                palette,
                bits_per_entry,
                data,
            } => {
                let bpe = *bits_per_entry as usize;
                let epw = 64 / bpe;
                let mask = (1u64 << bpe) - 1;
                for (idx, slot) in out.iter_mut().enumerate() {
                    let pal_idx = ((data[idx / epw] >> ((idx % epw) * bpe)) & mask) as usize;
                    *slot = palette.get(pal_idx).copied().unwrap_or(BlockId::AIR);
                }
            }
        }
        out
    }

    /// Reconstructs compact palette storage from a dense block buffer.
    pub fn from_dense(dense: &[BlockId]) -> Self {
        debug_assert_eq!(dense.len(), CHUNK_VOLUME);
        let first = dense[0];
        if dense.iter().all(|&b| b == first) {
            return Self::Uniform(first);
        }
        let mut storage = Self::Uniform(first);
        for y in 0..CHUNK_SIZE {
            for z in 0..CHUNK_SIZE {
                for x in 0..CHUNK_SIZE {
                    let b = dense[Self::index(x, y, z)];
                    if b != first {
                        storage.set(x, y, z, b);
                    }
                }
            }
        }
        storage
    }

    pub fn is_empty(&self) -> bool {
        matches!(self, Self::Uniform(b) if b.is_air())
    }
}

/// A 32x32x32 voxel chunk anchored at integer chunk coordinates `coord`.
#[derive(Debug, Clone)]
pub struct Chunk {
    pub coord: IVec3,
    pub storage: ChunkStorage,
    pub dirty_mesh: bool,
    pub modified: bool,
}

impl Chunk {
    pub fn new_empty(coord: IVec3) -> Self {
        Self {
            coord,
            storage: ChunkStorage::uniform(BlockId::AIR),
            dirty_mesh: false,
            modified: false,
        }
    }

    #[inline]
    pub fn get(&self, x: usize, y: usize, z: usize) -> BlockId {
        self.storage.get(x, y, z)
    }

    #[inline]
    pub fn set(&mut self, x: usize, y: usize, z: usize, block: BlockId) -> bool {
        if self.storage.set(x, y, z, block) {
            self.dirty_mesh = true;
            true
        } else {
            false
        }
    }

    #[inline]
    pub fn world_origin(&self) -> IVec3 {
        self.coord * CHUNK_SIZE as i32
    }
}
