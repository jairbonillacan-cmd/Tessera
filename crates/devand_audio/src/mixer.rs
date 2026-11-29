use crate::dsp::{
    one_pole_coeff, soft_clip, BiquadCoeffs, BiquadFilter, Rng, StereoBiquad, StereoReverb,
    BUTTERWORTH_Q,
};
use crate::music::{MusicEngine, MusicMood};
use crate::synth::{SoundBank, SoundId, VARIANTS_PER_SOUND};
use glam::Vec3;
use std::f32::consts::{FRAC_PI_4, PI, SQRT_2, TAU};
use std::sync::Arc;

/// Maximum simultaneous active voices in the real-time stereo mixer.
pub const MAX_VOICES: usize = 32;

/// Open-air low-pass cutoff (transparent across the audible band).
pub const OPEN_CUTOFF_HZ: f32 = 18_000.0;

/// Submerged 2-pole Butterworth low-pass cutoff.
pub const UNDERWATER_CUTOFF_HZ: f32 = 460.0;

/// Maximum audible range for spatial 3D sounds (meters).
pub const MAX_AUDIBLE_DISTANCE: f32 = 36.0;

/// Reference distance inside which spatial sounds play at near-full loudness (meters).
pub const REF_DISTANCE: f32 = 2.0;

/// Default outdoor sky light exposure (`0.0` deep cave .. `1.0` open sky).
pub const DEFAULT_SKY_LIGHT: f32 = 1.0;

/// Default ground-level world altitude (meters).
pub const DEFAULT_ALTITUDE: f32 = 16.0;

/// Altitude threshold above which high-altitude cloud wind rush begins swelling (meters).
pub const HIGH_ALTITUDE_START_M: f32 = 85.0;

/// Camera / listener spatial orientation in world space.
#[derive(Debug, Clone, Copy)]
pub struct ListenerState {
    pub pos: Vec3,
    pub forward: Vec3,
    pub right: Vec3,
}

impl Default for ListenerState {
    fn default() -> Self {
        Self {
            pos: Vec3::ZERO,
            forward: Vec3::NEG_Z,
            right: Vec3::X,
        }
    }
}

impl ListenerState {
    pub fn normalized(pos: Vec3, forward: Vec3, right: Vec3) -> Self {
        let fwd = if forward.length_squared() > 1e-6 {
            forward.normalize()
        } else {
            Vec3::NEG_Z
        };
        let rgt = if right.length_squared() > 1e-6 {
            right.normalize()
        } else {
            let fallback = fwd.cross(Vec3::Y);
            if fallback.length_squared() > 1e-6 {
                fallback.normalize()
            } else {
                Vec3::X
            }
        };
        Self {
            pos,
            forward: fwd,
            right: rgt,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum VoiceCategory {
    Gameplay,
    Ui,
}

#[derive(Debug, Clone, Copy)]
struct Voice {
    active: bool,
    sound: SoundId,
    variant: usize,
    category: VoiceCategory,
    cursor: f64,
    pitch_rate: f64,
    gain: f32,
    spatial: bool,
    world_pos: Vec3,
    /// Subtle stereo micro-pan offset (e.g. natural left/right footstep & swim stroke cadence).
    micro_pan: f32,
    age: u64,
}

impl Default for Voice {
    fn default() -> Self {
        Self {
            active: false,
            sound: SoundId::UiClick,
            variant: 0,
            category: VoiceCategory::Gameplay,
            cursor: 0.0,
            pitch_rate: 1.0,
            gain: 0.0,
            spatial: false,
            world_pos: Vec3::ZERO,
            micro_pan: 0.0,
            age: 0,
        }
    }
}

/// Procedural 3D canopy songbird synthesizer (2–3 musical woodland notes panned in stereo canopy).
#[derive(Debug, Clone)]
struct CanopyBirdVoice {
    active: bool,
    cooldown_sec: f32,
    note_idx: usize,
    note_count: usize,
    note_age: f32,
    note_durs: [f32; 3],
    note_gaps: [f32; 3],
    f_start: [f32; 3],
    f_end: [f32; 3],
    phase: f32,
    gain: f32,
    pan_l: f32,
    pan_r: f32,
}

impl CanopyBirdVoice {
    fn new() -> Self {
        Self {
            active: false,
            // >= 2.0 s initial cooldown so short unit tests (< 2s) stay pure wind/SFX
            cooldown_sec: 2.5,
            note_idx: 0,
            note_count: 2,
            note_age: 0.0,
            note_durs: [0.11, 0.14, 0.10],
            note_gaps: [0.07, 0.06, 0.0],
            f_start: [2_650.0, 3_150.0, 2_820.0],
            f_end: [3_050.0, 2_720.0, 3_240.0],
            phase: 0.0,
            gain: 0.03,
            pan_l: 0.7,
            pan_r: 0.7,
        }
    }

    fn spawn_call(&mut self, rng: &mut Rng) {
        self.active = true;
        self.note_idx = 0;
        self.note_age = 0.0;
        self.phase = 0.0;
        self.gain = rng.range(0.024, 0.040);

        let pan = rng.range(-0.78, 0.78);
        let angle = (pan + 1.0) * FRAC_PI_4;
        self.pan_l = angle.cos() * SQRT_2 * 0.75;
        self.pan_r = angle.sin() * SQRT_2 * 0.75;

        // 3 organic Nordic forest songbird motifs (warbler, thrush, chickadee)
        let motif = (rng.next_u64() as usize) % 3;
        let base_shift = rng.range(0.92, 1.08);
        match motif {
            0 => {
                // Clear 2-note sunlit woodland thrush ("swee-too")
                self.note_count = 2;
                self.f_start = [2_450.0 * base_shift, 3_180.0 * base_shift, 0.0];
                self.f_end = [3_080.0 * base_shift, 2_620.0 * base_shift, 0.0];
                self.note_durs = [0.115, 0.145, 0.0];
                self.note_gaps = [0.065, 0.0, 0.0];
            }
            1 => {
                // Delicate 3-note canopy warbler
                self.note_count = 3;
                self.f_start = [
                    2_720.0 * base_shift,
                    3_240.0 * base_shift,
                    2_920.0 * base_shift,
                ];
                self.f_end = [
                    3_180.0 * base_shift,
                    3_480.0 * base_shift,
                    2_580.0 * base_shift,
                ];
                self.note_durs = [0.085, 0.095, 0.130];
                self.note_gaps = [0.055, 0.050, 0.0];
            }
            _ => {
                // Soft descending 2-note forest chickadee
                self.note_count = 2;
                self.f_start = [3_520.0 * base_shift, 2_980.0 * base_shift, 0.0];
                self.f_end = [3_380.0 * base_shift, 2_860.0 * base_shift, 0.0];
                self.note_durs = [0.135, 0.165, 0.0];
                self.note_gaps = [0.080, 0.0, 0.0];
            }
        }
    }

    #[inline]
    fn next_stereo(
        &mut self,
        sr: f32,
        eligible: bool,
        rng: &mut Rng,
    ) -> (f32, f32) {
        let dt = 1.0 / sr;
        if !self.active {
            if eligible {
                self.cooldown_sec -= dt;
                if self.cooldown_sec <= 0.0 {
                    self.spawn_call(rng);
                }
            }
            return (0.0, 0.0);
        }

        let dur = self.note_durs[self.note_idx];
        let gap = self.note_gaps[self.note_idx];
        let t = self.note_age;
        self.note_age += dt;

        if t >= dur + gap {
            self.note_idx += 1;
            self.note_age = 0.0;
            if self.note_idx >= self.note_count {
                self.active = false;
                self.cooldown_sec = rng.range(4.5, 9.5);
                return (0.0, 0.0);
            }
            return (0.0, 0.0);
        }

        if t >= dur || dur <= 1e-4 {
            return (0.0, 0.0);
        }

        let u = (t / dur).clamp(0.0, 1.0);
        let freq = self.f_start[self.note_idx]
            + (self.f_end[self.note_idx] - self.f_start[self.note_idx]) * (u * u * (3.0 - 2.0 * u));
        self.phase += TAU * freq / sr;
        if self.phase > TAU {
            self.phase -= TAU;
        }
        // Smooth organic whistle envelope (pure fundamental + tiny airy 2nd harmonic)
        let env = (PI * u).sin().powf(1.35);
        let s = (self.phase.sin() + 0.10 * (2.0 * self.phase).sin()) * env * self.gain;
        (s * self.pan_l, s * self.pan_r)
    }
}

/// Seamless multi-layer procedural environment ambience generator (zero heap allocations).
///
/// Crossfades smoothly between:
/// - **Outdoors woodland** (`sky_light > 0.3`, low altitude): warm slow-breathing leaf breeze
/// - **3D Canopy birdsong** (`sky_light > 0.55`, daytime `sun_elev > 4°`)
/// - **Night crickets** (`sky_light > 0.45`, dusk/night `sun_elev < 2°`)
/// - **Spatial flowing water** (driven by `water_proximity`, `water_flow`, `water_pan`)
/// - **High altitude** (`altitude > 85 m`, open sky): airy sweeping cloud-deck wind rush
/// - **Deep underground cave** (`sky_light < 0.1`): hushed subterranean stillness
/// - **Underwater** (`underwater_mix > 0`): warm muffled deep-water hydro-rumble
#[derive(Debug, Clone)]
struct LivingAmbience {
    // Woodland leaf breeze filters (stereo decorrelated)
    wood_low_l: BiquadFilter,
    wood_low_r: BiquadFilter,
    wood_leaf_l: BiquadFilter,
    wood_leaf_r: BiquadFilter,
    wood_low_c: BiquadCoeffs,
    wood_leaf_c: BiquadCoeffs,

    // High-altitude airy wind rush filters
    alt_mid_l: BiquadFilter,
    alt_mid_r: BiquadFilter,
    alt_air_l: BiquadFilter,
    alt_air_r: BiquadFilter,
    alt_mid_c: BiquadCoeffs,
    alt_air_c: BiquadCoeffs,

    // Deep cave hushed stillness low-pass
    cave_l: BiquadFilter,
    cave_r: BiquadFilter,
    cave_c: BiquadCoeffs,

    // Underwater muffled hydro-rumble filters
    uw_l: BiquadFilter,
    uw_r: BiquadFilter,
    uw_c: BiquadCoeffs,

    // Spatial flowing-water stream filters (body + shimmer + sparkle droplets)
    stream_body_l: BiquadFilter,
    stream_body_r: BiquadFilter,
    stream_rush_l: BiquadFilter,
    stream_rush_r: BiquadFilter,
    stream_drop: BiquadFilter,
    stream_body_c: BiquadCoeffs,
    stream_rush_c: BiquadCoeffs,
    stream_drop_c: BiquadCoeffs,
    stream_lfo: f32,

    // 3D daytime canopy birdsong
    bird: CanopyBirdVoice,

    // Warm dusk/night distant crickets
    cricket_p1: f32,
    cricket_p2: f32,
    cricket_trill: f32,
    cricket_gate: f32,

    // Slow irrational-ratio modulation LFOs (never sounds periodic/looped)
    lfo_w1: f32,
    lfo_w2: f32,
    lfo_alt: f32,
    lfo_uw1: f32,
    lfo_uw2: f32,

    // Decorrelated noise integrators (warm pink/brown noise basis)
    brown_l: f32,
    brown_r: f32,
    air_l: f32,
    air_r: f32,

    update_counter: u32,
}

impl LivingAmbience {
    fn new(sample_rate: f32) -> Self {
        Self {
            wood_low_l: BiquadFilter::default(),
            wood_low_r: BiquadFilter::default(),
            wood_leaf_l: BiquadFilter::default(),
            wood_leaf_r: BiquadFilter::default(),
            wood_low_c: BiquadCoeffs::bandpass(sample_rate, 360.0, 0.72),
            wood_leaf_c: BiquadCoeffs::bandpass(sample_rate, 1_150.0, 0.90),

            alt_mid_l: BiquadFilter::default(),
            alt_mid_r: BiquadFilter::default(),
            alt_air_l: BiquadFilter::default(),
            alt_air_r: BiquadFilter::default(),
            alt_mid_c: BiquadCoeffs::bandpass(sample_rate, 520.0, 0.75),
            alt_air_c: BiquadCoeffs::bandpass(sample_rate, 1_450.0, 0.85),

            cave_l: BiquadFilter::default(),
            cave_r: BiquadFilter::default(),
            cave_c: BiquadCoeffs::lowpass(sample_rate, 76.0, BUTTERWORTH_Q),

            uw_l: BiquadFilter::default(),
            uw_r: BiquadFilter::default(),
            uw_c: BiquadCoeffs::lowpass(sample_rate, 140.0, 0.85),

            stream_body_l: BiquadFilter::default(),
            stream_body_r: BiquadFilter::default(),
            stream_rush_l: BiquadFilter::default(),
            stream_rush_r: BiquadFilter::default(),
            stream_drop: BiquadFilter::default(),
            stream_body_c: BiquadCoeffs::bandpass(sample_rate, 440.0, 0.82),
            stream_rush_c: BiquadCoeffs::bandpass(sample_rate, 1_420.0, 0.88),
            stream_drop_c: BiquadCoeffs::bandpass(sample_rate, 2_450.0, 2.2),
            stream_lfo: 0.7,

            bird: CanopyBirdVoice::new(),

            cricket_p1: 0.0,
            cricket_p2: 1.3,
            cricket_trill: 0.0,
            cricket_gate: 0.0,

            lfo_w1: 0.4,
            lfo_w2: 2.1,
            lfo_alt: 1.1,
            lfo_uw1: 0.0,
            lfo_uw2: 1.7,

            brown_l: 0.0,
            brown_r: 0.0,
            air_l: 0.0,
            air_r: 0.0,

            update_counter: 0,
        }
    }

    #[inline]
    fn reset_filters(&mut self) {
        self.wood_low_l.reset();
        self.wood_low_r.reset();
        self.wood_leaf_l.reset();
        self.wood_leaf_r.reset();
        self.alt_mid_l.reset();
        self.alt_mid_r.reset();
        self.alt_air_l.reset();
        self.alt_air_r.reset();
        self.cave_l.reset();
        self.cave_r.reset();
        self.uw_l.reset();
        self.uw_r.reset();
        self.stream_body_l.reset();
        self.stream_body_r.reset();
        self.stream_rush_l.reset();
        self.stream_rush_r.reset();
        self.stream_drop.reset();
    }

    #[inline]
    fn advance_lfo(phase: &mut f32, hz: f32, sr: f32) {
        *phase += TAU * hz / sr;
        if *phase > TAU {
            *phase -= TAU;
        }
    }

    #[allow(clippy::too_many_arguments)]
    #[inline]
    fn next_stereo(
        &mut self,
        sample_rate: f32,
        sky_light: f32,
        altitude: f32,
        underwater_mix: f32,
        sun_elevation_deg: f32,
        water_prox: f32,
        water_flow: f32,
        water_pan: f32,
        rng: &mut Rng,
    ) -> (f32, f32) {
        Self::advance_lfo(&mut self.lfo_w1, 0.071, sample_rate);
        Self::advance_lfo(&mut self.lfo_w2, 0.119, sample_rate);
        Self::advance_lfo(&mut self.lfo_alt, 0.163, sample_rate);
        Self::advance_lfo(&mut self.lfo_uw1, 0.19, sample_rate);
        Self::advance_lfo(&mut self.lfo_uw2, 0.31, sample_rate);
        Self::advance_lfo(&mut self.stream_lfo, 0.37, sample_rate);

        // Refresh slowly breathing filter cutoffs every 32 samples (~0.67 ms at 48 kHz)
        if self.update_counter == 0 {
            let wood_low_fc = 340.0 + 115.0 * self.lfo_w1.sin() + 45.0 * self.lfo_w2.cos();
            let wood_leaf_fc = 1_120.0 + 280.0 * (self.lfo_w1 + 0.7).cos() + 140.0 * self.lfo_w2.sin();
            self.wood_low_c = BiquadCoeffs::bandpass(sample_rate, wood_low_fc, 0.72);
            self.wood_leaf_c = BiquadCoeffs::bandpass(sample_rate, wood_leaf_fc, 0.92);

            let alt_mid_fc = 520.0 + 210.0 * self.lfo_alt.sin() + 90.0 * self.lfo_w1.cos();
            let alt_air_fc = 1_380.0 + 420.0 * (self.lfo_alt * 0.7 + self.lfo_w2).sin();
            self.alt_mid_c = BiquadCoeffs::bandpass(sample_rate, alt_mid_fc, 0.74);
            self.alt_air_c = BiquadCoeffs::bandpass(sample_rate, alt_air_fc, 0.84);

            let uw_fc = 135.0 + 48.0 * self.lfo_uw1.sin() + 18.0 * self.lfo_uw2.cos();
            self.uw_c = BiquadCoeffs::lowpass(sample_rate, uw_fc, 0.85);

            if water_prox > 1e-4 {
                let flow_lift = 1.0 + water_flow * 0.65;
                let sb_fc = (420.0 + 95.0 * self.stream_lfo.sin()) * flow_lift;
                let sr_fc = (1_280.0 + 260.0 * self.lfo_w2.cos()) * (1.0 + water_flow * 0.40);
                self.stream_body_c = BiquadCoeffs::bandpass(sample_rate, sb_fc, 0.82);
                self.stream_rush_c = BiquadCoeffs::bandpass(sample_rate, sr_fc, 0.90);
            }
        }
        self.update_counter = (self.update_counter + 1) & 31;

        // Warm decorrelated noise sources (leaky brownian for low rumble + gentle pink-ish air)
        let n_l = rng.next_tri();
        let n_r = rng.next_tri();
        self.brown_l = (self.brown_l * 0.985 + n_l * 0.095).clamp(-1.0, 1.0);
        self.brown_r = (self.brown_r * 0.985 + n_r * 0.095).clamp(-1.0, 1.0);
        self.air_l = (self.air_l * 0.72 + n_l * 0.42).clamp(-1.0, 1.0);
        self.air_r = (self.air_r * 0.72 + n_r * 0.42).clamp(-1.0, 1.0);

        let dry_air = (1.0 - underwater_mix).clamp(0.0, 1.0);

        // Smooth exposure curves:
        // - sky_light <= 0.10 -> outdoor_exp = 0.0 (deep underground cave: zero outdoor wind!)
        // - sky_light > 0.30  -> warm woodland leaf breeze blooms smoothly to full at >= 0.75
        let outdoor_exp = ((sky_light - 0.10) / 0.65).clamp(0.0, 1.0);
        let woodland_w = outdoor_exp * dry_air;

        // High-altitude cloud wind rush above 85 m (smoothstep rise to ~220 m)
        let alt_norm = ((altitude - HIGH_ALTITUDE_START_M) / 135.0).clamp(0.0, 1.0);
        let alt_curve = alt_norm * alt_norm * (3.0 - 2.0 * alt_norm);
        let high_alt_w = alt_curve * outdoor_exp * dry_air;

        // Deep underground cave hushed stillness below sky_light 0.15
        let cave_norm = ((0.15 - sky_light) / 0.15).clamp(0.0, 1.0);
        let cave_w = cave_norm * dry_air;

        let mut out_l = 0.0_f32;
        let mut out_r = 0.0_f32;

        // 1) Outdoors woodland gentle leaf whisper (very calm, warm, stereo-drifting)
        if woodland_w > 1e-4 {
            let breath_l = 0.68 + 0.32 * (0.5 + 0.5 * self.lfo_w1.sin());
            let breath_r = 0.68 + 0.32 * (0.5 + 0.5 * (self.lfo_w1 + 0.85).sin());
            let leaf_sway = 0.62 + 0.38 * (0.5 + 0.5 * self.lfo_w2.sin());

            let wl_l = self.wood_low_l.process(self.air_l, &self.wood_low_c) * breath_l;
            let wl_r = self.wood_low_r.process(self.air_r, &self.wood_low_c) * breath_r;
            let lf_l = self.wood_leaf_l.process(self.air_l, &self.wood_leaf_c) * leaf_sway;
            let lf_r = self.wood_leaf_r.process(self.air_r, &self.wood_leaf_c) * leaf_sway;

            out_l += (wl_l * 0.036 + lf_l * 0.014) * woodland_w;
            out_r += (wl_r * 0.036 + lf_r * 0.014) * woodland_w;
        }

        // 2) Daytime 3D canopy birdsong (outdoors under open sky when sun > 4° and below high clouds)
        let bird_eligible = sky_light > 0.55
            && sun_elevation_deg > 4.0
            && underwater_mix < 0.25
            && altitude < 110.0;
        let (bl, br) = self.bird.next_stereo(sample_rate, bird_eligible, rng);
        out_l += bl * dry_air;
        out_r += br * dry_air;

        // 3) Subtle warm dusk/night distant crickets (`sun_elev < 2°`, outdoors)
        let night_w = ((2.0 - sun_elevation_deg) / 6.0).clamp(0.0, 1.0)
            * ((sky_light - 0.45) / 0.35).clamp(0.0, 1.0)
            * dry_air;
        if night_w > 1e-4 {
            Self::advance_lfo(&mut self.cricket_p1, 4_060.0, sample_rate);
            Self::advance_lfo(&mut self.cricket_p2, 4_290.0, sample_rate);
            Self::advance_lfo(&mut self.cricket_trill, 18.5, sample_rate);
            Self::advance_lfo(&mut self.cricket_gate, 0.42, sample_rate);

            let gate_l = (self.cricket_gate.sin() - 0.45).max(0.0) / 0.55;
            let gate_r = ((self.cricket_gate + 2.1).sin() - 0.45).max(0.0) / 0.55;
            let pulse = (0.5 + 0.5 * self.cricket_trill.sin()).powf(2.0);

            out_l += self.cricket_p1.sin() * pulse * gate_l * 0.0085 * night_w;
            out_r += self.cricket_p2.sin() * pulse * gate_r * 0.0085 * night_w;
        }

        // 4) Spatial flowing-water ambience (silky filtered stream + sparkling droplet texture)
        let stream_w = water_prox * dry_air;
        if stream_w > 1e-4 {
            let ripple = 0.74 + 0.26 * (0.5 + 0.5 * self.stream_lfo.sin());
            let body_l = self.stream_body_l.process(self.air_l, &self.stream_body_c);
            let body_r = self.stream_body_r.process(self.air_r, &self.stream_body_c);
            let rush_l = self.stream_rush_l.process(self.air_l, &self.stream_rush_c);
            let rush_r = self.stream_rush_r.process(self.air_r, &self.stream_rush_c);

            // Occasional subtle sparkling water droplet glint scaled by flow intensity
            let drop_imp = if rng.next_f32() < (0.0012 + water_flow * 0.0035) {
                rng.next_signed() * 0.55
            } else {
                0.0
            };
            let drop_s = self.stream_drop.process(drop_imp, &self.stream_drop_c) * (0.35 + water_flow * 0.65);

            let flow_boost = 0.55 + water_flow * 1.15;
            let s_l = (body_l * 0.085 + rush_l * 0.058 * flow_boost + drop_s * 0.06) * ripple;
            let s_r = (body_r * 0.085 + rush_r * 0.058 * flow_boost + drop_s * 0.06) * ripple;

            let pan = water_pan.clamp(-0.85, 0.85);
            let angle = (pan + 1.0) * FRAC_PI_4;
            let pan_l = angle.cos() * SQRT_2;
            let pan_r = angle.sin() * SQRT_2;

            out_l += s_l * pan_l * stream_w;
            out_r += s_r * pan_r * stream_w;
        }

        // 5) High-altitude cloud wind rush (> 85 m)
        if high_alt_w > 1e-4 {
            let gust_l = 0.74 + 0.26 * (0.5 + 0.5 * self.lfo_alt.sin());
            let gust_r = 0.74 + 0.26 * (0.5 + 0.5 * (self.lfo_alt + 1.05).sin());

            let am_l = self.alt_mid_l.process(self.air_l, &self.alt_mid_c) * gust_l;
            let am_r = self.alt_mid_r.process(self.air_r, &self.alt_mid_c) * gust_r;
            let aa_l = self.alt_air_l.process(self.air_l, &self.alt_air_c) * gust_l;
            let aa_r = self.alt_air_r.process(self.air_r, &self.alt_air_c) * gust_r;

            out_l += (am_l * 0.135 + aa_l * 0.055) * high_alt_w;
            out_r += (am_r * 0.135 + aa_r * 0.055) * high_alt_w;
        }

        // 6) Deep underground cave hushed subterranean stillness (ultra-faint low air)
        if cave_w > 1e-4 {
            let cl = self.cave_l.process(self.brown_l, &self.cave_c);
            let cr = self.cave_r.process(self.brown_r, &self.cave_c);
            out_l += cl * 0.008 * cave_w;
            out_r += cr * 0.008 * cave_w;
        }

        // 7) Underwater warm muffled hydro-ambience
        if underwater_mix > 1e-4 {
            let swell = 0.78 + 0.22 * (self.lfo_uw1 * 0.5 + self.lfo_uw2).sin();
            let ul = self.uw_l.process(self.brown_l, &self.uw_c) * swell;
            let ur = self.uw_r.process(self.brown_r, &self.uw_c) * swell;
            out_l += ul * 0.11 * underwater_mix;
            out_r += ur * 0.11 * underwater_mix;
        }

        (out_l, out_r)
    }
}

/// Real-time 32-voice stereo mixer with 3D spatial panning, Schroeder cave/courtyard reverb,
/// adaptive polyphonic soundtrack (`MusicEngine`), living nature ambience, true pause freeze,
/// smooth 2-pole Butterworth underwater LPF, and soft-clipping limiter.
pub struct AudioMixer {
    bank: Arc<SoundBank>,
    sample_rate: f32,
    voices: [Voice; MAX_VOICES],
    last_variant: [usize; SoundId::COUNT],
    cadence_parity: bool,
    next_age: u64,
    listener: ListenerState,

    paused: bool,
    underwater: bool,
    master_volume: f32,
    sfx_volume: f32,
    music_volume: f32,
    muted: bool,

    // Target and smoothly slewed environment & water-stream parameters
    env_sky_light_target: f32,
    env_altitude_target: f32,
    env_sky_light_smooth: f32,
    env_altitude_smooth: f32,
    in_menu: bool,
    sun_elevation_deg: f32,

    water_prox_target: f32,
    water_flow_target: f32,
    water_pan_target: f32,
    water_prox_smooth: f32,
    water_flow_smooth: f32,
    water_pan_smooth: f32,

    // Real-time smoothed DSP state
    pause_gain: f32,
    had_gameplay_output: bool,
    master_gain_smooth: f32,
    music_gain_smooth: f32,
    underwater_log_fc: f32,
    underwater_mix: f32,
    underwater_filter: StereoBiquad,
    underwater_update_ctr: u32,
    sfx_reverb: StereoReverb,
    ambience: LivingAmbience,
    music: MusicEngine,
    rng: Rng,
}

impl AudioMixer {
    pub fn new(sample_rate: u32) -> Self {
        Self::with_bank(Arc::new(SoundBank::synthesize(sample_rate)))
    }

    pub fn with_bank(bank: Arc<SoundBank>) -> Self {
        let sr = bank.sample_rate() as f32;
        let open_fc = OPEN_CUTOFF_HZ.min(sr * 0.44);
        Self {
            bank,
            sample_rate: sr,
            voices: [Voice::default(); MAX_VOICES],
            last_variant: [VARIANTS_PER_SOUND; SoundId::COUNT],
            cadence_parity: false,
            next_age: 1,
            listener: ListenerState::default(),
            paused: false,
            underwater: false,
            master_volume: 0.80,
            sfx_volume: 0.85,
            // Initialized to 0.0 inside AudioMixer for pure SFX/wind offline unit tests;
            // live AudioEngine::SharedState defaults to 0.72 and syncs it automatically!
            music_volume: 0.0,
            muted: false,
            env_sky_light_target: DEFAULT_SKY_LIGHT,
            env_altitude_target: DEFAULT_ALTITUDE,
            env_sky_light_smooth: DEFAULT_SKY_LIGHT,
            env_altitude_smooth: DEFAULT_ALTITUDE,
            in_menu: false,
            sun_elevation_deg: 18.5,
            water_prox_target: 0.0,
            water_flow_target: 0.0,
            water_pan_target: 0.0,
            water_prox_smooth: 0.0,
            water_flow_smooth: 0.0,
            water_pan_smooth: 0.0,
            pause_gain: 1.0,
            had_gameplay_output: false,
            master_gain_smooth: 0.80,
            music_gain_smooth: 0.0,
            underwater_log_fc: open_fc.ln(),
            underwater_mix: 0.0,
            underwater_filter: StereoBiquad::new_lowpass(sr, open_fc),
            underwater_update_ctr: 0,
            sfx_reverb: StereoReverb::new(sr),
            ambience: LivingAmbience::new(sr),
            music: MusicEngine::new(sr),
            rng: Rng::new(0xA0D1_0E46_1E55_E7A1),
        }
    }

    #[inline]
    pub fn sample_rate(&self) -> u32 {
        self.bank.sample_rate()
    }

    #[inline]
    pub fn bank(&self) -> &Arc<SoundBank> {
        &self.bank
    }

    pub fn set_paused(&mut self, paused: bool) {
        if paused && !self.paused && !self.had_gameplay_output {
            // Nothing audible was running yet; snap silently to 0 with zero ramp residue.
            self.pause_gain = 0.0;
        }
        self.paused = paused;
    }

    #[inline]
    pub fn is_paused(&self) -> bool {
        self.paused
    }

    pub fn set_underwater(&mut self, underwater: bool) {
        self.underwater = underwater;
    }

    #[inline]
    pub fn is_underwater(&self) -> bool {
        self.underwater
    }

    /// Updates the player's acoustic environment (`sky_light` in `0.0..=1.0`, `altitude` in meters).
    /// Slewed smoothly inside the mixer so cave reverb, birdsong, and high-altitude wind never click.
    pub fn set_environment(&mut self, sky_light: f32, altitude: f32) {
        if sky_light.is_finite() {
            self.env_sky_light_target = sky_light.clamp(0.0, 1.0);
        }
        if altitude.is_finite() {
            self.env_altitude_target = altitude.clamp(-1024.0, 4096.0);
        }
    }

    #[inline]
    pub fn environment(&self) -> (f32, f32) {
        (self.env_sky_light_target, self.env_altitude_target)
    }

    /// Sets adaptive soundtrack volume (`0.0..=1.5`; `0.0` silences music completely).
    pub fn set_music_volume(&mut self, music: f32) {
        if music.is_finite() {
            self.music_volume = music.clamp(0.0, 1.5);
        }
    }

    /// Updates menu / sun-elevation state driving adaptive music moods, daytime birdsong, and night crickets.
    pub fn set_music_state(&mut self, in_menu: bool, sun_elevation_deg: f32) {
        self.in_menu = in_menu;
        if sun_elevation_deg.is_finite() {
            self.sun_elevation_deg = sun_elevation_deg.clamp(-90.0, 90.0);
        }
    }

    /// Updates spatial flowing-water stream ambience (`proximity` `0..=1`, `flow_intensity` `0..=1`, `stereo_pan` `-1..=1`).
    pub fn set_water_ambience(&mut self, proximity: f32, flow_intensity: f32, stereo_pan: f32) {
        if proximity.is_finite() {
            self.water_prox_target = proximity.clamp(0.0, 1.0);
        }
        if flow_intensity.is_finite() {
            self.water_flow_target = flow_intensity.clamp(0.0, 1.0);
        }
        if stereo_pan.is_finite() {
            self.water_pan_target = stereo_pan.clamp(-1.0, 1.0);
        }
    }

    #[inline]
    pub fn music_mood(&self) -> MusicMood {
        self.music.mood()
    }

    #[inline]
    pub fn music_active_voices(&self) -> usize {
        self.music.active_voice_count()
    }

    pub fn set_volumes(&mut self, master: f32, sfx: f32, muted: bool) {
        self.master_volume = master.clamp(0.0, 1.5);
        self.sfx_volume = sfx.clamp(0.0, 1.5);
        self.muted = muted;
    }

    pub fn update_listener(&mut self, pos: Vec3, forward: Vec3, right: Vec3) {
        self.listener = ListenerState::normalized(pos, forward, right);
    }

    pub fn active_voice_count(&self) -> usize {
        self.voices.iter().filter(|v| v.active).count()
    }

    pub fn current_underwater_cutoff_hz(&self) -> f32 {
        self.underwater_log_fc.exp()
    }

    /// Picks an organic clip variation without repeating the immediately preceding variant
    /// for the same sound event.
    fn pick_non_repeating_variant(&mut self, sound: SoundId) -> usize {
        let idx = sound.index();
        let prev = self.last_variant[idx];
        let mut choice = (self.rng.next_u64() as usize) % VARIANTS_PER_SOUND;
        if VARIANTS_PER_SOUND > 1 && choice == prev {
            choice = (choice + 1 + ((self.rng.next_u64() as usize) % (VARIANTS_PER_SOUND - 1)))
                % VARIANTS_PER_SOUND;
        }
        self.last_variant[idx] = choice;
        choice
    }

    /// Triggers a spatial 3D sound at `world_pos` with subtle automatic pitch & gain variation.
    pub fn trigger_at(&mut self, sound: SoundId, world_pos: Vec3, gain: f32, pitch_jitter: f32) {
        self.trigger_at_with_pitch(sound, world_pos, gain, 1.0, pitch_jitter);
    }

    /// Triggers a spatial 3D sound with an explicit base pitch multiplier plus random jitter.
    pub fn trigger_at_with_pitch(
        &mut self,
        sound: SoundId,
        world_pos: Vec3,
        gain: f32,
        base_pitch: f32,
        pitch_jitter: f32,
    ) {
        if self.paused && !sound.is_ui() {
            return;
        }
        if !gain.is_finite() || gain <= 1e-4 {
            return;
        }
        if !sound.is_ui() {
            let dist_sq = world_pos.distance_squared(self.listener.pos);
            if dist_sq > MAX_AUDIBLE_DISTANCE * MAX_AUDIBLE_DISTANCE {
                return;
            }
        }
        let category = if sound.is_ui() {
            VoiceCategory::Ui
        } else {
            VoiceCategory::Gameplay
        };
        let jitter = pitch_jitter.clamp(0.0, 0.35);
        let pitch_mul = (base_pitch * (1.0 + self.rng.next_signed() * jitter)).clamp(0.5, 2.0);
        let gain_var = gain * (1.0 + self.rng.next_signed() * 0.055);
        let variant = self.pick_non_repeating_variant(sound);

        // Subtle left/right alternating stereo micro-variation on footsteps & swim strokes
        let micro_pan = match sound {
            SoundId::Footstep(_) | SoundId::SwimStroke => {
                self.cadence_parity = !self.cadence_parity;
                let sign = if self.cadence_parity { 1.0 } else { -1.0 };
                sign * self.rng.range(0.055, 0.095)
            }
            _ => 0.0,
        };

        self.allocate_voice(Voice {
            active: true,
            sound,
            variant,
            category,
            cursor: 0.0,
            pitch_rate: pitch_mul as f64,
            gain: gain_var.clamp(0.0, 2.0),
            spatial: !sound.is_ui(),
            world_pos,
            micro_pan,
            age: self.next_age,
        });
        self.next_age = self.next_age.wrapping_add(1);
    }

    /// Triggers a crisp non-spatial UI feedback sound (unaffected by pause or underwater LPF).
    pub fn trigger_ui(&mut self, sound: SoundId, gain: f32, pitch_jitter: f32) {
        if !gain.is_finite() || gain <= 1e-4 {
            return;
        }
        let jitter = pitch_jitter.clamp(0.0, 0.25);
        let pitch_mul = (1.0 + self.rng.next_signed() * jitter).clamp(0.7, 1.5);
        let variant = self.pick_non_repeating_variant(sound);

        self.allocate_voice(Voice {
            active: true,
            sound,
            variant,
            category: VoiceCategory::Ui,
            cursor: 0.0,
            pitch_rate: pitch_mul as f64,
            gain: gain.clamp(0.0, 2.0),
            spatial: false,
            world_pos: Vec3::ZERO,
            micro_pan: 0.0,
            age: self.next_age,
        });
        self.next_age = self.next_age.wrapping_add(1);
    }

    fn allocate_voice(&mut self, voice: Voice) {
        if let Some(slot) = self.voices.iter_mut().find(|v| !v.active) {
            *slot = voice;
            return;
        }
        // All 32 voices occupied: steal the oldest gameplay voice (or oldest overall if all UI).
        let mut steal_idx = 0usize;
        let mut oldest_age = u64::MAX;
        let mut found_gameplay = false;
        for (i, v) in self.voices.iter().enumerate() {
            let is_gp = v.category == VoiceCategory::Gameplay;
            if is_gp && !found_gameplay {
                found_gameplay = true;
                oldest_age = v.age;
                steal_idx = i;
            } else if is_gp == found_gameplay && v.age < oldest_age {
                oldest_age = v.age;
                steal_idx = i;
            }
        }
        self.voices[steal_idx] = voice;
    }

    /// Computes equal-power stereo `(gain_l, gain_r)` with inverse-distance rolloff,
    /// subtle rear attenuation, and optional footstep/swim micro-pan variation.
    #[inline]
    fn spatial_gains(&self, world_pos: Vec3, micro_pan: f32) -> (f32, f32) {
        let to_src = world_pos - self.listener.pos;
        let dist = to_src.length();
        if !dist.is_finite() || dist >= MAX_AUDIBLE_DISTANCE {
            return (0.0, 0.0);
        }

        // Smooth inverse-distance rolloff with cosine tail fade to 0 at MAX_AUDIBLE_DISTANCE
        let dist_atten = if dist <= REF_DISTANCE {
            1.0
        } else {
            let inv = REF_DISTANCE / (REF_DISTANCE + (dist - REF_DISTANCE) * 0.65);
            let fade_start = MAX_AUDIBLE_DISTANCE * 0.68;
            let tail = if dist > fade_start {
                let t = ((dist - fade_start) / (MAX_AUDIBLE_DISTANCE - fade_start)).clamp(0.0, 1.0);
                0.5 * (1.0 + (PI * t).cos())
            } else {
                1.0
            };
            inv * tail
        };

        if dist < 0.08 {
            // Directly on the listener: centered image with subtle left/right footstep micro-pan
            let pan = micro_pan.clamp(-0.2, 0.2);
            let angle = (pan + 1.0) * FRAC_PI_4;
            let base = dist_atten * SQRT_2;
            return (angle.cos() * base, angle.sin() * base);
        }

        let dir = to_src / dist;
        // Blend smoothly from centered to full stereo between 0.08 m and 1.1 m
        let stereo_blend = ((dist - 0.08) / 1.02).clamp(0.0, 1.0);
        // Subtle 0.84 head-shadow factor keeps natural cross-ear realism on headphones
        let pan =
            ((dir.dot(self.listener.right).clamp(-1.0, 1.0)) * stereo_blend * 0.84 + micro_pan)
                .clamp(-0.88, 0.88);

        // Subtle rear-hemisphere attenuation for front/back depth perception
        let front_dot = dir.dot(self.listener.forward).clamp(-1.0, 1.0);
        let rear_atten = if front_dot < 0.0 {
            1.0 + front_dot * 0.12 // down to 0.88 directly behind
        } else {
            1.0
        };

        // Constant-power pan law normalized so center (pan = 0) yields unity (1.0, 1.0)
        let angle = (pan + 1.0) * FRAC_PI_4;
        let base = dist_atten * rear_atten * SQRT_2;
        (angle.cos() * base, angle.sin() * base)
    }

    /// Renders interleaved stereo `[L0, R0, L1, R1, ...]` into `out`.
    /// Real-time safe: zero allocations, zero locks, soft-clipping limiter, zero NaNs.
    pub fn render_interleaved_stereo(&mut self, out: &mut [f32]) {
        let frames = out.len() / 2;
        if frames == 0 {
            return;
        }

        let sr = self.sample_rate;
        let master_target = if self.muted { 0.0 } else { self.master_volume };
        let master_coeff = one_pole_coeff(0.008, sr);
        let music_coeff = one_pole_coeff(0.025, sr);
        let uw_coeff = one_pole_coeff(0.055, sr);
        let env_coeff = one_pole_coeff(0.28, sr);
        let water_coeff = one_pole_coeff(0.14, sr);
        let pause_down_step = 1.0 / (0.0014 * sr).max(1.0); // ~1.4 ms click-free mute ramp
        let pause_up_step = 1.0 / (0.0045 * sr).max(1.0);   // ~4.5 ms smooth resume ramp

        let open_log_fc = OPEN_CUTOFF_HZ.min(sr * 0.44).ln();
        let sub_log_fc = UNDERWATER_CUTOFF_HZ.ln();
        let target_log_fc = if self.underwater {
            sub_log_fc
        } else {
            open_log_fc
        };
        let target_uw_mix = if self.underwater { 1.0 } else { 0.0 };

        // Sync adaptive music mood once per render block
        let mood = MusicEngine::resolve_mood(
            self.in_menu,
            self.underwater_mix,
            self.env_sky_light_smooth,
            self.sun_elevation_deg,
        );
        self.music.set_mood(mood);

        // Precompute spatial stereo gains per active voice once per render block (~5-10 ms)
        let mut voice_gains_l = [0.0_f32; MAX_VOICES];
        let mut voice_gains_r = [0.0_f32; MAX_VOICES];
        for (i, v) in self.voices.iter().enumerate() {
            if !v.active {
                continue;
            }
            if v.spatial {
                let (gl, gr) = self.spatial_gains(v.world_pos, v.micro_pan);
                voice_gains_l[i] = gl * v.gain;
                voice_gains_r[i] = gr * v.gain;
            } else {
                voice_gains_l[i] = v.gain;
                voice_gains_r[i] = v.gain;
            }
        }

        let sfx_gain = self.sfx_volume;
        let mut block_gameplay_peak = 0.0_f32;

        for frame in 0..frames {
            // Smooth master/music volume, environment, water stream, and underwater cutoff
            self.master_gain_smooth += master_coeff * (master_target - self.master_gain_smooth);
            if self.master_gain_smooth < 1e-6 && master_target == 0.0 {
                self.master_gain_smooth = 0.0;
            }

            self.music_gain_smooth += music_coeff * (self.music_volume - self.music_gain_smooth);
            if self.music_gain_smooth < 1e-6 && self.music_volume == 0.0 {
                self.music_gain_smooth = 0.0;
            }

            self.env_sky_light_smooth +=
                env_coeff * (self.env_sky_light_target - self.env_sky_light_smooth);
            self.env_altitude_smooth +=
                env_coeff * (self.env_altitude_target - self.env_altitude_smooth);

            self.water_prox_smooth += water_coeff * (self.water_prox_target - self.water_prox_smooth);
            if self.water_prox_smooth < 1e-5 && self.water_prox_target == 0.0 {
                self.water_prox_smooth = 0.0;
            }
            self.water_flow_smooth += water_coeff * (self.water_flow_target - self.water_flow_smooth);
            self.water_pan_smooth += water_coeff * (self.water_pan_target - self.water_pan_smooth);

            self.underwater_log_fc += uw_coeff * (target_log_fc - self.underwater_log_fc);
            self.underwater_mix += uw_coeff * (target_uw_mix - self.underwater_mix);
            if self.underwater_mix < 1e-5 && !self.underwater {
                self.underwater_mix = 0.0;
            }

            if self.underwater_update_ctr == 0 {
                self.underwater_filter
                    .set_lowpass(sr, self.underwater_log_fc.exp());
            }
            self.underwater_update_ctr = (self.underwater_update_ctr + 1) & 15;

            // Smooth pause/resume gate (exact 0.0 once muted; freezes gameplay cursors, ambience & music)
            if self.paused {
                self.pause_gain = (self.pause_gain - pause_down_step).max(0.0);
            } else {
                self.pause_gain = (self.pause_gain + pause_up_step).min(1.0);
            }

            let mut gp_l = 0.0_f32;
            let mut gp_r = 0.0_f32;
            let mut ui_l = 0.0_f32;
            let mut ui_r = 0.0_f32;

            for i in 0..MAX_VOICES {
                let v = &mut self.voices[i];
                if !v.active {
                    continue;
                }
                let clip = self.bank.get(v.sound, v.variant);
                match v.category {
                    VoiceCategory::Gameplay => {
                        if self.pause_gain > 0.0 {
                            let s = clip.sample_linear(v.cursor);
                            gp_l += s * voice_gains_l[i];
                            gp_r += s * voice_gains_r[i];
                        }
                        if !self.paused {
                            v.cursor += v.pitch_rate;
                            if v.cursor >= clip.samples.len() as f64 {
                                v.active = false;
                            }
                        }
                    }
                    VoiceCategory::Ui => {
                        let s = clip.sample_linear(v.cursor);
                        ui_l += s * voice_gains_l[i];
                        ui_r += s * voice_gains_r[i];
                        v.cursor += v.pitch_rate;
                        if v.cursor >= clip.samples.len() as f64 {
                            v.active = false;
                        }
                    }
                }
            }

            // Gameplay SFX + sky-modulated Schroeder stereo reverb + living nature ambience + adaptive music
            // Freezes & silences completely when paused (UI remains crisp and audible!).
            let (world_l, world_r) = if self.pause_gain > 0.0 {
                let (fl, fr) = self.underwater_filter.process_stereo(gp_l, gp_r);

                // Smooth outdoor courtyard -> deep stone cavern reverb driven by sky_light
                let cave_factor = (1.0 - self.env_sky_light_smooth).clamp(0.0, 1.0);
                let rev_send = 0.06 + 0.32 * cave_factor;
                let rev_fb = 0.34 + 0.48 * cave_factor;
                let rev_damp = 0.54 - 0.16 * cave_factor;
                let (wet_l, wet_r) = self.sfx_reverb.process_stereo(fl, fr, rev_fb, rev_damp);

                let sfx_l = fl + wet_l * rev_send;
                let sfx_r = fr + wet_r * rev_send;

                let (amb_l, amb_r) = self.ambience.next_stereo(
                    sr,
                    self.env_sky_light_smooth,
                    self.env_altitude_smooth,
                    self.underwater_mix,
                    self.sun_elevation_deg,
                    self.water_prox_smooth,
                    self.water_flow_smooth,
                    self.water_pan_smooth,
                    &mut self.rng,
                );

                let (mus_l, mus_r) = if self.music_gain_smooth > 1e-5 {
                    let (ml, mr) = self.music.next_stereo();
                    (ml * self.music_gain_smooth, mr * self.music_gain_smooth)
                } else {
                    (0.0, 0.0)
                };

                let out_l = ((sfx_l + amb_l) * sfx_gain + mus_l) * self.pause_gain;
                let out_r = ((sfx_r + amb_r) * sfx_gain + mus_r) * self.pause_gain;
                block_gameplay_peak = block_gameplay_peak.max(out_l.abs().max(out_r.abs()));
                (out_l, out_r)
            } else {
                // Keep filters & reverb drained cleanly during pause silence
                self.underwater_filter.reset();
                self.sfx_reverb.reset();
                self.ambience.reset_filters();
                (0.0, 0.0)
            };

            let mix_l = (world_l + ui_l * sfx_gain) * self.master_gain_smooth;
            let mix_r = (world_r + ui_r * sfx_gain) * self.master_gain_smooth;

            out[frame * 2] = soft_clip(mix_l);
            out[frame * 2 + 1] = soft_clip(mix_r);
        }

        self.had_gameplay_output = block_gameplay_peak > 1e-6;
    }
}
