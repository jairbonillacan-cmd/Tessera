//! Mass-conserving cellular fluid constants and hydrostatic equilibrium helpers.
//!
//! Each voxel stores an integer mass in `0..=FLUID_MAX_MASS` (`0..=80`):
//! - `0`: dry / empty
//! - `1..=64` (`FLUID_MAX_LEVEL`): partially-filled to full free-surface water cell
//! - `65..=80` (`FLUID_MAX_LEVEL + FLUID_MAX_COMPRESSION`): hydrostatically compressed water
//!   supporting communicating vessels (U-tubes) and deep tranquil ponds without creating mass.

pub const FLUID_EMPTY: u8 = 0;
pub const FLUID_MAX_LEVEL: u8 = 64;
pub const FLUID_COMP_PER_BLOCK: u8 = 2;
pub const FLUID_MAX_COMPRESSION: u8 = 16;
pub const FLUID_MAX_MASS: u8 = FLUID_MAX_LEVEL + FLUID_MAX_COMPRESSION; // 80
pub const FLUID_FULL_SURFACE_HEIGHT: f32 = 0.88;
pub const FLUID_MIN_SURFACE_HEIGHT: f32 = 0.08;

/// Computes the visual & hydrodynamic water surface height `[0.0..=1.0]` inside a 1m voxel cell.
/// When `above_has_water` is true, returns `1.0` so stacked water columns connect seamlessly;
/// otherwise maps `mass` (`1..=64`) smoothly across `[FLUID_MIN_SURFACE_HEIGHT..=FLUID_FULL_SURFACE_HEIGHT]`.
#[inline]
pub fn fluid_level_height(mass: u8, above_has_water: bool) -> f32 {
    if mass == 0 {
        0.0
    } else if above_has_water {
        1.0
    } else {
        let frac = (mass.min(FLUID_MAX_LEVEL) as f32) / (FLUID_MAX_LEVEL as f32);
        FLUID_MIN_SURFACE_HEIGHT + frac * (FLUID_FULL_SURFACE_HEIGHT - FLUID_MIN_SURFACE_HEIGHT)
    }
}

/// Computes the hydrostatic equilibrium mass of the lower cell in a stacked vertical pair holding
/// `total` mass units.
///
/// - `total <= 64`: all mass settles into the lower cell (`total`).
/// - `64 < total <= 130`: lower cell compresses smoothly by up to `+FLUID_COMP_PER_BLOCK` (`+2`),
///   matching a tranquil `64` (top) / `66` (below) equilibrium pair.
/// - `total > 130`: lower cell holds `FLUID_COMP_PER_BLOCK` (`+2`) more than the cell above
///   (`(total + 2) / 2`), capped at `FLUID_MAX_MASS` (`80`), sustaining multi-block hydrostatic
///   head for communicating vessels (U-tubes) and deep ponds (`64, 66, 68, 70, ...`).
#[inline]
pub fn equilibrium_lower_mass(total: u16) -> u8 {
    if total <= FLUID_MAX_LEVEL as u16 {
        total as u8
    } else if total <= (2 * FLUID_MAX_LEVEL + FLUID_COMP_PER_BLOCK) as u16 {
        let above_est = total - FLUID_MAX_LEVEL as u16;
        let bonus = ((above_est * FLUID_COMP_PER_BLOCK as u16).div_ceil(FLUID_MAX_LEVEL as u16))
            .min(FLUID_COMP_PER_BLOCK as u16);
        (FLUID_MAX_LEVEL as u16 + bonus).min(FLUID_MAX_MASS as u16) as u8
    } else {
        ((total + FLUID_COMP_PER_BLOCK as u16).div_ceil(2)).min(FLUID_MAX_MASS as u16) as u8
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fluid_level_height_and_hydrostatic_equilibrium_are_monotonic_and_stable() {
        assert_eq!(fluid_level_height(0, false), 0.0);
        assert_eq!(fluid_level_height(0, true), 0.0);
        assert_eq!(fluid_level_height(1, true), 1.0);
        assert_eq!(fluid_level_height(64, true), 1.0);
        assert!((fluid_level_height(64, false) - FLUID_FULL_SURFACE_HEIGHT).abs() < 1e-6);
        assert!(fluid_level_height(1, false) > FLUID_MIN_SURFACE_HEIGHT);
        assert!(fluid_level_height(32, false) > 0.45 && fluid_level_height(32, false) < 0.50);

        // Monotonicity across full pair mass range [0..=160]
        let mut prev = 0u8;
        for total in 0..=(2 * FLUID_MAX_MASS as u16) {
            let eq = equilibrium_lower_mass(total);
            assert!(eq >= prev, "Non-monotonic equilibrium at total={total}: {eq} < {prev}");
            assert!(eq as u16 <= total, "Equilibrium exceeded total at {total}: {eq}");
            assert!(eq <= FLUID_MAX_MASS);
            prev = eq;
        }

        // Exact fixed points for multi-block pond / U-tube columns: 64 -> 66 -> 68 -> 70 -> ... -> 80
        assert_eq!(equilibrium_lower_mass(64 + 66), 66);
        assert_eq!(equilibrium_lower_mass(66 + 68), 68);
        assert_eq!(equilibrium_lower_mass(68 + 70), 70);
        assert_eq!(equilibrium_lower_mass(78 + 80), 80);
    }
}
