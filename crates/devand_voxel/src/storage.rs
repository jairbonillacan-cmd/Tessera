use crate::block::BlockId;
use crate::chunk::{Chunk, ChunkStorage, CHUNK_VOLUME};
use crate::fluid::FLUID_MAX_LEVEL;
use glam::IVec3;
use std::path::{Path, PathBuf};

const CHUNK_MAGIC: &[u8; 4] = b"TSRA";
const CHUNK_FORMAT_VERSION: u16 = 1;
const FLUID_TRAILER_MAGIC: &[u8; 4] = b"FLUD";

fn chunk_file_path(world_dir: &Path, coord: IVec3) -> PathBuf {
    world_dir
        .join("chunks")
        .join(format!("c_{}_{}_{}.tzst", coord.x, coord.y, coord.z))
}

/// Saves a single chunk compressed with Zstd (level 3) using a compact binary header
/// plus an optional `FLUD` trailer preserving exact cellular fluid levels (`0..=80`).
pub fn save_chunk_zstd(world_dir: &Path, chunk: &Chunk) -> std::io::Result<()> {
    let chunks_dir = world_dir.join("chunks");
    std::fs::create_dir_all(&chunks_dir)?;

    let extra_fluid = if chunk.fluid.is_some() {
        4 + CHUNK_VOLUME
    } else {
        0
    };
    let mut raw = Vec::with_capacity(7 + CHUNK_VOLUME * 2 + extra_fluid);
    raw.extend_from_slice(CHUNK_MAGIC);
    raw.extend_from_slice(&CHUNK_FORMAT_VERSION.to_le_bytes());

    match &chunk.storage {
        ChunkStorage::Uniform(block) => {
            raw.push(0u8); // uniform flag
            raw.extend_from_slice(&block.0.to_le_bytes());
        }
        ChunkStorage::Paletted { .. } => {
            raw.push(1u8); // dense u16 payload (compresses exceptionally well under zstd)
            let dense = chunk.storage.to_dense();
            for b in dense {
                raw.extend_from_slice(&b.0.to_le_bytes());
            }
        }
    }

    if let Some(ref fluid) = chunk.fluid {
        raw.extend_from_slice(FLUID_TRAILER_MAGIC);
        raw.extend_from_slice(&fluid[..]);
    }

    let compressed = zstd::encode_all(raw.as_slice(), 3)?;
    let path = chunk_file_path(world_dir, chunk.coord);
    let tmp_path = path.with_extension("tzst.tmp");
    std::fs::write(&tmp_path, compressed)?;
    std::fs::rename(&tmp_path, &path)?;
    Ok(())
}

/// Loads a Zstd-compressed chunk if present on disk, restoring partial/compressed `FLUD` levels
/// when present and hydrating legacy water blocks to `FLUID_MAX_LEVEL` (64) otherwise.
pub fn load_chunk_zstd(world_dir: &Path, coord: IVec3) -> std::io::Result<Option<Chunk>> {
    let path = chunk_file_path(world_dir, coord);
    if !path.exists() {
        return Ok(None);
    }
    let compressed = std::fs::read(&path)?;
    let raw = zstd::decode_all(compressed.as_slice())?;
    if raw.len() < 7 || &raw[0..4] != CHUNK_MAGIC {
        return Ok(None);
    }
    let version = u16::from_le_bytes([raw[4], raw[5]]);
    if version != CHUNK_FORMAT_VERSION {
        return Ok(None);
    }
    let kind = raw[6];
    let (storage, payload_end) = match kind {
        0 if raw.len() >= 9 => {
            let id = u16::from_le_bytes([raw[7], raw[8]]);
            (ChunkStorage::uniform(BlockId(id)), 9usize)
        }
        1 if raw.len() >= 7 + CHUNK_VOLUME * 2 => {
            let mut dense = Vec::with_capacity(CHUNK_VOLUME);
            let payload = &raw[7..7 + CHUNK_VOLUME * 2];
            for pair in payload.chunks_exact(2) {
                dense.push(BlockId(u16::from_le_bytes([pair[0], pair[1]])));
            }
            (ChunkStorage::from_dense(&dense), 7 + CHUNK_VOLUME * 2)
        }
        _ => return Ok(None),
    };

    let trailer_len = 4 + CHUNK_VOLUME;
    let fluid = if raw.len() >= payload_end + trailer_len
        && &raw[payload_end..payload_end + 4] == FLUID_TRAILER_MAGIC
    {
        let mut layer = vec![0u8; CHUNK_VOLUME].into_boxed_slice();
        layer.copy_from_slice(&raw[payload_end + 4..payload_end + trailer_len]);
        for m in layer.iter_mut() {
            *m = crate::fluid::normalize_water_state(*m);
        }
        if layer.iter().any(|&m| m > 0) {
            let arr: Box<[u8; CHUNK_VOLUME]> = layer.try_into().expect("CHUNK_VOLUME len");
            Some(arr)
        } else {
            None
        }
    } else {
        // Legacy format without FLUD trailer: hydrate any WATER blocks to FLUID_MAX_LEVEL (64)
        let has_water = match &storage {
            ChunkStorage::Uniform(b) => b.is_water(),
            ChunkStorage::Paletted { palette, .. } => palette.contains(&BlockId::WATER),
        };
        if has_water {
            let mut layer = vec![0u8; CHUNK_VOLUME].into_boxed_slice();
            let dense = storage.to_dense();
            for (dst, b) in layer.iter_mut().zip(dense.into_iter()) {
                if b.is_water() {
                    *dst = FLUID_MAX_LEVEL;
                }
            }
            let arr: Box<[u8; CHUNK_VOLUME]> = layer.try_into().expect("CHUNK_VOLUME len");
            Some(arr)
        } else {
            None
        }
    };

    Ok(Some(Chunk {
        coord,
        storage,
        fluid,
        dirty_mesh: true,
        modified: false,
    }))
}
