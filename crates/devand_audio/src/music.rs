//! Adaptive polyphonic procedural woodland soundtrack engine (`MusicEngine`).
//!
//! Zero heap allocations inside `next_stereo()`: fixed 16-voice polyphonic pool with
//! 4 warm physical/harmonic instruments (`FeltPiano`, `WoodlandHarp`, `WarmStrings`,
//! `StarlightCelesta`), 5 adaptive environmental moods (`Menu`, `Daylight`, `Night`,
//! `Cave`, `Underwater`), and a dedicated lush stereo hall shimmer tail.

use crate::dsp::{
    one_pole_coeff, BiquadCoeffs, BiquadFilter, Rng, StereoBiquad, StereoReverb, BUTTERWORTH_Q,
};
use std::f32::consts::{FRAC_PI_4, SQRT_2, TAU};

const MAX_MUSIC_VOICES: usize = 16;
const PIANO_PARTIALS: usize = 8;

/// Adaptive soundtrack mood determined from menu state, submersion, skylight, and sun angle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MusicMood {
    Menu,
    Daylight,
    Night,
    Cave,
    Underwater,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum InstrumentKind {
    FeltPiano,
    WoodlandHarp,
    WarmStrings,
    StarlightCelesta,
}

/// Fixed-size zero-allocation polyphonic music voice supporting all 4 acoustic instruments.
#[derive(Debug, Clone, Copy)]
struct MusicVoice {
    active: bool,
    kind: InstrumentKind,
    age_sec: f32,
    duration_sec: f32,
    release_sec: f32,
    attack_sec: f32,
    velocity: f32,
    base_freq: f32,
    pan_l: f32,
    pan_r: f32,
    // Up to 8 partial phases & increments (for FeltPiano stiff-string partials / Harp / Strings / Celesta)
    phases: [f32; PIANO_PARTIALS],
    phase_incs: [f32; PIANO_PARTIALS],
    partial_amps: [f32; PIANO_PARTIALS],
    partial_decays: [f32; PIANO_PARTIALS],
    partial_count: usize,
    // Per-voice warm tonal filter + hammer/vibrato state
    lpf: BiquadFilter,
    lpf_coeffs: BiquadCoeffs,
    vib_phase: f32,
    hammer_filter: BiquadFilter,
    hammer_coeffs: BiquadCoeffs,
    order_seq: u64,
}

impl Default for MusicVoice {
    fn default() -> Self {
        Self {
            active: false,
            kind: InstrumentKind::FeltPiano,
            age_sec: 0.0,
            duration_sec: 1.0,
            release_sec: 0.6,
            attack_sec: 0.01,
            velocity: 0.0,
            base_freq: 220.0,
            pan_l: 1.0,
            pan_r: 1.0,
            phases: [0.0; PIANO_PARTIALS],
            phase_incs: [0.0; PIANO_PARTIALS],
            partial_amps: [0.0; PIANO_PARTIALS],
            partial_decays: [1.0; PIANO_PARTIALS],
            partial_count: 1,
            lpf: BiquadFilter::default(),
            lpf_coeffs: BiquadCoeffs::default(),
            vib_phase: 0.0,
            hammer_filter: BiquadFilter::default(),
            hammer_coeffs: BiquadCoeffs::default(),
            order_seq: 0,
        }
    }
}

#[inline]
fn midi_to_hz(midi: f32) -> f32 {
    440.0 * 2.0_f32.powf((midi - 69.0) / 12.0)
}

#[inline]
fn pan_gains(pan: f32) -> (f32, f32) {
    let p = pan.clamp(-0.85, 0.85);
    let angle = (p + 1.0) * FRAC_PI_4;
    (angle.cos() * SQRT_2 * 0.72, angle.sin() * SQRT_2 * 0.72)
}

impl MusicVoice {
    fn start(
        &mut self,
        kind: InstrumentKind,
        midi: f32,
        velocity: f32,
        duration_sec: f32,
        pan: f32,
        sample_rate: f32,
        rng: &mut Rng,
        order_seq: u64,
    ) {
        let sr = sample_rate.max(8_000.0);
        let f0 = midi_to_hz(midi).clamp(28.0, sr * 0.22);
        let vel = velocity.clamp(0.05, 1.0);
        let (pan_l, pan_r) = pan_gains(pan);

        self.active = true;
        self.kind = kind;
        self.age_sec = 0.0;
        self.duration_sec = duration_sec.max(0.25);
        self.velocity = vel;
        self.base_freq = f0;
        self.pan_l = pan_l;
        self.pan_r = pan_r;
        self.phases = [0.0; PIANO_PARTIALS];
        self.phase_incs = [0.0; PIANO_PARTIALS];
        self.partial_amps = [0.0; PIANO_PARTIALS];
        self.partial_decays = [1.0; PIANO_PARTIALS];
        self.lpf.reset();
        self.hammer_filter.reset();
        self.vib_phase = rng.range(0.0, TAU);
        self.order_seq = order_seq;

        let nyquist_guard = sr * 0.42;

        match kind {
            InstrumentKind::FeltPiano => {
                // Soft felt hammer transient + stiff-string inharmonic partials (B = 0.00022)
                const INHARMONIC_B: f32 = 0.00022;
                self.attack_sec = 0.007;
                self.release_sec = 1.6;
                let base_decay = (0.48 + (f0 / 320.0).sqrt() * 0.26).clamp(0.45, 1.45);
                let weights: [f32; PIANO_PARTIALS] = [1.0, 0.56, 0.31, 0.17, 0.095, 0.052, 0.028, 0.015];
                let mut count = 0;
                for n in 1..=PIANO_PARTIALS {
                    let nf = n as f32;
                    let fn_hz = nf * f0 * (1.0 + INHARMONIC_B * nf * nf).sqrt();
                    if fn_hz >= nyquist_guard {
                        break;
                    }
                    self.phases[count] = rng.range(0.0, 0.25);
                    self.phase_incs[count] = TAU * fn_hz / sr;
                    self.partial_amps[count] = weights[n - 1];
                    // Upper partials die progressively faster for warm felt piano tone
                    self.partial_decays[count] =
                        base_decay * (1.0 + 0.55 * (nf - 1.0) + 0.14 * (nf - 1.0) * (nf - 1.0));
                    count += 1;
                }
                self.partial_count = count.max(1);
                let lpf_fc = (1_400.0 + vel * 1_200.0 + f0 * 1.4).clamp(1_100.0, 3_600.0);
                self.lpf_coeffs = BiquadCoeffs::lowpass(sr, lpf_fc, BUTTERWORTH_Q);
                self.hammer_coeffs = BiquadCoeffs::bandpass(sr, 780.0 + f0 * 0.55, 1.05);
            }

            InstrumentKind::WoodlandHarp => {
                // Plucked acoustic harp with warm spruce soundboard resonance
                self.attack_sec = 0.0035;
                self.release_sec = 1.4;
                let base_decay = (0.62 + (f0 / 280.0).sqrt() * 0.30).clamp(0.55, 1.65);
                let weights: [f32; 6] = [1.0, 0.48, 0.24, 0.11, 0.055, 0.024];
                let mut count = 0;
                for (i, &w) in weights.iter().enumerate() {
                    let nf = (i + 1) as f32;
                    let fn_hz = nf * f0 * (1.0 + 0.00008 * nf * nf).sqrt();
                    if fn_hz >= nyquist_guard {
                        break;
                    }
                    self.phases[count] = rng.range(0.0, 0.35);
                    self.phase_incs[count] = TAU * fn_hz / sr;
                    self.partial_amps[count] = w;
                    self.partial_decays[count] = base_decay * (1.0 + 0.75 * (nf - 1.0));
                    count += 1;
                }
                // Warm spruce soundboard resonance partial around ~215 Hz
                if count < PIANO_PARTIALS {
                    self.phases[count] = 0.0;
                    self.phase_incs[count] = TAU * (195.0 + (f0 % 55.0)) / sr;
                    self.partial_amps[count] = 0.14;
                    self.partial_decays[count] = 7.5;
                    count += 1;
                }
                self.partial_count = count.max(1);
                self.lpf_coeffs = BiquadCoeffs::lowpass(sr, (2_100.0 + f0 * 1.5).min(4_200.0), BUTTERWORTH_Q);
                self.hammer_coeffs = BiquadCoeffs::bandpass(sr, 1_450.0, 1.2);
            }

            InstrumentKind::WarmStrings => {
                // Bowed chamber cello / viola ensemble: 3 detuned unison voices, slow swell,
                // subtle delayed 5.1 Hz vibrato, velvet 900..1500 Hz biquad low-pass (zero saw buzz!)
                self.attack_sec = rng.range(0.55, 1.25);
                self.release_sec = 1.6;
                let detunes = [1.0_f32, 0.9962, 1.0041]; // 0, -6.6c, +7.1c lush ensemble width
                for (i, &d) in detunes.iter().enumerate() {
                    self.phases[i] = rng.range(0.0, TAU);
                    self.phase_incs[i] = TAU * (f0 * d) / sr;
                    self.partial_amps[i] = 1.0 / 3.0;
                    self.partial_decays[i] = 0.0;
                }
                self.partial_count = 3;
                let lpf_fc = (920.0 + vel * 520.0).clamp(900.0, 1_480.0);
                self.lpf_coeffs = BiquadCoeffs::lowpass(sr, lpf_fc, BUTTERWORTH_Q);
                self.hammer_coeffs = BiquadCoeffs::default();
            }

            InstrumentKind::StarlightCelesta => {
                // Delicate glassy bell overtones decaying cleanly into pure luminous sine warmth
                self.attack_sec = 0.0025;
                self.release_sec = 1.8;
                let ratios: [(f32, f32, f32); 4] = [
                    (1.0, 1.0, 0.72),    // warm fundamental
                    (2.0, 0.34, 1.45),   // pure octave glow
                    (2.756, 0.14, 9.5),  // brief glassy celesta tine transient
                    (4.02, 0.07, 13.0),  // ultra-brief crystalline shimmer
                ];
                let mut count = 0;
                for &(ratio, amp, dec) in &ratios {
                    let fn_hz = f0 * ratio;
                    if fn_hz >= nyquist_guard {
                        continue;
                    }
                    self.phases[count] = 0.0;
                    self.phase_incs[count] = TAU * fn_hz / sr;
                    self.partial_amps[count] = amp;
                    self.partial_decays[count] = dec;
                    count += 1;
                }
                self.partial_count = count.max(1);
                self.lpf_coeffs = BiquadCoeffs::lowpass(sr, 3_800.0, BUTTERWORTH_Q);
                self.hammer_coeffs = BiquadCoeffs::default();
            }
        }
    }

    #[inline]
    fn next_stereo(&mut self, sr: f32, rng: &mut Rng) -> (f32, f32) {
        if !self.active {
            return (0.0, 0.0);
        }
        let dt = 1.0 / sr;
        let t = self.age_sec;
        self.age_sec += dt;

        let total_life = self.duration_sec + self.release_sec;
        if t >= total_life {
            self.active = false;
            return (0.0, 0.0);
        }

        // Smooth attack & release envelope
        let atk = if t < self.attack_sec {
            let u = (t / self.attack_sec).clamp(0.0, 1.0);
            // Smooth S-curve bow / felt onset
            u * u * (3.0 - 2.0 * u)
        } else {
            1.0
        };
        let rel = if t > self.duration_sec {
            let u = ((t - self.duration_sec) / self.release_sec).clamp(0.0, 1.0);
            let inv = 1.0 - u;
            inv * inv
        } else {
            1.0
        };

        let sample = match self.kind {
            InstrumentKind::FeltPiano => {
                let mut sum = 0.0_f32;
                for i in 0..self.partial_count {
                    let env = (-t * self.partial_decays[i]).exp();
                    sum += self.phases[i].sin() * self.partial_amps[i] * env;
                    self.phases[i] += self.phase_incs[i];
                    if self.phases[i] > TAU {
                        self.phases[i] -= TAU;
                    }
                }
                // Soft felt hammer thud in first 12 ms
                if t < 0.014 {
                    let h_env = (-t * 260.0).exp();
                    let felt = self.hammer_filter.process(rng.next_tri(), &self.hammer_coeffs);
                    sum += felt * h_env * 0.24;
                }
                self.lpf.process(sum * 0.44, &self.lpf_coeffs) * atk * rel * self.velocity
            }

            InstrumentKind::WoodlandHarp => {
                let mut sum = 0.0_f32;
                for i in 0..self.partial_count {
                    let env = (-t * self.partial_decays[i]).exp();
                    sum += self.phases[i].sin() * self.partial_amps[i] * env;
                    self.phases[i] += self.phase_incs[i];
                    if self.phases[i] > TAU {
                        self.phases[i] -= TAU;
                    }
                }
                if t < 0.008 {
                    let p_env = (-t * 420.0).exp();
                    let pluck = self.hammer_filter.process(rng.next_tri(), &self.hammer_coeffs);
                    sum += pluck * p_env * 0.18;
                }
                self.lpf.process(sum * 0.46, &self.lpf_coeffs) * atk * rel * self.velocity
            }

            InstrumentKind::WarmStrings => {
                // Delayed subtle 5.1 Hz chamber vibrato
                self.vib_phase += TAU * 5.1 / sr;
                if self.vib_phase > TAU {
                    self.vib_phase -= TAU;
                }
                let vib_ramp = ((t - 0.42) / 0.65).clamp(0.0, 1.0);
                let vib_mul = 1.0 + self.vib_phase.sin() * (0.0042 * vib_ramp);

                let mut sum = 0.0_f32;
                for i in 0..self.partial_count {
                    let p = self.phases[i];
                    // Band-limited velvet bowed waveform (fundamental + soft odd/even cello overtones)
                    let wave = p.sin()
                        + 0.44 * (2.0 * p).sin()
                        + 0.19 * (3.0 * p).sin()
                        + 0.07 * (4.0 * p).sin();
                    sum += wave * self.partial_amps[i];
                    self.phases[i] += self.phase_incs[i] * vib_mul;
                    if self.phases[i] > TAU {
                        self.phases[i] -= TAU;
                    }
                }
                self.lpf.process(sum * 0.34, &self.lpf_coeffs) * atk * rel * self.velocity
            }

            InstrumentKind::StarlightCelesta => {
                let mut sum = 0.0_f32;
                for i in 0..self.partial_count {
                    let env = (-t * self.partial_decays[i]).exp();
                    sum += self.phases[i].sin() * self.partial_amps[i] * env;
                    self.phases[i] += self.phase_incs[i];
                    if self.phases[i] > TAU {
                        self.phases[i] -= TAU;
                    }
                }
                self.lpf.process(sum * 0.38, &self.lpf_coeffs) * atk * rel * self.velocity
            }
        };

        (sample * self.pan_l, sample * self.pan_r)
    }
}

/// Real-time adaptive polyphonic woodland music engine with built-in hall shimmer.
pub struct MusicEngine {
    sample_rate: f32,
    mood: MusicMood,
    voices: [MusicVoice; MAX_MUSIC_VOICES],
    voice_seq: u64,

    // Phrase & step scheduler state
    step_timer_sec: f32,
    phrase_index: usize,
    step_in_phrase: usize,
    motif_variant: usize,

    // Lush concert-hall stereo shimmer + underwater/warmth filter
    hall_reverb: StereoReverb,
    tone_lpf: StereoBiquad,
    tone_fc_smooth: f32,
    reverb_fb_smooth: f32,
    reverb_send_smooth: f32,
    tone_update_ctr: u32,
    rng: Rng,
}

impl MusicEngine {
    pub fn new(sample_rate: f32) -> Self {
        let sr = sample_rate.clamp(8_000.0, 192_000.0);
        Self {
            sample_rate: sr,
            mood: MusicMood::Menu,
            voices: [MusicVoice::default(); MAX_MUSIC_VOICES],
            voice_seq: 1,
            // Opens gently ~0.35 s after boot so Menu & gameplay soundtracks enter gracefully
            step_timer_sec: 0.35,
            phrase_index: 0,
            step_in_phrase: 0,
            motif_variant: 0,
            hall_reverb: StereoReverb::new(sr),
            tone_lpf: StereoBiquad::new_lowpass(sr, 4_200.0),
            tone_fc_smooth: 4_200.0,
            reverb_fb_smooth: 0.78,
            reverb_send_smooth: 0.34,
            tone_update_ctr: 0,
            rng: Rng::new(0x7E55_E7A0_0051_C001),
        }
    }

    #[inline]
    pub fn mood(&self) -> MusicMood {
        self.mood
    }

    /// Resolves the active musical mood from menu state, underwater submersion, skylight, and sun elevation.
    #[inline]
    pub fn resolve_mood(
        in_menu: bool,
        underwater_mix: f32,
        sky_light: f32,
        sun_elevation_deg: f32,
    ) -> MusicMood {
        if in_menu {
            MusicMood::Menu
        } else if underwater_mix > 0.30 {
            MusicMood::Underwater
        } else if sky_light < 0.25 {
            MusicMood::Cave
        } else if sun_elevation_deg < 5.0 {
            MusicMood::Night
        } else {
            MusicMood::Daylight
        }
    }

    /// Smoothly transitions to `new_mood`: ringing voices finish naturally while the new mood's
    /// opening chord/melody enters gently within `~0.35 s`.
    pub fn set_mood(&mut self, new_mood: MusicMood) {
        if self.mood == new_mood {
            return;
        }
        self.mood = new_mood;
        self.step_in_phrase = 0;
        self.motif_variant = (self.rng.next_u64() as usize) % 3;
        self.step_timer_sec = self.step_timer_sec.min(0.35);
    }

    pub fn reset(&mut self) {
        for v in &mut self.voices {
            v.active = false;
        }
        self.hall_reverb.reset();
        self.tone_lpf.reset();
        self.step_in_phrase = 0;
        self.step_timer_sec = 0.35;
    }

    pub fn active_voice_count(&self) -> usize {
        self.voices.iter().filter(|v| v.active).count()
    }

    fn spawn_note(
        &mut self,
        kind: InstrumentKind,
        midi: f32,
        velocity: f32,
        duration_sec: f32,
        pan: f32,
    ) {
        let vel_human = (velocity * self.rng.range(0.91, 1.07)).clamp(0.06, 0.96);
        let slot_idx = if let Some(idx) = self.voices.iter().position(|v| !v.active) {
            idx
        } else {
            // Steal oldest voice cleanly
            self.voices
                .iter()
                .enumerate()
                .min_by_key(|(_, v)| v.order_seq)
                .map(|(i, _)| i)
                .unwrap_or(0)
        };
        let seq = self.voice_seq;
        self.voice_seq = self.voice_seq.wrapping_add(1);
        self.voices[slot_idx].start(
            kind,
            midi,
            vel_human,
            duration_sec,
            pan,
            self.sample_rate,
            &mut self.rng,
            seq,
        );
    }

    /// Triggers the next musical beat/note for the current mood and returns seconds until the next step.
    fn trigger_next_step(&mut self) -> f32 {
        let step = self.step_in_phrase;
        let bar = self.phrase_index % 4;
        let variant = self.motif_variant;

        let next_delay = match self.mood {
            MusicMood::Menu => {
                // "Threshold of the Clearing" — Dmaj9 -> Bm11 -> Gmaj9 -> A6add9 (serene Nordic warmth)
                const CHORDS: [[f32; 4]; 4] = [
                    [50.0, 57.0, 64.0, 66.0], // D3, A3, E4, F#4
                    [47.0, 54.0, 57.0, 62.0], // B2, F#3, A3, D4
                    [43.0, 50.0, 57.0, 59.0], // G2, D3, A3, B3
                    [45.0, 52.0, 54.0, 59.0], // A2, E3, F#3, B3
                ];
                const MELODY_A: [[f32; 4]; 4] = [
                    [78.0, 76.0, 74.0, 69.0], // F#5, E5, D5, A4
                    [71.0, 74.0, 76.0, 74.0], // B4, D5, E5, D5
                    [76.0, 74.0, 71.0, 69.0], // E5, D5, B4, A4
                    [73.0, 74.0, 76.0, 78.0], // C#5, D5, E5, F#5
                ];
                const MELODY_B: [[f32; 4]; 4] = [
                    [74.0, 76.0, 78.0, 81.0], // D5, E5, F#5, A5
                    [78.0, 74.0, 71.0, 69.0], // F#5, D5, B4, A4
                    [71.0, 74.0, 76.0, 71.0], // B4, D5, E5, B4
                    [69.0, 73.0, 74.0, 76.0], // A4, C#5, D5, E5
                ];
                let chord = CHORDS[bar];
                let mel = if variant % 2 == 0 {
                    MELODY_A[bar]
                } else {
                    MELODY_B[bar]
                };

                if step == 0 {
                    // Warm strings foundation + felt piano bass & fifth
                    self.spawn_note(InstrumentKind::WarmStrings, chord[0], 0.36, 4.4, -0.28);
                    self.spawn_note(InstrumentKind::WarmStrings, chord[1], 0.28, 4.4, 0.28);
                    self.spawn_note(InstrumentKind::FeltPiano, chord[0], 0.56, 3.2, -0.22);
                    self.spawn_note(InstrumentKind::FeltPiano, mel[0], 0.58, 2.4, 0.18);
                } else if step < 4 {
                    let piano_note = chord[step];
                    let pan = ((piano_note - 60.0) / 36.0).clamp(-0.32, 0.32);
                    self.spawn_note(InstrumentKind::FeltPiano, piano_note, 0.44, 2.5, pan);
                    if step == 2 || self.rng.next_f32() < 0.72 {
                        self.spawn_note(InstrumentKind::FeltPiano, mel[step], 0.50, 2.1, 0.16);
                    }
                    if step == 3 {
                        self.spawn_note(InstrumentKind::WoodlandHarp, chord[2] + 12.0, 0.34, 2.6, -0.35);
                    }
                }

                self.step_in_phrase += 1;
                if self.step_in_phrase >= 4 {
                    self.step_in_phrase = 0;
                    self.phrase_index += 1;
                    if self.phrase_index % 4 == 0 {
                        self.motif_variant = (self.motif_variant + 1) % 3;
                        self.rng.range(2.0, 3.0)
                    } else {
                        self.rng.range(1.05, 1.35)
                    }
                } else {
                    self.rng.range(0.82, 0.98)
                }
            }

            MusicMood::Daylight => {
                // "Sunlit Pines & Mossy Stone" — Gmaj9 -> Em9 -> Cmaj9#11 -> D6add9 (serene woodland air)
                const CHORDS: [[f32; 4]; 4] = [
                    [43.0, 50.0, 57.0, 59.0], // G2, D3, A3, B3
                    [40.0, 47.0, 54.0, 55.0], // E2, B2, F#3, G3
                    [48.0, 55.0, 59.0, 62.0], // C3, G3, B3, D4
                    [50.0, 57.0, 61.0, 64.0], // D3, A3, C#4 (warm Lydian lift), E4
                ];
                const MELODY: [[f32; 4]; 4] = [
                    [71.0, 74.0, 78.0, 79.0], // B4, D5, F#5, G5
                    [74.0, 71.0, 69.0, 67.0], // D5, B4, A4, G4
                    [71.0, 74.0, 76.0, 79.0], // B4, D5, E5, G5
                    [78.0, 74.0, 71.0, 69.0], // F#5, D5, B4, A4
                ];
                let chord = CHORDS[bar];
                let mel = MELODY[bar];

                if step == 0 {
                    self.spawn_note(InstrumentKind::FeltPiano, chord[0] + 12.0, 0.54, 3.2, -0.20);
                    self.spawn_note(InstrumentKind::FeltPiano, mel[0], 0.52, 2.6, 0.16);
                    if bar % 2 == 0 {
                        self.spawn_note(InstrumentKind::WarmStrings, chord[0], 0.30, 4.8, -0.30);
                        self.spawn_note(InstrumentKind::WarmStrings, chord[1], 0.24, 4.8, 0.30);
                    }
                } else if step == 1 {
                    self.spawn_note(InstrumentKind::WoodlandHarp, chord[2] + 12.0, 0.44, 2.5, -0.34);
                    self.spawn_note(InstrumentKind::FeltPiano, mel[1], 0.46, 2.2, 0.14);
                } else if step == 2 {
                    self.spawn_note(InstrumentKind::FeltPiano, chord[3] + 12.0, 0.42, 2.4, 0.22);
                    if variant != 2 {
                        self.spawn_note(InstrumentKind::WoodlandHarp, mel[2], 0.42, 2.6, 0.36);
                    }
                } else {
                    self.spawn_note(InstrumentKind::FeltPiano, mel[3], 0.46, 2.8, 0.10);
                    self.spawn_note(InstrumentKind::WoodlandHarp, chord[1] + 12.0, 0.36, 2.5, -0.26);
                }

                self.step_in_phrase += 1;
                if self.step_in_phrase >= 4 {
                    self.step_in_phrase = 0;
                    self.phrase_index += 1;
                    if self.phrase_index % 4 == 0 {
                        self.motif_variant = (self.motif_variant + 1) % 3;
                        // Spacious 3.2..6.5 s exploration rest so birdsong & woodland breeze shine
                        self.rng.range(3.2, 6.5)
                    } else {
                        self.rng.range(1.15, 1.55)
                    }
                } else {
                    self.rng.range(0.88, 1.12)
                }
            }

            MusicMood::Night => {
                // "Amber Lanterns under Starlight" — Bm9 -> Gmaj7 -> Em9 -> Dmaj9 nocturne
                const CHORDS: [[f32; 3]; 4] = [
                    [47.0, 54.0, 61.0], // B2, F#3, C#4
                    [43.0, 50.0, 59.0], // G2, D3, B3
                    [40.0, 47.0, 55.0], // E2, B2, G3
                    [50.0, 57.0, 64.0], // D3, A3, E4
                ];
                const STARS: [[f32; 3]; 4] = [
                    [78.0, 81.0, 86.0], // F#5, A5, D6
                    [74.0, 78.0, 83.0], // D5, F#5, B5
                    [76.0, 79.0, 83.0], // E5, G5, B5
                    [78.0, 81.0, 85.0], // F#5, A5, C#6
                ];
                let chord = CHORDS[bar];
                let star = STARS[bar];

                if step == 0 {
                    self.spawn_note(InstrumentKind::WarmStrings, chord[0], 0.30, 5.2, -0.26);
                    self.spawn_note(InstrumentKind::FeltPiano, chord[1], 0.46, 3.6, -0.14);
                    self.spawn_note(InstrumentKind::StarlightCelesta, star[0], 0.42, 3.2, 0.30);
                } else if step == 1 {
                    self.spawn_note(InstrumentKind::FeltPiano, chord[2], 0.42, 3.2, 0.10);
                    self.spawn_note(InstrumentKind::StarlightCelesta, star[1], 0.38, 3.0, -0.34);
                } else {
                    self.spawn_note(InstrumentKind::StarlightCelesta, star[2], 0.34, 3.4, 0.24);
                    self.spawn_note(InstrumentKind::FeltPiano, chord[0] + 12.0, 0.36, 3.2, -0.18);
                }

                self.step_in_phrase += 1;
                if self.step_in_phrase >= 3 {
                    self.step_in_phrase = 0;
                    self.phrase_index += 1;
                    if self.phrase_index % 4 == 0 {
                        self.rng.range(3.5, 6.8)
                    } else {
                        self.rng.range(1.5, 2.1)
                    }
                } else {
                    self.rng.range(1.15, 1.55)
                }
            }

            MusicMood::Cave => {
                // "Hollow Stone & Deep Roots" — deep echoing cello drones & sparse reverberant celesta
                const DRONES: [(f32, f32); 4] = [
                    (36.0, 43.0), // C2 + G2
                    (32.0, 39.0), // Ab1 + Eb2
                    (41.0, 48.0), // F2 + C3
                    (31.0, 38.0), // G1 + D2
                ];
                const ECHO_NOTES: [f32; 6] = [67.0, 72.0, 74.0, 75.0, 79.0, 63.0]; // G4, C5, D5, Eb5, G5, Eb4
                let (root, fifth) = DRONES[bar];

                if step == 0 {
                    self.spawn_note(InstrumentKind::WarmStrings, root, 0.46, 6.2, -0.22);
                    self.spawn_note(InstrumentKind::WarmStrings, fifth, 0.34, 6.0, 0.24);
                    let echo = ECHO_NOTES[(bar + variant) % ECHO_NOTES.len()];
                    let echo_pan = self.rng.range(-0.45, 0.45);
                    self.spawn_note(InstrumentKind::StarlightCelesta, echo, 0.38, 3.8, echo_pan);
                } else {
                    let echo = ECHO_NOTES[(bar * 2 + step + variant) % ECHO_NOTES.len()];
                    self.spawn_note(InstrumentKind::FeltPiano, echo - 12.0, 0.34, 3.6, -0.20);
                    self.spawn_note(InstrumentKind::StarlightCelesta, echo, 0.34, 3.6, 0.35);
                }

                self.step_in_phrase += 1;
                if self.step_in_phrase >= 2 {
                    self.step_in_phrase = 0;
                    self.phrase_index += 1;
                    self.rng.range(3.2, 6.0)
                } else {
                    self.rng.range(1.8, 2.6)
                }
            }

            MusicMood::Underwater => {
                // "Submerged Emerald Light" — floating F Lydian harp ripples & warm liquid pads
                const PADS: [(f32, f32, f32); 4] = [
                    (41.0, 48.0, 57.0), // F2, C3, A3
                    (43.0, 50.0, 59.0), // G2, D3, B3
                    (39.0, 46.0, 55.0), // Eb2, Bb2, G3
                    (41.0, 48.0, 55.0), // F2, C3, G3
                ];
                const HARP_RIPPLE: [[f32; 4]; 4] = [
                    [65.0, 69.0, 72.0, 76.0], // F4, A4, C5, E5
                    [67.0, 71.0, 74.0, 79.0], // G4, B4, D5, G5
                    [63.0, 67.0, 70.0, 74.0], // Eb4, G4, Bb4, D5
                    [65.0, 67.0, 72.0, 77.0], // F4, G4, C5, F5
                ];
                let (p0, p1, p2) = PADS[bar];
                let rip = HARP_RIPPLE[bar];

                if step == 0 {
                    self.spawn_note(InstrumentKind::WarmStrings, p0, 0.36, 5.2, -0.32);
                    self.spawn_note(InstrumentKind::WarmStrings, p1, 0.30, 5.2, 0.32);
                    self.spawn_note(InstrumentKind::WarmStrings, p2, 0.22, 4.8, 0.0);
                }
                let pan = -0.38 + (step as f32) * 0.25;
                self.spawn_note(InstrumentKind::WoodlandHarp, rip[step], 0.44, 3.0, pan);
                if step == 3 {
                    self.spawn_note(InstrumentKind::StarlightCelesta, rip[3] + 12.0, 0.24, 3.2, -pan);
                }

                self.step_in_phrase += 1;
                if self.step_in_phrase >= 4 {
                    self.step_in_phrase = 0;
                    self.phrase_index += 1;
                    self.rng.range(1.6, 2.8)
                } else {
                    self.rng.range(0.65, 0.92)
                }
            }
        };

        next_delay
    }

    /// Generates one stereo frame of the adaptive polyphonic soundtrack (zero heap allocations).
    #[inline]
    pub fn next_stereo(&mut self) -> (f32, f32) {
        let sr = self.sample_rate;
        let dt = 1.0 / sr;

        self.step_timer_sec -= dt;
        if self.step_timer_sec <= 0.0 {
            self.step_timer_sec = self.trigger_next_step();
        }

        let mut dry_l = 0.0_f32;
        let mut dry_r = 0.0_f32;
        for i in 0..MAX_MUSIC_VOICES {
            if self.voices[i].active {
                let (vl, vr) = self.voices[i].next_stereo(sr, &mut self.rng);
                dry_l += vl;
                dry_r += vr;
            }
        }

        // Smooth mood-specific hall shimmer & tonal warmth
        let (target_fc, target_fb, target_send) = match self.mood {
            MusicMood::Menu => (4_200.0, 0.78, 0.34),
            MusicMood::Daylight => (4_400.0, 0.76, 0.32),
            MusicMood::Night => (3_600.0, 0.82, 0.40),
            MusicMood::Cave => (2_400.0, 0.86, 0.48),
            MusicMood::Underwater => (1_450.0, 0.84, 0.46),
        };
        let coeff = one_pole_coeff(0.18, sr);
        self.tone_fc_smooth += coeff * (target_fc - self.tone_fc_smooth);
        self.reverb_fb_smooth += coeff * (target_fb - self.reverb_fb_smooth);
        self.reverb_send_smooth += coeff * (target_send - self.reverb_send_smooth);

        if self.tone_update_ctr == 0 {
            self.tone_lpf.set_lowpass(sr, self.tone_fc_smooth);
        }
        self.tone_update_ctr = (self.tone_update_ctr + 1) & 31;

        let (wet_l, wet_r) =
            self.hall_reverb
                .process_stereo(dry_l, dry_r, self.reverb_fb_smooth, 0.42);
        let sum_l = (dry_l + wet_l * self.reverb_send_smooth) * 0.48;
        let sum_r = (dry_r + wet_r * self.reverb_send_smooth) * 0.48;

        self.tone_lpf.process_stereo(sum_l, sum_r)
    }
}
