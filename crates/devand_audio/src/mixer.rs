use crate::dsp::{one_pole_coeff, soft_clip, BiquadCoeffs, BiquadFilter, Rng, StereoBiquad, BUTTERWORTH_Q};
use crate::synth::{SoundBank, SoundId, VARIANTS_PER_SOUND};
use glam::Vec3;
use std::f32::consts::{FRAC_PI_4, SQRT_2, TAU};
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
            age: 0,
        }
    }
}

/// Seamless procedural low-frequency underwater ambience generator (zero memory loops).
#[derive(Debug, Clone)]
struct UnderwaterAmbience {
    lpf_l: BiquadFilter,
    lpf_r: BiquadFilter,
    coeffs: BiquadCoeffs,
    lfo_a: f32,
    lfo_b: f32,
    brown_l: f32,
    brown_r: f32,
    update_counter: u32,
}

impl UnderwaterAmbience {
    fn new(sample_rate: f32) -> Self {
        Self {
            lpf_l: BiquadFilter::default(),
            lpf_r: BiquadFilter::default(),
            coeffs: BiquadCoeffs::lowpass(sample_rate, 145.0, BUTTERWORTH_Q),
            lfo_a: 0.0,
            lfo_b: 1.7,
            brown_l: 0.0,
            brown_r: 0.0,
            update_counter: 0,
        }
    }

    #[inline]
    fn next_stereo(&mut self, sample_rate: f32, rng: &mut Rng) -> (f32, f32) {
        self.lfo_a += TAU * 0.19 / sample_rate;
        if self.lfo_a > TAU {
            self.lfo_a -= TAU;
        }
        self.lfo_b += TAU * 0.31 / sample_rate;
        if self.lfo_b > TAU {
            self.lfo_b -= TAU;
        }

        // Refresh undulating current cutoff every 32 samples (~0.66 ms at 48 kHz)
        if self.update_counter == 0 {
            let fc = 135.0 + 48.0 * self.lfo_a.sin() + 18.0 * self.lfo_b.cos();
            self.coeffs = BiquadCoeffs::lowpass(sample_rate, fc, 0.85);
        }
        self.update_counter = (self.update_counter + 1) & 31;

        // Gentle decorrelated leaky Brownian rumble
        self.brown_l = (self.brown_l * 0.985 + rng.next_signed() * 0.095).clamp(-1.0, 1.0);
        self.brown_r = (self.brown_r * 0.985 + rng.next_signed() * 0.095).clamp(-1.0, 1.0);

        let swell = 0.78 + 0.22 * (self.lfo_a * 0.5 + self.lfo_b).sin();
        let l = self.lpf_l.process(self.brown_l, &self.coeffs) * swell;
        let r = self.lpf_r.process(self.brown_r, &self.coeffs) * swell;
        (l, r)
    }
}

/// Real-time 32-voice stereo mixer with 3D spatial panning, pause freeze,
/// smooth 2-pole Butterworth underwater LPF, underwater ambience, and soft-clipping limiter.
pub struct AudioMixer {
    bank: Arc<SoundBank>,
    sample_rate: f32,
    voices: [Voice; MAX_VOICES],
    next_age: u64,
    listener: ListenerState,

    paused: bool,
    underwater: bool,
    master_volume: f32,
    sfx_volume: f32,
    muted: bool,

    // Real-time smoothed DSP state
    pause_gain: f32,
    had_gameplay_output: bool,
    master_gain_smooth: f32,
    underwater_log_fc: f32,
    underwater_mix: f32,
    underwater_filter: StereoBiquad,
    underwater_update_ctr: u32,
    ambience: UnderwaterAmbience,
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
            next_age: 1,
            listener: ListenerState::default(),
            paused: false,
            underwater: false,
            master_volume: 0.80,
            sfx_volume: 0.85,
            muted: false,
            pause_gain: 1.0,
            had_gameplay_output: false,
            master_gain_smooth: 0.80,
            underwater_log_fc: open_fc.ln(),
            underwater_mix: 0.0,
            underwater_filter: StereoBiquad::new_lowpass(sr, open_fc),
            underwater_update_ctr: 0,
            ambience: UnderwaterAmbience::new(sr),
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
        let gain_var = gain * (1.0 + self.rng.next_signed() * 0.05);
        let variant = (self.rng.next_u64() as usize) % VARIANTS_PER_SOUND;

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
        let variant = (self.rng.next_u64() as usize) % VARIANTS_PER_SOUND;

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

    /// Computes equal-power stereo `(gain_l, gain_r)` with inverse-distance rolloff and subtle rear attenuation.
    #[inline]
    fn spatial_gains(&self, world_pos: Vec3) -> (f32, f32) {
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
                0.5 * (1.0 + (std::f32::consts::PI * t).cos())
            } else {
                1.0
            };
            inv * tail
        };

        if dist < 0.08 {
            // Directly on the listener (player's own feet / jump): clean centered mono image
            return (dist_atten, dist_atten);
        }

        let dir = to_src / dist;
        // Blend smoothly from centered to full stereo between 0.08 m and 1.1 m
        let stereo_blend = ((dist - 0.08) / 1.02).clamp(0.0, 1.0);
        // Subtle 0.84 head-shadow factor keeps natural cross-ear realism on headphones
        let pan = (dir.dot(self.listener.right).clamp(-1.0, 1.0)) * stereo_blend * 0.84;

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
        let uw_coeff = one_pole_coeff(0.055, sr);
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

        // Precompute spatial stereo gains per active voice once per render block (~5-10 ms)
        let mut voice_gains_l = [0.0_f32; MAX_VOICES];
        let mut voice_gains_r = [0.0_f32; MAX_VOICES];
        for (i, v) in self.voices.iter().enumerate() {
            if !v.active {
                continue;
            }
            if v.spatial {
                let (gl, gr) = self.spatial_gains(v.world_pos);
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
            // Smooth master volume & underwater cutoff
            self.master_gain_smooth += master_coeff * (master_target - self.master_gain_smooth);
            if self.master_gain_smooth < 1e-6 && master_target == 0.0 {
                self.master_gain_smooth = 0.0;
            }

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

            // Smooth pause/resume gate (exact 0.0 once muted; freezes gameplay cursors immediately)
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

            // Subtle organic underwater ambience rumble when submerged (freezes silently when paused)
            if self.underwater_mix > 0.001 && self.pause_gain > 0.0 {
                let (amb_l, amb_r) = self.ambience.next_stereo(sr, &mut self.rng);
                let amb_gain = self.underwater_mix * 0.11;
                gp_l += amb_l * amb_gain;
                gp_r += amb_r * amb_gain;
            }

            // Filter gameplay bus through 2-pole Butterworth underwater low-pass
            let (filt_l, filt_r) = if self.pause_gain > 0.0 {
                let (fl, fr) = self.underwater_filter.process_stereo(gp_l, gp_r);
                let g = self.pause_gain * sfx_gain;
                let out_l = fl * g;
                let out_r = fr * g;
                block_gameplay_peak = block_gameplay_peak.max(out_l.abs().max(out_r.abs()));
                (out_l, out_r)
            } else {
                // Keep filter drained cleanly during pause silence
                self.underwater_filter.reset();
                (0.0, 0.0)
            };

            let mix_l = (filt_l + ui_l * sfx_gain) * self.master_gain_smooth;
            let mix_r = (filt_r + ui_r * sfx_gain) * self.master_gain_smooth;

            out[frame * 2] = soft_clip(mix_l);
            out[frame * 2 + 1] = soft_clip(mix_r);
        }

        self.had_gameplay_output = block_gameplay_peak > 1e-6;
    }
}
