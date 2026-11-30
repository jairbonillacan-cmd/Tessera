//! Authentic Minecraft-style cellular water states, level heights & helpers.
//!
//! Each voxel stores a compact byte `u8`:
//! - `0` (`WATER_EMPTY`): dry / empty
//! - `1..=7` (`WATER_FLOW_MIN..=WATER_FLOW_MAX`): flowing water decaying `-1` per horizontal step
//!   (`7` directly adjacent to source, `1` at the 7th outer block — 8-block total span)
//! - `8` (`WATER_SOURCE` / `FLUID_MAX_LEVEL`): permanent Water Source (never self-depletes; created
//!   by placement, worldgen, or the 2-source Infinite Water Spring rule)
//! - `bit 0x80` (`WATER_FALLING_BIT`): vertical falling water curtain (`h = 1.0`) feeding `level = 7`
//!   lateral spread upon hitting a solid floor.
//! - Legacy values `9..=127` loaded from older Zstd `FLUD` chunks normalize cleanly to `WATER_SOURCE`.

pub const FLUID_EMPTY: u8 = 0;
pub const WATER_EMPTY: u8 = 0;
pub const WATER_FLOW_MIN: u8 = 1;
pub const WATER_FLOW_MAX: u8 = 7;
pub const WATER_SOURCE: u8 = 8;
pub const WATER_FALLING_BIT: u8 = 0x80;

pub const FLUID_MAX_LEVEL: u8 = WATER_SOURCE;
pub const FLUID_COMP_PER_BLOCK: u8 = 0;
pub const FLUID_MAX_MASS: u8 = WATER_SOURCE | WATER_FALLING_BIT;

pub const FLUID_FULL_SURFACE_HEIGHT: f32 = 0.88;
pub const FLUID_MIN_SURFACE_HEIGHT: f32 = 0.10;
pub const MIN_WATER_SLOPE_SEARCH_DIST: usize = 4;

/// Normalizes any raw `Chunk::fluid` byte into valid Minecraft water state encoding.
/// Migrates legacy v0.9.x hydrostatic values (`9..=80` without `WATER_FALLING_BIT`) to `WATER_SOURCE`.
#[inline]
pub const fn normalize_water_state(raw: u8) -> u8 {
    if raw == 0 {
        WATER_EMPTY
    } else if (raw & WATER_FALLING_BIT) != 0 {
        let lvl = raw & 0x0F;
        let clamped = if lvl == 0 || lvl > WATER_SOURCE {
            WATER_SOURCE
        } else {
            lvl
        };
        clamped | WATER_FALLING_BIT
    } else if raw >= WATER_SOURCE {
        WATER_SOURCE
    } else {
        raw
    }
}

#[inline]
pub const fn is_water(raw: u8) -> bool {
    raw != 0
}

#[inline]
pub const fn is_water_source(raw: u8) -> bool {
    normalize_water_state(raw) == WATER_SOURCE
}

#[inline]
pub const fn is_water_falling(raw: u8) -> bool {
    (raw & WATER_FALLING_BIT) != 0
}

/// Horizontal/source depth value `0..=8` (`8` for source, `1..=7` for flowing).
#[inline]
pub const fn water_level(raw: u8) -> u8 {
    normalize_water_state(raw) & 0x0F
}

/// Effective spreading strength (`8` for a source OR grounded falling stream, `1..=7` for flowing).
#[inline]
pub const fn effective_spread_level(raw: u8) -> u8 {
    if raw == 0 {
        0
    } else if is_water_falling(raw) {
        WATER_SOURCE
    } else {
        water_level(raw)
    }
}

/// Computes the visual & hydrodynamic water surface height `[0.0..=1.0]` inside a 1m voxel cell.
/// Returns `1.0` when water sits above or the cell is actively falling vertically; otherwise maps
/// `WATER_SOURCE` (`8`) to `0.88` and flowing levels `1..=7` across `0.1975..=0.7825`.
#[inline]
pub fn fluid_level_height(state: u8, above_has_water: bool) -> f32 {
    let norm = normalize_water_state(state);
    if norm == 0 {
        0.0
    } else if above_has_water || is_water_falling(norm) {
        1.0
    } else {
        let lvl = (norm & 0x0F).min(WATER_SOURCE);
        let frac = (lvl as f32) / (WATER_SOURCE as f32);
        FLUID_MIN_SURFACE_HEIGHT + frac * (FLUID_FULL_SURFACE_HEIGHT - FLUID_MIN_SURFACE_HEIGHT)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn minecraft_water_states_and_heights_are_monotonic_and_backward_compatible() {
        assert_eq!(fluid_level_height(WATER_EMPTY, false), 0.0);
        assert_eq!(fluid_level_height(WATER_EMPTY, true), 0.0);
        assert_eq!(fluid_level_height(WATER_SOURCE | WATER_FALLING_BIT, false), 1.0);
        assert_eq!(fluid_level_height(WATER_FLOW_MIN, true), 1.0);
        assert!((fluid_level_height(WATER_SOURCE, false) - FLUID_FULL_SURFACE_HEIGHT).abs() < 1e-6);

        let mut prev = 0.0f32;
        for lvl in WATER_FLOW_MIN..=WATER_SOURCE {
            let h = fluid_level_height(lvl, false);
            assert!(h > prev && h <= FLUID_FULL_SURFACE_HEIGHT + 1e-6);
            prev = h;
        }

        // Legacy v0.9.x hydrostatic pond masses (64..=80) normalize cleanly to WATER_SOURCE (8)
        for legacy in [9u8, 64, 66, 70, 80] {
            assert_eq!(normalize_water_state(legacy), WATER_SOURCE);
            assert!(is_water_source(legacy));
        }
    }
}
