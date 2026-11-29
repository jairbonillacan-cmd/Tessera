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
    /// Optional dense cellular fluid mass layer (`0..=FLUID_MAX_MASS`), allocated lazily only
    /// when a chunk contains water so dry terrain & sky chunks incur zero extra memory.
    pub fluid: Option<Box<[u8; CHUNK_VOLUME]>>,
    pub dirty_mesh: bool,
    pub modified: bool,
}

impl Chunk {
    pub fn new_empty(coord: IVec3) -> Self {
        Self {
            coord,
            storage: ChunkStorage::uniform(BlockId::AIR),
            fluid: None,
            dirty_mesh: false,
            modified: false,
        }
    }

    #[inline]
    pub fn get(&self, x: usize, y: usize, z: usize) -> BlockId {
        self.storage.get(x, y, z)
    }

    fn ensure_fluid_layer(&mut self) -> &mut [u8; CHUNK_VOLUME] {
        if self.fluid.is_none() {
            let mut layer = vec![0u8; CHUNK_VOLUME].into_boxed_slice();
            let has_water = match &self.storage {
                ChunkStorage::Uniform(b) => b.is_water(),
                ChunkStorage::Paletted { palette, .. } => palette.contains(&BlockId::WATER),
            };
            if has_water {
                let dense = self.storage.to_dense();
                for (dst, b) in layer.iter_mut().zip(dense.into_iter()) {
                    if b.is_water() {
                        *dst = crate::fluid::FLUID_MAX_LEVEL;
                    }
                }
            }
            let arr: Box<[u8; CHUNK_VOLUME]> = layer.try_into().expect("CHUNK_VOLUME len");
            self.fluid = Some(arr);
        }
        self.fluid.as_mut().unwrap()
    }

    #[inline]
    pub fn fluid_mass(&self, x: usize, y: usize, z: usize) -> u8 {
        if let Some(ref fluid) = self.fluid {
            fluid[ChunkStorage::index(x, y, z)]
        } else if self.storage.get(x, y, z).is_water() {
            crate::fluid::FLUID_MAX_LEVEL
        } else {
            crate::fluid::FLUID_EMPTY
        }
    }

    /// Sets the cellular fluid mass (`0..=FLUID_MAX_MASS`) at `(x, y, z)`, keeping `BlockId::WATER`
    /// and `BlockId::AIR` synchronized automatically and releasing `self.fluid` when empty.
    pub fn set_fluid_mass(&mut self, x: usize, y: usize, z: usize, mass: u8) -> bool {
        let clamped = mass.min(crate::fluid::FLUID_MAX_MASS);
        let idx = ChunkStorage::index(x, y, z);
        let old_mass = self.fluid_mass(x, y, z);
        let cur_block = self.storage.get(x, y, z);

        if clamped == 0 {
            let mut changed = false;
            if cur_block.is_water() {
                changed |= self.storage.set(x, y, z, BlockId::AIR);
            }
            if let Some(ref mut fluid) = self.fluid {
                if fluid[idx] != 0 {
                    fluid[idx] = 0;
                    changed = true;
                    if fluid.iter().all(|&m| m == 0) {
                        self.fluid = None;
                    }
                }
            }
            if changed {
                self.dirty_mesh = true;
            }
            changed
        } else {
            let block_changed = if !cur_block.is_water() {
                self.storage.set(x, y, z, BlockId::WATER)
            } else {
                false
            };
            let fluid = self.ensure_fluid_layer();
            fluid[idx] = clamped;
            let changed = block_changed || old_mass != clamped;
            if changed {
                self.dirty_mesh = true;
            }
            changed
        }
    }

    #[inline]
    pub fn set(&mut self, x: usize, y: usize, z: usize, block: BlockId) -> bool {
        let idx = ChunkStorage::index(x, y, z);
        let block_changed = self.storage.set(x, y, z, block);
        let mut mass_changed = false;

        if block.is_water() {
            let cur_mass = self.fluid_mass(x, y, z);
            if cur_mass == 0 || self.fluid.is_none() {
                let fluid = self.ensure_fluid_layer();
                if fluid[idx] == 0 {
                    fluid[idx] = crate::fluid::FLUID_MAX_LEVEL;
                    mass_changed = true;
                }
            }
        } else if let Some(ref mut fluid) = self.fluid {
            if fluid[idx] != 0 {
                fluid[idx] = 0;
                mass_changed = true;
                if fluid.iter().all(|&m| m == 0) {
                    self.fluid = None;
                }
            }
        }

        if block_changed || mass_changed {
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
