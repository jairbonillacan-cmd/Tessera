use crate::aabb::{collect_world_colliders, sweep_axis, Aabb};
use devand_voxel::{raycast_world_ex, BlockSampler};
use glam::{IVec3, Mat4, Vec3};

/// Exposed water top-surface offset inside a water voxel (matches `devand_voxel::mesher`).
pub const WATER_SURFACE_HEIGHT: f32 = 0.86;

/// Returns `true` if `pt` lies inside a water volume, accounting for the recessed `0.86 m`
/// exposed water surface when the block above is non-water and non-opaque.
#[inline]
pub fn is_point_in_water<S: BlockSampler>(sampler: &S, pt: Vec3) -> bool {
    let bp = pt.floor().as_ivec3();
    if !sampler.get_block(bp).is_water() {
        return false;
    }
    let above = sampler.get_block(bp + IVec3::Y);
    if above.is_water() || above.is_opaque_full_cube() {
        true
    } else {
        (pt.y - bp.y as f32) <= WATER_SURFACE_HEIGHT
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CameraMode {
    FirstPerson,
    ThirdPersonBack,
    ThirdPersonFront,
    Isometric,
}

impl CameraMode {
    pub fn next(self) -> Self {
        match self {
            Self::FirstPerson => Self::ThirdPersonBack,
            Self::ThirdPersonBack => Self::ThirdPersonFront,
            Self::ThirdPersonFront => Self::Isometric,
            Self::Isometric => Self::FirstPerson,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::FirstPerson => "First Person",
            Self::ThirdPersonBack => "Third Person (Back)",
            Self::ThirdPersonFront => "Third Person (Front)",
            Self::Isometric => "Isometric",
        }
    }
}

/// Per-tick movement and action inputs for `PlayerController::step`.
/// `toggle_fly` is the edge-triggered fly toggle (bound to `F` by default) and never interferes
/// with continuous hold-Space jumping on ground.
#[derive(Debug, Clone, Copy, Default)]
pub struct MoveInput {
    pub forward: f32,
    pub right: f32,
    pub jump_held: bool,
    pub jump_just_pressed: bool,
    pub sprint: bool,
    pub sneak: bool,
    pub fly_up: bool,
    pub fly_down: bool,
    pub toggle_fly: bool,
}

/// Backwards-compatible alias for `MoveInput`.
pub type ControllerInput = MoveInput;

impl MoveInput {
    /// Builder helper to set the edge-triggered fly toggle (`toggle_fly`).
    #[inline]
    pub fn with_fly_toggle(mut self, fly_toggle_just_pressed: bool) -> Self {
        self.toggle_fly = fly_toggle_just_pressed;
        self
    }

    /// Returns whether the edge-triggered fly toggle was pressed this tick.
    #[inline]
    pub fn fly_toggle_just_pressed(self) -> bool {
        self.toggle_fly
    }
}

#[derive(Debug, Clone, Copy)]
struct WaterSample {
    in_water: bool,
    eyes_underwater: bool,
    submersion: f32,
    surface_y: Option<f32>,
}

/// High-craft deterministic 60 Hz voxel movement controller + procedural animation parameters:
/// - Swept AABB against 1m voxels, 0.25m sub-voxels, and sculpted tree trunks
/// - Smooth step-up (0.56m), coyote time, jump buffer, sneak edge-lock, crisp 3D flight
/// - Real swimming & underwater physics: entry cushioning, hydrodynamic drag, buoyancy, 3D swim, riverbank hop
/// - 4 Camera Modes: First Person, Third Person (Back), Third Person (Front), Isometric
/// - Smooth body yaw follow, walk/sprint/swim gait cycle, airborne blend, and block-interaction arm swing
#[derive(Debug, Clone)]
pub struct PlayerController {
    pub pos: Vec3,
    pub prev_pos: Vec3,
    pub vel: Vec3,
    pub yaw: f32,
    pub pitch: f32,

    // Character procedural animation state
    pub body_yaw: f32,
    pub prev_body_yaw: f32,
    pub gait_phase: f32,
    pub gait_blend: f32,
    pub air_blend: f32,
    pub swing_progress: f32, // 0.0 = idle, 0.0..1.0 = active break/place arm swing
    pub horiz_speed: f32,

    pub half_width: f32,
    pub stand_height: f32,
    pub sneak_height: f32,
    pub current_height: f32,

    pub eye_height: f32,
    pub prev_eye_height: f32,
    pub step_visual_offset: f32,
    pub prev_step_visual_offset: f32,

    pub on_ground: bool,
    pub flying: bool,
    pub sprinting: bool,
    pub sneaking: bool,
    pub in_water: bool,
    pub eyes_underwater: bool,
    pub water_submersion: f32,
    pub camera_mode: CameraMode,

    pub coyote_timer: f32,
    pub jump_buffer_timer: f32,
    pub double_tap_space_timer: f32,
    water_exit_boost_timer: f32,

    pub bob_phase: f32,
    pub prev_bob_phase: f32,
    pub bob_blend: f32,
    pub prev_bob_blend: f32,
    pub fov_offset: f32,
    pub prev_fov_offset: f32,
}

impl PlayerController {
    const WALK_SPEED: f32 = 5.4;
    const SPRINT_SPEED: f32 = 8.1;
    const SNEAK_SPEED: f32 = 2.45;
    const FLY_SPEED: f32 = 13.5;
    const FLY_SPRINT_SPEED: f32 = 35.0;
    const FLY_SPRINT_FOV_BOOST: f32 = 6.5;
    const SWIM_SPEED: f32 = 3.85;
    const SWIM_SPRINT_SPEED: f32 = 5.65;
    const SWIM_ASCEND_SPEED: f32 = 3.45;
    const SWIM_DIVE_SPEED: f32 = 3.35;
    const WATER_IDLE_SINK_SPEED: f32 = -0.75;
    const WATER_SURFACE_EXIT_VELOCITY: f32 = 8.15;
    const GRAVITY: f32 = 26.5;
    const JUMP_VELOCITY: f32 = 8.85;
    const STEP_UP_HEIGHT: f32 = 0.56;
    const COYOTE_SECS: f32 = 0.115;
    const JUMP_BUFFER_SECS: f32 = 0.165;
    const STAND_EYE: f32 = 1.62;
    const SNEAK_EYE: f32 = 1.28;

    pub fn new(spawn: Vec3, yaw: f32, pitch: f32) -> Self {
        Self {
            pos: spawn,
            prev_pos: spawn,
            vel: Vec3::ZERO,
            yaw,
            pitch,
            body_yaw: yaw,
            prev_body_yaw: yaw,
            gait_phase: 0.0,
            gait_blend: 0.0,
            air_blend: 0.0,
            swing_progress: 0.0,
            horiz_speed: 0.0,
            half_width: 0.30,
            stand_height: 1.80,
            sneak_height: 1.48,
            current_height: 1.80,
            eye_height: Self::STAND_EYE,
            prev_eye_height: Self::STAND_EYE,
            step_visual_offset: 0.0,
            prev_step_visual_offset: 0.0,
            on_ground: false,
            flying: false,
            sprinting: false,
            sneaking: false,
            in_water: false,
            eyes_underwater: false,
            water_submersion: 0.0,
            camera_mode: CameraMode::FirstPerson,
            coyote_timer: 0.0,
            jump_buffer_timer: 0.0,
            double_tap_space_timer: 0.0,
            water_exit_boost_timer: 0.0,
            bob_phase: 0.0,
            prev_bob_phase: 0.0,
            bob_blend: 0.0,
            prev_bob_blend: 0.0,
            fov_offset: 0.0,
            prev_fov_offset: 0.0,
        }
    }

    pub fn trigger_arm_swing(&mut self) {
        if !self.swing_progress.is_finite() || self.swing_progress <= 0.0 {
            self.swing_progress = 0.001;
        } else if self.swing_progress >= 0.30 {
            // Smoothly re-trigger rapid mining/building clicks into a fresh strike without snapping back to 0
            self.swing_progress = 0.12;
        }
    }

    pub fn aabb(&self) -> Aabb {
        Aabb::from_feet(self.pos, self.half_width, self.current_height)
    }

    /// Returns `true` if the given camera eye position is submerged in water.
    /// Useful for both First-Person and Third-Person underwater visual effects.
    #[inline]
    pub fn is_eye_underwater<S: BlockSampler>(&self, world: &S, eye: Vec3) -> bool {
        is_point_in_water(world, eye)
    }

    pub fn look_direction(&self) -> Vec3 {
        let (sy, cy) = self.yaw.sin_cos();
        let (sp, cp) = self.pitch.sin_cos();
        Vec3::new(cy * cp, sp, sy * cp).normalize()
    }

    pub fn cardinal_facing(&self) -> &'static str {
        let d = self.look_direction();
        if d.x.abs() > d.z.abs() {
            if d.x >= 0.0 {
                "East (+X)"
            } else {
                "West (-X)"
            }
        } else if d.z >= 0.0 {
            "South (+Z)"
        } else {
            "North (-Z)"
        }
    }

    pub fn apply_mouse_delta(&mut self, dx: f32, dy: f32, sensitivity: f32) {
        let scale = sensitivity * 0.015;
        self.yaw += dx * scale;
        self.pitch = (self.pitch - dy * scale).clamp(-1.54, 1.54);
    }

    fn sample_water_state<S: BlockSampler>(&self, sampler: &S) -> WaterSample {
        let feet_y = self.pos.y;
        let height = self.current_height.max(0.1);
        let head_y = feet_y + height;
        let r = self.half_width * 0.72;

        let sample_pts = [
            (self.pos.x, self.pos.z, 2.0f32),
            (self.pos.x - r, self.pos.z - r, 1.0),
            (self.pos.x + r, self.pos.z - r, 1.0),
            (self.pos.x - r, self.pos.z + r, 1.0),
            (self.pos.x + r, self.pos.z + r, 1.0),
        ];

        let y_min = feet_y.floor() as i32;
        let y_max = (head_y + 1.0).floor() as i32;

        let mut center_sub = 0.0f32;
        let mut weighted_sub = 0.0f32;
        let mut surface_y: Option<f32> = None;

        for (idx, &(px, pz, weight)) in sample_pts.iter().enumerate() {
            let bx = px.floor() as i32;
            let bz = pz.floor() as i32;
            let mut col_overlap = 0.0f32;

            for by in y_min..=y_max {
                if !sampler.get_block(IVec3::new(bx, by, bz)).is_water() {
                    continue;
                }
                let above = sampler.get_block(IVec3::new(bx, by + 1, bz));
                let exposed_surface = !above.is_water() && !above.is_opaque_full_cube();
                let w_top = if exposed_surface {
                    by as f32 + WATER_SURFACE_HEIGHT
                } else {
                    by as f32 + 1.0
                };

                let ov_lo = (by as f32).max(feet_y);
                let ov_hi = w_top.min(head_y);
                if ov_hi > ov_lo {
                    col_overlap += ov_hi - ov_lo;
                    if exposed_surface {
                        surface_y = Some(surface_y.map_or(w_top, |prev| prev.max(w_top)));
                    }
                } else if exposed_surface && by as f32 <= head_y + 0.5 && col_overlap > 0.0 {
                    surface_y = Some(surface_y.map_or(w_top, |prev| prev.max(w_top)));
                }
            }

            let sub = (col_overlap / height).clamp(0.0, 1.0);
            if idx == 0 {
                center_sub = sub;
            }
            weighted_sub += sub * weight;
        }

        let avg_sub = (weighted_sub / 6.0).clamp(0.0, 1.0);
        let submersion = center_sub.max(avg_sub);

        let eye_pos = self.pos + Vec3::Y * (self.eye_height + self.step_visual_offset);
        let eyes_underwater = is_point_in_water(sampler, eye_pos);
        let in_water = submersion > 0.08 || eyes_underwater;

        WaterSample {
            in_water,
            eyes_underwater,
            submersion,
            surface_y,
        }
    }

    fn apply_water_entry_cushion(&mut self) {
        if self.flying {
            return;
        }
        if self.vel.y < -2.5 {
            self.vel.y = (self.vel.y * 0.28).max(-6.0);
        }
        self.vel.x *= 0.72;
        self.vel.z *= 0.72;
    }

    pub fn step<S: BlockSampler>(&mut self, sampler: &S, input: MoveInput, dt: f32) {
        self.prev_pos = self.pos;
        self.prev_eye_height = self.eye_height;
        self.prev_step_visual_offset = self.step_visual_offset;
        self.prev_fov_offset = self.fov_offset;
        self.prev_body_yaw = self.body_yaw;
        self.prev_bob_phase = self.bob_phase;
        self.prev_bob_blend = self.bob_blend;

        self.step_visual_offset *= (-16.0 * dt).exp();
        if self.step_visual_offset.abs() < 0.001 {
            self.step_visual_offset = 0.0;
        }

        if self.water_exit_boost_timer > 0.0 {
            self.water_exit_boost_timer = (self.water_exit_boost_timer - dt).max(0.0);
        }

        // Advance right-arm block-break/place swing animation strictly bounded in [0.0, 1.0)
        if !self.swing_progress.is_finite() || self.swing_progress < 0.0 {
            self.swing_progress = 0.0;
        } else if self.swing_progress > 0.0 {
            self.swing_progress = (self.swing_progress + dt.max(0.0) * 4.4).clamp(0.0, 1.0);
            if self.swing_progress >= 1.0 {
                self.swing_progress = 0.0;
            }
        }

        if self.double_tap_space_timer > 0.0 {
            self.double_tap_space_timer = (self.double_tap_space_timer - dt).max(0.0);
        }

        // Dedicated Fly key (`F` by default) toggles flying cleanly without interfering with rapid jumping!
        if input.toggle_fly {
            self.flying = !self.flying;
            self.vel.y = 0.0;
            if self.flying {
                self.on_ground = false;
                self.coyote_timer = 0.0;
                self.jump_buffer_timer = 0.0;
                self.water_exit_boost_timer = 0.0;
            }
        }

        // Sample current water immersion before physics integration
        let was_in_water = self.in_water;
        let pre_water = self.sample_water_state(sampler);
        self.in_water = pre_water.in_water;
        self.eyes_underwater = pre_water.eyes_underwater;
        self.water_submersion = pre_water.submersion;

        if !was_in_water && self.in_water {
            self.apply_water_entry_cushion();
        }

        let forward_flat = Vec3::new(self.yaw.cos(), 0.0, self.yaw.sin()).normalize_or_zero();
        let right_flat = Vec3::new(-forward_flat.z, 0.0, forward_flat.x);
        let mut wish = forward_flat * input.forward + right_flat * input.right;
        if wish.length_squared() > 1.0 {
            wish = wish.normalize();
        }

        self.sneaking = input.sneak && !self.flying && !self.in_water;
        self.sprinting = if self.flying {
            input.sprint
                && (wish.length_squared() > 0.01
                    || input.fly_up
                    || input.jump_held
                    || input.fly_down
                    || input.sneak)
        } else {
            input.sprint && input.forward > 0.2 && !self.sneaking
        };

        let target_height = if self.sneaking {
            self.sneak_height
        } else {
            self.stand_height
        };
        if target_height > self.current_height {
            let probe = Aabb::from_feet(self.pos, self.half_width - 0.01, target_height);
            let mut cols = Vec::with_capacity(16);
            collect_world_colliders(sampler, probe, &mut cols);
            if !cols.iter().any(|c| probe.intersects(c)) {
                self.current_height = target_height;
            } else {
                self.sneaking = true;
            }
        } else {
            self.current_height = target_height;
        }

        let target_eye = if self.sneaking {
            Self::SNEAK_EYE
        } else {
            Self::STAND_EYE
        };
        self.eye_height += (target_eye - self.eye_height) * (1.0 - (-18.0 * dt).exp());

        let mut colliders = Vec::with_capacity(48);

        if self.flying {
            self.on_ground = false;
            let speed = if input.sprint {
                Self::FLY_SPRINT_SPEED
            } else {
                Self::FLY_SPEED
            };
            let fly_up = input.fly_up || input.jump_held;
            let fly_down = input.fly_down || input.sneak;
            let vertical = (fly_up as i32 - fly_down as i32) as f32;
            let target_vel = wish * speed + Vec3::Y * (vertical * speed * 0.72);
            let accel = 1.0 - (-13.0 * dt).exp();
            self.vel = self.vel.lerp(target_vel, accel);
            self.move_with_collision(sampler, self.vel * dt, false, false, &mut colliders);
            self.on_ground = false;
        } else if self.in_water {
            self.coyote_timer = 0.0;
            self.jump_buffer_timer = 0.0;

            let swim_speed = if input.sprint && input.forward > 0.2 {
                Self::SWIM_SPRINT_SPEED
            } else {
                Self::SWIM_SPEED
            };
            let look = self.look_direction();
            let target_horiz = wish * swim_speed;

            // Check if the player is actively executing a riverbank exit hop
            if self.water_exit_boost_timer > 0.0 {
                // Air-like arc out of the water onto the riverbank while preserving horizontal drive
                let horiz_alpha = 1.0 - (-9.0 * dt).exp();
                self.vel.x += (target_horiz.x - self.vel.x) * horiz_alpha;
                self.vel.z += (target_horiz.z - self.vel.z) * horiz_alpha;
                self.vel.y = (self.vel.y - Self::GRAVITY * dt).max(-12.0);
                if self.vel.y <= 0.0 {
                    self.water_exit_boost_timer = 0.0;
                }
            } else {
                // Hydrodynamic drag & fluid 3D swimming + natural buoyancy
                let horiz_rate = if wish.length_squared() > 0.01 { 7.5 } else { 5.0 };
                let alpha_h = 1.0 - (-horiz_rate * dt).exp();
                self.vel.x += (target_horiz.x - self.vel.x) * alpha_h;
                self.vel.z += (target_horiz.z - self.vel.z) * alpha_h;

                let active_pitch_swim = input.forward > 0.1
                    && (self.eyes_underwater || (look.y < -0.12 && self.water_submersion > 0.45));
                let target_vy = if input.jump_held {
                    if let Some(surface_y) = pre_water.surface_y {
                        // Treading cleanly at the surface (head comfortably above waterline)
                        let float_y = surface_y - 0.92;
                        if self.pos.y >= float_y - 0.18 {
                            ((float_y - self.pos.y) * 6.0).clamp(-0.6, Self::SWIM_ASCEND_SPEED)
                        } else {
                            Self::SWIM_ASCEND_SPEED
                        }
                    } else {
                        Self::SWIM_ASCEND_SPEED
                    }
                } else if input.sneak {
                    -Self::SWIM_DIVE_SPEED
                } else if active_pitch_swim {
                    // Fluid 3D swimming along look pitch when underwater
                    let mut pitch_drive = look.y * input.forward.max(0.0) * swim_speed * 0.92;
                    if !self.eyes_underwater {
                        pitch_drive = pitch_drive.min(0.15);
                    }
                    pitch_drive
                } else {
                    // Gentle natural buoyancy sink when idle underwater
                    Self::WATER_IDLE_SINK_SPEED
                };

                let vert_rate = if input.jump_held || input.sneak {
                    8.5
                } else if active_pitch_swim {
                    7.5
                } else {
                    5.2
                };
                let alpha_v = 1.0 - (-vert_rate * dt).exp();
                self.vel.y += (target_vy - self.vel.y) * alpha_v;

                // Clean riverbank hop: holding Space + moving into a 1-block bank at the water surface
                if input.jump_held
                    && !self.eyes_underwater
                    && wish.length_squared() > 0.04
                    && self.vel.y < 3.5
                {
                    if let Some(surface_y) = pre_water.surface_y {
                        if self.pos.y >= surface_y - 1.25 {
                            let wish_dir = wish.normalize();
                            let bank_probe = self.aabb().translate(wish_dir * 0.24);
                            collect_world_colliders(sampler, bank_probe, &mut colliders);
                            let hitting_bank = colliders.iter().any(|c| bank_probe.intersects(c));
                            if hitting_bank {
                                let landing_probe = Aabb::from_feet(
                                    Vec3::new(
                                        self.pos.x + wish_dir.x * 0.38,
                                        surface_y + 0.18,
                                        self.pos.z + wish_dir.z * 0.38,
                                    ),
                                    self.half_width - 0.04,
                                    self.current_height,
                                );
                                collect_world_colliders(sampler, landing_probe, &mut colliders);
                                let landing_clear =
                                    !colliders.iter().any(|c| landing_probe.intersects(c));
                                if landing_clear {
                                    self.vel.y = Self::WATER_SURFACE_EXIT_VELOCITY;
                                    self.water_exit_boost_timer = 0.28;
                                    self.on_ground = false;
                                }
                            }
                        }
                    }
                }
            }

            self.move_with_collision(sampler, self.vel * dt, false, false, &mut colliders);
        } else {
            if self.on_ground {
                self.coyote_timer = Self::COYOTE_SECS;
            } else {
                self.coyote_timer = (self.coyote_timer - dt).max(0.0);
            }
            if input.jump_just_pressed {
                self.jump_buffer_timer = Self::JUMP_BUFFER_SECS;
            } else {
                self.jump_buffer_timer = (self.jump_buffer_timer - dt).max(0.0);
            }

            let target_speed = if self.sneaking {
                Self::SNEAK_SPEED
            } else if self.sprinting {
                Self::SPRINT_SPEED
            } else {
                Self::WALK_SPEED
            };
            let target_horiz = wish * target_speed;

            let horiz_rate = if self.on_ground {
                if wish.length_squared() > 0.01 { 18.0 } else { 22.0 }
            } else if wish.length_squared() > 0.01 {
                5.5
            } else {
                1.8
            };
            let alpha = 1.0 - (-horiz_rate * dt).exp();
            self.vel.x += (target_horiz.x - self.vel.x) * alpha;
            self.vel.z += (target_horiz.z - self.vel.z) * alpha;

            // Responsive jumping: supports BOTH holding Space to bunny-hop continuously AND buffered taps!
            let wants_jump = self.jump_buffer_timer > 0.0 || (input.jump_held && self.on_ground);
            if wants_jump && self.coyote_timer > 0.0 {
                self.vel.y = Self::JUMP_VELOCITY;
                self.on_ground = false;
                self.coyote_timer = 0.0;
                self.jump_buffer_timer = 0.0;
            }

            if !input.jump_held && self.vel.y > 3.8 {
                self.vel.y -= Self::GRAVITY * 0.65 * dt;
            }

            self.vel.y = (self.vel.y - Self::GRAVITY * dt).max(-48.0);

            self.move_with_collision(
                sampler,
                self.vel * dt,
                self.on_ground && !self.sneaking,
                self.on_ground && self.sneaking,
                &mut colliders,
            );
        }

        // Refresh post-movement water state so public fields & entry cushioning are exact this tick
        let post_water = self.sample_water_state(sampler);
        let entered_during_move = !self.in_water && post_water.in_water;
        self.in_water = post_water.in_water;
        self.eyes_underwater = post_water.eyes_underwater;
        self.water_submersion = post_water.submersion;
        if entered_during_move {
            self.apply_water_entry_cushion();
        }
        if !self.in_water {
            self.water_exit_boost_timer = 0.0;
        }

        // Update character procedural animation variables
        let horiz_vel = Vec3::new(self.vel.x, 0.0, self.vel.z);
        let horiz_speed = horiz_vel.length();
        self.horiz_speed = horiz_speed;

        // Smooth body yaw: aligns with movement direction when moving, softly trails head look when idle
        let target_body_yaw = if horiz_speed > 0.45 {
            let move_yaw = horiz_vel.z.atan2(horiz_vel.x);
            // Keep torso generally facing forward when strafing backwards
            let diff = wrap_angle(move_yaw - self.yaw);
            if diff.abs() > 1.85 {
                self.yaw
            } else {
                self.yaw + diff * 0.45
            }
        } else {
            let head_diff = wrap_angle(self.yaw - self.body_yaw);
            if head_diff.abs() > 0.72 {
                self.yaw - head_diff.signum() * 0.72
            } else {
                self.body_yaw
            }
        };
        let yaw_step = wrap_angle(target_body_yaw - self.body_yaw);
        self.body_yaw += yaw_step * (1.0 - (-11.0 * dt).exp());

        // Gait cycle phase & smooth walk/sprint/swim/air blends
        let gait_target = if self.flying {
            0.0
        } else if self.in_water {
            (self.vel.length() / Self::SWIM_SPEED).clamp(0.15, 1.2)
        } else {
            (horiz_speed / Self::WALK_SPEED).clamp(0.0, 1.45)
        };
        self.gait_blend += (gait_target - self.gait_blend) * (1.0 - (-12.0 * dt).exp());
        if (horiz_speed > 0.25 || (self.in_water && self.vel.length() > 0.25)) && !self.flying {
            let rate = if self.in_water {
                3.6 + self.vel.length() * 0.9
            } else {
                4.6 + horiz_speed * 1.15
            };
            self.gait_phase += dt * rate;
        }

        let air_target = if !self.on_ground && !self.flying && !self.in_water {
            1.0
        } else {
            0.0
        };
        self.air_blend += (air_target - self.air_blend) * (1.0 - (-10.0 * dt).exp());

        // FOV widening & smooth grounded stride glide
        let target_fov_offset = if self.flying && input.sprint && self.vel.length() > 14.0 {
            Self::FLY_SPRINT_FOV_BOOST
        } else if self.in_water && input.sprint && horiz_speed > 3.5 {
            4.5
        } else if self.sprinting && horiz_speed > 5.8 {
            7.5
        } else {
            0.0
        };
        self.fov_offset += (target_fov_offset - self.fov_offset) * (1.0 - (-10.0 * dt).exp());

        let bob_target = if self.on_ground && !self.flying && !self.in_water && horiz_speed > 0.4 {
            (horiz_speed / Self::WALK_SPEED).clamp(0.0, 1.0)
        } else {
            0.0
        };
        self.bob_blend += (bob_target - self.bob_blend) * (1.0 - (-12.0 * dt).exp());
        if bob_target > 0.05 {
            self.bob_phase += dt * (6.2 + horiz_speed * 0.45);
        }
    }

    fn move_with_collision<S: BlockSampler>(
        &mut self,
        sampler: &S,
        mut delta: Vec3,
        allow_step_up: bool,
        sneak_edge_clamp: bool,
        colliders: &mut Vec<Aabb>,
    ) {
        if sneak_edge_clamp {
            let probe_x = Aabb::from_feet(
                Vec3::new(self.pos.x + delta.x, self.pos.y - 0.12, self.pos.z),
                self.half_width - 0.02,
                0.15,
            );
            collect_world_colliders(sampler, probe_x, colliders);
            if !colliders.iter().any(|c| probe_x.intersects(c)) {
                delta.x = 0.0;
                self.vel.x = 0.0;
            }

            let probe_z = Aabb::from_feet(
                Vec3::new(self.pos.x + delta.x, self.pos.y - 0.12, self.pos.z + delta.z),
                self.half_width - 0.02,
                0.15,
            );
            collect_world_colliders(sampler, probe_z, colliders);
            if !colliders.iter().any(|c| probe_z.intersects(c)) {
                delta.z = 0.0;
                self.vel.z = 0.0;
            }
        }

        let start_aabb = self.aabb();
        let broad = start_aabb
            .expanded(delta)
            .expanded(Vec3::new(0.0, Self::STEP_UP_HEIGHT + 0.15, 0.0))
            .expanded(Vec3::new(0.0, -0.05, 0.0));
        collect_world_colliders(sampler, broad, colliders);

        let mut cur = start_aabb;
        let dx_direct = sweep_axis(cur, colliders, 0, delta.x);
        cur = cur.translate(Vec3::new(dx_direct, 0.0, 0.0));
        let dz_direct = sweep_axis(cur, colliders, 2, delta.z);
        let direct_horiz_sq = dx_direct * dx_direct + dz_direct * dz_direct;
        let blocked_horiz =
            (dx_direct - delta.x).abs() > 1e-4 || (dz_direct - delta.z).abs() > 1e-4;

        let mut stepped = false;
        if allow_step_up && blocked_horiz {
            let up = sweep_axis(start_aabb, colliders, 1, Self::STEP_UP_HEIGHT);
            if up > 0.05 {
                let raised = start_aabb.translate(Vec3::new(0.0, up, 0.0));
                let sx = sweep_axis(raised, colliders, 0, delta.x);
                let raised_x = raised.translate(Vec3::new(sx, 0.0, 0.0));
                let sz = sweep_axis(raised_x, colliders, 2, delta.z);
                let step_horiz_sq = sx * sx + sz * sz;
                if step_horiz_sq > direct_horiz_sq + 1e-5 {
                    let raised_xz = raised_x.translate(Vec3::new(0.0, 0.0, sz));
                    let down = sweep_axis(raised_xz, colliders, 1, -up);
                    let net_y = up + down;
                    if net_y > 0.01 && net_y <= Self::STEP_UP_HEIGHT + 0.01 {
                        self.pos.x += sx;
                        self.pos.z += sz;
                        self.pos.y += net_y;
                        self.step_visual_offset -= net_y;
                        stepped = true;
                    }
                }
            }
        }

        if !stepped {
            self.pos.x += dx_direct;
            self.pos.z += dz_direct;
            if (dx_direct - delta.x).abs() > 1e-4 {
                self.vel.x = 0.0;
            }
            if (dz_direct - delta.z).abs() > 1e-4 {
                self.vel.z = 0.0;
            }
        }

        let cur_y = self.aabb();
        let dy = sweep_axis(cur_y, colliders, 1, delta.y);
        self.pos.y += dy;
        let hit_vertical = (dy - delta.y).abs() > 1e-5;
        if hit_vertical {
            if delta.y < 0.0 {
                self.on_ground = true;
            }
            self.vel.y = 0.0;
        } else if delta.y <= 0.0 && !self.flying {
            // Secondary contact probe prevents single-tick `on_ground` flicker on flat seams
            let probe_dy = sweep_axis(self.aabb(), colliders, 1, -0.004);
            self.on_ground = probe_dy.abs() < 0.002;
            if self.on_ground && self.vel.y < 0.0 {
                self.vel.y = 0.0;
            }
        } else {
            self.on_ground = false;
        }
    }

    pub fn interpolated_body_yaw(&self, alpha: f32) -> f32 {
        self.prev_body_yaw + wrap_angle(self.body_yaw - self.prev_body_yaw) * alpha
    }

    pub fn build_camera<S: BlockSampler>(
        &self,
        sampler: &S,
        alpha: f32,
        aspect: f32,
        base_fov_deg: f32,
        head_bob_enabled: bool,
    ) -> CameraMatrices {
        let interp_pos = self.prev_pos.lerp(self.pos, alpha);
        let interp_eye = self.prev_eye_height + (self.eye_height - self.prev_eye_height) * alpha;
        let interp_step = self.prev_step_visual_offset
            + (self.step_visual_offset - self.prev_step_visual_offset) * alpha;
        let interp_fov = self.prev_fov_offset + (self.fov_offset - self.prev_fov_offset) * alpha;
        let interp_bob_phase =
            self.prev_bob_phase + (self.bob_phase - self.prev_bob_phase) * alpha;
        let interp_bob_blend =
            self.prev_bob_blend + (self.bob_blend - self.prev_bob_blend) * alpha;

        let head = interp_pos + Vec3::Y * (interp_eye + interp_step);
        let forward = self.look_direction();
        let (sy, cy) = self.yaw.sin_cos();
        let right_basis = Vec3::new(-sy, 0.0, cy);
        let up_basis = right_basis.cross(forward).normalize_or_zero();

        match self.camera_mode {
            CameraMode::FirstPerson => {
                let mut eye = head;
                if head_bob_enabled && interp_bob_blend > 0.005 && !self.in_water && !self.flying {
                    // Grounded, silky stride glide (<= 0.0045 m vertical + soft horizontal micro-sway)
                    // so walking feels steady and natural — never hopping!
                    let strength = interp_bob_blend.min(1.0);
                    let bob_y = (interp_bob_phase * 2.0).sin() * 0.0045 * strength;
                    let bob_x = interp_bob_phase.cos() * 0.0085 * strength;
                    eye += Vec3::Y * bob_y + right_basis * bob_x;
                }
                let fov = (base_fov_deg + interp_fov).clamp(50.0, 115.0).to_radians();
                let view = Mat4::look_to_rh(eye, forward, up_basis);
                let mut proj = Mat4::perspective_rh(fov, aspect.max(0.1), 0.08, 1200.0);
                proj.y_axis.y *= -1.0;
                CameraMatrices {
                    eye,
                    forward,
                    view,
                    proj,
                    view_proj: proj * view,
                }
            }
            CameraMode::ThirdPersonBack => {
                let desired_dist = 4.4;
                let back_dir = -forward;
                let dist = if let Some(hit) =
                    raycast_world_ex(sampler, head, back_dir, desired_dist, true, false)
                {
                    (hit.distance - 0.30).max(0.85)
                } else {
                    desired_dist
                };
                let eye = head + back_dir * dist + Vec3::Y * 0.22;
                let target = head + forward * 1.4;
                let tp_forward = (target - eye).normalize_or_zero();
                let tp_up = if tp_forward.y.abs() > 0.995 {
                    up_basis
                } else {
                    Vec3::Y
                };
                let fov = (base_fov_deg + interp_fov * 0.55)
                    .clamp(50.0, 110.0)
                    .to_radians();
                let view = Mat4::look_at_rh(eye, target, tp_up);
                let mut proj = Mat4::perspective_rh(fov, aspect.max(0.1), 0.1, 1200.0);
                proj.y_axis.y *= -1.0;
                CameraMatrices {
                    eye,
                    forward: tp_forward,
                    view,
                    proj,
                    view_proj: proj * view,
                }
            }
            CameraMode::ThirdPersonFront => {
                // Front-facing selfie/showcase camera looking straight back at the explorer's face!
                let desired_dist = 3.85;
                let front_dir = Vec3::new(
                    forward.x,
                    (-forward.y * 0.55 + 0.10).clamp(-0.65, 0.72),
                    forward.z,
                )
                .normalize_or_zero();
                let pivot = head - Vec3::Y * 0.24;
                let dist = if let Some(hit) =
                    raycast_world_ex(sampler, pivot, front_dir, desired_dist, true, false)
                {
                    (hit.distance - 0.28).max(0.95)
                } else {
                    desired_dist
                };
                let eye = pivot + front_dir * dist;
                let target = pivot + Vec3::Y * 0.08;
                let fov = (base_fov_deg * 0.92).clamp(50.0, 100.0).to_radians();
                let view = Mat4::look_at_rh(eye, target, Vec3::Y);
                let mut proj = Mat4::perspective_rh(fov, aspect.max(0.1), 0.1, 1200.0);
                proj.y_axis.y *= -1.0;
                CameraMatrices {
                    eye,
                    forward: (target - eye).normalize_or_zero(),
                    view,
                    proj,
                    view_proj: proj * view,
                }
            }
            CameraMode::Isometric => {
                let iso_yaw = self.yaw - std::f32::consts::FRAC_PI_4;
                let iso_dir =
                    Vec3::new(iso_yaw.cos() * 0.72, -0.68, iso_yaw.sin() * 0.72).normalize();
                let target = interp_pos + Vec3::Y * 1.1;
                let eye = target - iso_dir * 26.0;
                let view = Mat4::look_at_rh(eye, target, Vec3::Y);
                let half_h = 11.5;
                let half_w = half_h * aspect.max(0.1);
                let mut proj = Mat4::orthographic_rh(-half_w, half_w, -half_h, half_h, 0.5, 220.0);
                proj.y_axis.y *= -1.0;
                CameraMatrices {
                    eye,
                    forward: iso_dir,
                    view,
                    proj,
                    view_proj: proj * view,
                }
            }
        }
    }
}

#[inline]
fn wrap_angle(mut a: f32) -> f32 {
    while a > std::f32::consts::PI {
        a -= std::f32::consts::TAU;
    }
    while a < -std::f32::consts::PI {
        a += std::f32::consts::TAU;
    }
    a
}

#[derive(Debug, Clone, Copy)]
pub struct CameraMatrices {
    pub eye: Vec3,
    pub forward: Vec3,
    pub view: Mat4,
    pub proj: Mat4,
    pub view_proj: Mat4,
}

impl CameraMatrices {
    /// Orthonormal camera right vector extracted directly from row 0 of `self.view`.
    /// Mathematically exact and free of gimbal collapse even at `±89°` pitch.
    #[inline]
    pub fn right(&self) -> Vec3 {
        let r = self.view.row(0).truncate();
        let len_sq = r.length_squared();
        if len_sq > 1e-8 && r.is_finite() {
            r * len_sq.sqrt().recip()
        } else {
            Vec3::X
        }
    }

    /// Orthonormal camera up vector extracted directly from row 1 of `self.view`.
    /// Mathematically exact and free of gimbal collapse even at `±89°` pitch.
    #[inline]
    pub fn up(&self) -> Vec3 {
        let u = self.view.row(1).truncate();
        let len_sq = u.length_squared();
        if len_sq > 1e-8 && u.is_finite() {
            u * len_sq.sqrt().recip()
        } else {
            Vec3::Y
        }
    }

    /// Orthonormal camera forward vector extracted directly from `-row 2` of `self.view`.
    #[inline]
    pub fn view_forward(&self) -> Vec3 {
        let f = -self.view.row(2).truncate();
        let len_sq = f.length_squared();
        if len_sq > 1e-8 && f.is_finite() {
            f * len_sq.sqrt().recip()
        } else {
            self.forward.normalize_or_zero()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use devand_voxel::{BlockId, BlockSampler};
    use glam::IVec3;

    struct FlatFloor;
    impl BlockSampler for FlatFloor {
        fn get_block(&self, p: IVec3) -> BlockId {
            if p.y < 16 {
                BlockId::STONE
            } else {
                BlockId::AIR
            }
        }
    }

    /// Pond carved from flat ground (`y = 16` surface, pond basin `x in 0..8, z in 0..8`,
    /// water at `y = 13..=15`, stone bed at `y <= 12`, solid bank outside at `y <= 15`).
    struct PondWorld;
    impl BlockSampler for PondWorld {
        fn get_block(&self, p: IVec3) -> BlockId {
            let in_basin = (0..8).contains(&p.x) && (0..8).contains(&p.z);
            if in_basin {
                if p.y < 13 {
                    BlockId::STONE
                } else if p.y <= 15 {
                    BlockId::WATER
                } else {
                    BlockId::AIR
                }
            } else if p.y < 16 {
                BlockId::GRASS
            } else {
                BlockId::AIR
            }
        }
    }

    #[test]
    fn walking_300_ticks_across_flat_ground_and_chunk_seams_never_hops() {
        let world = FlatFloor;
        // Start near the x=32 chunk boundary and walk diagonally across multiple block & chunk seams
        let mut p = PlayerController::new(Vec3::new(28.5, 16.0, -2.5), 0.32, 0.0);
        let dt = 1.0 / 60.0;

        for _ in 0..5 {
            p.step(&world, MoveInput::default(), dt);
        }
        let start_y = p.pos.y;
        assert!(p.on_ground);

        let mut max_eye_dev = 0.0f32;
        for tick in 0..300 {
            let inp = MoveInput {
                forward: 1.0,
                sprint: tick >= 150,
                ..Default::default()
            };
            p.step(&world, inp, dt);
            assert!(
                p.on_ground,
                "on_ground flickered false on flat ground at tick {tick} (pos={:?})",
                p.pos
            );
            assert!(
                (p.pos.y - start_y).abs() < 1e-4,
                "Vertical hop/drift detected at tick {tick}: pos.y={}, start_y={start_y}",
                p.pos.y
            );
            let cam = p.build_camera(&world, 0.5, 16.0 / 9.0, 78.0, true);
            let expected_eye_y = start_y + PlayerController::STAND_EYE;
            max_eye_dev = max_eye_dev.max((cam.eye.y - expected_eye_y).abs());
        }
        assert!(
            p.pos.x > 40.0,
            "Player should have crossed the x=32 chunk seam (x={})",
            p.pos.x
        );
        assert!(
            max_eye_dev <= 0.008,
            "Head-bob vertical glide must stay <= 0.008m (got {max_eye_dev:.5}m)"
        );
    }

    #[test]
    fn continuous_jumping_while_holding_space_never_stalls_or_flies() {
        let world = FlatFloor;
        let mut p = PlayerController::new(Vec3::new(0.5, 16.0, 0.5), 0.0, 0.0);
        let dt = 1.0 / 60.0;

        // Settle cleanly onto the floor
        for _ in 0..5 {
            p.step(&world, MoveInput::default(), dt);
        }
        assert!(p.on_ground);

        // Hold Space continuously for 2.5 seconds (150 ticks): must perform >= 3 consecutive jumps!
        let mut jumps_detected = 0;
        let mut prev_on_ground = true;
        for _ in 0..150 {
            let inp = MoveInput {
                forward: 1.0,
                jump_held: true,
                ..Default::default()
            };
            p.step(&world, inp, dt);
            assert!(!p.flying, "Holding space must never toggle fly mode");
            if prev_on_ground && !p.on_ground && p.vel.y > 4.0 {
                jumps_detected += 1;
            }
            prev_on_ground = p.on_ground;
        }
        assert!(
            jumps_detected >= 3,
            "Expected >= 3 consecutive jumps while holding Space, got {jumps_detected}"
        );
    }

    #[test]
    fn fly_toggle_and_vertical_flight_controls_work_reliably() {
        let world = FlatFloor;
        let mut p = PlayerController::new(Vec3::new(0.5, 16.0, 0.5), 0.0, 0.0);
        let dt = 1.0 / 60.0;

        // Toggle flight ON via edge press
        p.step(&world, ControllerInput::default().with_fly_toggle(true), dt);
        assert!(p.flying);
        assert!(!p.on_ground);

        // Ascend smoothly using Space (`jump_held`) + Sprint boost
        let y_before_up = p.pos.y;
        for _ in 0..30 {
            p.step(
                &world,
                MoveInput {
                    jump_held: true,
                    sprint: true,
                    ..Default::default()
                },
                dt,
            );
        }
        assert!(
            p.pos.y > y_before_up + 4.0,
            "Expected crisp ascent while flying with Space+Sprint (delta={})",
            p.pos.y - y_before_up
        );

        // Descend smoothly using Sneak
        let y_before_down = p.pos.y;
        for _ in 0..30 {
            p.step(
                &world,
                MoveInput {
                    sneak: true,
                    ..Default::default()
                },
                dt,
            );
        }
        assert!(
            p.pos.y < y_before_down - 2.0,
            "Expected smooth descent while flying with Sneak (delta={})",
            p.pos.y - y_before_down
        );

        // Toggle flight OFF cleanly
        p.step(&world, ControllerInput::default().with_fly_toggle(true), dt);
        assert!(!p.flying);
    }

    #[test]
    fn swimming_cushions_fall_tracks_immersion_swims_up_dives_and_exits_bank() {
        let world = PondWorld;
        let dt = 1.0 / 60.0;

        // 1. Fall from high altitude into the pond: water cushions vertical impact!
        let mut p = PlayerController::new(Vec3::new(4.0, 26.0, 4.0), 0.0, 0.0);
        let mut max_air_fall_speed = 0.0f32;
        let mut entered = false;
        for _ in 0..120 {
            p.step(&world, MoveInput::default(), dt);
            if !p.in_water {
                max_air_fall_speed = max_air_fall_speed.max(-p.vel.y);
            } else if !entered {
                entered = true;
                assert!(
                    p.vel.y > -7.0,
                    "Water entry must cushion high fall speed (air peak={max_air_fall_speed}, after entry={})",
                    p.vel.y
                );
            }
        }
        assert!(entered, "Player should have plunged into the pond");
        assert!(p.in_water);
        assert!(p.eyes_underwater, "Idle player should sink underwater in 3-block pond");
        assert!(p.water_submersion > 0.9);

        // Verify camera eye underwater helper matches exact 15.86 surface
        assert!(p.is_eye_underwater(&world, Vec3::new(4.0, 15.80, 4.0)));
        assert!(!p.is_eye_underwater(&world, Vec3::new(4.0, 15.90, 4.0)));

        // 2. Swim upward with Space from the bottom of the pond
        let bottom_y = p.pos.y;
        for _ in 0..60 {
            p.step(
                &world,
                MoveInput {
                    jump_held: true,
                    ..Default::default()
                },
                dt,
            );
        }
        assert!(
            p.pos.y > bottom_y + 1.2,
            "Holding Space underwater must swim upward smoothly (bottom={bottom_y}, now={})",
            p.pos.y
        );
        assert!(
            !p.eyes_underwater,
            "Holding Space should bring eyes cleanly above the water surface (pos.y={})",
            p.pos.y
        );

        // 3. Dive downward with Sneak
        let surface_y = p.pos.y;
        for _ in 0..45 {
            p.step(
                &world,
                MoveInput {
                    sneak: true,
                    ..Default::default()
                },
                dt,
            );
        }
        assert!(
            p.pos.y < surface_y - 1.0,
            "Holding Sneak in water must dive downward (surface={surface_y}, now={})",
            p.pos.y
        );
        assert!(p.eyes_underwater);

        // 4. Swim toward the +X riverbank (`x = 8.0`, top `y = 16.0`) holding Space + Forward
        p.pos = Vec3::new(7.45, 14.9, 4.0);
        p.prev_pos = p.pos;
        p.vel = Vec3::ZERO;
        p.yaw = 0.0; // Facing +X toward the bank
        for _ in 0..45 {
            p.step(
                &world,
                MoveInput {
                    forward: 1.0,
                    jump_held: true,
                    ..Default::default()
                },
                dt,
            );
        }
        assert!(
            p.pos.x > 8.0 && p.pos.y >= 15.99,
            "Holding Space + Forward at water surface should hop cleanly onto 1-block bank (pos={:?})",
            p.pos
        );

        // 5. 3D pitch-guided underwater swimming: looking down + Forward glides down; looking up + Forward rises
        p.pos = Vec3::new(4.0, 14.2, 4.0);
        p.prev_pos = p.pos;
        p.vel = Vec3::ZERO;
        p.yaw = 0.0;
        p.pitch = -0.75; // Looking downward underwater
        for _ in 0..30 {
            p.step(
                &world,
                MoveInput {
                    forward: 1.0,
                    ..Default::default()
                },
                dt,
            );
        }
        let after_pitch_dive_y = p.pos.y;
        assert!(
            after_pitch_dive_y < 13.7,
            "Looking down + Forward underwater should glide downward smoothly (y={after_pitch_dive_y})"
        );

        p.pitch = 0.75; // Looking upward underwater
        for _ in 0..30 {
            p.step(
                &world,
                MoveInput {
                    forward: 1.0,
                    ..Default::default()
                },
                dt,
            );
        }
        assert!(
            p.pos.y > after_pitch_dive_y + 0.6,
            "Looking up + Forward underwater should glide upward smoothly (from {after_pitch_dive_y} to {})",
            p.pos.y
        );
    }

    #[test]
    fn build_camera_is_bit_identical_mid_air_with_frozen_alpha() {
        let world = FlatFloor;
        let mut p = PlayerController::new(Vec3::new(2.5, 16.0, 2.5), 0.7, -0.25);
        let dt = 1.0 / 60.0;

        // Jump so prev_pos != pos mid-air
        p.step(&world, MoveInput::default(), dt);
        p.step(
            &world,
            MoveInput {
                forward: 1.0,
                jump_held: true,
                jump_just_pressed: true,
                ..Default::default()
            },
            dt,
        );
        p.step(
            &world,
            MoveInput {
                forward: 1.0,
                jump_held: true,
                ..Default::default()
            },
            dt,
        );
        assert_ne!(p.prev_pos, p.pos, "Player must be mid-air with prev_pos != pos");

        let frozen_alpha = 0.37125;
        for mode in [
            CameraMode::FirstPerson,
            CameraMode::ThirdPersonBack,
            CameraMode::ThirdPersonFront,
            CameraMode::Isometric,
        ] {
            p.camera_mode = mode;
            let first = p.build_camera(&world, frozen_alpha, 16.0 / 9.0, 78.0, true);
            for _ in 0..20 {
                let next = p.build_camera(&world, frozen_alpha, 16.0 / 9.0, 78.0, true);
                assert_eq!(next.eye.to_array().map(f32::to_bits), first.eye.to_array().map(f32::to_bits));
                assert_eq!(
                    next.view_proj.to_cols_array().map(f32::to_bits),
                    first.view_proj.to_cols_array().map(f32::to_bits)
                );
            }
        }
    }

    #[test]
    fn sprint_flying_boosts_horizontal_vertical_and_fov_cleanly() {
        let world = FlatFloor;
        let dt = 1.0 / 60.0;

        // Measure steady-state normal flight speed
        let mut cruise = PlayerController::new(Vec3::new(0.5, 40.0, 0.5), 0.0, 0.0);
        cruise.flying = true;
        for _ in 0..90 {
            cruise.step(
                &world,
                MoveInput {
                    forward: 1.0,
                    ..Default::default()
                },
                dt,
            );
        }
        let cruise_speed = cruise.vel.length();

        // Measure steady-state sprint-flight speed
        let mut sprint_fly = PlayerController::new(Vec3::new(0.5, 40.0, 0.5), 0.0, 0.0);
        sprint_fly.flying = true;
        for _ in 0..90 {
            sprint_fly.step(
                &world,
                MoveInput {
                    forward: 1.0,
                    sprint: true,
                    ..Default::default()
                },
                dt,
            );
        }
        let sprint_speed = sprint_fly.vel.length();
        let ratio = sprint_speed / cruise_speed.max(1e-4);
        assert!(
            ratio >= 2.2,
            "Sprint-flying must be >= 2.2x normal fly speed (cruise={cruise_speed:.2}, sprint={sprint_speed:.2}, ratio={ratio:.2})"
        );
        assert!(
            sprint_fly.sprinting,
            "PlayerController::sprinting should be true while sprint-flying"
        );
        assert!(
            (sprint_fly.fov_offset - 6.5).abs() < 0.25,
            "Expected smooth +6.5 deg FOV boost when sprint-flying, got {}",
            sprint_fly.fov_offset
        );

        // Verify simultaneous Sprint + Sneak (FlyDown) has zero key conflict and boosts descent cleanly
        let mut cruise_down = PlayerController::new(Vec3::new(0.5, 120.0, 0.5), 0.0, 0.0);
        cruise_down.flying = true;
        let mut sprint_down = PlayerController::new(Vec3::new(0.5, 120.0, 0.5), 0.0, 0.0);
        sprint_down.flying = true;
        for _ in 0..45 {
            cruise_down.step(
                &world,
                MoveInput {
                    sneak: true,
                    ..Default::default()
                },
                dt,
            );
            sprint_down.step(
                &world,
                MoveInput {
                    sneak: true,
                    sprint: true,
                    ..Default::default()
                },
                dt,
            );
        }
        assert!(
            (-sprint_down.vel.y) / (-cruise_down.vel.y).max(1e-4) >= 2.2,
            "Sprint + Sneak while flying must boost vertical descent >= 2.2x (cruise={}, sprint={})",
            -cruise_down.vel.y,
            -sprint_down.vel.y
        );
    }

    #[test]
    fn camera_basis_stays_orthonormal_at_extreme_pitch_and_rapid_swing_stays_bounded() {
        let world = FlatFloor;
        let dt = 1.0 / 60.0;

        for &yaw_deg in &[0.0f32, 37.0, 90.0, -142.0] {
            for &pitch_deg in &[89.0f32, -89.0, 89.9, -89.9, 90.0, -90.0] {
                let p = PlayerController::new(
                    Vec3::new(4.0, 20.0, 4.0),
                    yaw_deg.to_radians(),
                    pitch_deg.to_radians(),
                );
                let cam = p.build_camera(&world, 0.5, 16.0 / 9.0, 78.0, true);
                let r = cam.right();
                let u = cam.up();
                let f = cam.view_forward();

                assert!(r.is_finite() && u.is_finite() && f.is_finite());
                assert!((r.length() - 1.0).abs() < 1e-4, "right not unit: {r:?}");
                assert!((u.length() - 1.0).abs() < 1e-4, "up not unit: {u:?}");
                assert!((f.length() - 1.0).abs() < 1e-4, "forward not unit: {f:?}");
                assert!(r.dot(u).abs() < 1e-4, "right·up != 0 at pitch {pitch_deg}");
                assert!(r.dot(f).abs() < 1e-4, "right·fwd != 0 at pitch {pitch_deg}");
                assert!(u.dot(f).abs() < 1e-4, "up·fwd != 0 at pitch {pitch_deg}");
                assert!(
                    (r.cross(u) + f).length() < 1e-3,
                    "basis must remain right-handed (r×u == -f) at pitch {pitch_deg}"
                );
            }
        }

        // Spam trigger_arm_swing rapidly on every tick: must stay strictly in [0.0, 1.0) and advance smoothly
        let mut p = PlayerController::new(Vec3::new(0.5, 16.0, 0.5), 0.0, 0.0);
        let mut max_seen = 0.0f32;
        for tick in 0..60 {
            if tick % 2 == 0 {
                p.trigger_arm_swing();
            }
            p.step(&world, MoveInput::default(), dt);
            assert!(
                p.swing_progress.is_finite()
                    && p.swing_progress >= 0.0
                    && p.swing_progress < 1.0,
                "swing_progress out of bounds at tick {tick}: {}",
                p.swing_progress
            );
            max_seen = max_seen.max(p.swing_progress);
        }
        assert!(
            max_seen > 0.25,
            "Rapid clicking should still advance swing smoothly past 0.25 (max_seen={max_seen})"
        );
    }
}
