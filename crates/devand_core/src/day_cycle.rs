use crate::config::Language;
use std::f64::consts::TAU;

/// Full day/night cycle duration in seconds at `day_cycle_speed = 1.0` (25 minutes).
pub const DAY_CYCLE_DURATION_SECS: f64 = 1500.0;

/// Exact phase durations (seconds at `1.0x`), summing to `1500.0 s`.
pub const DAWN_DURATION_SECS: f64 = 120.0;
pub const DAY_DURATION_SECS: f64 = 780.0;
pub const SUNSET_DURATION_SECS: f64 = 150.0;
pub const NIGHT_DURATION_SECS: f64 = 450.0;

/// Normalized `[0.0, 1.0)` phase boundaries.
pub const DAWN_START_PHASE: f64 = 0.0;
pub const DAY_START_PHASE: f64 = DAWN_DURATION_SECS / DAY_CYCLE_DURATION_SECS; // 0.08
pub const DAY_PEAK_PHASE: f64 =
    DAY_START_PHASE + 0.5 * (DAY_DURATION_SECS / DAY_CYCLE_DURATION_SECS); // 0.34 (noon)
pub const SUNSET_START_PHASE: f64 =
    DAY_START_PHASE + DAY_DURATION_SECS / DAY_CYCLE_DURATION_SECS; // 0.60
pub const NIGHT_START_PHASE: f64 =
    SUNSET_START_PHASE + SUNSET_DURATION_SECS / DAY_CYCLE_DURATION_SECS; // 0.70
pub const NIGHT_NADIR_PHASE: f64 =
    NIGHT_START_PHASE + 0.5 * (NIGHT_DURATION_SECS / DAY_CYCLE_DURATION_SECS); // 0.85 (midnight)

/// Physical solar elevation bounds along the cycle (`-42°` midnight .. `+72°` noon).
pub const CYCLE_MIN_ELEVATION_DEG: f32 = -42.0;
pub const CYCLE_MAX_ELEVATION_DEG: f32 = 72.0;

/// Supported speed multiplier bounds exposed across Options UI, chat commands, and client tick.
pub const DAY_CYCLE_SPEED_MIN: f32 = 0.2;
pub const DAY_CYCLE_SPEED_MAX: f32 = 20.0;

/// Default initial normalized world phase for new or legacy worlds:
/// Morning / golden hour at `07:30`, `~18.5°` elevation, `232.0°` grove-backlit azimuth.
pub const DEFAULT_WORLD_PHASE: f64 = 0.0904;

// Smooth monotonic 360° azimuth curve parameters:
// `unwrapped_azim(p) = AZIM_OFFSET + 360 * p - AZIM_WARP * sin(2π * (p - AZIM_CENTER))`
// Derivative is `360 - 2π * 44 * cos(...) >= 83.5 deg/phase > 0` everywhere (C∞ monotonic),
// sweeps exactly +360° per cycle, aligns dawn/morning with the NW Hero Oak & Birch grove (232° at 07:30)
// and dusk/sunset with the NE Birch grove & Sanctuary (~328°..12°), keeping the moon over the grove at night.
const AZIM_WARP_DEG: f64 = 44.0;
const AZIM_CENTER_PHASE: f64 = 0.35;
const AZIM_OFFSET_DEG: f64 = 155.536_290_077_624_7;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DayPhase {
    Dawn,
    Day,
    Sunset,
    Night,
}

impl DayPhase {
    pub fn label_es(self) -> &'static str {
        match self {
            Self::Dawn => "Amanecer",
            Self::Day => "Día pleno",
            Self::Sunset => "Atardecer",
            Self::Night => "Noche",
        }
    }

    pub fn label_en(self) -> &'static str {
        match self {
            Self::Dawn => "Dawn",
            Self::Day => "Day",
            Self::Sunset => "Sunset",
            Self::Night => "Night",
        }
    }

    pub fn label(self, lang: Language) -> &'static str {
        match lang {
            Language::Es => self.label_es(),
            Language::En => self.label_en(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct DayCycleState {
    pub normalized_phase: f64,
    pub sun_elevation_deg: f32,
    pub sun_azimuth_deg: f32,
    pub phase: DayPhase,
    pub clock_minutes: u16,
    pub clock_hh_mm: String,
}

/// Wraps any finite phase into `[0.0, 1.0)`. Non-finite values fall back to `DEFAULT_WORLD_PHASE`.
#[inline]
pub fn normalize_phase(phase: f64) -> f64 {
    if !phase.is_finite() {
        return DEFAULT_WORLD_PHASE;
    }
    let wrapped = phase.rem_euclid(1.0);
    if wrapped >= 1.0 || wrapped < 0.0 {
        0.0
    } else {
        wrapped
    }
}

/// Clamps `day_cycle_speed` safely into `[DAY_CYCLE_SPEED_MIN, DAY_CYCLE_SPEED_MAX]`.
#[inline]
pub fn clamp_cycle_speed(speed: f32) -> f32 {
    if !speed.is_finite() {
        1.0
    } else {
        speed.clamp(DAY_CYCLE_SPEED_MIN, DAY_CYCLE_SPEED_MAX)
    }
}

/// Advances normalized world phase by `dt_secs` at `speed` (`1.0` full cycle = `1500.0 s` at `1.0x`).
#[inline]
pub fn advance_phase(phase: f64, dt_secs: f64, speed: f32) -> f64 {
    let p = normalize_phase(phase);
    if !dt_secs.is_finite() || dt_secs <= 0.0 {
        return p;
    }
    let spd = clamp_cycle_speed(speed) as f64;
    normalize_phase(p + (dt_secs * spd) / DAY_CYCLE_DURATION_SECS)
}

/// Returns the active `DayPhase` for a normalized phase `0.0..1.0`.
#[inline]
pub fn phase_kind(phase: f64) -> DayPhase {
    let p = normalize_phase(phase);
    if p < DAY_START_PHASE {
        DayPhase::Dawn
    } else if p < SUNSET_START_PHASE {
        DayPhase::Day
    } else if p < NIGHT_START_PHASE {
        DayPhase::Sunset
    } else {
        DayPhase::Night
    }
}

#[inline]
fn pchip_tangent(h_left: f64, delta_left: f64, h_right: f64, delta_right: f64) -> f64 {
    if delta_left * delta_right <= 0.0 {
        0.0
    } else {
        let w1 = 2.0 * h_right + h_left;
        let w2 = h_right + 2.0 * h_left;
        (w1 + w2) / (w1 / delta_left + w2 / delta_right)
    }
}

#[inline]
fn eval_cubic_hermite(p: f64, p0: f64, p1: f64, y0: f64, y1: f64, m0: f64, m1: f64) -> f64 {
    let h = p1 - p0;
    let t = ((p - p0) / h).clamp(0.0, 1.0);
    let t2 = t * t;
    let t3 = t2 * t;
    let h00 = 2.0 * t3 - 3.0 * t2 + 1.0;
    let h10 = t3 - 2.0 * t2 + t;
    let h01 = -2.0 * t3 + 3.0 * t2;
    let h11 = t3 - t2;
    h00 * y0 + h10 * (h * m0) + h01 * y1 + h11 * (h * m1)
}

/// Evaluates the C1-smooth piecewise cubic Hermite solar elevation curve (degrees) for `phase` in `0.0..1.0`.
pub fn eval_sun_elevation(phase: f64) -> f32 {
    let p = normalize_phase(phase);

    const KNOTS_P: [f64; 7] = [
        DAWN_START_PHASE,   // 0.00
        DAY_START_PHASE,    // 0.08
        DAY_PEAK_PHASE,     // 0.34
        SUNSET_START_PHASE, // 0.60
        NIGHT_START_PHASE,  // 0.70
        NIGHT_NADIR_PHASE,  // 0.85
        1.0,                // 1.00 (periodic wrap to 0.00)
    ];
    const KNOTS_Y: [f64; 7] = [-4.0, 16.0, 72.0, 16.0, -4.0, -42.0, -4.0];

    let h0 = KNOTS_P[1] - KNOTS_P[0];
    let h1 = KNOTS_P[2] - KNOTS_P[1];
    let h2 = KNOTS_P[3] - KNOTS_P[2];
    let h3 = KNOTS_P[4] - KNOTS_P[3];
    let h4 = KNOTS_P[5] - KNOTS_P[4];
    let h5 = KNOTS_P[6] - KNOTS_P[5];

    let d0 = (KNOTS_Y[1] - KNOTS_Y[0]) / h0;
    let d1 = (KNOTS_Y[2] - KNOTS_Y[1]) / h1;
    let d2 = (KNOTS_Y[3] - KNOTS_Y[2]) / h2;
    let d3 = (KNOTS_Y[4] - KNOTS_Y[3]) / h3;
    let d4 = (KNOTS_Y[5] - KNOTS_Y[4]) / h4;
    let d5 = (KNOTS_Y[6] - KNOTS_Y[5]) / h5;

    let m_wrap = pchip_tangent(h5, d5, h0, d0);
    let slopes = [
        m_wrap,
        pchip_tangent(h0, d0, h1, d1),
        pchip_tangent(h1, d1, h2, d2),
        pchip_tangent(h2, d2, h3, d3),
        pchip_tangent(h3, d3, h4, d4),
        pchip_tangent(h4, d4, h5, d5),
        m_wrap,
    ];

    let seg = if p < KNOTS_P[1] {
        0
    } else if p < KNOTS_P[2] {
        1
    } else if p < KNOTS_P[3] {
        2
    } else if p < KNOTS_P[4] {
        3
    } else if p < KNOTS_P[5] {
        4
    } else {
        5
    };

    eval_cubic_hermite(
        p,
        KNOTS_P[seg],
        KNOTS_P[seg + 1],
        KNOTS_Y[seg],
        KNOTS_Y[seg + 1],
        slopes[seg],
        slopes[seg + 1],
    ) as f32
}

/// Evaluates continuous unwrapped solar azimuth (monotonic +360° per full cycle, C∞ smooth).
#[inline]
pub fn eval_sun_azimuth_unwrapped(phase: f64) -> f64 {
    AZIM_OFFSET_DEG + 360.0 * phase - AZIM_WARP_DEG * (TAU * (phase - AZIM_CENTER_PHASE)).sin()
}

/// Evaluates solar azimuth in `[0.0, 360.0)` degrees for normalized `phase`.
#[inline]
pub fn eval_sun_azimuth(phase: f64) -> f32 {
    let p = normalize_phase(phase);
    let az = eval_sun_azimuth_unwrapped(p).rem_euclid(360.0);
    if az >= 360.0 {
        0.0
    } else {
        az as f32
    }
}

/// Evaluates clock time `(total_minutes_in_day 0..1440, "HH:MM")` from normalized `phase`.
/// Anchors: Dawn start `05:30`, Day start `07:19`, Noon `12:00`, Sunset start `16:41`, Night start `18:30`, Midnight `00:00`.
pub fn eval_clock_hh_mm(phase: f64) -> (u16, String) {
    let p = normalize_phase(phase);
    // Piece intervals in (p_start, p_end, mins_start, mins_end) where midnight is 1440 -> 0 wrap.
    let mins_f = if p < DAY_START_PHASE {
        let u = (p - DAWN_START_PHASE) / (DAY_START_PHASE - DAWN_START_PHASE);
        330.0 + u * (439.0 - 330.0)
    } else if p < DAY_PEAK_PHASE {
        let u = (p - DAY_START_PHASE) / (DAY_PEAK_PHASE - DAY_START_PHASE);
        439.0 + u * (720.0 - 439.0)
    } else if p < SUNSET_START_PHASE {
        let u = (p - DAY_PEAK_PHASE) / (SUNSET_START_PHASE - DAY_PEAK_PHASE);
        720.0 + u * (1001.0 - 720.0)
    } else if p < NIGHT_START_PHASE {
        let u = (p - SUNSET_START_PHASE) / (NIGHT_START_PHASE - SUNSET_START_PHASE);
        1001.0 + u * (1110.0 - 1001.0)
    } else if p < NIGHT_NADIR_PHASE {
        let u = (p - NIGHT_START_PHASE) / (NIGHT_NADIR_PHASE - NIGHT_START_PHASE);
        1110.0 + u * (1440.0 - 1110.0)
    } else {
        let u = (p - NIGHT_NADIR_PHASE) / (1.0 - NIGHT_NADIR_PHASE);
        u * 330.0
    };

    let mins = (mins_f.floor() as i32).rem_euclid(1440) as u16;
    let hh = mins / 60;
    let mm = mins % 60;
    (mins, format!("{hh:02}:{mm:02}"))
}

/// Pure evaluation function returning `(sun_elevation_deg, sun_azimuth_deg, phase, HH:MM)`
/// wrapped in `DayCycleState` for any normalized world clock `phase`.
pub fn eval_day_cycle(phase: f64) -> DayCycleState {
    let p = normalize_phase(phase);
    let sun_elevation_deg = eval_sun_elevation(p);
    let sun_azimuth_deg = eval_sun_azimuth(p);
    let phase_enum = phase_kind(p);
    let (clock_minutes, clock_hh_mm) = eval_clock_hh_mm(p);
    DayCycleState {
        normalized_phase: p,
        sun_elevation_deg,
        sun_azimuth_deg,
        phase: phase_enum,
        clock_minutes,
        clock_hh_mm,
    }
}

/// Convenience wrapper returning `(sun_elevation_deg, sun_azimuth_deg, phase, "HH:MM")`.
#[inline]
pub fn eval_day_cycle_tuple(phase: f64) -> (f32, f32, DayPhase, String) {
    let s = eval_day_cycle(phase);
    (s.sun_elevation_deg, s.sun_azimuth_deg, s.phase, s.clock_hh_mm)
}

/// Shortest signed angular difference `(target - current)` in `(-180.0, 180.0]`.
#[inline]
pub fn shortest_angle_delta_deg(target_deg: f32, current_deg: f32) -> f32 {
    let mut d = (target_deg - current_deg).rem_euclid(360.0);
    if d > 180.0 {
        d -= 360.0;
    }
    d
}

/// Shortest distance on the periodic `[0.0, 1.0)` phase circle.
#[inline]
fn circular_phase_distance(a: f64, b: f64) -> f64 {
    let d = (a - b).abs();
    d.min(1.0 - d)
}

/// Inverts a solar elevation (and optional azimuth) back to the matching normalized cycle `phase`
/// so resuming `/daycycle on` continues smoothly without jumping.
pub fn phase_from_sun(
    elevation_deg: f32,
    azimuth_deg: Option<f32>,
    current_phase: f64,
) -> f64 {
    let target = (elevation_deg as f64).clamp(
        CYCLE_MIN_ELEVATION_DEG as f64,
        CYCLE_MAX_ELEVATION_DEG as f64,
    );
    if target >= CYCLE_MAX_ELEVATION_DEG as f64 - 1e-4 {
        return DAY_PEAK_PHASE;
    }
    if target <= CYCLE_MIN_ELEVATION_DEG as f64 + 1e-4 {
        return NIGHT_NADIR_PHASE;
    }

    // Rising branch: continuous monotonic interval `[0.85, 1.34]` (evaluated modulo 1.0)
    let mut lo_r = NIGHT_NADIR_PHASE;
    let mut hi_r = 1.0 + DAY_PEAK_PHASE;
    for _ in 0..48 {
        let mid = 0.5 * (lo_r + hi_r);
        if (eval_sun_elevation(mid) as f64) < target {
            lo_r = mid;
        } else {
            hi_r = mid;
        }
    }
    let rise_phase = normalize_phase(0.5 * (lo_r + hi_r));

    // Setting branch: continuous monotonic interval `[0.34, 0.85]`
    let mut lo_s = DAY_PEAK_PHASE;
    let mut hi_s = NIGHT_NADIR_PHASE;
    for _ in 0..48 {
        let mid = 0.5 * (lo_s + hi_s);
        if (eval_sun_elevation(mid) as f64) > target {
            lo_s = mid;
        } else {
            hi_s = mid;
        }
    }
    let set_phase = normalize_phase(0.5 * (lo_s + hi_s));

    if let Some(az) = azimuth_deg.filter(|a| a.is_finite()) {
        let rise_diff = shortest_angle_delta_deg(az, eval_sun_azimuth(rise_phase)).abs();
        let set_diff = shortest_angle_delta_deg(az, eval_sun_azimuth(set_phase)).abs();
        if (rise_diff - set_diff).abs() > 1e-2 {
            if rise_diff <= set_diff {
                return rise_phase;
            } else {
                return set_phase;
            }
        }
    }

    let cur = normalize_phase(current_phase);
    if circular_phase_distance(rise_phase, cur) <= circular_phase_distance(set_phase, cur) {
        rise_phase
    } else {
        set_phase
    }
}

/// Maps `/time <preset>` strings cleanly to normalized cycle phases.
pub fn preset_to_phase(preset: &str) -> Option<f64> {
    match preset.trim().to_ascii_lowercase().as_str() {
        "dawn" => Some(0.042),                        // Amanecer (~06:27, +6.5°)
        "morning" | "golden" => Some(DEFAULT_WORLD_PHASE), // Día pleno early (~07:30, +18.5°)
        "day" => Some(0.174),                         // Día pleno mid-morning (~09:30, +42°)
        "noon" => Some(DAY_PEAK_PHASE),               // Mediodía (12:00, +72°)
        "sunset" => Some(0.655),                      // Atardecer (~17:41, +5.0°)
        "dusk" | "twilight" => Some(0.692),           // Fin de atardecer (~18:21, -2.4°)
        "night" => Some(0.760),                       // Noche (~20:42, -19.5°)
        "midnight" => Some(NIGHT_NADIR_PHASE),        // Medianoche (00:00, -42°)
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_phase_durations_at_1x_match_120_780_150_450_seconds() {
        let steps = 15_000usize;
        let dt = DAY_CYCLE_DURATION_SECS / (steps as f64); // 0.1 s resolution
        let mut counts = [0usize; 4];

        let mut p = 0.0;
        for _ in 0..steps {
            match phase_kind(p) {
                DayPhase::Dawn => counts[0] += 1,
                DayPhase::Day => counts[1] += 1,
                DayPhase::Sunset => counts[2] += 1,
                DayPhase::Night => counts[3] += 1,
            }
            p = advance_phase(p, dt, 1.0);
        }

        let dawn_s = counts[0] as f64 * dt;
        let day_s = counts[1] as f64 * dt;
        let sunset_s = counts[2] as f64 * dt;
        let night_s = counts[3] as f64 * dt;

        assert!((dawn_s - 120.0).abs() <= 0.2, "dawn={dawn_s}");
        assert!((day_s - 780.0).abs() <= 0.2, "day={day_s}");
        assert!((sunset_s - 150.0).abs() <= 0.2, "sunset={sunset_s}");
        assert!((night_s - 450.0).abs() <= 0.2, "night={night_s}");
        assert!(((dawn_s + day_s + sunset_s + night_s) - 1500.0).abs() < 1e-6);

        // Exact analytical boundaries
        assert!((DAY_START_PHASE * DAY_CYCLE_DURATION_SECS - 120.0).abs() < 1e-9);
        assert!(
            ((SUNSET_START_PHASE - DAY_START_PHASE) * DAY_CYCLE_DURATION_SECS - 780.0).abs()
                < 1e-9
        );
        assert!(
            ((NIGHT_START_PHASE - SUNSET_START_PHASE) * DAY_CYCLE_DURATION_SECS - 150.0).abs()
                < 1e-9
        );
        assert!(((1.0 - NIGHT_START_PHASE) * DAY_CYCLE_DURATION_SECS - 450.0).abs() < 1e-9);
    }

    #[test]
    fn elevation_knots_smoothness_and_monotonic_bounds_hold() {
        // Exact boundary elevations
        assert!((eval_sun_elevation(0.0) - (-4.0)).abs() < 1e-4);
        assert!((eval_sun_elevation(DAY_START_PHASE) - 16.0).abs() < 1e-4);
        assert!((eval_sun_elevation(DAY_PEAK_PHASE) - 72.0).abs() < 1e-4);
        assert!((eval_sun_elevation(SUNSET_START_PHASE) - 16.0).abs() < 1e-4);
        assert!((eval_sun_elevation(NIGHT_START_PHASE) - (-4.0)).abs() < 1e-4);
        assert!((eval_sun_elevation(NIGHT_NADIR_PHASE) - (-42.0)).abs() < 1e-4);

        // Check C1 continuity (no sudden value or derivative jumps) across all boundaries & wrap-around
        let eps = 1e-4;
        for &boundary in &[
            0.0,
            DAY_START_PHASE,
            DAY_PEAK_PHASE,
            SUNSET_START_PHASE,
            NIGHT_START_PHASE,
            NIGHT_NADIR_PHASE,
        ] {
            let left = eval_sun_elevation(boundary - eps);
            let at = eval_sun_elevation(boundary);
            let right = eval_sun_elevation(boundary + eps);
            assert!(
                (at - left).abs() < 0.05 && (right - at).abs() < 0.05,
                "Elevation jump at boundary {boundary}: left={left}, at={at}, right={right}"
            );
            let slope_left = (at - left) / eps as f32;
            let slope_right = (right - at) / eps as f32;
            assert!(
                (slope_right - slope_left).abs() < 2.0,
                "Derivative kink at boundary {boundary}: left={slope_left}, right={slope_right}"
            );
        }

        // Strict elevation bounds [-42, +72] and monotonicity within each half-arc
        let n = 3000;
        let mut prev_e = eval_sun_elevation(0.0);
        for i in 1..=n {
            let p = i as f64 / n as f64;
            let e = eval_sun_elevation(p);
            assert!(
                (-42.0 - 1e-4..=72.0 + 1e-4).contains(&e),
                "Elevation {e} out of [-42, 72] at phase {p}"
            );
            let p_mid = (i as f64 - 0.5) / n as f64;
            if p_mid < DAY_PEAK_PHASE || p_mid > NIGHT_NADIR_PHASE {
                assert!(e >= prev_e - 1e-5, "Expected rising at p={p}: {prev_e} -> {e}");
            } else {
                assert!(e <= prev_e + 1e-5, "Expected setting at p={p}: {prev_e} -> {e}");
            }
            prev_e = e;
        }

        // Verify clock milestones & tuple helper
        assert_eq!(eval_day_cycle_tuple(DAY_PEAK_PHASE).3, "12:00");
        assert_eq!(eval_day_cycle_tuple(NIGHT_NADIR_PHASE).3, "00:00");
        assert_eq!(eval_day_cycle_tuple(0.0).3, "05:30");
    }

    #[test]
    fn azimuth_sweeps_360_continuously_without_wrap_jump_and_aligns_with_grove() {
        let total_sweep = eval_sun_azimuth_unwrapped(1.0) - eval_sun_azimuth_unwrapped(0.0);
        assert!(
            (total_sweep - 360.0).abs() < 1e-9,
            "Full cycle must sweep exact 360°, got {total_sweep}"
        );

        // Strictly monotonically increasing and smooth across 0.0 <-> 1.0 wrap-around
        let n = 1500;
        let mut prev_unwrapped = eval_sun_azimuth_unwrapped(0.0);
        let mut prev_step: Option<f64> = None;
        for i in 1..=n {
            let p = i as f64 / n as f64;
            let cur_unwrapped = eval_sun_azimuth_unwrapped(p);
            let step = cur_unwrapped - prev_unwrapped;
            assert!(step > 0.0, "Azimuth reversed at p={p}: step={step}");
            if let Some(ps) = prev_step {
                assert!(
                    (step - ps).abs() < 0.02,
                    "Abrupt azimuth speed jump at p={p}: {ps} -> {step}"
                );
            }
            prev_step = Some(step);
            prev_unwrapped = cur_unwrapped;
        }

        // Wrap-around 0.9999 <-> 0.0001 continuity on mod-360 output
        let a_before = eval_sun_azimuth(0.9999);
        let a_zero = eval_sun_azimuth(0.0);
        let a_after = eval_sun_azimuth(0.0001);
        assert!(shortest_angle_delta_deg(a_zero, a_before).abs() < 0.2);
        assert!(shortest_angle_delta_deg(a_after, a_zero).abs() < 0.2);

        // Morning default (~07:30, ~18.5°) aligns with Hero Oak & Birch grove (~232°)
        let start = eval_day_cycle(DEFAULT_WORLD_PHASE);
        assert_eq!(start.clock_hh_mm, "07:30");
        assert_eq!(start.phase, DayPhase::Day);
        assert!((start.sun_elevation_deg - 18.5).abs() < 0.15);
        assert!((start.sun_azimuth_deg - 232.0).abs() < 0.15);

        // Dawn & Sunset both frame the northern/eastern/western grove (-Z arc: 190°..360°..15°)
        let dawn = eval_day_cycle(0.042);
        assert!((195.0..=235.0).contains(&dawn.sun_azimuth_deg));
        let sunset = eval_day_cycle(0.655);
        assert!(sunset.sun_azimuth_deg >= 325.0 || sunset.sun_azimuth_deg <= 15.0);
    }

    #[test]
    fn wrap_around_phase_and_time_inversion_stay_continuous() {
        let s0 = eval_day_cycle(0.0);
        let s1 = eval_day_cycle(1.0);
        assert_eq!(s0.phase, s1.phase);
        assert_eq!(s0.clock_hh_mm, s1.clock_hh_mm);
        assert!((s0.sun_elevation_deg - s1.sun_elevation_deg).abs() < 1e-4);
        assert!(shortest_angle_delta_deg(s0.sun_azimuth_deg, s1.sun_azimuth_deg).abs() < 1e-4);

        // Advancing 1500s at 1.0x or 75s at 20.0x returns cleanly to the exact starting phase
        let after_1x = advance_phase(DEFAULT_WORLD_PHASE, 1500.0, 1.0);
        assert!((after_1x - DEFAULT_WORLD_PHASE).abs() < 1e-9);
        let after_20x = advance_phase(DEFAULT_WORLD_PHASE, 75.0, 20.0);
        assert!((after_20x - DEFAULT_WORLD_PHASE).abs() < 1e-9);

        // `/sun` phase inversion recovers exact elevation and preserves rising/setting branch
        let rise_p = phase_from_sun(24.0, None, 0.10);
        assert!((eval_sun_elevation(rise_p) - 24.0).abs() < 1e-3);
        assert!(rise_p < DAY_PEAK_PHASE);

        let set_p = phase_from_sun(24.0, None, 0.55);
        assert!((eval_sun_elevation(set_p) - 24.0).abs() < 1e-3);
        assert!(set_p > DAY_PEAK_PHASE && set_p < SUNSET_START_PHASE);

        // Explicit azimuth selects sunset vs dawn at +6.0°
        let p_sunset = phase_from_sun(6.0, Some(345.0), 0.0);
        assert_eq!(phase_kind(p_sunset), DayPhase::Sunset);
        let p_dawn = phase_from_sun(6.0, Some(211.0), 0.65);
        assert_eq!(phase_kind(p_dawn), DayPhase::Dawn);
    }
}
