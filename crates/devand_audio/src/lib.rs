//! `devand_audio` — Pure-Rust procedural Foley synthesizer & real-time 3D stereo mixer
//! built on `cpal` for Devand Engine / Tessera.

pub mod dsp;
pub mod material;
pub mod mixer;
pub mod music;
pub mod synth;

pub use dsp::StereoReverb;
pub use material::SoundMaterial;
pub use mixer::{
    AudioMixer, ListenerState, DEFAULT_ALTITUDE, DEFAULT_SKY_LIGHT, HIGH_ALTITUDE_START_M,
    MAX_AUDIBLE_DISTANCE, MAX_VOICES, OPEN_CUTOFF_HZ, UNDERWATER_CUTOFF_HZ,
};
pub use music::{MusicEngine, MusicMood};
pub use synth::{SoundBank, SoundClip, SoundId, VARIANTS_PER_SOUND};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample, Stream};
use glam::Vec3;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use tracing::{info, warn};

const CMD_RING_CAPACITY: usize = 256;
const CALLBACK_CHUNK_FRAMES: usize = 512;

#[derive(Debug, Clone, Copy)]
enum MixerCmd {
    PlayAt {
        sound: SoundId,
        world_pos: Vec3,
        gain: f32,
        base_pitch: f32,
        pitch_jitter: f32,
    },
    PlayUi {
        sound: SoundId,
        gain: f32,
        pitch_jitter: f32,
    },
}

/// Fixed-capacity command ring drained with `try_lock()` on the real-time audio thread
/// (zero heap allocations and never blocks the OS audio callback).
struct CommandRing {
    buf: [Option<MixerCmd>; CMD_RING_CAPACITY],
    head: usize,
    tail: usize,
    len: usize,
}

impl CommandRing {
    fn new() -> Self {
        Self {
            buf: [None; CMD_RING_CAPACITY],
            head: 0,
            tail: 0,
            len: 0,
        }
    }

    fn push(&mut self, cmd: MixerCmd) {
        if self.len == CMD_RING_CAPACITY {
            // Overwrite oldest queued event rather than allocating or stalling
            self.head = (self.head + 1) % CMD_RING_CAPACITY;
            self.len -= 1;
        }
        self.buf[self.tail] = Some(cmd);
        self.tail = (self.tail + 1) % CMD_RING_CAPACITY;
        self.len += 1;
    }

    fn pop(&mut self) -> Option<MixerCmd> {
        if self.len == 0 {
            return None;
        }
        let cmd = self.buf[self.head].take();
        self.head = (self.head + 1) % CMD_RING_CAPACITY;
        self.len -= 1;
        cmd
    }
}

struct SharedState {
    paused: AtomicBool,
    underwater: AtomicBool,
    muted: AtomicBool,
    in_menu: AtomicBool,
    master_vol_bits: AtomicU32,
    sfx_vol_bits: AtomicU32,
    music_vol_bits: AtomicU32,
    env_sky_light_bits: AtomicU32,
    env_altitude_bits: AtomicU32,
    sun_elev_bits: AtomicU32,
    water_prox_bits: AtomicU32,
    water_flow_bits: AtomicU32,
    water_pan_bits: AtomicU32,
    listener_pos: [AtomicU32; 3],
    listener_fwd: [AtomicU32; 3],
    listener_right: [AtomicU32; 3],
    listener_seq: AtomicU64,
    commands: Mutex<CommandRing>,
}

impl SharedState {
    fn new() -> Self {
        Self {
            paused: AtomicBool::new(false),
            underwater: AtomicBool::new(false),
            muted: AtomicBool::new(false),
            in_menu: AtomicBool::new(true),
            master_vol_bits: AtomicU32::new(0.80_f32.to_bits()),
            sfx_vol_bits: AtomicU32::new(0.85_f32.to_bits()),
            music_vol_bits: AtomicU32::new(0.72_f32.to_bits()),
            env_sky_light_bits: AtomicU32::new(DEFAULT_SKY_LIGHT.to_bits()),
            env_altitude_bits: AtomicU32::new(DEFAULT_ALTITUDE.to_bits()),
            sun_elev_bits: AtomicU32::new(18.5_f32.to_bits()),
            water_prox_bits: AtomicU32::new(0.0_f32.to_bits()),
            water_flow_bits: AtomicU32::new(0.0_f32.to_bits()),
            water_pan_bits: AtomicU32::new(0.0_f32.to_bits()),
            listener_pos: [
                AtomicU32::new(0.0_f32.to_bits()),
                AtomicU32::new(0.0_f32.to_bits()),
                AtomicU32::new(0.0_f32.to_bits()),
            ],
            listener_fwd: [
                AtomicU32::new(0.0_f32.to_bits()),
                AtomicU32::new(0.0_f32.to_bits()),
                AtomicU32::new((-1.0_f32).to_bits()),
            ],
            listener_right: [
                AtomicU32::new(1.0_f32.to_bits()),
                AtomicU32::new(0.0_f32.to_bits()),
                AtomicU32::new(0.0_f32.to_bits()),
            ],
            listener_seq: AtomicU64::new(0),
            commands: Mutex::new(CommandRing::new()),
        }
    }

    #[inline]
    fn push_cmd(&self, cmd: MixerCmd) {
        if let Ok(mut ring) = self.commands.lock() {
            ring.push(cmd);
        }
    }

    fn sync_into_mixer(&self, mixer: &mut AudioMixer, last_listener_seq: &mut u64) {
        mixer.set_paused(self.paused.load(Ordering::Relaxed));
        mixer.set_underwater(self.underwater.load(Ordering::Relaxed));
        mixer.set_environment(
            f32::from_bits(self.env_sky_light_bits.load(Ordering::Relaxed)),
            f32::from_bits(self.env_altitude_bits.load(Ordering::Relaxed)),
        );
        mixer.set_music_volume(f32::from_bits(self.music_vol_bits.load(Ordering::Relaxed)));
        mixer.set_music_state(
            self.in_menu.load(Ordering::Relaxed),
            f32::from_bits(self.sun_elev_bits.load(Ordering::Relaxed)),
        );
        mixer.set_water_ambience(
            f32::from_bits(self.water_prox_bits.load(Ordering::Relaxed)),
            f32::from_bits(self.water_flow_bits.load(Ordering::Relaxed)),
            f32::from_bits(self.water_pan_bits.load(Ordering::Relaxed)),
        );
        mixer.set_volumes(
            f32::from_bits(self.master_vol_bits.load(Ordering::Relaxed)),
            f32::from_bits(self.sfx_vol_bits.load(Ordering::Relaxed)),
            self.muted.load(Ordering::Relaxed),
        );

        let seq = self.listener_seq.load(Ordering::Acquire);
        if seq != *last_listener_seq {
            let pos = Vec3::new(
                f32::from_bits(self.listener_pos[0].load(Ordering::Relaxed)),
                f32::from_bits(self.listener_pos[1].load(Ordering::Relaxed)),
                f32::from_bits(self.listener_pos[2].load(Ordering::Relaxed)),
            );
            let fwd = Vec3::new(
                f32::from_bits(self.listener_fwd[0].load(Ordering::Relaxed)),
                f32::from_bits(self.listener_fwd[1].load(Ordering::Relaxed)),
                f32::from_bits(self.listener_fwd[2].load(Ordering::Relaxed)),
            );
            let right = Vec3::new(
                f32::from_bits(self.listener_right[0].load(Ordering::Relaxed)),
                f32::from_bits(self.listener_right[1].load(Ordering::Relaxed)),
                f32::from_bits(self.listener_right[2].load(Ordering::Relaxed)),
            );
            mixer.update_listener(pos, fwd, right);
            *last_listener_seq = seq;
        }

        // Non-blocking drain so the OS audio thread NEVER waits on the game thread
        if let Ok(mut ring) = self.commands.try_lock() {
            while let Some(cmd) = ring.pop() {
                match cmd {
                    MixerCmd::PlayAt {
                        sound,
                        world_pos,
                        gain,
                        base_pitch,
                        pitch_jitter,
                    } => {
                        mixer.trigger_at_with_pitch(sound, world_pos, gain, base_pitch, pitch_jitter);
                    }
                    MixerCmd::PlayUi {
                        sound,
                        gain,
                        pitch_jitter,
                    } => {
                        mixer.trigger_ui(sound, gain, pitch_jitter);
                    }
                }
            }
        }
    }
}

/// Real-time procedural stereo audio engine for Tessera.
///
/// Opens the OS default stereo output stream via `cpal` and degrades gracefully
/// to silent headless operation with zero panics if no audio hardware is present.
pub struct AudioEngine {
    shared: Arc<SharedState>,
    bank: Arc<SoundBank>,
    sample_rate: u32,
    device_active: bool,
    _stream: Option<Stream>,
}

impl Default for AudioEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl AudioEngine {
    /// Initializes the audio engine on the default OS stereo output device.
    /// Falls back cleanly to silent headless mode if no audio device is available.
    pub fn new() -> Self {
        let host = cpal::default_host();
        let Some(device) = host.default_output_device() else {
            warn!("No audio output device found; running devand_audio in silent headless mode");
            return Self::new_headless(48_000);
        };

        let config = match device.default_output_config() {
            Ok(cfg) => cfg,
            Err(err) => {
                warn!(error = %err, "Failed to query default audio output config; falling back to headless mode");
                return Self::new_headless(48_000);
            }
        };

        let sample_rate = config.sample_rate().0.clamp(8_000, 192_000);
        let channels = config.channels().max(1) as usize;
        let sample_format = config.sample_format();
        let stream_config: cpal::StreamConfig = config.into();

        let shared = Arc::new(SharedState::new());
        let bank = Arc::new(SoundBank::synthesize(sample_rate));

        let stream_result = match sample_format {
            SampleFormat::F32 => build_output_stream::<f32>(
                &device,
                &stream_config,
                channels,
                Arc::clone(&shared),
                Arc::clone(&bank),
            ),
            SampleFormat::I16 => build_output_stream::<i16>(
                &device,
                &stream_config,
                channels,
                Arc::clone(&shared),
                Arc::clone(&bank),
            ),
            SampleFormat::U16 => build_output_stream::<u16>(
                &device,
                &stream_config,
                channels,
                Arc::clone(&shared),
                Arc::clone(&bank),
            ),
            SampleFormat::I32 => build_output_stream::<i32>(
                &device,
                &stream_config,
                channels,
                Arc::clone(&shared),
                Arc::clone(&bank),
            ),
            SampleFormat::F64 => build_output_stream::<f64>(
                &device,
                &stream_config,
                channels,
                Arc::clone(&shared),
                Arc::clone(&bank),
            ),
            other => {
                warn!(format = ?other, "Unsupported cpal sample format; falling back to headless mode");
                return Self {
                    shared,
                    bank,
                    sample_rate,
                    device_active: false,
                    _stream: None,
                };
            }
        };

        match stream_result {
            Ok(stream) => match stream.play() {
                Ok(()) => {
                    let dev_name = device.name().unwrap_or_else(|_| "Default Output".to_string());
                    info!(
                        device = %dev_name,
                        sample_rate,
                        channels,
                        format = ?sample_format,
                        "devand_audio initialized real-time stereo output"
                    );
                    Self {
                        shared,
                        bank,
                        sample_rate,
                        device_active: true,
                        _stream: Some(stream),
                    }
                }
                Err(err) => {
                    warn!(error = %err, "Failed to start audio stream; falling back to headless mode");
                    Self {
                        shared,
                        bank,
                        sample_rate,
                        device_active: false,
                        _stream: None,
                    }
                }
            },
            Err(err) => {
                warn!(error = %err, "Failed to build audio output stream; falling back to headless mode");
                Self {
                    shared,
                    bank,
                    sample_rate,
                    device_active: false,
                    _stream: None,
                }
            }
        }
    }

    /// Creates a silent headless engine (useful for deterministic tests or servers without audio devices).
    pub fn new_headless(sample_rate: u32) -> Self {
        let sr = sample_rate.clamp(8_000, 192_000);
        Self {
            shared: Arc::new(SharedState::new()),
            bank: Arc::new(SoundBank::synthesize(sr)),
            sample_rate: sr,
            device_active: false,
            _stream: None,
        }
    }

    #[inline]
    pub fn is_device_active(&self) -> bool {
        self.device_active
    }

    #[inline]
    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    #[inline]
    pub fn bank(&self) -> &Arc<SoundBank> {
        &self.bank
    }

    /// Freezes and silences gameplay audio immediately on pause (`ESC`) and resumes smoothly on unpause.
    /// UI sounds remain audible while paused so pause-menu buttons respond cleanly.
    pub fn set_paused(&self, paused: bool) {
        self.shared.paused.store(paused, Ordering::Relaxed);
    }

    #[inline]
    pub fn is_paused(&self) -> bool {
        self.shared.paused.load(Ordering::Relaxed)
    }

    /// Smoothly sweeps the 2-pole Butterworth low-pass filter between open air (`~18 kHz`)
    /// and submerged underwater (`~460 Hz`) plus subtle underwater ambience rumble.
    pub fn set_underwater(&self, underwater: bool) {
        self.shared.underwater.store(underwater, Ordering::Relaxed);
    }

    #[inline]
    pub fn is_underwater(&self) -> bool {
        self.shared.underwater.load(Ordering::Relaxed)
    }

    /// Updates living procedural environment ambience (`sky_light` in `0.0..=1.0`,
    /// `altitude` in meters; defaults `1.0`, `16.0`).
    ///
    /// - Outdoors (`sky_light > 0.3`, low altitude): gentle warm woodland leaf breeze
    /// - High altitude (`altitude > 85 m`): airy cloud-layer wind rush swelling with height
    /// - Deep underground cave (`sky_light < 0.1`): fades breeze down to hushed stillness
    /// - Underwater / paused: smoothly crossfaded or silenced cleanly with zero clicks
    pub fn set_environment(&self, sky_light: f32, altitude: f32) {
        if sky_light.is_finite() {
            self.shared
                .env_sky_light_bits
                .store(sky_light.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
        }
        if altitude.is_finite() {
            self.shared
                .env_altitude_bits
                .store(altitude.clamp(-1024.0, 4096.0).to_bits(), Ordering::Relaxed);
        }
    }

    #[inline]
    pub fn environment(&self) -> (f32, f32) {
        (
            f32::from_bits(self.shared.env_sky_light_bits.load(Ordering::Relaxed)),
            f32::from_bits(self.shared.env_altitude_bits.load(Ordering::Relaxed)),
        )
    }

    /// Updates master gain, SFX gain, and mute state smoothly with zero zipper clicks.
    pub fn set_volumes(&self, master: f32, sfx: f32, muted: bool) {
        self.shared
            .master_vol_bits
            .store(master.clamp(0.0, 1.5).to_bits(), Ordering::Relaxed);
        self.shared
            .sfx_vol_bits
            .store(sfx.clamp(0.0, 1.5).to_bits(), Ordering::Relaxed);
        self.shared.muted.store(muted, Ordering::Relaxed);
    }

    /// Updates adaptive polyphonic soundtrack volume (`0.0..=1.5`; default `0.72`).
    pub fn set_music_volume(&self, music: f32) {
        if music.is_finite() {
            self.shared
                .music_vol_bits
                .store(music.clamp(0.0, 1.5).to_bits(), Ordering::Relaxed);
        }
    }

    /// Updates menu / time-of-day state driving adaptive music moods, birdsong, and night crickets.
    pub fn set_music_state(&self, in_menu: bool, sun_elevation_deg: f32) {
        self.shared.in_menu.store(in_menu, Ordering::Relaxed);
        if sun_elevation_deg.is_finite() {
            self.shared
                .sun_elev_bits
                .store(sun_elevation_deg.clamp(-90.0, 90.0).to_bits(), Ordering::Relaxed);
        }
    }

    /// Updates spatial flowing-water stream ambience (`proximity` `0..=1`, `flow_intensity` `0..=1`, `stereo_pan` `-1..=1`).
    pub fn set_water_ambience(&self, proximity: f32, flow_intensity: f32, stereo_pan: f32) {
        if proximity.is_finite() {
            self.shared
                .water_prox_bits
                .store(proximity.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
        }
        if flow_intensity.is_finite() {
            self.shared
                .water_flow_bits
                .store(flow_intensity.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
        }
        if stereo_pan.is_finite() {
            self.shared
                .water_pan_bits
                .store(stereo_pan.clamp(-1.0, 1.0).to_bits(), Ordering::Relaxed);
        }
    }

    /// Updates the 3D listener position and camera basis (`forward`, `right`) for spatial panning.
    pub fn update_listener(&self, pos: Vec3, forward: Vec3, right: Vec3) {
        self.shared.listener_pos[0].store(pos.x.to_bits(), Ordering::Relaxed);
        self.shared.listener_pos[1].store(pos.y.to_bits(), Ordering::Relaxed);
        self.shared.listener_pos[2].store(pos.z.to_bits(), Ordering::Relaxed);

        self.shared.listener_fwd[0].store(forward.x.to_bits(), Ordering::Relaxed);
        self.shared.listener_fwd[1].store(forward.y.to_bits(), Ordering::Relaxed);
        self.shared.listener_fwd[2].store(forward.z.to_bits(), Ordering::Relaxed);

        self.shared.listener_right[0].store(right.x.to_bits(), Ordering::Relaxed);
        self.shared.listener_right[1].store(right.y.to_bits(), Ordering::Relaxed);
        self.shared.listener_right[2].store(right.z.to_bits(), Ordering::Relaxed);

        self.shared.listener_seq.fetch_add(1, Ordering::Release);
    }

    /// Low-level spatial 3D sound trigger.
    pub fn play_at(&self, sound: SoundId, world_pos: Vec3, gain: f32, pitch_jitter: f32) {
        self.shared.push_cmd(MixerCmd::PlayAt {
            sound,
            world_pos,
            gain,
            base_pitch: 1.0,
            pitch_jitter,
        });
    }

    /// Low-level non-spatial UI sound trigger.
    pub fn play_ui(&self, sound: SoundId, gain: f32, pitch_jitter: f32) {
        self.shared.push_cmd(MixerCmd::PlayUi {
            sound,
            gain,
            pitch_jitter,
        });
    }

    // -------------------------------------------------------------------------
    // High-level Tessera Foley Actions
    // -------------------------------------------------------------------------

    /// Plays block or micro-voxel destruction Foley tailored to `mat`.
    pub fn play_block_break(&self, mat: SoundMaterial, pos: Vec3, is_micro: bool) {
        let sound = if is_micro {
            SoundId::MicroBreak(mat)
        } else {
            SoundId::BlockBreak(mat)
        };
        let gain = if is_micro { 0.62 } else { 0.76 };
        let jitter = if is_micro { 0.07 } else { 0.06 };
        self.play_at(sound, pos, gain, jitter);
    }

    /// Plays tactile progressive mining hit Foley tailored to `mat`, rising smoothly in pitch
    /// from `0.94` to `1.10` as `progress` advances across `0.0..=1.0`.
    pub fn play_block_hit(&self, mat: SoundMaterial, world_pos: Vec3, progress: f32) {
        let p = if progress.is_finite() {
            progress.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let base_pitch = 0.94 + 0.16 * p;
        let gain = 0.50 + 0.12 * p;
        self.shared.push_cmd(MixerCmd::PlayAt {
            sound: SoundId::BlockHit(mat),
            world_pos,
            gain,
            base_pitch,
            pitch_jitter: 0.045,
        });
    }

    /// Plays crisp placement Foley tailored to `mat`.
    pub fn play_block_place(&self, mat: SoundMaterial, pos: Vec3, is_micro: bool) {
        let sound = if is_micro {
            SoundId::MicroPlace(mat)
        } else {
            SoundId::BlockPlace(mat)
        };
        let gain = if is_micro { 0.56 } else { 0.64 };
        let jitter = if is_micro { 0.075 } else { 0.055 };
        self.play_at(sound, pos, gain, jitter);
    }

    /// Plays a gentle, grounded footstep tailored to the surface material and sprint cadence.
    pub fn play_footstep(&self, mat: SoundMaterial, pos: Vec3, sprinting: bool) {
        let gain = if sprinting { 0.34 } else { 0.24 };
        let base_pitch = if sprinting { 1.05 } else { 0.98 };
        self.shared.push_cmd(MixerCmd::PlayAt {
            sound: SoundId::Footstep(mat),
            world_pos: pos,
            gain,
            base_pitch,
            pitch_jitter: 0.075,
        });
    }

    /// Plays a subtle jump launch cloth/air push at `pos`.
    pub fn play_jump(&self, pos: Vec3) {
        self.play_at(SoundId::Jump, pos, 0.26, 0.055);
    }

    /// Plays a material-specific landing thud scaled cleanly by downward `impact_speed` (m/s).
    pub fn play_land(&self, mat: SoundMaterial, pos: Vec3, impact_speed: f32) {
        let speed = impact_speed.abs();
        let norm = ((speed - 2.0) / 10.0).clamp(0.18, 1.0);
        let gain = 0.28 + 0.42 * norm;
        let base_pitch = 1.05 - 0.13 * norm;
        self.shared.push_cmd(MixerCmd::PlayAt {
            sound: SoundId::Land(mat),
            world_pos: pos,
            gain,
            base_pitch,
            pitch_jitter: 0.05,
        });
    }

    /// Plays a warm water splash scaled by entry `intensity` (typical range `0.2..=1.5`).
    pub fn play_water_splash(&self, pos: Vec3, intensity: f32) {
        let clamped = intensity.clamp(0.2, 1.5);
        let gain = (0.30 + 0.42 * clamped).min(0.82);
        let base_pitch = (1.10 - 0.12 * clamped).clamp(0.84, 1.14);
        self.shared.push_cmd(MixerCmd::PlayAt {
            sound: SoundId::WaterSplash,
            world_pos: pos,
            gain,
            base_pitch,
            pitch_jitter: 0.065,
        });
    }

    /// Plays a smooth hydrodynamic swim stroke pull.
    pub fn play_swim_stroke(&self, pos: Vec3) {
        self.play_at(SoundId::SwimStroke, pos, 0.36, 0.07);
    }

    /// Plays a crisp Minecraft-inspired upward bubble/pop pickup Foley at `world_pos`.
    pub fn play_item_pickup(&self, world_pos: Vec3, stack_bonus_pitch: f32) {
        let base_pitch = 1.0 + stack_bonus_pitch.clamp(0.0, 0.22);
        self.shared.push_cmd(MixerCmd::PlayAt {
            sound: SoundId::ItemPickup,
            world_pos,
            gain: 0.72,
            base_pitch,
            pitch_jitter: 0.10,
        });
    }

    /// Plays a soft airy toss Foley when dropping an item or stack (`Q` / `Ctrl+Q`).
    pub fn play_item_drop(&self, world_pos: Vec3) {
        self.play_at(SoundId::ItemDrop, world_pos, 0.58, 0.08);
    }

    /// Plays a soft muted stone/wood tactile UI click (zero chime).
    pub fn play_ui_click(&self) {
        self.play_ui(SoundId::UiClick, 0.28, 0.03);
    }

    /// Plays an ultra-subtle, low-pitched wooden/leather tick when switching hotbar slots.
    pub fn play_hotbar_tick(&self) {
        self.play_ui(SoundId::HotbarTick, 0.18, 0.035);
    }

    /// Plays a soft airy cloth/parchment rustle for toggling the inventory drawer (`E`).
    pub fn play_inventory_toggle(&self, open: bool) {
        let sound = if open {
            SoundId::InventoryOpen
        } else {
            SoundId::InventoryClose
        };
        self.play_ui(sound, 0.30, 0.03);
    }
}

fn build_output_stream<T>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    channels: usize,
    shared: Arc<SharedState>,
    bank: Arc<SoundBank>,
) -> Result<Stream, cpal::BuildStreamError>
where
    T: SizedSample + FromSample<f32>,
{
    let mut mixer = AudioMixer::with_bank(bank);
    let mut last_listener_seq = 0_u64;
    let mut stereo_scratch = vec![0.0_f32; CALLBACK_CHUNK_FRAMES * 2];

    device.build_output_stream(
        config,
        move |data: &mut [T], _| {
            shared.sync_into_mixer(&mut mixer, &mut last_listener_seq);

            let total_frames = data.len() / channels;
            let mut frame_offset = 0;

            while frame_offset < total_frames {
                let chunk_frames = (total_frames - frame_offset).min(CALLBACK_CHUNK_FRAMES);
                let scratch = &mut stereo_scratch[..chunk_frames * 2];
                mixer.render_interleaved_stereo(scratch);

                for f in 0..chunk_frames {
                    let l = scratch[f * 2];
                    let r = scratch[f * 2 + 1];
                    let dst_base = (frame_offset + f) * channels;
                    match channels {
                        1 => {
                            data[dst_base] = T::from_sample((l + r) * 0.5);
                        }
                        2 => {
                            data[dst_base] = T::from_sample(l);
                            data[dst_base + 1] = T::from_sample(r);
                        }
                        _ => {
                            data[dst_base] = T::from_sample(l);
                            data[dst_base + 1] = T::from_sample(r);
                            let zero = T::from_sample(0.0_f32);
                            for ch in 2..channels {
                                data[dst_base + ch] = zero;
                            }
                        }
                    }
                }

                frame_offset += chunk_frames;
            }
        },
        move |err| {
            warn!(error = %err, "cpal output stream callback error");
        },
        None,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dsp::{soft_clip, BiquadCoeffs, BiquadFilter};
    use devand_voxel::{BlockId, ALL_INVENTORY_ITEMS};

    #[test]
    fn every_inventory_block_maps_and_synthesizes_valid_audio() {
        let bank = SoundBank::synthesize(48_000);

        // Verify intentional distinct mappings for key blocks
        assert_eq!(SoundMaterial::from_block(BlockId::GRASS), SoundMaterial::Grass);
        assert_eq!(SoundMaterial::from_block(BlockId::MICRO_MOSS), SoundMaterial::Grass);
        assert_eq!(SoundMaterial::from_block(BlockId::DIRT), SoundMaterial::Dirt);
        assert_eq!(SoundMaterial::from_block(BlockId::FOREST_PATH), SoundMaterial::Dirt);
        assert_eq!(SoundMaterial::from_block(BlockId::STONE), SoundMaterial::Stone);
        assert_eq!(SoundMaterial::from_block(BlockId::MOSSY_STONE), SoundMaterial::Stone);
        assert_eq!(SoundMaterial::from_block(BlockId::CARVED_PILLAR), SoundMaterial::Stone);
        assert_eq!(SoundMaterial::from_block(BlockId::STONE_SLAB), SoundMaterial::Stone);
        assert_eq!(SoundMaterial::from_block(BlockId::MOSSY_PLINTH), SoundMaterial::Stone);
        assert_eq!(SoundMaterial::from_block(BlockId::MICRO_STONE), SoundMaterial::Stone);
        assert_eq!(SoundMaterial::from_block(BlockId::MICRO_BRICK), SoundMaterial::Stone);
        assert_eq!(SoundMaterial::from_block(BlockId::WOOD), SoundMaterial::Wood);
        assert_eq!(SoundMaterial::from_block(BlockId::TIMBER_BEAM), SoundMaterial::Wood);
        assert_eq!(SoundMaterial::from_block(BlockId::MICRO_OAK), SoundMaterial::Wood);
        assert_eq!(SoundMaterial::from_block(BlockId::BRANCH_CLUSTER), SoundMaterial::Foliage);
        assert_eq!(SoundMaterial::from_block(BlockId::GRASS_TUFT), SoundMaterial::Foliage);
        assert_eq!(SoundMaterial::from_block(BlockId::FERN), SoundMaterial::Foliage);
        assert_eq!(SoundMaterial::from_block(BlockId::BLUEBELL), SoundMaterial::Foliage);
        assert_eq!(SoundMaterial::from_block(BlockId::MUSHROOM), SoundMaterial::Foliage);
        assert_eq!(
            SoundMaterial::from_block(BlockId::AMBER_LANTERN),
            SoundMaterial::CrystalAmber
        );
        assert_eq!(
            SoundMaterial::from_block(BlockId::LANTERN_POST),
            SoundMaterial::CrystalAmber
        );
        assert_eq!(
            SoundMaterial::from_block(BlockId::MICRO_AMBER),
            SoundMaterial::CrystalAmber
        );
        assert_eq!(SoundMaterial::from_block(BlockId::WATER), SoundMaterial::Water);

        // Verify every item in ALL_INVENTORY_ITEMS produces valid break, place, footstep, and land audio
        assert!(!ALL_INVENTORY_ITEMS.is_empty());
        for &block in ALL_INVENTORY_ITEMS {
            let mat = SoundMaterial::from_block(block);
            let is_micro = block.is_micro_voxel();
            let sound_ids = [
                if is_micro {
                    SoundId::MicroBreak(mat)
                } else {
                    SoundId::BlockBreak(mat)
                },
                if is_micro {
                    SoundId::MicroPlace(mat)
                } else {
                    SoundId::BlockPlace(mat)
                },
                SoundId::Footstep(mat),
                SoundId::Land(mat),
                SoundId::BlockHit(mat),
            ];

            for sound_id in sound_ids {
                for v in 0..VARIANTS_PER_SOUND {
                    let clip = bank.get(sound_id, v);
                    assert!(
                        !clip.samples.is_empty(),
                        "Empty clip for {:?} / {:?} variant {}",
                        block,
                        sound_id,
                        v
                    );
                    assert!(
                        clip.samples.iter().all(|s| s.is_finite()),
                        "Non-finite sample in {:?} / {:?}",
                        block,
                        sound_id
                    );
                    let peak = clip.peak();
                    let rms = clip.rms();
                    assert!(
                        peak <= 1.0,
                        "Clip peak {} exceeded 1.0 for {:?} / {:?}",
                        peak,
                        block,
                        sound_id
                    );
                    assert!(
                        rms > 0.01,
                        "Clip RMS {} too quiet for {:?} / {:?}",
                        rms,
                        block,
                        sound_id
                    );
                }
            }
        }

        // Also validate non-material movement & UI clips
        for sound_id in [
            SoundId::Jump,
            SoundId::WaterSplash,
            SoundId::SwimStroke,
            SoundId::UiClick,
            SoundId::HotbarTick,
            SoundId::InventoryOpen,
            SoundId::InventoryClose,
        ] {
            for v in 0..VARIANTS_PER_SOUND {
                let clip = bank.get(sound_id, v);
                assert!(!clip.samples.is_empty());
                assert!(clip.samples.iter().all(|s| s.is_finite()));
                assert!(clip.peak() <= 1.0);
                assert!(clip.rms() > 0.01);
            }
        }
    }

    #[test]
    fn mixer_renders_overlapping_voices_cleanly_without_clipping_or_nans() {
        let mut mixer = AudioMixer::new(48_000);
        mixer.set_volumes(1.0, 1.0, false);
        mixer.update_listener(Vec3::ZERO, Vec3::NEG_Z, Vec3::X);

        // Stack 16 loud overlapping sounds simultaneously (stress-testing limiter & voice allocation)
        for (i, mat) in SoundMaterial::ALL.iter().enumerate() {
            let offset = Vec3::new((i as f32 - 3.0) * 0.8, 0.0, -1.5);
            mixer.trigger_at(SoundId::BlockBreak(*mat), offset, 1.0, 0.05);
            mixer.trigger_at(SoundId::BlockPlace(*mat), offset * 0.5, 0.9, 0.05);
        }
        mixer.trigger_at(SoundId::WaterSplash, Vec3::new(0.0, 0.0, -1.0), 1.0, 0.05);
        mixer.trigger_ui(SoundId::UiClick, 0.8, 0.02);
        assert!(mixer.active_voice_count() >= 15);

        let mut stereo = vec![0.0_f32; 2048 * 2];
        mixer.render_interleaved_stereo(&mut stereo);

        assert!(stereo.iter().all(|s| s.is_finite()));
        let peak = stereo.iter().fold(0.0_f32, |a, &s| a.max(s.abs()));
        let rms = (stereo.iter().map(|&s| s * s).sum::<f32>() / stereo.len() as f32).sqrt();
        assert!(peak <= 1.0, "Mixer output clipped past 1.0: peak={}", peak);
        assert!(rms > 0.05, "Expected substantial mixed acoustic energy, rms={}", rms);
    }

    #[test]
    fn mixer_pause_freezes_and_mutes_gameplay_then_resumes() {
        let mut mixer = AudioMixer::new(48_000);
        mixer.set_volumes(1.0, 1.0, false);
        mixer.update_listener(Vec3::ZERO, Vec3::NEG_Z, Vec3::X);

        mixer.trigger_at(
            SoundId::BlockBreak(SoundMaterial::CrystalAmber),
            Vec3::new(0.0, 0.0, -1.0),
            1.0,
            0.0,
        );
        mixer.trigger_at(SoundId::WaterSplash, Vec3::new(0.0, 0.0, -1.0), 1.0, 0.0);

        // Render initial audible block
        let mut pre_pause = vec![0.0_f32; 512 * 2];
        mixer.render_interleaved_stereo(&mut pre_pause);
        let pre_peak = pre_pause.iter().fold(0.0_f32, |a, &s| a.max(s.abs()));
        assert!(pre_peak > 0.05, "Expected audible signal before pause");

        // Pause: ramps down cleanly within ~1.4 ms (~68 frames) and freezes voice playheads
        mixer.set_paused(true);
        let mut ramp_out = vec![0.0_f32; 256 * 2];
        mixer.render_interleaved_stereo(&mut ramp_out);

        // Subsequent 2048 stereo frames while paused must be strictly silent (0.0)
        let mut paused_buf = vec![0.0_f32; 2048 * 2];
        mixer.render_interleaved_stereo(&mut paused_buf);
        let paused_peak = paused_buf.iter().fold(0.0_f32, |a, &s| a.max(s.abs()));
        assert_eq!(
            paused_peak, 0.0,
            "Paused mixer must produce exact silence after anti-click ramp"
        );
        // Voices stayed frozen in place rather than finishing during pause
        assert_eq!(mixer.active_voice_count(), 2);

        // Unpause: frozen gameplay voices smoothly resume from where they paused
        mixer.set_paused(false);
        let mut resumed_buf = vec![0.0_f32; 2048 * 2];
        mixer.render_interleaved_stereo(&mut resumed_buf);
        let resumed_peak = resumed_buf.iter().fold(0.0_f32, |a, &s| a.max(s.abs()));
        assert!(
            resumed_peak > 0.02,
            "Frozen voices should resume cleanly after unpause, got peak={}",
            resumed_peak
        );
    }

    #[test]
    fn mixer_underwater_lowpass_demonstrably_attenuates_high_frequencies() {
        let sr = 48_000_u32;
        let render_hf_energy = |underwater: bool| -> f32 {
            let mut mixer = AudioMixer::new(sr);
            mixer.set_volumes(1.0, 1.0, false);
            mixer.update_listener(Vec3::ZERO, Vec3::NEG_Z, Vec3::X);
            mixer.set_underwater(underwater);

            // Let the smooth underwater cutoff settle (~0.35s) before triggering the bright test sound
            let mut settle = vec![0.0_f32; 16_384 * 2];
            mixer.render_interleaved_stereo(&mut settle);

            // Foliage + Stone break carry natural organic texture in 1.5–4.5 kHz
            mixer.trigger_at(
                SoundId::BlockBreak(SoundMaterial::Foliage),
                Vec3::new(0.0, 0.0, -0.5),
                1.0,
                0.0,
            );
            mixer.trigger_at(
                SoundId::BlockBreak(SoundMaterial::Stone),
                Vec3::new(0.0, 0.0, -0.5),
                1.0,
                0.0,
            );

            let mut out = vec![0.0_f32; 2048 * 2];
            mixer.render_interleaved_stereo(&mut out);

            // Measure strictly > 1.6 kHz energy using a 2-pole high-pass probe filter
            let hp_c = BiquadCoeffs::highpass(sr as f32, 1_600.0, crate::dsp::BUTTERWORTH_Q);
            let mut hp = BiquadFilter::default();
            let mut hf_energy = 0.0_f32;
            for frame in 0..2048 {
                let mono = 0.5 * (out[frame * 2] + out[frame * 2 + 1]);
                let hi = hp.process(mono, &hp_c);
                hf_energy += hi * hi;
            }
            hf_energy / 2048.0
        };

        let open_hf = render_hf_energy(false);
        let sub_hf = render_hf_energy(true);
        assert!(open_hf > 1e-3, "Open-air sound should have clear organic mid-high energy: {}", open_hf);
        assert!(
            sub_hf < open_hf * 0.05,
            "Underwater 460 Hz LPF should strongly attenuate >1.6 kHz energy (open={}, submerged={})",
            open_hf,
            sub_hf
        );
    }

    #[test]
    fn ui_and_crystal_amber_are_warm_damped_and_non_slot_like() {
        let sr = 48_000_u32;
        let bank = SoundBank::synthesize(sr);

        let hf_ratio = |clip: &SoundClip, cutoff_hz: f32| -> f32 {
            let total: f32 = clip.samples.iter().map(|&s| s * s).sum();
            if total <= 1e-12 {
                return 0.0;
            }
            let hp_c = BiquadCoeffs::highpass(sr as f32, cutoff_hz, crate::dsp::BUTTERWORTH_Q);
            let mut hp = BiquadFilter::default();
            let hi: f32 = clip
                .samples
                .iter()
                .map(|&s| {
                    let y = hp.process(s, &hp_c);
                    y * y
                })
                .sum();
            hi / total
        };

        // HotbarTick & UiClick: short, muted, warmly low-passed (< 1.8 kHz / < 2.2 kHz), zero bright tick
        for id in [SoundId::HotbarTick, SoundId::UiClick] {
            for v in 0..VARIANTS_PER_SOUND {
                let clip = bank.get(id, v);
                let dur_ms = (clip.samples.len() as f32 / sr as f32) * 1_000.0;
                assert!(dur_ms <= 30.0, "{:?} too long: {:.1} ms", id, dur_ms);
                let hi_frac = hf_ratio(clip, 2_200.0);
                assert!(
                    hi_frac < 0.08,
                    "{:?} has too much bright >2.2kHz energy ({:.3}) — keep warm & muted",
                    id,
                    hi_frac
                );
            }
        }

        // InventoryOpen / Close: soft airy cloth rustle, warmly low-passed
        for id in [SoundId::InventoryOpen, SoundId::InventoryClose] {
            let clip = bank.get(id, 0);
            let hi_frac = hf_ratio(clip, 3_500.0);
            assert!(
                hi_frac < 0.08,
                "{:?} should be soft low-passed cloth rustle, got >3.5kHz ratio {:.3}",
                id,
                hi_frac
            );
        }

        // CrystalAmber break & place: short, heavily damped hollow glass-and-iron thud (NO bell tail!)
        for id in [
            SoundId::BlockBreak(SoundMaterial::CrystalAmber),
            SoundId::BlockPlace(SoundMaterial::CrystalAmber),
        ] {
            let clip = bank.get(id, 0);
            let dur_ms = (clip.samples.len() as f32 / sr as f32) * 1_000.0;
            assert!(
                dur_ms <= 175.0,
                "{:?} should be short & damped, got {:.1} ms",
                id,
                dur_ms
            );
            let split = clip.samples.len() / 3;
            let tail_start = clip.samples.len() * 2 / 3;
            let attack_rms = (clip.samples[..split].iter().map(|&s| s * s).sum::<f32>()
                / split.max(1) as f32)
                .sqrt();
            let tail_rms = (clip.samples[tail_start..].iter().map(|&s| s * s).sum::<f32>()
                / (clip.samples.len() - tail_start).max(1) as f32)
                .sqrt();
            assert!(
                tail_rms < attack_rms * 0.25,
                "{:?} rings too long (attack_rms={:.4}, tail_rms={:.4})",
                id,
                attack_rms,
                tail_rms
            );
        }
    }

    #[test]
    fn spatial_panning_and_distance_attenuation_work_accurately() {
        let mut mixer = AudioMixer::new(48_000);
        mixer.set_volumes(1.0, 1.0, false);
        mixer.update_listener(Vec3::ZERO, Vec3::NEG_Z, Vec3::X);

        // Sound strictly to the right (+X)
        mixer.trigger_at(
            SoundId::BlockBreak(SoundMaterial::Wood),
            Vec3::new(5.0, 0.0, 0.0),
            1.0,
            0.0,
        );
        let mut right_buf = vec![0.0_f32; 2048 * 2];
        mixer.render_interleaved_stereo(&mut right_buf);

        let energy_l: f32 = right_buf.iter().step_by(2).map(|&s| s * s).sum();
        let energy_r: f32 = right_buf.iter().skip(1).step_by(2).map(|&s| s * s).sum();
        assert!(
            energy_r > energy_l * 4.0,
            "Right-side source must pan strongly to right channel (L={}, R={})",
            energy_l,
            energy_r
        );

        // Far source should be noticeably quieter than close source
        let mut close_mixer = AudioMixer::new(48_000);
        close_mixer.set_volumes(1.0, 1.0, false);
        close_mixer.trigger_at(
            SoundId::BlockBreak(SoundMaterial::Stone),
            Vec3::new(0.0, 0.0, -2.0),
            1.0,
            0.0,
        );
        let mut close_buf = vec![0.0_f32; 2048 * 2];
        close_mixer.render_interleaved_stereo(&mut close_buf);
        let close_energy: f32 = close_buf.iter().map(|&s| s * s).sum();

        let mut far_mixer = AudioMixer::new(48_000);
        far_mixer.set_volumes(1.0, 1.0, false);
        far_mixer.trigger_at(
            SoundId::BlockBreak(SoundMaterial::Stone),
            Vec3::new(0.0, 0.0, -18.0),
            1.0,
            0.0,
        );
        let mut far_buf = vec![0.0_f32; 2048 * 2];
        far_mixer.render_interleaved_stereo(&mut far_buf);
        let far_energy: f32 = far_buf.iter().map(|&s| s * s).sum();

        assert!(
            close_energy > far_energy * 8.0,
            "Closer source should be much louder than far source (close={}, far={})",
            close_energy,
            far_energy
        );
    }

    #[test]
    fn soft_clip_never_exceeds_unity_or_returns_nan() {
        for &v in &[0.0, 0.5, -0.5, 1.0, -1.0, 10.0, -50.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            let y = soft_clip(v);
            assert!(y.is_finite());
            assert!(y.abs() <= 1.0);
        }
    }

    #[test]
    fn headless_engine_exposes_all_gameplay_and_ui_methods_without_panicking() {
        let engine = AudioEngine::new_headless(48_000);
        assert!(!engine.is_device_active());
        assert_eq!(engine.sample_rate(), 48_000);

        engine.set_volumes(0.8, 0.85, false);
        engine.update_listener(Vec3::ZERO, Vec3::NEG_Z, Vec3::X);
        engine.set_underwater(true);
        assert!(engine.is_underwater());
        engine.set_underwater(false);
        engine.set_paused(true);
        assert!(engine.is_paused());
        engine.set_paused(false);

        for mat in SoundMaterial::ALL {
            engine.play_block_break(mat, Vec3::new(1.0, 2.0, 3.0), false);
            engine.play_block_break(mat, Vec3::new(1.0, 2.0, 3.0), true);
            engine.play_block_hit(mat, Vec3::new(1.0, 2.0, 3.0), 0.35);
            engine.play_block_hit(mat, Vec3::new(1.0, 2.0, 3.0), 0.90);
            engine.play_block_place(mat, Vec3::new(1.0, 2.0, 3.0), false);
            engine.play_block_place(mat, Vec3::new(1.0, 2.0, 3.0), true);
            engine.play_footstep(mat, Vec3::ZERO, false);
            engine.play_footstep(mat, Vec3::ZERO, true);
            engine.play_land(mat, Vec3::ZERO, 6.5);
        }
        engine.set_music_volume(0.72);
        engine.set_music_state(false, 22.0);
        engine.set_water_ambience(0.6, 0.4, 0.25);
        engine.play_jump(Vec3::ZERO);
        engine.play_water_splash(Vec3::ZERO, 1.0);
        engine.play_swim_stroke(Vec3::ZERO);
        engine.play_ui_click();
        engine.play_hotbar_tick();
        engine.play_inventory_toggle(true);
        engine.play_inventory_toggle(false);
    }

    #[test]
    fn ui_sounds_stay_audible_while_paused_and_underwater_ambience_freezes() {
        let mut mixer = AudioMixer::new(48_000);
        mixer.set_volumes(1.0, 1.0, false);
        mixer.set_underwater(true);

        // Let underwater mix settle so ambient rumble is active
        let mut settle = vec![0.0_f32; 16_384 * 2];
        mixer.render_interleaved_stereo(&mut settle);
        let uw_amb_peak = settle
            .iter()
            .skip(8_192)
            .fold(0.0_f32, |a, &s| a.max(s.abs()));
        assert!(
            uw_amb_peak > 0.002 && uw_amb_peak < 0.25,
            "Submerged ambience should be subtle and audible, peak={}",
            uw_amb_peak
        );

        // Pause freezes underwater ambience completely
        mixer.set_paused(true);
        let mut ramp = vec![0.0_f32; 256 * 2];
        mixer.render_interleaved_stereo(&mut ramp);
        let mut silent = vec![0.0_f32; 1024 * 2];
        mixer.render_interleaved_stereo(&mut silent);
        assert_eq!(
            silent.iter().fold(0.0_f32, |a, &s| a.max(s.abs())),
            0.0,
            "Underwater ambience must silence completely while paused"
        );

        // UI click still plays crisply during pause menu
        mixer.trigger_ui(SoundId::UiClick, 0.8, 0.0);
        let mut ui_buf = vec![0.0_f32; 1024 * 2];
        mixer.render_interleaved_stereo(&mut ui_buf);
        let ui_peak = ui_buf.iter().fold(0.0_f32, |a, &s| a.max(s.abs()));
        assert!(
            ui_peak > 0.1,
            "UI feedback should remain audible in the pause menu, peak={}",
            ui_peak
        );

        // Mute silences even UI sounds cleanly
        mixer.set_volumes(1.0, 1.0, true);
        let mut mute_ramp = vec![0.0_f32; 4096 * 2];
        mixer.render_interleaved_stereo(&mut mute_ramp);
        mixer.trigger_ui(SoundId::UiClick, 0.8, 0.0);
        let mut muted_buf = vec![0.0_f32; 1024 * 2];
        mixer.render_interleaved_stereo(&mut muted_buf);
        let muted_peak = muted_buf.iter().fold(0.0_f32, |a, &s| a.max(s.abs()));
        assert!(
            muted_peak < 1e-4,
            "Muted engine must silence all audio, peak={}",
            muted_peak
        );
    }

    #[test]
    fn default_os_audio_engine_initializes_gracefully_without_panic() {
        let engine = AudioEngine::new();
        assert!(engine.sample_rate() >= 8_000);
        assert_eq!(engine.environment(), (DEFAULT_SKY_LIGHT, DEFAULT_ALTITUDE));
        engine.set_environment(0.0, -287.0);
        assert_eq!(engine.environment(), (0.0, -287.0));
        engine.set_environment(1.0, 180.0);
        assert_eq!(engine.environment(), (1.0, 180.0));
        engine.set_volumes(0.0, 0.0, true);
        engine.set_paused(true);
        engine.set_underwater(false);
    }

    #[test]
    fn living_environment_ambience_adapts_smoothly_and_silences_on_pause() {
        let sr = 48_000_u32;
        let mut mixer = AudioMixer::new(sr);
        mixer.set_volumes(1.0, 1.0, false);

        let measure_rms_and_smoothness = |m: &mut AudioMixer, settle_frames: usize, measure_frames: usize| -> (f32, f32, f32) {
            let mut settle = vec![0.0_f32; settle_frames * 2];
            m.render_interleaved_stereo(&mut settle);
            assert!(settle.iter().all(|s| s.is_finite()));

            let mut max_step = 0.0_f32;
            for i in 2..settle.len() {
                let d = (settle[i] - settle[i - 2]).abs();
                if d > max_step {
                    max_step = d;
                }
            }

            let mut buf = vec![0.0_f32; measure_frames * 2];
            m.render_interleaved_stereo(&mut buf);
            assert!(buf.iter().all(|s| s.is_finite()));
            let peak = buf.iter().fold(0.0_f32, |a, &s| a.max(s.abs()));
            assert!(peak <= 1.0);
            let rms = (buf.iter().map(|&s| s * s).sum::<f32>() / buf.len() as f32).sqrt();
            (rms, peak, max_step)
        };

        // 1) Outdoors woodland (sky_light = 1.0, altitude = 16 m): calm gentle leaf breeze
        mixer.set_environment(1.0, 16.0);
        let (woodland_rms, woodland_peak, woodland_step) =
            measure_rms_and_smoothness(&mut mixer, 8_192, 16_384);
        assert!(
            woodland_rms > 0.002 && woodland_rms < 0.04,
            "Woodland breeze should be subtle & calming, rms={:.5}",
            woodland_rms
        );
        assert!(woodland_peak < 0.12 && woodland_step < 0.05);

        // 2) Deep underground cave (sky_light = 0.0, altitude = -287 m): fades to hushed stillness
        mixer.set_environment(0.0, -287.0);
        let (cave_rms, cave_peak, cave_step) =
            measure_rms_and_smoothness(&mut mixer, 48_000, 16_384);
        assert!(
            cave_rms < woodland_rms * 0.35,
            "Deep cave should hush outdoor breeze (woodland_rms={:.5}, cave_rms={:.5})",
            woodland_rms,
            cave_rms
        );
        assert!(cave_peak < 0.02 && cave_step < 0.05);

        // 3) High altitude soaring (sky_light = 1.0, altitude = 210 m): airy wind rush swells smoothly
        mixer.set_environment(1.0, 210.0);
        let (high_rms, high_peak, high_step) =
            measure_rms_and_smoothness(&mut mixer, 48_000, 16_384);
        assert!(
            high_rms > woodland_rms * 2.2,
            "High altitude (>85m) should swell above ground breeze (woodland={:.5}, high={:.5})",
            woodland_rms,
            high_rms
        );
        assert!(high_peak <= 0.45 && high_step < 0.06);

        // 4) Underwater crossfade while at high altitude still produces warm muffled hydro-ambience
        mixer.set_underwater(true);
        let (uw_rms, uw_peak, uw_step) = measure_rms_and_smoothness(&mut mixer, 24_000, 8_192);
        assert!(uw_rms > 0.003 && uw_peak < 0.30 && uw_step < 0.06);
        mixer.set_underwater(false);

        // 5) True pause silences ALL ambience (even high-altitude wind!) to exact 0.0
        mixer.set_paused(true);
        let mut ramp = vec![0.0_f32; 256 * 2];
        mixer.render_interleaved_stereo(&mut ramp);
        let mut paused_buf = vec![0.0_f32; 4096 * 2];
        mixer.render_interleaved_stereo(&mut paused_buf);
        assert_eq!(
            paused_buf.iter().fold(0.0_f32, |a, &s| a.max(s.abs())),
            0.0,
            "Paused mixer must silence all environment ambience completely"
        );
    }

    #[test]
    fn foley_has_four_distinct_variants_and_subtle_footstep_stereo_cadence() {
        assert_eq!(VARIANTS_PER_SOUND, 4);
        let bank = SoundBank::synthesize(48_000);
        for id in [
            SoundId::Footstep(SoundMaterial::Grass),
            SoundId::Footstep(SoundMaterial::Water),
            SoundId::SwimStroke,
        ] {
            let v0 = bank.get(id, 0);
            let v3 = bank.get(id, 3);
            let diff: f32 = v0
                .samples
                .iter()
                .zip(v3.samples.iter())
                .map(|(a, b)| (a - b).abs())
                .sum();
            assert!(diff > 1.0, "Variants 0 and 3 of {:?} must be organically distinct", id);
        }

        // Two consecutive footsteps at listener origin should alternate subtle stereo micro-pan
        let mut mixer = AudioMixer::new(48_000);
        mixer.set_volumes(1.0, 1.0, false);
        mixer.set_environment(0.0, -100.0); // hush outdoor breeze so step balance is crystal clear
        let mut settle = vec![0.0_f32; 48_000 * 2];
        mixer.render_interleaved_stereo(&mut settle);

        let measure_step_bias = |m: &mut AudioMixer| -> f32 {
            m.trigger_at(SoundId::Footstep(SoundMaterial::Wood), Vec3::ZERO, 0.8, 0.0);
            let mut buf = vec![0.0_f32; 4096 * 2];
            m.render_interleaved_stereo(&mut buf);
            let el: f32 = buf.iter().step_by(2).map(|&s| s * s).sum();
            let er: f32 = buf.iter().skip(1).step_by(2).map(|&s| s * s).sum();
            (er - el) / (er + el).max(1e-9)
        };

        let bias_1 = measure_step_bias(&mut mixer);
        let bias_2 = measure_step_bias(&mut mixer);
        assert!(
            bias_1 * bias_2 < 0.0,
            "Consecutive footsteps should alternate subtle L/R stereo micro-cadence (b1={:.4}, b2={:.4})",
            bias_1,
            bias_2
        );
        assert!(
            bias_1.abs() < 0.30 && bias_2.abs() < 0.30,
            "Footstep stereo micro-pan should stay subtle & natural"
        );
    }

    #[test]
    fn music_engine_all_five_moods_produce_rich_finite_audio_and_zero_volume_silences() {
        let sr = 48_000_u32;
        let moods = [
            MusicMood::Menu,
            MusicMood::Daylight,
            MusicMood::Night,
            MusicMood::Cave,
            MusicMood::Underwater,
        ];

        for mood in moods {
            let mut engine = MusicEngine::new(sr as f32);
            engine.set_mood(mood);

            // Render 3.0 seconds of stereo soundtrack so initial note onset + hall shimmer develop fully
            let frames = sr as usize * 3;
            let mut energy = 0.0_f64;
            let mut peak = 0.0_f32;
            for _ in 0..frames {
                let (l, r) = engine.next_stereo();
                assert!(l.is_finite() && r.is_finite(), "Non-finite sample in mood {:?}", mood);
                let l_lim = soft_clip(l);
                let r_lim = soft_clip(r);
                peak = peak.max(l_lim.abs().max(r_lim.abs()));
                energy += (l_lim as f64) * (l_lim as f64) + (r_lim as f64) * (r_lim as f64);
            }
            let rms = (energy / (frames as f64 * 2.0)).sqrt() as f32;
            println!("music mood {:?}: rms={:.5}, peak={:.4}", mood, rms, peak);
            assert!(
                rms > 0.004,
                "Music mood {:?} should produce rich harmonic energy (rms={:.5})",
                mood,
                rms
            );
            assert!(peak <= 1.0, "Music mood {:?} clipped past 1.0 (peak={:.4})", mood, peak);
        }

        // Verify mood resolver priorities cleanly
        assert_eq!(MusicEngine::resolve_mood(true, 1.0, 0.0, -20.0), MusicMood::Menu);
        assert_eq!(MusicEngine::resolve_mood(false, 0.5, 0.0, -20.0), MusicMood::Underwater);
        assert_eq!(MusicEngine::resolve_mood(false, 0.0, 0.1, 30.0), MusicMood::Cave);
        assert_eq!(MusicEngine::resolve_mood(false, 0.0, 1.0, 2.0), MusicMood::Night);
        assert_eq!(MusicEngine::resolve_mood(false, 0.0, 1.0, 25.0), MusicMood::Daylight);

        // Verify music_volume == 0.0 in AudioMixer silences music completely (while 0.72 produces audio)
        let mut mixer = AudioMixer::new(sr);
        mixer.set_volumes(1.0, 0.0, false); // SFX = 0 so only music contributes
        mixer.set_music_state(true, 18.0);
        mixer.set_music_volume(0.72);
        let mut loud = vec![0.0_f32; sr as usize * 2]; // 1.0 s stereo
        mixer.render_interleaved_stereo(&mut loud);
        let loud_rms = (loud.iter().map(|&s| s * s).sum::<f32>() / loud.len() as f32).sqrt();
        assert!(loud_rms > 0.004, "Mixer with music_volume=0.72 should output music (rms={:.5})", loud_rms);

        mixer.set_music_volume(0.0);
        let mut ramp = vec![0.0_f32; 16_384 * 2];
        mixer.render_interleaved_stereo(&mut ramp);
        let mut silent = vec![0.0_f32; 4096 * 2];
        mixer.render_interleaved_stereo(&mut silent);
        let silent_peak = silent.iter().fold(0.0_f32, |a, &s| a.max(s.abs()));
        assert!(
            silent_peak < 1e-5,
            "Setting music_volume = 0.0 must silence music cleanly (peak={:.6})",
            silent_peak
        );

        // Verify pausing silences active music completely to exact 0.0
        mixer.set_music_volume(0.72);
        let mut wake = vec![0.0_f32; 8192 * 2];
        mixer.render_interleaved_stereo(&mut wake);
        mixer.set_paused(true);
        let mut p_ramp = vec![0.0_f32; 256 * 2];
        mixer.render_interleaved_stereo(&mut p_ramp);
        let mut p_silent = vec![0.0_f32; 2048 * 2];
        mixer.render_interleaved_stereo(&mut p_silent);
        assert_eq!(
            p_silent.iter().fold(0.0_f32, |a, &s| a.max(s.abs())),
            0.0,
            "Paused mixer must silence active music to exact 0.0"
        );
    }

    #[test]
    fn stereo_reverb_cave_tail_has_measurably_longer_decay_than_open_sky() {
        let sr = 48_000_u32;

        // Direct StereoReverb tail check (cave fb=0.80 vs outdoor fb=0.34)
        let measure_reverb_tail = |fb: f32, damp: f32| -> f32 {
            let mut rev = StereoReverb::new(sr as f32);
            let mut tail_energy = 0.0_f32;
            let total = (sr as usize * 3) / 4; // 0.75 s
            let tail_start = sr as usize / 4;  // 0.25 s..0.75 s
            for i in 0..total {
                let imp = if i == 0 { 1.0 } else { 0.0 };
                let (wl, wr) = rev.process_stereo(imp, imp, fb, damp);
                assert!(wl.is_finite() && wr.is_finite());
                if i >= tail_start {
                    tail_energy += wl * wl + wr * wr;
                }
            }
            (tail_energy / ((total - tail_start) as f32 * 2.0)).sqrt()
        };
        let open_rev_tail = measure_reverb_tail(0.34, 0.54);
        let cave_rev_tail = measure_reverb_tail(0.80, 0.38);
        println!(
            "StereoReverb tail RMS (0.25..0.75s): open={:.6}, cave={:.6} (ratio={:.1}x)",
            open_rev_tail,
            cave_rev_tail,
            cave_rev_tail / open_rev_tail.max(1e-9)
        );
        assert!(
            cave_rev_tail > open_rev_tail * 8.0,
            "Cave StereoReverb tail must decay much longer than open sky (open={:.6}, cave={:.6})",
            open_rev_tail,
            cave_rev_tail
        );

        // End-to-end AudioMixer cave vs open-sky Stone hit tail comparison (subtracting idle ambience floor)
        let measure_mixer_hit_tail = |sky_light: f32| -> f32 {
            let measure_tail = |trigger_hit: bool| -> f32 {
                let mut mixer = AudioMixer::new(sr);
                mixer.set_volumes(1.0, 1.0, false);
                mixer.set_environment(sky_light, if sky_light < 0.1 { -280.0 } else { 16.0 });
                let mut settle = vec![0.0_f32; (sr as usize * 3 / 2) * 2];
                mixer.render_interleaved_stereo(&mut settle);

                if trigger_hit {
                    mixer.trigger_at(
                        SoundId::BlockHit(SoundMaterial::Stone),
                        Vec3::new(0.0, 0.0, -1.0),
                        0.95,
                        0.0,
                    );
                }
                let mut attack = vec![0.0_f32; (sr as usize / 5) * 2]; // 0.20 s
                mixer.render_interleaved_stereo(&mut attack);
                let mut tail = vec![0.0_f32; (sr as usize * 2 / 5) * 2]; // 0.20..0.60 s
                mixer.render_interleaved_stereo(&mut tail);

                let hp_c = BiquadCoeffs::highpass(sr as f32, 220.0, crate::dsp::BUTTERWORTH_Q);
                let mut hp = BiquadFilter::default();
                let mut energy = 0.0_f32;
                for f in 0..(tail.len() / 2) {
                    let m = 0.5 * (tail[f * 2] + tail[f * 2 + 1]);
                    let y = hp.process(m, &hp_c);
                    energy += y * y;
                }
                energy / (tail.len() as f32 * 0.5)
            };

            let with_hit = measure_tail(true);
            let baseline = measure_tail(false);
            (with_hit - baseline).max(0.0).sqrt()
        };

        let open_tail = measure_mixer_hit_tail(1.0);
        let cave_tail = measure_mixer_hit_tail(0.0);
        println!(
            "AudioMixer BlockHit(Stone) net reverb tail RMS (>220 Hz, 0.20..0.60s): open={:.6}, cave={:.6} (ratio={:.1}x)",
            open_tail,
            cave_tail,
            cave_tail / open_tail.max(1e-9)
        );
        assert!(
            cave_tail > open_tail * 5.0,
            "Deep cave mixer reverb tail must strongly exceed open sky (open={:.6}, cave={:.6})",
            open_tail,
            cave_tail
        );
    }

    #[test]
    fn flowing_water_ambience_responds_to_proximity_flow_and_stereo_pan() {
        let sr = 48_000_u32;
        let mut mixer = AudioMixer::new(sr);
        mixer.set_volumes(1.0, 1.0, false);
        mixer.set_environment(0.0, -50.0); // Hush outdoor breeze so stream response is isolated cleanly
        let mut settle = vec![0.0_f32; sr as usize * 2];
        mixer.render_interleaved_stereo(&mut settle);

        // Baseline dry (water proximity = 0.0)
        mixer.set_water_ambience(0.0, 0.0, 0.0);
        let mut dry = vec![0.0_f32; 8192 * 2];
        mixer.render_interleaved_stereo(&mut dry);
        let dry_rms = (dry.iter().map(|&s| s * s).sum::<f32>() / dry.len() as f32).sqrt();

        // Near calm pond on the right (prox = 0.85, flow = 0.15, pan = +0.8)
        mixer.set_water_ambience(0.85, 0.15, 0.80);
        let mut ramp_calm = vec![0.0_f32; 16_384 * 2];
        mixer.render_interleaved_stereo(&mut ramp_calm);
        let mut calm = vec![0.0_f32; 16_384 * 2];
        mixer.render_interleaved_stereo(&mut calm);
        let calm_rms = (calm.iter().map(|&s| s * s).sum::<f32>() / calm.len() as f32).sqrt();

        // Near rushing waterfall on the right (prox = 1.0, flow = 1.0, pan = +0.8)
        mixer.set_water_ambience(1.0, 1.0, 0.80);
        let mut ramp_rush = vec![0.0_f32; 16_384 * 2];
        mixer.render_interleaved_stereo(&mut ramp_rush);
        let mut rush = vec![0.0_f32; 16_384 * 2];
        mixer.render_interleaved_stereo(&mut rush);
        assert!(rush.iter().all(|s| s.is_finite()));
        let rush_rms = (rush.iter().map(|&s| s * s).sum::<f32>() / rush.len() as f32).sqrt();
        let rush_el: f32 = rush.iter().step_by(2).map(|&s| s * s).sum();
        let rush_er: f32 = rush.iter().skip(1).step_by(2).map(|&s| s * s).sum();
        println!(
            "Water ambience RMS: dry={:.5}, calm={:.5}, rush={:.5} (pan R/L={:.1}x)",
            dry_rms,
            calm_rms,
            rush_rms,
            rush_er / rush_el.max(1e-9)
        );
        assert!(
            calm_rms > dry_rms * 3.0,
            "Water proximity must clearly activate flowing-water ambience (dry={:.5}, calm={:.5})",
            dry_rms,
            calm_rms
        );
        assert!(
            rush_rms > calm_rms * 1.4,
            "Higher water flow intensity must increase stream energy (calm={:.5}, rush={:.5})",
            calm_rms,
            rush_rms
        );
        assert!(
            rush_er > rush_el * 3.5,
            "Positive stereo_pan must pan flowing water cleanly to the right ear (L={:.4}, R={:.4})",
            rush_el,
            rush_er
        );
    }
}
