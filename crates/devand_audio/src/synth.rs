use crate::dsp::{
    add_micro_room_warmth, dc_block, fade_edges, normalize_peak, BiquadCoeffs, BiquadFilter, Rng,
    BUTTERWORTH_Q,
};
use crate::material::SoundMaterial;
use std::f32::consts::{PI, TAU};

/// Number of organically distinct pre-synthesized variations per sound event.
pub const VARIANTS_PER_SOUND: usize = 4;

/// Every sound event synthesized and cached by [`SoundBank`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SoundId {
    BlockBreak(SoundMaterial),
    MicroBreak(SoundMaterial),
    BlockPlace(SoundMaterial),
    MicroPlace(SoundMaterial),
    Footstep(SoundMaterial),
    Land(SoundMaterial),
    BlockHit(SoundMaterial),
    Jump,
    WaterSplash,
    SwimStroke,
    UiClick,
    HotbarTick,
    InventoryOpen,
    InventoryClose,
    ItemPickup,
    ItemDrop,
}

impl SoundId {
    pub const COUNT: usize = SoundMaterial::COUNT * 7 + 9;

    #[inline]
    pub const fn index(self) -> usize {
        match self {
            Self::BlockBreak(m) => m.index(),
            Self::MicroBreak(m) => SoundMaterial::COUNT + m.index(),
            Self::BlockPlace(m) => SoundMaterial::COUNT * 2 + m.index(),
            Self::MicroPlace(m) => SoundMaterial::COUNT * 3 + m.index(),
            Self::Footstep(m) => SoundMaterial::COUNT * 4 + m.index(),
            Self::Land(m) => SoundMaterial::COUNT * 5 + m.index(),
            Self::BlockHit(m) => SoundMaterial::COUNT * 6 + m.index(),
            Self::Jump => SoundMaterial::COUNT * 7,
            Self::WaterSplash => SoundMaterial::COUNT * 7 + 1,
            Self::SwimStroke => SoundMaterial::COUNT * 7 + 2,
            Self::UiClick => SoundMaterial::COUNT * 7 + 3,
            Self::HotbarTick => SoundMaterial::COUNT * 7 + 4,
            Self::InventoryOpen => SoundMaterial::COUNT * 7 + 5,
            Self::InventoryClose => SoundMaterial::COUNT * 7 + 6,
            Self::ItemPickup => SoundMaterial::COUNT * 7 + 7,
            Self::ItemDrop => SoundMaterial::COUNT * 7 + 8,
        }
    }

    #[inline]
    pub const fn is_ui(self) -> bool {
        matches!(
            self,
            Self::UiClick | Self::HotbarTick | Self::InventoryOpen | Self::InventoryClose
        )
    }

    /// Lists every `SoundId` variant for exhaustive synthesis and verification.
    pub fn all() -> Vec<Self> {
        let mut list = Vec::with_capacity(Self::COUNT);
        for m in SoundMaterial::ALL {
            list.push(Self::BlockBreak(m));
        }
        for m in SoundMaterial::ALL {
            list.push(Self::MicroBreak(m));
        }
        for m in SoundMaterial::ALL {
            list.push(Self::BlockPlace(m));
        }
        for m in SoundMaterial::ALL {
            list.push(Self::MicroPlace(m));
        }
        for m in SoundMaterial::ALL {
            list.push(Self::Footstep(m));
        }
        for m in SoundMaterial::ALL {
            list.push(Self::Land(m));
        }
        for m in SoundMaterial::ALL {
            list.push(Self::BlockHit(m));
        }
        list.push(Self::Jump);
        list.push(Self::WaterSplash);
        list.push(Self::SwimStroke);
        list.push(Self::UiClick);
        list.push(Self::HotbarTick);
        list.push(Self::InventoryOpen);
        list.push(Self::InventoryClose);
        list.push(Self::ItemPickup);
        list.push(Self::ItemDrop);
        debug_assert_eq!(list.len(), Self::COUNT);
        list
    }
}

/// Cached mono PCM clip synthesized at the engine's native sample rate.
#[derive(Debug, Clone)]
pub struct SoundClip {
    pub samples: Vec<f32>,
    pub sample_rate: u32,
}

impl SoundClip {
    /// Linearly interpolated fractional sample lookup for pitch-shifted playback.
    #[inline]
    pub fn sample_linear(&self, pos: f64) -> f32 {
        if pos < 0.0 || self.samples.is_empty() {
            return 0.0;
        }
        let i0 = pos as usize;
        if i0 >= self.samples.len() {
            return 0.0;
        }
        let frac = (pos - i0 as f64) as f32;
        let s0 = self.samples[i0];
        let s1 = self.samples.get(i0 + 1).copied().unwrap_or(0.0);
        s0 + (s1 - s0) * frac
    }

    pub fn peak(&self) -> f32 {
        self.samples
            .iter()
            .fold(0.0_f32, |acc, &s| acc.max(s.abs()))
    }

    pub fn rms(&self) -> f32 {
        if self.samples.is_empty() {
            return 0.0;
        }
        let energy: f32 = self.samples.iter().map(|&s| s * s).sum();
        (energy / self.samples.len() as f32).sqrt()
    }
}

/// Complete pre-synthesized Foley library cached in memory at startup.
#[derive(Debug, Clone)]
pub struct SoundBank {
    sample_rate: u32,
    clips: Vec<[SoundClip; VARIANTS_PER_SOUND]>,
}

impl SoundBank {
    pub fn synthesize(sample_rate: u32) -> Self {
        let sr = sample_rate.clamp(8_000, 192_000);
        let mut clips = Vec::with_capacity(SoundId::COUNT);
        for id in SoundId::all() {
            let base_seed = (id.index() as u64).wrapping_mul(0x9E37_79B9) ^ 0x5445_5353_4552_4132;
            let v0 = synthesize_clip(id, sr, base_seed ^ 0x1357_9BDF);
            let v1 = synthesize_clip(id, sr, base_seed ^ 0x2468_ACE1);
            let v2 = synthesize_clip(id, sr, base_seed ^ 0x369C_F258);
            let v3 = synthesize_clip(id, sr, base_seed ^ 0x48AD_15B7);
            clips.push([v0, v1, v2, v3]);
        }
        Self {
            sample_rate: sr,
            clips,
        }
    }

    #[inline]
    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    #[inline]
    pub fn get(&self, id: SoundId, variant: usize) -> &SoundClip {
        &self.clips[id.index()][variant % VARIANTS_PER_SOUND]
    }
}

#[derive(Clone, Copy)]
enum FilterKind {
    LowPass,
    BandPass,
}

fn new_buf(sr: u32, dur_sec: f32) -> Vec<f32> {
    let n = ((dur_sec * sr as f32).round() as usize).max(64);
    vec![0.0_f32; n]
}

/// Applies a warm 2-pole Butterworth low-pass filter in-place across a finished clip
/// so harsh high-frequency digital edges and synthetic sheen are always tamed.
fn apply_warm_lowpass(buf: &mut [f32], sr: f32, cutoff_hz: f32) {
    let coeffs = BiquadCoeffs::lowpass(sr, cutoff_hz, BUTTERWORTH_Q);
    let mut lpf = BiquadFilter::default();
    for s in buf.iter_mut() {
        *s = lpf.process(*s, &coeffs);
    }
}

/// Adds a heavily damped, grounded physical body thump (low-frequency pitch drop).
#[allow(clippy::too_many_arguments)]
fn add_body_thump(
    buf: &mut [f32],
    sr: f32,
    start_sec: f32,
    dur_sec: f32,
    f_start: f32,
    f_end: f32,
    decay_rate: f32,
    gain: f32,
) {
    let start = (start_sec * sr) as usize;
    let count = (dur_sec * sr) as usize;
    let end = (start + count).min(buf.len());
    if start >= end {
        return;
    }
    let mut phase = 0.0_f32;
    let attack = (0.0022 * sr).max(1.0);
    for (idx, slot) in buf[start..end].iter_mut().enumerate() {
        let t = idx as f32 / sr;
        let u = idx as f32 / count.max(1) as f32;
        let freq = f_end + (f_start - f_end) * (-u * 8.5).exp();
        phase += TAU * freq / sr;
        let env = (idx as f32 / attack).min(1.0) * (-t * decay_rate).exp();
        let body = phase.sin() + 0.12 * (2.0 * phase).sin();
        *slot += body * env * gain;
    }
}

/// Adds a short, heavily damped hollow wood or thick-glass cavity resonance.
/// Kept strictly fast-decaying and low-frequency so it feels tactile, never bell-like.
#[allow(clippy::too_many_arguments)]
fn add_damped_cavity(
    buf: &mut [f32],
    sr: f32,
    start_sec: f32,
    dur_sec: f32,
    freq: f32,
    decay_rate: f32,
    gain: f32,
    phase_offset: f32,
) {
    let start = (start_sec * sr) as usize;
    let count = (dur_sec * sr) as usize;
    let end = (start + count).min(buf.len());
    if start >= end {
        return;
    }
    let attack = (0.0014 * sr).max(1.0);
    let w = TAU * freq / sr;
    for (idx, slot) in buf[start..end].iter_mut().enumerate() {
        let t = idx as f32 / sr;
        let env = (idx as f32 / attack).min(1.0) * (-t * decay_rate).exp();
        *slot += (w * idx as f32 + phase_offset).sin() * env * gain;
    }
}

/// Adds a natural low-Q filtered noise texture burst (soil, grit, leaves, cloth, foam).
#[allow(clippy::too_many_arguments)]
fn add_noise_texture(
    buf: &mut [f32],
    sr: f32,
    start_sec: f32,
    dur_sec: f32,
    kind: FilterKind,
    freq: f32,
    q: f32,
    attack_sec: f32,
    decay_rate: f32,
    gain: f32,
    rng: &mut Rng,
) {
    let start = (start_sec * sr) as usize;
    let count = (dur_sec * sr) as usize;
    let end = (start + count).min(buf.len());
    if start >= end {
        return;
    }
    let coeffs = match kind {
        FilterKind::LowPass => BiquadCoeffs::lowpass(sr, freq, q),
        FilterKind::BandPass => BiquadCoeffs::bandpass(sr, freq, q),
    };
    let mut filter = BiquadFilter::default();
    let attack = (attack_sec * sr).max(1.0);

    for (idx, slot) in buf[start..end].iter_mut().enumerate() {
        let t = idx as f32 / sr;
        let env = (idx as f32 / attack).min(1.0) * (-t * decay_rate).exp();
        let n = filter.process(rng.next_tri(), &coeffs);
        *slot += n * env * gain;
    }
}

/// Adds a smooth swept-bandpass noise brush (cloth satchel rustle, leaf swish, water pull).
/// Zero sinusoidal tones — 100% organic filtered airflow / texture.
#[allow(clippy::too_many_arguments)]
fn add_swept_noise(
    buf: &mut [f32],
    sr: f32,
    start_sec: f32,
    dur_sec: f32,
    f_start: f32,
    f_end: f32,
    q: f32,
    gain: f32,
    rng: &mut Rng,
) {
    let start = (start_sec * sr) as usize;
    let count = (dur_sec * sr) as usize;
    let end = (start + count).min(buf.len());
    if start >= end {
        return;
    }
    let mut filter = BiquadFilter::default();
    let mut coeffs = BiquadCoeffs::bandpass(sr, f_start, q);
    for (idx, slot) in buf[start..end].iter_mut().enumerate() {
        let u = idx as f32 / count.max(1) as f32;
        if (idx & 7) == 0 {
            let fc = f_start + (f_end - f_start) * u;
            coeffs = BiquadCoeffs::bandpass(sr, fc, q);
        }
        let env = (PI * u.powf(0.75)).sin().powf(1.35);
        *slot += filter.process(rng.next_tri(), &coeffs) * env * gain;
    }
}

/// Adds a subtle, muted low-mid liquid gurgle droplet (warm & understated, never arcade).
#[allow(clippy::too_many_arguments)]
fn add_soft_gurgle(
    buf: &mut [f32],
    sr: f32,
    start_sec: f32,
    dur_sec: f32,
    f_start: f32,
    f_end: f32,
    gain: f32,
) {
    let start = (start_sec * sr) as usize;
    let count = (dur_sec * sr) as usize;
    let end = (start + count).min(buf.len());
    if start >= end {
        return;
    }
    let ratio = (f_end / f_start.max(60.0)).clamp(0.5, 2.1);
    let mut phase = 0.0_f32;
    for (idx, slot) in buf[start..end].iter_mut().enumerate() {
        let u = idx as f32 / count.max(1) as f32;
        let freq = f_start * ratio.powf(u);
        phase += TAU * freq / sr;
        let env = (PI * u.powf(0.7)).sin().powf(1.6);
        *slot += phase.sin() * env * gain;
    }
}

/// Scatters short, low-Q organic micro-grains across a time window (soil clods, dry gravel, wood fibers, leaves).
#[allow(clippy::too_many_arguments)]
fn add_granular_scatter(
    buf: &mut [f32],
    sr: f32,
    grains: usize,
    win_start: f32,
    win_end: f32,
    min_hz: f32,
    max_hz: f32,
    q: f32,
    grain_dur: f32,
    gain: f32,
    rng: &mut Rng,
) {
    for g in 0..grains {
        let frac = (g as f32 + rng.next_f32() * 0.72) / grains.max(1) as f32;
        let start = win_start + (win_end - win_start) * frac.clamp(0.0, 1.0);
        let freq = rng.range(min_hz, max_hz);
        let amp = gain * rng.range(0.55, 1.05) * (1.0 - 0.50 * frac);
        add_noise_texture(
            buf,
            sr,
            start,
            grain_dur * rng.range(0.75, 1.3),
            FilterKind::BandPass,
            freq,
            q,
            0.0014,
            1.0 / (grain_dur * 0.35).max(0.003),
            amp,
            rng,
        );
    }
}

/// Master clip synthesizer dispatching each [`SoundId`] to warm, grounded, organic Foley.
fn synthesize_clip(id: SoundId, sample_rate: u32, seed: u64) -> SoundClip {
    let mut rng = Rng::new(seed);
    let sr = sample_rate as f32;

    let (mut buf, peak_target, room_wet, warm_lpf_hz) = match id {
        SoundId::BlockBreak(mat) => synth_break(mat, sample_rate, false, &mut rng),
        SoundId::MicroBreak(mat) => synth_break(mat, sample_rate, true, &mut rng),
        SoundId::BlockPlace(mat) => synth_place(mat, sample_rate, false, &mut rng),
        SoundId::MicroPlace(mat) => synth_place(mat, sample_rate, true, &mut rng),
        SoundId::Footstep(mat) => synth_footstep(mat, sample_rate, &mut rng),
        SoundId::Land(mat) => synth_land(mat, sample_rate, &mut rng),
        SoundId::BlockHit(mat) => synth_block_hit(mat, sample_rate, &mut rng),
        SoundId::Jump => synth_jump(sample_rate, &mut rng),
        SoundId::WaterSplash => synth_water_splash(sample_rate, &mut rng),
        SoundId::SwimStroke => synth_swim_stroke(sample_rate, &mut rng),
        SoundId::UiClick => synth_ui_click(sample_rate, &mut rng),
        SoundId::HotbarTick => synth_hotbar_tick(sample_rate, &mut rng),
        SoundId::InventoryOpen => synth_inventory_toggle(sample_rate, true, &mut rng),
        SoundId::InventoryClose => synth_inventory_toggle(sample_rate, false, &mut rng),
        SoundId::ItemPickup => synth_item_pickup(sample_rate, &mut rng),
        SoundId::ItemDrop => synth_item_drop(sample_rate, &mut rng),
    };

    if room_wet > 0.0 {
        add_micro_room_warmth(&mut buf, sr, room_wet);
    }
    apply_warm_lowpass(&mut buf, sr, warm_lpf_hz);
    dc_block(&mut buf, sr);

    // Tailored silky boundary envelopes: extra-smooth onset/release on footsteps, water wade,
    // and swim strokes so continuous traversal stays calm and non-fatiguing over long sessions.
    let (fin_sec, fout_sec) = match id {
        SoundId::SwimStroke => (0.016, 0.038),
        SoundId::Footstep(SoundMaterial::Water) => (0.008, 0.026),
        SoundId::Footstep(_) => (0.004, 0.018),
        SoundId::WaterSplash => (0.006, 0.032),
        SoundId::InventoryOpen | SoundId::InventoryClose => (0.008, 0.022),
        _ => (0.0012, 0.010),
    };
    let fin = ((fin_sec * sr) as usize).max(6);
    let fout = ((fout_sec * sr) as usize).max(28);
    fade_edges(&mut buf, fin, fout);
    normalize_peak(&mut buf, peak_target);

    SoundClip {
        samples: buf,
        sample_rate,
    }
}

fn synth_break(
    mat: SoundMaterial,
    sample_rate: u32,
    is_micro: bool,
    rng: &mut Rng,
) -> (Vec<f32>, f32, f32, f32) {
    let sr = sample_rate as f32;
    let p_mul = if is_micro {
        rng.range(1.22, 1.34)
    } else {
        rng.range(0.95, 1.05)
    };

    match mat {
        SoundMaterial::Grass => {
            let dur = if is_micro { 0.12 } else { 0.19 };
            let mut buf = new_buf(sample_rate, dur);
            // Warm damp soil root thump
            add_body_thump(
                &mut buf,
                sr,
                0.0,
                dur * 0.60,
                108.0 * p_mul,
                46.0 * p_mul,
                if is_micro { 48.0 } else { 30.0 },
                0.78,
            );
            // Organic turf tear (low-Q mid + warm airy brush)
            add_noise_texture(
                &mut buf,
                sr,
                0.002,
                dur * 0.72,
                FilterKind::BandPass,
                1_280.0 * p_mul,
                0.95,
                0.004,
                if is_micro { 38.0 } else { 22.0 },
                0.76,
                rng,
            );
            add_noise_texture(
                &mut buf,
                sr,
                0.006,
                dur * 0.80,
                FilterKind::BandPass,
                2_650.0 * p_mul,
                1.0,
                0.008,
                if is_micro { 42.0 } else { 24.0 },
                0.38,
                rng,
            );
            // Soft torn root/blade micro-grains
            add_granular_scatter(
                &mut buf,
                sr,
                if is_micro { 4 } else { 6 },
                0.006,
                dur * 0.65,
                1_100.0 * p_mul,
                3_200.0 * p_mul,
                1.4,
                0.022,
                0.32,
                rng,
            );
            (buf, if is_micro { 0.68 } else { 0.78 }, 0.08, 4_600.0)
        }

        SoundMaterial::Dirt => {
            let dur = if is_micro { 0.12 } else { 0.21 };
            let mut buf = new_buf(sample_rate, dur);
            // Deep earthy loam thump
            add_body_thump(
                &mut buf,
                sr,
                0.0,
                dur * 0.60,
                98.0 * p_mul,
                42.0 * p_mul,
                if is_micro { 46.0 } else { 26.0 },
                0.86,
            );
            // Dense matte soil crunch
            add_noise_texture(
                &mut buf,
                sr,
                0.001,
                dur * 0.74,
                FilterKind::BandPass,
                520.0 * p_mul,
                0.95,
                0.003,
                if is_micro { 36.0 } else { 20.0 },
                0.82,
                rng,
            );
            // Dry crumbling loam clods
            add_granular_scatter(
                &mut buf,
                sr,
                if is_micro { 5 } else { 10 },
                0.004,
                dur * 0.75,
                280.0 * p_mul,
                1_350.0 * p_mul,
                1.5,
                0.024,
                0.48,
                rng,
            );
            (buf, if is_micro { 0.68 } else { 0.80 }, 0.08, 3_600.0)
        }

        SoundMaterial::Stone => {
            // Gritty dry mineral scrape + damped limestone crack + falling gravel (zero ringing sine!)
            let dur = if is_micro { 0.13 } else { 0.22 };
            let mut buf = new_buf(sample_rate, dur);
            // Heavy dry rock body thud
            add_body_thump(
                &mut buf,
                sr,
                0.0,
                dur * 0.45,
                152.0 * p_mul,
                62.0 * p_mul,
                if is_micro { 54.0 } else { 38.0 },
                0.80,
            );
            // Crisp dry fracture crack (wideband matte impact, NOT a bell)
            add_noise_texture(
                &mut buf,
                sr,
                0.0,
                0.036,
                FilterKind::BandPass,
                1_950.0 * p_mul,
                0.85,
                0.0007,
                82.0,
                0.95,
                rng,
            );
            // Dry mineral grit & masonry crunch
            add_noise_texture(
                &mut buf,
                sr,
                0.004,
                dur * 0.68,
                FilterKind::BandPass,
                980.0 * p_mul,
                0.95,
                0.002,
                if is_micro { 34.0 } else { 22.0 },
                0.76,
                rng,
            );
            // Tumbling dry limestone pebbles & dust
            add_granular_scatter(
                &mut buf,
                sr,
                if is_micro { 5 } else { 9 },
                0.010,
                dur * 0.80,
                780.0 * p_mul,
                2_950.0 * p_mul,
                1.6,
                0.020,
                0.48,
                rng,
            );
            (buf, if is_micro { 0.72 } else { 0.82 }, 0.12, 4_500.0)
        }

        SoundMaterial::Wood => {
            // Natural dry hollow wood knock with short decay + dry fibrous timber snap
            let dur = if is_micro { 0.12 } else { 0.19 };
            let mut buf = new_buf(sample_rate, dur);
            let f1 = rng.range(192.0, 222.0) * p_mul;
            let f2 = rng.range(430.0, 485.0) * p_mul;
            // Short, heavily damped hollow timber cavity (dies quickly, zero musical ring)
            add_damped_cavity(&mut buf, sr, 0.0, 0.085, f1, 56.0, 0.68, 0.0);
            add_damped_cavity(&mut buf, sr, 0.0, 0.065, f2, 74.0, 0.36, 0.5);
            add_body_thump(&mut buf, sr, 0.0, 0.075, 138.0 * p_mul, 76.0, 44.0, 0.52);
            // Dry wood grain fracture & staggered fibrous splinters
            add_noise_texture(
                &mut buf,
                sr,
                0.0,
                0.048,
                FilterKind::BandPass,
                1_250.0 * p_mul,
                1.1,
                0.0009,
                62.0,
                0.78,
                rng,
            );
            add_granular_scatter(
                &mut buf,
                sr,
                if is_micro { 3 } else { 6 },
                0.006,
                dur * 0.62,
                820.0 * p_mul,
                2_650.0 * p_mul,
                1.5,
                0.018,
                0.46,
                rng,
            );
            (buf, if is_micro { 0.70 } else { 0.80 }, 0.10, 4_100.0)
        }

        SoundMaterial::Foliage => {
            // Pure breezy soft leaf rustle + subtle dry twig noise snap (zero tonal sine)
            let dur = if is_micro { 0.11 } else { 0.18 };
            let mut buf = new_buf(sample_rate, dur);
            add_swept_noise(
                &mut buf,
                sr,
                0.0,
                dur * 0.88,
                1_650.0,
                2_850.0,
                0.95,
                0.72,
                rng,
            );
            add_noise_texture(
                &mut buf,
                sr,
                0.004,
                dur * 0.80,
                FilterKind::BandPass,
                3_350.0,
                1.0,
                0.010,
                22.0,
                0.46,
                rng,
            );
            // Subtle dry green twig snap (filtered noise, no ringing tone)
            add_noise_texture(
                &mut buf,
                sr,
                0.005,
                0.022,
                FilterKind::BandPass,
                1_520.0,
                1.4,
                0.0008,
                135.0,
                0.42,
                rng,
            );
            add_granular_scatter(
                &mut buf,
                sr,
                if is_micro { 4 } else { 7 },
                0.008,
                dur * 0.78,
                1_800.0,
                4_300.0,
                1.4,
                0.022,
                0.34,
                rng,
            );
            (buf, if is_micro { 0.62 } else { 0.70 }, 0.06, 5_200.0)
        }

        SoundMaterial::CrystalAmber => {
            // Warm, realistic hollow glass-and-iron thud + heavily damped woody-glass crunch
            // ZERO bell arpeggios, ZERO high-Q jackpot pings!
            let dur = if is_micro { 0.11 } else { 0.16 };
            let mut buf = new_buf(sample_rate, dur);
            // Solid wrought-iron & lantern base thud
            add_body_thump(&mut buf, sr, 0.0, 0.075, 185.0 * p_mul, 84.0, 44.0, 0.76);
            // Short, heavily damped warm hollow glass-jar resonance (dies inside ~90 ms)
            let glass_body = rng.range(410.0, 465.0) * if is_micro { 1.18 } else { 1.0 };
            add_damped_cavity(&mut buf, sr, 0.0, 0.095, glass_body, 54.0, 0.34, 0.0);
            add_damped_cavity(
                &mut buf,
                sr,
                0.0,
                0.070,
                glass_body * 1.62,
                72.0,
                0.18,
                0.7,
            );
            // Matte thick-amber glass crackle & fracture texture (low-Q filtered noise)
            add_noise_texture(
                &mut buf,
                sr,
                0.0,
                0.045,
                FilterKind::BandPass,
                1_480.0 * p_mul,
                1.0,
                0.0009,
                64.0,
                0.72,
                rng,
            );
            add_granular_scatter(
                &mut buf,
                sr,
                if is_micro { 4 } else { 6 },
                0.006,
                dur * 0.68,
                1_250.0,
                3_100.0,
                1.7,
                0.018,
                0.42,
                rng,
            );
            (buf, if is_micro { 0.68 } else { 0.76 }, 0.10, 3_600.0)
        }

        SoundMaterial::Water => {
            // Organic warm water splash & swish (muted natural liquid, zero cartoon bleeps)
            let dur = if is_micro { 0.14 } else { 0.24 };
            let mut buf = new_buf(sample_rate, dur);
            add_body_thump(&mut buf, sr, 0.0, 0.085, 112.0, 50.0, 30.0, 0.45);
            add_swept_noise(&mut buf, sr, 0.0, dur * 0.85, 520.0, 1_450.0, 0.85, 0.74, rng);
            add_noise_texture(
                &mut buf,
                sr,
                0.006,
                dur * 0.78,
                FilterKind::BandPass,
                1_680.0,
                0.95,
                0.012,
                17.0,
                0.44,
                rng,
            );
            let drops = if is_micro { 2 } else { 3 };
            for i in 0..drops {
                let start = 0.012 + i as f32 * 0.042 + rng.range(0.0, 0.014);
                let f0 = rng.range(230.0, 360.0);
                add_soft_gurgle(&mut buf, sr, start, 0.042, f0, f0 * 1.65, 0.20);
            }
            (buf, 0.72, 0.10, 3_600.0)
        }
    }
}

fn synth_place(
    mat: SoundMaterial,
    sample_rate: u32,
    is_micro: bool,
    rng: &mut Rng,
) -> (Vec<f32>, f32, f32, f32) {
    let sr = sample_rate as f32;
    let p_mul = if is_micro { 1.24 } else { 1.0 };

    match mat {
        SoundMaterial::Grass => {
            let dur = if is_micro { 0.08 } else { 0.115 };
            let mut buf = new_buf(sample_rate, dur);
            add_body_thump(&mut buf, sr, 0.0, 0.075, 122.0 * p_mul, 54.0, 40.0, 0.84);
            add_noise_texture(
                &mut buf,
                sr,
                0.001,
                0.068,
                FilterKind::BandPass,
                1_080.0 * p_mul,
                1.0,
                0.003,
                38.0,
                0.52,
                rng,
            );
            (buf, 0.72, 0.06, 3_800.0)
        }
        SoundMaterial::Dirt => {
            let dur = if is_micro { 0.08 } else { 0.115 };
            let mut buf = new_buf(sample_rate, dur);
            add_body_thump(&mut buf, sr, 0.0, 0.080, 110.0 * p_mul, 48.0, 38.0, 0.88);
            add_noise_texture(
                &mut buf,
                sr,
                0.001,
                0.065,
                FilterKind::LowPass,
                780.0 * p_mul,
                BUTTERWORTH_Q,
                0.002,
                40.0,
                0.56,
                rng,
            );
            add_granular_scatter(
                &mut buf, sr, 3, 0.004, 0.048, 360.0, 960.0, 1.5, 0.016, 0.26, rng,
            );
            (buf, 0.74, 0.06, 3_200.0)
        }
        SoundMaterial::Stone => {
            // Solid weighted matte masonry clack — zero ring!
            let dur = if is_micro { 0.075 } else { 0.11 };
            let mut buf = new_buf(sample_rate, dur);
            add_body_thump(&mut buf, sr, 0.0, 0.070, 168.0 * p_mul, 72.0, 48.0, 0.86);
            add_damped_cavity(&mut buf, sr, 0.0, 0.042, rng.range(430.0, 510.0) * p_mul, 96.0, 0.20, 0.0);
            add_noise_texture(
                &mut buf,
                sr,
                0.0,
                0.032,
                FilterKind::BandPass,
                1_380.0 * p_mul,
                1.0,
                0.0006,
                88.0,
                0.72,
                rng,
            );
            (buf, 0.76, 0.10, 3_800.0)
        }
        SoundMaterial::Wood => {
            // Warm, short, dry timber knock
            let dur = if is_micro { 0.08 } else { 0.115 };
            let mut buf = new_buf(sample_rate, dur);
            let f1 = rng.range(205.0, 238.0) * p_mul;
            let f2 = rng.range(455.0, 510.0) * p_mul;
            add_damped_cavity(&mut buf, sr, 0.0, 0.075, f1, 62.0, 0.74, 0.0);
            add_damped_cavity(&mut buf, sr, 0.0, 0.052, f2, 86.0, 0.34, 0.5);
            add_body_thump(&mut buf, sr, 0.0, 0.060, 148.0 * p_mul, 82.0, 52.0, 0.50);
            add_noise_texture(
                &mut buf,
                sr,
                0.0,
                0.026,
                FilterKind::BandPass,
                1_280.0 * p_mul,
                1.2,
                0.0007,
                110.0,
                0.44,
                rng,
            );
            (buf, 0.76, 0.09, 3_600.0)
        }
        SoundMaterial::Foliage => {
            // Soft brushy plant tuck
            let dur = if is_micro { 0.085 } else { 0.12 };
            let mut buf = new_buf(sample_rate, dur);
            add_body_thump(&mut buf, sr, 0.0, 0.050, 130.0, 68.0, 54.0, 0.34);
            add_swept_noise(&mut buf, sr, 0.0, dur * 0.85, 1_400.0, 2_300.0, 0.95, 0.68, rng);
            (buf, 0.64, 0.05, 4_200.0)
        }
        SoundMaterial::CrystalAmber => {
            // Warm grounded iron-and-glass set-down thud (heavily damped woody-glass resonance, ZERO ping!)
            let dur = if is_micro { 0.085 } else { 0.12 };
            let mut buf = new_buf(sample_rate, dur);
            add_body_thump(&mut buf, sr, 0.0, 0.065, 162.0 * p_mul, 76.0, 50.0, 0.80);
            let f = rng.range(385.0, 435.0) * p_mul;
            add_damped_cavity(&mut buf, sr, 0.0, 0.080, f, 64.0, 0.34, 0.0);
            add_damped_cavity(&mut buf, sr, 0.0, 0.055, f * 1.56, 86.0, 0.16, 0.6);
            add_noise_texture(
                &mut buf,
                sr,
                0.0,
                0.030,
                FilterKind::BandPass,
                1_120.0 * p_mul,
                1.05,
                0.0008,
                82.0,
                0.48,
                rng,
            );
            (buf, 0.72, 0.08, 3_200.0)
        }
        SoundMaterial::Water => {
            // Warm pouring swish & soft plop
            let dur = if is_micro { 0.11 } else { 0.16 };
            let mut buf = new_buf(sample_rate, dur);
            add_swept_noise(&mut buf, sr, 0.0, dur * 0.82, 480.0, 1_220.0, 0.9, 0.68, rng);
            add_soft_gurgle(&mut buf, sr, 0.008, 0.048, 250.0, 480.0, 0.34);
            (buf, 0.68, 0.08, 3_200.0)
        }
    }
}

fn synth_footstep(
    mat: SoundMaterial,
    sample_rate: u32,
    rng: &mut Rng,
) -> (Vec<f32>, f32, f32, f32) {
    let sr = sample_rate as f32;
    let p_var = rng.range(0.94, 1.07);
    match mat {
        SoundMaterial::Grass => {
            // 2-stage heel-cushion + soft toe-roll turf brush
            let mut buf = new_buf(sample_rate, 0.13);
            add_body_thump(&mut buf, sr, 0.0, 0.058, 96.0 * p_var, 44.0, 44.0, 0.62);
            add_body_thump(&mut buf, sr, 0.024, 0.044, 82.0 * p_var, 40.0, 56.0, 0.30);
            add_swept_noise(
                &mut buf,
                sr,
                0.004,
                0.098,
                1_220.0 * p_var,
                1_980.0 * p_var,
                0.90,
                0.50,
                rng,
            );
            (buf, 0.46, 0.05, 3_050.0)
        }
        SoundMaterial::Dirt => {
            // Heel plant + toe soil roll crunch
            let mut buf = new_buf(sample_rate, 0.13);
            add_body_thump(&mut buf, sr, 0.0, 0.062, 94.0 * p_var, 42.0, 42.0, 0.68);
            add_body_thump(&mut buf, sr, 0.025, 0.042, 80.0 * p_var, 38.0, 58.0, 0.32);
            add_noise_texture(
                &mut buf,
                sr,
                0.003,
                0.084,
                FilterKind::BandPass,
                620.0 * p_var,
                0.95,
                0.008,
                31.0,
                0.54,
                rng,
            );
            add_granular_scatter(
                &mut buf,
                sr,
                5,
                0.010,
                0.082,
                380.0 * p_var,
                1_340.0 * p_var,
                1.45,
                0.018,
                0.30,
                rng,
            );
            (buf, 0.48, 0.05, 2_850.0)
        }
        SoundMaterial::Stone => {
            // Crisp heel-toe boot tap on quarry stone (zero metallic ring)
            let mut buf = new_buf(sample_rate, 0.105);
            add_body_thump(&mut buf, sr, 0.0, 0.046, 138.0 * p_var, 62.0, 58.0, 0.68);
            add_body_thump(&mut buf, sr, 0.022, 0.034, 118.0 * p_var, 56.0, 74.0, 0.34);
            add_noise_texture(
                &mut buf,
                sr,
                0.001,
                0.040,
                FilterKind::BandPass,
                1_340.0 * p_var,
                0.95,
                0.0025,
                70.0,
                0.54,
                rng,
            );
            add_granular_scatter(&mut buf, sr, 2, 0.018, 0.052, 900.0, 2_100.0, 1.5, 0.014, 0.22, rng);
            (buf, 0.48, 0.08, 3_050.0)
        }
        SoundMaterial::Wood => {
            // Warm hollow oak plank heel-toe step
            let mut buf = new_buf(sample_rate, 0.115);
            let f1 = rng.range(156.0, 186.0);
            add_damped_cavity(&mut buf, sr, 0.0, 0.070, f1, 54.0, 0.70, 0.0);
            add_damped_cavity(&mut buf, sr, 0.0, 0.048, f1 * 2.12, 80.0, 0.24, 0.4);
            add_damped_cavity(&mut buf, sr, 0.024, 0.052, f1 * 0.94, 68.0, 0.34, 0.8);
            add_noise_texture(
                &mut buf,
                sr,
                0.003,
                0.044,
                FilterKind::BandPass,
                920.0 * p_var,
                1.05,
                0.005,
                60.0,
                0.36,
                rng,
            );
            (buf, 0.48, 0.08, 2_800.0)
        }
        SoundMaterial::Foliage => {
            // Soft leafy woodland brush
            let mut buf = new_buf(sample_rate, 0.125);
            add_swept_noise(
                &mut buf,
                sr,
                0.0,
                0.105,
                1_500.0 * p_var,
                2_450.0 * p_var,
                0.92,
                0.56,
                rng,
            );
            add_granular_scatter(
                &mut buf,
                sr,
                4,
                0.010,
                0.082,
                1_550.0,
                3_400.0,
                1.35,
                0.022,
                0.26,
                rng,
            );
            (buf, 0.40, 0.05, 3_800.0)
        }
        SoundMaterial::CrystalAmber => {
            // Soft muted boot tap on iron/thick glass (zero bell!)
            let mut buf = new_buf(sample_rate, 0.102);
            add_body_thump(&mut buf, sr, 0.0, 0.048, 144.0 * p_var, 68.0, 58.0, 0.64);
            add_damped_cavity(
                &mut buf,
                sr,
                0.0,
                0.052,
                rng.range(405.0, 460.0),
                80.0,
                0.20,
                0.0,
            );
            add_noise_texture(
                &mut buf,
                sr,
                0.001,
                0.034,
                FilterKind::BandPass,
                1_120.0 * p_var,
                1.0,
                0.003,
                78.0,
                0.44,
                rng,
            );
            (buf, 0.44, 0.07, 2_750.0)
        }
        SoundMaterial::Water => {
            // Silky shallow wade swish with smooth liquid bloom
            let mut buf = new_buf(sample_rate, 0.165);
            add_swept_noise(
                &mut buf,
                sr,
                0.0,
                0.145,
                520.0 * p_var,
                1_320.0 * p_var,
                0.85,
                0.62,
                rng,
            );
            add_swept_noise(
                &mut buf,
                sr,
                0.018,
                0.120,
                1_150.0 * p_var,
                640.0 * p_var,
                0.95,
                0.34,
                rng,
            );
            add_soft_gurgle(&mut buf, sr, 0.020, 0.046, 250.0 * p_var, 470.0 * p_var, 0.18);
            (buf, 0.50, 0.08, 3_000.0)
        }
    }
}

/// Tactile progressive mining tap (`BlockHit`) tailored to each material — crisp, dry, and
/// designed to climb naturally in pitch (`0.94 -> 1.10`) as mining progress nears `1.0`.
fn synth_block_hit(
    mat: SoundMaterial,
    sample_rate: u32,
    rng: &mut Rng,
) -> (Vec<f32>, f32, f32, f32) {
    let sr = sample_rate as f32;
    let p_var = rng.range(0.95, 1.06);

    match mat {
        SoundMaterial::Stone => {
            // Crisp chisel-on-stone clink + dry rocky grit scrape (warm & tactile, zero bell)
            let mut buf = new_buf(sample_rate, 0.088);
            add_body_thump(&mut buf, sr, 0.0, 0.048, 178.0 * p_var, 76.0, 62.0, 0.74);
            add_damped_cavity(&mut buf, sr, 0.0, 0.038, rng.range(520.0, 620.0) * p_var, 115.0, 0.24, 0.0);
            add_noise_texture(
                &mut buf,
                sr,
                0.0,
                0.026,
                FilterKind::BandPass,
                2_050.0 * p_var,
                1.05,
                0.0005,
                110.0,
                0.88,
                rng,
            );
            add_granular_scatter(&mut buf, sr, 4, 0.005, 0.056, 950.0, 2_850.0, 1.6, 0.015, 0.38, rng);
            (buf, 0.70, 0.08, 4_400.0)
        }
        SoundMaterial::Wood => {
            // Resonant dry axe-on-oak thock + fibrous timber bite
            let mut buf = new_buf(sample_rate, 0.090);
            let f1 = rng.range(210.0, 244.0);
            add_damped_cavity(&mut buf, sr, 0.0, 0.068, f1, 66.0, 0.78, 0.0);
            add_damped_cavity(&mut buf, sr, 0.0, 0.046, f1 * 2.15, 92.0, 0.34, 0.5);
            add_body_thump(&mut buf, sr, 0.0, 0.054, 152.0 * p_var, 82.0, 56.0, 0.56);
            add_noise_texture(
                &mut buf,
                sr,
                0.0,
                0.028,
                FilterKind::BandPass,
                1_380.0 * p_var,
                1.2,
                0.0007,
                105.0,
                0.56,
                rng,
            );
            (buf, 0.68, 0.08, 3_900.0)
        }
        SoundMaterial::Dirt => {
            // Compact shovel/hand soil bite + dry loam crumbs
            let mut buf = new_buf(sample_rate, 0.090);
            add_body_thump(&mut buf, sr, 0.0, 0.058, 112.0 * p_var, 48.0, 48.0, 0.80);
            add_noise_texture(
                &mut buf,
                sr,
                0.001,
                0.052,
                FilterKind::BandPass,
                640.0 * p_var,
                0.95,
                0.002,
                46.0,
                0.64,
                rng,
            );
            add_granular_scatter(&mut buf, sr, 4, 0.005, 0.058, 340.0, 1_220.0, 1.5, 0.016, 0.36, rng);
            (buf, 0.66, 0.06, 3_400.0)
        }
        SoundMaterial::Grass => {
            // Crisp turf shovel slice + muted soil tap
            let mut buf = new_buf(sample_rate, 0.090);
            add_body_thump(&mut buf, sr, 0.0, 0.054, 118.0 * p_var, 52.0, 50.0, 0.72);
            add_swept_noise(
                &mut buf,
                sr,
                0.0,
                0.068,
                1_180.0 * p_var,
                2_150.0 * p_var,
                0.95,
                0.62,
                rng,
            );
            (buf, 0.64, 0.06, 4_100.0)
        }
        SoundMaterial::Foliage => {
            // Crisp leafy cut + soft twig snip
            let mut buf = new_buf(sample_rate, 0.080);
            add_swept_noise(
                &mut buf,
                sr,
                0.0,
                0.068,
                1_650.0 * p_var,
                2_750.0 * p_var,
                0.95,
                0.64,
                rng,
            );
            add_noise_texture(
                &mut buf,
                sr,
                0.003,
                0.018,
                FilterKind::BandPass,
                1_580.0 * p_var,
                1.4,
                0.0007,
                150.0,
                0.40,
                rng,
            );
            (buf, 0.56, 0.05, 4_800.0)
        }
        SoundMaterial::CrystalAmber => {
            // Damped glass-and-iron tap (short woody-glass cavity, zero jackpot ring!)
            let mut buf = new_buf(sample_rate, 0.090);
            add_body_thump(&mut buf, sr, 0.0, 0.052, 172.0 * p_var, 80.0, 56.0, 0.76);
            let f = rng.range(405.0, 455.0) * p_var;
            add_damped_cavity(&mut buf, sr, 0.0, 0.062, f, 74.0, 0.30, 0.0);
            add_noise_texture(
                &mut buf,
                sr,
                0.0,
                0.026,
                FilterKind::BandPass,
                1_360.0 * p_var,
                1.05,
                0.0007,
                96.0,
                0.56,
                rng,
            );
            (buf, 0.66, 0.08, 3_400.0)
        }
        SoundMaterial::Water => {
            // Light liquid surface slap
            let mut buf = new_buf(sample_rate, 0.098);
            add_swept_noise(&mut buf, sr, 0.0, 0.082, 540.0 * p_var, 1_320.0 * p_var, 0.90, 0.66, rng);
            add_soft_gurgle(&mut buf, sr, 0.010, 0.036, 260.0, 470.0, 0.22);
            (buf, 0.58, 0.06, 3_200.0)
        }
    }
}

fn synth_land(
    mat: SoundMaterial,
    sample_rate: u32,
    rng: &mut Rng,
) -> (Vec<f32>, f32, f32, f32) {
    let sr = sample_rate as f32;
    let (mut base, _, wet, lpf) = synth_footstep(mat, sample_rate, rng);
    let target_len = ((0.19 * sr) as usize).max(base.len());
    base.resize(target_len, 0.0);
    // Grounded two-foot weight settle beneath the surface texture
    add_body_thump(&mut base, sr, 0.0, 0.125, 114.0, 36.0, 26.0, 0.96);
    add_body_thump(&mut base, sr, 0.022, 0.085, 86.0, 38.0, 36.0, 0.42);
    add_noise_texture(
        &mut base, sr, 0.002, 0.086, FilterKind::LowPass, 580.0, BUTTERWORTH_Q, 0.003, 30.0, 0.50,
        rng,
    );
    (base, 0.80, wet + 0.03, lpf)
}

fn synth_jump(sample_rate: u32, rng: &mut Rng) -> (Vec<f32>, f32, f32, f32) {
    let sr = sample_rate as f32;
    let mut buf = new_buf(sample_rate, 0.105);
    // Pure soft cloth/air launch brush (zero arcade sine boing!)
    add_swept_noise(&mut buf, sr, 0.0, 0.090, 360.0, 920.0, 0.9, 0.62, rng);
    add_body_thump(&mut buf, sr, 0.0, 0.055, 110.0, 62.0, 52.0, 0.30);
    (buf, 0.44, 0.04, 2_200.0)
}

fn synth_water_splash(sample_rate: u32, rng: &mut Rng) -> (Vec<f32>, f32, f32, f32) {
    let sr = sample_rate as f32;
    let mut buf = new_buf(sample_rate, 0.44);
    // Deeper water plunge displacement + lively foaming spray
    add_body_thump(&mut buf, sr, 0.0, 0.155, 136.0, 40.0, 20.0, 0.78);
    add_swept_noise(&mut buf, sr, 0.0, 0.36, 460.0, 1_620.0, 0.74, 0.82, rng);
    add_noise_texture(
        &mut buf, sr, 0.014, 0.30, FilterKind::BandPass, 1_880.0, 0.90, 0.018, 11.5, 0.46, rng,
    );
    // Subtle warm low-mid submerged bubble rumble
    for i in 0..6 {
        let start = 0.018 + i as f32 * 0.044 + rng.range(0.0, 0.022);
        let f0 = rng.range(205.0, 385.0);
        add_soft_gurgle(&mut buf, sr, start, rng.range(0.036, 0.062), f0, f0 * 1.68, 0.21);
    }
    (buf, 0.82, 0.12, 3_650.0)
}

fn synth_swim_stroke(sample_rate: u32, rng: &mut Rng) -> (Vec<f32>, f32, f32, f32) {
    let sr = sample_rate as f32;
    let p_var = rng.range(0.93, 1.07);
    let mut buf = new_buf(sample_rate, 0.32);
    // Smooth warm hydrodynamic water pull with silky swell and glide tail
    add_swept_noise(&mut buf, sr, 0.0, 0.29, 220.0 * p_var, 640.0 * p_var, 0.95, 0.78, rng);
    add_swept_noise(&mut buf, sr, 0.04, 0.24, 620.0 * p_var, 280.0 * p_var, 0.95, 0.46, rng);
    for i in 0..2 {
        let start = 0.065 + i as f32 * 0.082 + rng.range(0.0, 0.02);
        let f0 = rng.range(200.0, 310.0);
        add_soft_gurgle(&mut buf, sr, start, 0.050, f0, f0 * 1.50, 0.12);
    }
    (buf, 0.58, 0.08, 2_600.0)
}

fn synth_ui_click(sample_rate: u32, rng: &mut Rng) -> (Vec<f32>, f32, f32, f32) {
    let sr = sample_rate as f32;
    // Soft muted stone/wood tactile tap (~22 ms, gentle low-mid body, zero chime)
    let mut buf = new_buf(sample_rate, 0.026);
    add_body_thump(&mut buf, sr, 0.0, 0.022, rng.range(195.0, 225.0), 96.0, 145.0, 0.72);
    add_noise_texture(
        &mut buf, sr, 0.0, 0.016, FilterKind::BandPass, 780.0, 1.0, 0.0008, 185.0, 0.56, rng,
    );
    (buf, 0.52, 0.0, 1_850.0)
}

fn synth_hotbar_tick(sample_rate: u32, rng: &mut Rng) -> (Vec<f32>, f32, f32, f32) {
    let sr = sample_rate as f32;
    // Ultra-subtle, very soft, low-pitched damped wooden/leather tick (~20 ms, low-passed < 1.8 kHz)
    let mut buf = new_buf(sample_rate, 0.022);
    add_body_thump(&mut buf, sr, 0.0, 0.018, rng.range(152.0, 174.0), 86.0, 165.0, 0.64);
    add_noise_texture(
        &mut buf, sr, 0.0, 0.015, FilterKind::BandPass, 480.0, 1.1, 0.0010, 195.0, 0.58, rng,
    );
    (buf, 0.42, 0.0, 1_550.0)
}

fn synth_inventory_toggle(
    sample_rate: u32,
    open: bool,
    rng: &mut Rng,
) -> (Vec<f32>, f32, f32, f32) {
    let sr = sample_rate as f32;
    // Pure soft airy cloth/parchment satchel rustle — ZERO tonal bleeps or chimes!
    if open {
        let mut buf = new_buf(sample_rate, 0.13);
        add_swept_noise(&mut buf, sr, 0.0, 0.12, 580.0, 1_380.0, 0.90, 0.76, rng);
        add_noise_texture(
            &mut buf, sr, 0.012, 0.095, FilterKind::BandPass, 1_950.0, 0.95, 0.018, 28.0, 0.34, rng,
        );
        (buf, 0.48, 0.0, 2_900.0)
    } else {
        let mut buf = new_buf(sample_rate, 0.115);
        add_swept_noise(&mut buf, sr, 0.0, 0.105, 1_220.0, 500.0, 0.95, 0.74, rng);
        add_body_thump(&mut buf, sr, 0.018, 0.048, 128.0, 68.0, 72.0, 0.24);
        (buf, 0.46, 0.0, 2_600.0)
    }
}

fn synth_item_pickup(sample_rate: u32, rng: &mut Rng) -> (Vec<f32>, f32, f32, f32) {
    let sr = sample_rate as f32;
    let p_var = rng.range(0.96, 1.05);
    // Crisp, cheerful Minecraft-inspired upward bubble pop (~75 ms)
    let mut buf = new_buf(sample_rate, 0.078);
    add_soft_gurgle(
        &mut buf,
        sr,
        0.002,
        0.064,
        420.0 * p_var,
        880.0 * p_var,
        0.82,
    );
    add_soft_gurgle(
        &mut buf,
        sr,
        0.008,
        0.050,
        840.0 * p_var,
        1_680.0 * p_var,
        0.34,
    );
    add_noise_texture(
        &mut buf,
        sr,
        0.0,
        0.024,
        FilterKind::BandPass,
        1_550.0 * p_var,
        1.1,
        0.001,
        140.0,
        0.24,
        rng,
    );
    (buf, 0.62, 0.03, 3_600.0)
}

fn synth_item_drop(sample_rate: u32, rng: &mut Rng) -> (Vec<f32>, f32, f32, f32) {
    let sr = sample_rate as f32;
    let p_var = rng.range(0.95, 1.06);
    // Soft airy toss swoosh + gentle wooden/cloth release thump (~95 ms)
    let mut buf = new_buf(sample_rate, 0.095);
    add_swept_noise(
        &mut buf,
        sr,
        0.0,
        0.085,
        1_120.0 * p_var,
        420.0 * p_var,
        0.95,
        0.64,
        rng,
    );
    add_body_thump(
        &mut buf,
        sr,
        0.006,
        0.056,
        180.0 * p_var,
        95.0 * p_var,
        62.0,
        0.48,
    );
    (buf, 0.50, 0.03, 2_750.0)
}
