use std::f32::consts::{FRAC_1_SQRT_2, PI, TAU};

/// Butterworth 2-pole quality factor (`1 / sqrt(2)`).
pub const BUTTERWORTH_Q: f32 = FRAC_1_SQRT_2;

/// Fast deterministic `xorshift64*` PRNG seeded via SplitMix64.
/// Zero allocations, safe for real-time audio threads and deterministic Foley synthesis.
#[derive(Debug, Clone, Copy)]
pub struct Rng {
    state: u64,
}

impl Rng {
    pub fn new(seed: u64) -> Self {
        // SplitMix64 avalanche so small sequential seeds (0, 1, 2...) stay completely uncorrelated.
        let mut z = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        let state = (z ^ (z >> 31)) | 1;
        Self { state }
    }

    #[inline]
    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.state;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.state = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// Uniform float in `[0.0, 1.0)`.
    #[inline]
    pub fn next_f32(&mut self) -> f32 {
        ((self.next_u64() >> 40) as f32) * (1.0 / ((1u32 << 24) as f32))
    }

    /// Uniform float in `[-1.0, 1.0]`.
    #[inline]
    pub fn next_signed(&mut self) -> f32 {
        self.next_f32() * 2.0 - 1.0
    }

    /// Triangular PDF noise in `[-1.0, 1.0]` — noticeably smoother than raw white noise.
    #[inline]
    pub fn next_tri(&mut self) -> f32 {
        (self.next_f32() + self.next_f32()) - 1.0
    }

    /// Uniform float in `[lo, hi]`.
    #[inline]
    pub fn range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.next_f32()
    }
}

/// Normalized RBJ Audio EQ Cookbook biquad filter coefficients.
#[derive(Debug, Clone, Copy)]
pub struct BiquadCoeffs {
    pub b0: f32,
    pub b1: f32,
    pub b2: f32,
    pub a1: f32,
    pub a2: f32,
}

impl Default for BiquadCoeffs {
    fn default() -> Self {
        Self {
            b0: 1.0,
            b1: 0.0,
            b2: 0.0,
            a1: 0.0,
            a2: 0.0,
        }
    }
}

impl BiquadCoeffs {
    #[inline]
    fn clamp_freq(sample_rate: f32, cutoff_hz: f32) -> f32 {
        let max_fc = (sample_rate * 0.45).max(40.0);
        cutoff_hz.clamp(20.0, max_fc)
    }

    pub fn lowpass(sample_rate: f32, cutoff_hz: f32, q: f32) -> Self {
        let sr = sample_rate.max(8_000.0);
        let fc = Self::clamp_freq(sr, cutoff_hz);
        let w0 = TAU * fc / sr;
        let cos_w0 = w0.cos();
        let sin_w0 = w0.sin();
        let alpha = sin_w0 / (2.0 * q.max(0.05));

        let b0 = (1.0 - cos_w0) * 0.5;
        let b1 = 1.0 - cos_w0;
        let b2 = b0;
        let a0 = 1.0 + alpha;
        let a1 = -2.0 * cos_w0;
        let a2 = 1.0 - alpha;
        let inv_a0 = 1.0 / a0;

        Self {
            b0: b0 * inv_a0,
            b1: b1 * inv_a0,
            b2: b2 * inv_a0,
            a1: a1 * inv_a0,
            a2: a2 * inv_a0,
        }
    }

    pub fn highpass(sample_rate: f32, cutoff_hz: f32, q: f32) -> Self {
        let sr = sample_rate.max(8_000.0);
        let fc = Self::clamp_freq(sr, cutoff_hz);
        let w0 = TAU * fc / sr;
        let cos_w0 = w0.cos();
        let sin_w0 = w0.sin();
        let alpha = sin_w0 / (2.0 * q.max(0.05));

        let b0 = (1.0 + cos_w0) * 0.5;
        let b1 = -(1.0 + cos_w0);
        let b2 = b0;
        let a0 = 1.0 + alpha;
        let a1 = -2.0 * cos_w0;
        let a2 = 1.0 - alpha;
        let inv_a0 = 1.0 / a0;

        Self {
            b0: b0 * inv_a0,
            b1: b1 * inv_a0,
            b2: b2 * inv_a0,
            a1: a1 * inv_a0,
            a2: a2 * inv_a0,
        }
    }

    /// Constant 0 dB peak-gain bandpass filter.
    pub fn bandpass(sample_rate: f32, center_hz: f32, q: f32) -> Self {
        let sr = sample_rate.max(8_000.0);
        let fc = Self::clamp_freq(sr, center_hz);
        let w0 = TAU * fc / sr;
        let cos_w0 = w0.cos();
        let sin_w0 = w0.sin();
        let alpha = sin_w0 / (2.0 * q.max(0.05));

        let b0 = alpha;
        let b1 = 0.0;
        let b2 = -alpha;
        let a0 = 1.0 + alpha;
        let a1 = -2.0 * cos_w0;
        let a2 = 1.0 - alpha;
        let inv_a0 = 1.0 / a0;

        Self {
            b0: b0 * inv_a0,
            b1: b1 * inv_a0,
            b2: b2 * inv_a0,
            a1: a1 * inv_a0,
            a2: a2 * inv_a0,
        }
    }

    pub fn peaking(sample_rate: f32, center_hz: f32, q: f32, gain_db: f32) -> Self {
        let sr = sample_rate.max(8_000.0);
        let fc = Self::clamp_freq(sr, center_hz);
        let a = 10.0_f32.powf(gain_db / 40.0);
        let w0 = TAU * fc / sr;
        let cos_w0 = w0.cos();
        let sin_w0 = w0.sin();
        let alpha = sin_w0 / (2.0 * q.max(0.05));

        let b0 = 1.0 + alpha * a;
        let b1 = -2.0 * cos_w0;
        let b2 = 1.0 - alpha * a;
        let a0 = 1.0 + alpha / a;
        let a1 = -2.0 * cos_w0;
        let a2 = 1.0 - alpha / a;
        let inv_a0 = 1.0 / a0;

        Self {
            b0: b0 * inv_a0,
            b1: b1 * inv_a0,
            b2: b2 * inv_a0,
            a1: a1 * inv_a0,
            a2: a2 * inv_a0,
        }
    }
}

/// Direct Form II Transposed biquad filter (smooth and stable under real-time cutoff sweeps).
#[derive(Debug, Clone, Copy, Default)]
pub struct BiquadFilter {
    z1: f32,
    z2: f32,
}

impl BiquadFilter {
    #[inline]
    pub fn reset(&mut self) {
        self.z1 = 0.0;
        self.z2 = 0.0;
    }

    #[inline]
    pub fn process(&mut self, x: f32, c: &BiquadCoeffs) -> f32 {
        let x = if x.is_finite() { x } else { 0.0 };
        let y = c.b0 * x + self.z1;
        let mut z1 = c.b1 * x - c.a1 * y + self.z2;
        let mut z2 = c.b2 * x - c.a2 * y;

        // Denormal flush for steady real-time CPU load
        if z1.abs() < 1e-24 {
            z1 = 0.0;
        }
        if z2.abs() < 1e-24 {
            z2 = 0.0;
        }
        if !y.is_finite() {
            self.reset();
            return 0.0;
        }
        self.z1 = z1;
        self.z2 = z2;
        y
    }
}

/// Synchronized stereo 2-pole biquad filter (used for the underwater low-pass sweep).
#[derive(Debug, Clone, Copy, Default)]
pub struct StereoBiquad {
    left: BiquadFilter,
    right: BiquadFilter,
    coeffs: BiquadCoeffs,
}

impl StereoBiquad {
    pub fn new_lowpass(sample_rate: f32, cutoff_hz: f32) -> Self {
        Self {
            left: BiquadFilter::default(),
            right: BiquadFilter::default(),
            coeffs: BiquadCoeffs::lowpass(sample_rate, cutoff_hz, BUTTERWORTH_Q),
        }
    }

    #[inline]
    pub fn set_lowpass(&mut self, sample_rate: f32, cutoff_hz: f32) {
        self.coeffs = BiquadCoeffs::lowpass(sample_rate, cutoff_hz, BUTTERWORTH_Q);
    }

    #[inline]
    pub fn process_stereo(&mut self, l: f32, r: f32) -> (f32, f32) {
        (
            self.left.process(l, &self.coeffs),
            self.right.process(r, &self.coeffs),
        )
    }

    #[inline]
    pub fn reset(&mut self) {
        self.left.reset();
        self.right.reset();
    }
}

/// C1-continuous soft-knee limiter.
/// Transparent below `0.72`, saturating smoothly via `tanh` asymptotically below `0.98`.
/// Strictly bounded to `[-0.98, 0.98]` and immune to `NaN`/`Inf`.
#[inline]
pub fn soft_clip(x: f32) -> f32 {
    if !x.is_finite() {
        return 0.0;
    }
    const THRESHOLD: f32 = 0.72;
    const CEILING: f32 = 0.98;
    const HEADROOM: f32 = CEILING - THRESHOLD;

    let ax = x.abs();
    if ax <= THRESHOLD {
        x
    } else {
        let excess = ax - THRESHOLD;
        let limited = THRESHOLD + HEADROOM * (excess / HEADROOM).tanh();
        limited.copysign(x)
    }
}

/// Computes an exponential per-sample smoothing coefficient for time constant `tau_sec`.
#[inline]
pub fn one_pole_coeff(tau_sec: f32, sample_rate: f32) -> f32 {
    if tau_sec <= 1e-6 || sample_rate <= 0.0 {
        1.0
    } else {
        1.0 - (-1.0 / (tau_sec * sample_rate)).exp()
    }
}

/// Removes low-frequency DC offset from a synthesized clip buffer (~18 Hz highpass).
pub fn dc_block(buf: &mut [f32], sample_rate: f32) {
    let r = (-TAU * 18.0 / sample_rate.max(8_000.0)).exp();
    let mut prev_x = 0.0_f32;
    let mut prev_y = 0.0_f32;
    for s in buf.iter_mut() {
        let x = if s.is_finite() { *s } else { 0.0 };
        let y = x - prev_x + r * prev_y;
        prev_x = x;
        prev_y = if y.abs() < 1e-24 { 0.0 } else { y };
        *s = y;
    }
}

/// Applies smooth cosine-squared fade-in and fade-out at clip boundaries to guarantee zero clicks.
pub fn fade_edges(buf: &mut [f32], fade_in_samples: usize, fade_out_samples: usize) {
    let len = buf.len();
    if len == 0 {
        return;
    }
    let fin = fade_in_samples.min(len);
    for (i, s) in buf.iter_mut().take(fin).enumerate() {
        let t = (i as f32 + 0.5) / (fin as f32);
        let w = 0.5 - 0.5 * (PI * t).cos();
        *s *= w;
    }
    let fout = fade_out_samples.min(len);
    for i in 0..fout {
        let idx = len - 1 - i;
        let t = (i as f32 + 0.5) / (fout as f32);
        let w = 0.5 - 0.5 * (PI * t).cos();
        buf[idx] *= w;
    }
}

/// Adds subtle, natural outdoor/courtyard micro-reflections so synthesized Foley feels
/// physically grounded instead of dry synthetic noise.
pub fn add_micro_room_warmth(buf: &mut [f32], sample_rate: f32, wet: f32) {
    if buf.is_empty() || wet <= 0.0 {
        return;
    }
    let taps: [(f32, f32); 3] = [(0.0041, 0.45), (0.0079, -0.32), (0.0127, 0.22)];
    let dry = buf.to_vec();
    let lpf_c = BiquadCoeffs::lowpass(sample_rate, 3_400.0, BUTTERWORTH_Q);
    let mut lpf = BiquadFilter::default();

    for (i, out) in buf.iter_mut().enumerate() {
        let mut refl = 0.0_f32;
        for &(delay_sec, gain) in &taps {
            let d = (delay_sec * sample_rate).round() as usize;
            if i >= d {
                refl += dry[i - d] * gain;
            }
        }
        *out += wet * lpf.process(refl, &lpf_c);
    }
}

/// Normalizes buffer peak to `target_peak` (clamped safely `<= 0.95`) and sanitizes any non-finite values.
pub fn normalize_peak(buf: &mut [f32], target_peak: f32) {
    let target = target_peak.clamp(0.05, 0.95);
    let mut peak = 0.0_f32;
    for s in buf.iter_mut() {
        if !s.is_finite() {
            *s = 0.0;
        }
        let a = s.abs();
        if a > peak {
            peak = a;
        }
    }
    if peak > 1e-6 {
        let scale = target / peak;
        for s in buf.iter_mut() {
            *s = (*s * scale).clamp(-0.98, 0.98);
        }
    }
}

/// Single damped feedback comb filter (Schroeder/Freeverb topology) with 1-pole HF absorption.
#[derive(Debug, Clone)]
struct CombFilter {
    buf: Vec<f32>,
    idx: usize,
    lp_state: f32,
}

impl CombFilter {
    fn new(delay_samples: usize) -> Self {
        Self {
            buf: vec![0.0; delay_samples.max(16)],
            idx: 0,
            lp_state: 0.0,
        }
    }

    #[inline]
    fn reset(&mut self) {
        self.buf.fill(0.0);
        self.idx = 0;
        self.lp_state = 0.0;
    }

    #[inline]
    fn process(&mut self, x: f32, feedback: f32, damping: f32) -> f32 {
        let delayed = self.buf[self.idx];
        let mut lp = delayed * (1.0 - damping) + self.lp_state * damping;
        if lp.abs() < 1e-24 || !lp.is_finite() {
            lp = 0.0;
        }
        self.lp_state = lp;
        let write = x + lp * feedback;
        self.buf[self.idx] = if write.is_finite() && write.abs() >= 1e-24 {
            write
        } else {
            0.0
        };
        self.idx += 1;
        if self.idx >= self.buf.len() {
            self.idx = 0;
        }
        delayed
    }
}

/// Unitary Schroeder allpass diffuser for silky echo density without comb coloration.
#[derive(Debug, Clone)]
struct AllpassFilter {
    buf: Vec<f32>,
    idx: usize,
}

impl AllpassFilter {
    fn new(delay_samples: usize) -> Self {
        Self {
            buf: vec![0.0; delay_samples.max(8)],
            idx: 0,
        }
    }

    #[inline]
    fn reset(&mut self) {
        self.buf.fill(0.0);
        self.idx = 0;
    }

    #[inline]
    fn process(&mut self, x: f32) -> f32 {
        const G: f32 = 0.5;
        let delayed = self.buf[self.idx];
        let out = -G * x + delayed;
        let write = x + G * delayed;
        self.buf[self.idx] = if write.is_finite() && write.abs() >= 1e-24 {
            write
        } else {
            0.0
        };
        self.idx += 1;
        if self.idx >= self.buf.len() {
            self.idx = 0;
        }
        if out.is_finite() { out } else { 0.0 }
    }
}

/// Real-time zero-allocation spatial stereo reverb:
/// `10 ms` stereo pre-delay + 4 parallel low-pass damped feedback comb filters per channel
/// (with mutually-prime stereo-spread delay lengths) + 2 series Schroeder allpass diffusers.
#[derive(Debug, Clone)]
pub struct StereoReverb {
    pre_l: Vec<f32>,
    pre_r: Vec<f32>,
    pre_idx: usize,
    combs_l: [CombFilter; 4],
    combs_r: [CombFilter; 4],
    ap_l: [AllpassFilter; 2],
    ap_r: [AllpassFilter; 2],
}

impl StereoReverb {
    pub fn new(sample_rate: f32) -> Self {
        let sr = sample_rate.clamp(8_000.0, 192_000.0);
        let scale = sr / 48_000.0;
        let scaled = |base_48k: usize| ((base_48k as f32 * scale).round() as usize).max(16);
        let pre_len = ((0.014 * sr).round() as usize).max(16);

        Self {
            pre_l: vec![0.0; pre_len],
            pre_r: vec![0.0; pre_len],
            pre_idx: 0,
            combs_l: [
                CombFilter::new(scaled(1619)),
                CombFilter::new(scaled(1847)),
                CombFilter::new(scaled(2081)),
                CombFilter::new(scaled(2333)),
            ],
            combs_r: [
                CombFilter::new(scaled(1657)),
                CombFilter::new(scaled(1879)),
                CombFilter::new(scaled(2113)),
                CombFilter::new(scaled(2371)),
            ],
            ap_l: [
                AllpassFilter::new(scaled(241)),
                AllpassFilter::new(scaled(557)),
            ],
            ap_r: [
                AllpassFilter::new(scaled(263)),
                AllpassFilter::new(scaled(587)),
            ],
        }
    }

    pub fn reset(&mut self) {
        self.pre_l.fill(0.0);
        self.pre_r.fill(0.0);
        self.pre_idx = 0;
        for c in &mut self.combs_l {
            c.reset();
        }
        for c in &mut self.combs_r {
            c.reset();
        }
        for a in &mut self.ap_l {
            a.reset();
        }
        for a in &mut self.ap_r {
            a.reset();
        }
    }

    /// Processes a stereo dry send and returns pure wet stereo `(wet_l, wet_r)`.
    /// `feedback` (`0.0..=0.88`) controls tail length; `damping` (`0.05..=0.85`) controls HF rolloff.
    #[inline]
    pub fn process_stereo(&mut self, in_l: f32, in_r: f32, feedback: f32, damping: f32) -> (f32, f32) {
        let fb = feedback.clamp(0.0, 0.88);
        let damp = damping.clamp(0.05, 0.85);

        let xl = if in_l.is_finite() { in_l } else { 0.0 };
        let xr = if in_r.is_finite() { in_r } else { 0.0 };

        // Subtle cross-feed into 10 ms pre-delay for natural room envelopment
        let feed_l = xl * 0.78 + xr * 0.22;
        let feed_r = xr * 0.78 + xl * 0.22;

        let dl = self.pre_l[self.pre_idx];
        let dr = self.pre_r[self.pre_idx];
        self.pre_l[self.pre_idx] = feed_l;
        self.pre_r[self.pre_idx] = feed_r;
        self.pre_idx += 1;
        if self.pre_idx >= self.pre_l.len() {
            self.pre_idx = 0;
        }

        let mut sum_l = 0.0_f32;
        let mut sum_r = 0.0_f32;
        for i in 0..4 {
            sum_l += self.combs_l[i].process(dl, fb, damp);
            sum_r += self.combs_r[i].process(dr, fb, damp);
        }
        sum_l *= 0.25;
        sum_r *= 0.25;

        let ap0_l = self.ap_l[0].process(sum_l);
        let raw_l = self.ap_l[1].process(ap0_l);
        let ap0_r = self.ap_r[0].process(sum_r);
        let raw_r = self.ap_r[1].process(ap0_r);
        // Gentle stereo cross-blend preserves spacious width while keeping centered sources L/R balanced
        let wet_l = raw_l * 0.72 + raw_r * 0.28;
        let wet_r = raw_r * 0.72 + raw_l * 0.28;
        (wet_l, wet_r)
    }
}
