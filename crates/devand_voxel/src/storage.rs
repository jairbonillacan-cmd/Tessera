use crate::block::BlockId;
use crate::chunk::{Chunk, ChunkStorage, CHUNK_VOLUME};
use glam::IVec3;
use std::path::{Path, PathBuf};

const CHUNK_MAGIC: &[u8; 4] = b"TSRA";
const CHUNK_FORMAT_VERSION: u16 = 1;

fn chunk_file_path(world_dir: &Path, coord: IVec3) -> PathBuf {
    world_dir
        .join("chunks")
        .join(format!("c_{}_{}_{}.tzst", coord.x, coord.y, coord.z))
}

/// Saves a single chunk compressed with Zstd (level 3) using a compact binary header.
pub fn save_chunk_zstd(world_dir: &Path, chunk: &Chunk) -> std::io::Result<()> {
    let chunks_dir = world_dir.join("chunks");
    std::fs::create_dir_all(&chunks_dir)?;

    let mut raw = Vec::with_capacity(6 + CHUNK_VOLUME * 2);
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

    let compressed = zstd::encode_all(raw.as_slice(), 3)?;
    let path = chunk_file_path(world_dir, chunk.coord);
    let tmp_path = path.with_extension("tzst.tmp");
    std::fs::write(&tmp_path, compressed)?;
    std::fs::rename(&tmp_path, &path)?;
    Ok(())
}

/// Loads a Zstd-compressed chunk if present on disk.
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
    let storage = match kind {
        0 if raw.len() >= 9 => {
            let id = u16::from_le_bytes([raw[7], raw[8]]);
            ChunkStorage::uniform(BlockId(id))
        }
        1 if raw.len() >= 7 + CHUNK_VOLUME * 2 => {
            let mut dense = Vec::with_capacity(CHUNK_VOLUME);
            let payload = &raw[7..7 + CHUNK_VOLUME * 2];
            for pair in payload.chunks_exact(2) {
                dense.push(BlockId(u16::from_le_bytes([pair[0], pair[1]])));
            }
            ChunkStorage::from_dense(&dense)
        }
        _ => return Ok(None),
    };

    Ok(Some(Chunk {
        coord,
        storage,
        dirty_mesh: true,
        modified: false,
    }))
}
