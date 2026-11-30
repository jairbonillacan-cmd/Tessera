use crate::aabb::{collect_world_colliders, sweep_axis, would_aabbs_overlap_entity, Aabb};
use devand_voxel::fluid::{fluid_level_height, FLUID_FULL_SURFACE_HEIGHT};
use devand_voxel::{raycast_world_ex, BlockId, BlockSampler};
use glam::{IVec3, Mat4, Vec3};

/// Exposed full-cell water top-surface offset inside a water voxel (matches `devand_voxel::fluid`).
pub const WATER_SURFACE_HEIGHT: f32 = FLUID_FULL_SURFACE_HEIGHT;

/// Returns `true` if `pt` lies inside a fluid volume, accounting for exact partial fluid
/// levels (`0..=80` mass) via `devand_voxel::fluid::fluid_level_height`.
#[inline]
pub fn is_point_in_water<S: BlockSampler>(sampler: &S, pt: Vec3) -> bool {
    let bp = pt.floor().as_ivec3();
    let mass = sampler.get_fluid_mass(bp);
    if mass == 0 {
        return false;
    }
    let above_pos = bp + IVec3::Y;
    let above_has_water =
        sampler.get_fluid_mass(above_pos) > 0 || sampler.get_block(above_pos).is_opaque_full_cube();
    let h = fluid_level_height(mass, above_has_water);
    (pt.y - bp.y as f32) <= h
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
/// `toggle_fly` is the edge-triggered fly toggle (bound to `F` by default); `double_tap_fly`
/// enables Freeplay double-tap Space flight; `allow_fly` enforces Story-mode no-fly rules;
/// `water_current` gently carries the player horizontally when swimming in flowing water.
#[derive(Debug, Clone, Copy)]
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
    pub allow_fly: bool,
    pub double_tap_fly: bool,
    pub water_current: Vec3,
}

impl Default for MoveInput {
    fn default() -> Self {
        Self {
            forward: 0.0,
            right: 0.0,
            jump_held: false,
            jump_just_pressed: false,
            sprint: false,
            sneak: false,
            fly_up: false,
            fly_down: false,
            toggle_fly: false,
            allow_fly: true,
            double_tap_fly: false,
            water_current: Vec3::ZERO,
        }
    }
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

    /// Configures flight rules for the active `GameMode`:
    /// Freeplay enables both `allow_fly` and `double_tap_fly`; Story disables flight.
    #[inline]
    pub fn with_game_mode(mut self, is_freeplay: bool) -> Self {
        self.allow_fly = is_freeplay;
        self.double_tap_fly = is_freeplay;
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
    pub landing_squash: f32,
    pub prev_landing_squash: f32,
    pub swim_phase: f32,
    pub prev_swim_phase: f32,
    pub sprint_fly_blend: f32,
    pub prev_sprint_fly_blend: f32,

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
    pub cam_dist_smooth: f32,
    pub prev_cam_dist_smooth: f32,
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
    const WATER_SURFACE_EXIT_VELOCITY: f32 = 8.25;
    const DOUBLE_TAP_FLY_WINDOW: f32 = 0.32;
    const GRAVITY: f32 = 26.5;
    const JUMP_VELOCITY: f32 = 8.85;
    const STEP_UP_HEIGHT: f32 = 0.56;
    const COYOTE_SECS: f32 = 0.10;
    const JUMP_BUFFER_SECS: f32 = 0.10;
    const STAND_EYE: f32 = 1.62;
    const SNEAK_EYE: f32 = 1.30;
    const TP_BACK_DIST: f32 = 4.4;
    const TP_FRONT_DIST: f32 = 3.85;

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
            landing_squash: 0.0,
            prev_landing_squash: 0.0,
            swim_phase: 0.0,
            prev_swim_phase: 0.0,
            sprint_fly_blend: 0.0,
            prev_sprint_fly_blend: 0.0,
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
            cam_dist_smooth: Self::TP_BACK_DIST,
            prev_cam_dist_smooth: Self::TP_BACK_DIST,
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

    /// Swept union of current and previous-tick player AABBs (when displacement `< 1.0 m`)
    /// so fast motion cannot slip a newly placed block inside the player between ticks.
    #[inline]
    pub fn placement_guard_aabb(&self) -> Aabb {
        let cur = self.aabb();
        if (self.pos - self.prev_pos).length_squared() < 1.0 {
            let prev = Aabb::from_feet(self.prev_pos, self.half_width, self.current_height);
            Aabb {
                min: cur.min.min(prev.min),
                max: cur.max.max(prev.max),
            }
        } else {
            cur
        }
    }

    /// Returns `true` if placing the solid collider `boxes` does not intrude (`> 2 mm`) into the player.
    #[inline]
    pub fn can_place_colliders(&self, boxes: &[(Vec3, Vec3)]) -> bool {
        !would_aabbs_overlap_entity(self.placement_guard_aabb(), boxes)
    }

    /// Returns `true` if placing `block` at `block_pos` does not overlap the player's body.
    /// Non-solid blocks (`AIR`, `WATER`, flora) always return `true`.
    pub fn can_place_block(&self, block_pos: IVec3, block: BlockId) -> bool {
        if !block.is_solid() {
            return true;
        }
        let mut boxes = Vec::with_capacity(24);
        block.collect_world_colliders(block_pos, &mut boxes);
        self.can_place_colliders(&boxes)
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
                let cell = IVec3::new(bx, by, bz);
                let mass = sampler.get_fluid_mass(cell);
                if mass == 0 {
                    continue;
                }
                let above_pos = cell + IVec3::Y;
                let above_has_water = sampler.get_fluid_mass(above_pos) > 0;
                let above_opaque = sampler.get_block(above_pos).is_opaque_full_cube();
                let exposed_surface = !above_has_water && !above_opaque;
                let w_top = by as f32 + fluid_level_height(mass, above_has_water || above_opaque);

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
        // Graduated immersion: full swimming requires >= 34% submersion or submerged eyes;
        // shallow puddles (0.04..0.34) stay grounded in wading mode while preserving exact `water_submersion`.
        let in_water = eyes_underwater || submersion >= 0.34;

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
        self.prev_landing_squash = self.landing_squash;
        self.prev_swim_phase = self.swim_phase;
        self.prev_sprint_fly_blend = self.sprint_fly_blend;
        self.prev_cam_dist_smooth = self.cam_dist_smooth;

        self.step_visual_offset *= (-16.0 * dt).exp();
        if self.step_visual_offset.abs() < 0.001 {
            self.step_visual_offset = 0.0;
        }

        // Smooth exponential decay of elastic landing squash (~0.22 s recovery)
        if self.landing_squash > 0.0 {
            self.landing_squash *= (-14.0 * dt).exp();
            if self.landing_squash < 0.005 {
                self.landing_squash = 0.0;
            }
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

        // Enforce Story-mode no-fly guard, Freeplay double-tap Space flight, and dedicated `F` fly key
        let mut toggled_by_double_tap = false;
        if !input.allow_fly {
            self.flying = false;
            self.double_tap_space_timer = 0.0;
        } else {
            if input.double_tap_fly && input.jump_just_pressed {
                if self.double_tap_space_timer > 0.0 {
                    self.flying = !self.flying;
                    self.vel.y = 0.0;
                    self.double_tap_space_timer = 0.0;
                    self.coyote_timer = 0.0;
                    self.jump_buffer_timer = 0.0;
                    self.water_exit_boost_timer = 0.0;
                    if self.flying {
                        self.on_ground = false;
                    }
                    toggled_by_double_tap = true;
                } else {
                    self.double_tap_space_timer = Self::DOUBLE_TAP_FLY_WINDOW;
                }
            }

            if input.toggle_fly && !toggled_by_double_tap {
                self.flying = !self.flying;
                self.vel.y = 0.0;
                self.double_tap_space_timer = 0.0;
                if self.flying {
                    self.on_ground = false;
                    self.coyote_timer = 0.0;
                    self.jump_buffer_timer = 0.0;
                    self.water_exit_boost_timer = 0.0;
                }
            }
        }

        let mut colliders = Vec::with_capacity(48);

        // Gentle minimum-axis depenetration if an external edit or tight seam overlaps the player
        if !self.flying {
            self.resolve_penetration(sampler, &mut colliders);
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
            let probe = Aabb::from_feet(self.pos, self.half_width - 0.002, target_height);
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
        self.eye_height += (target_eye - self.eye_height) * (1.0 - (-14.0 * dt).exp());
        if (target_eye - self.eye_height).abs() < 1e-4 {
            self.eye_height = target_eye;
        }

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
            let prev_y = self.pos.y;
            self.move_with_collision(sampler, self.vel * dt, false, false, &mut colliders);
            let landed_while_descending = input.double_tap_fly
                && fly_down
                && !fly_up
                && (self.on_ground
                    || (self.vel.y <= 0.0
                        && (self.pos.y - prev_y).abs() < 1e-4
                        && sweep_axis(self.aabb(), &colliders, 1, -0.06).abs() < 0.055));
            if landed_while_descending {
                self.flying = false;
                self.on_ground = true;
                self.vel.y = 0.0;
                self.double_tap_space_timer = 0.0;
            } else {
                self.on_ground = false;
            }
        } else if self.in_water {
            self.coyote_timer = 0.0;
            self.jump_buffer_timer = 0.0;

            let swim_speed = if input.sprint && input.forward > 0.2 {
                Self::SWIM_SPRINT_SPEED
            } else {
                Self::SWIM_SPEED
            };
            let look = self.look_direction();
            let current_horiz = Vec3::new(input.water_current.x, 0.0, input.water_current.z);
            let target_horiz = wish * swim_speed + current_horiz * 2.1;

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
                // Hydrodynamic drag & fluid 3D swimming + natural buoyancy + 3D flowing/waterfall current
                let horiz_rate = if wish.length_squared() > 0.01 {
                    7.5
                } else if current_horiz.length_squared() > 0.001 {
                    4.6
                } else {
                    5.0
                };
                let alpha_h = 1.0 - (-horiz_rate * dt).exp();
                self.vel.x += (target_horiz.x - self.vel.x) * alpha_h;
                self.vel.z += (target_horiz.z - self.vel.z) * alpha_h;

                let active_pitch_swim = input.forward > 0.1
                    && (self.eyes_underwater || (look.y < -0.12 && self.water_submersion > 0.45));
                let base_target_vy = if input.jump_held {
                    if let Some(surface_y) = pre_water.surface_y {
                        // Smooth Archimedes spring-damper bob toward surface_y - 0.90
                        let float_y = surface_y - 0.90;
                        if self.pos.y >= float_y - 0.24 {
                            let err = float_y - self.pos.y;
                            let wave_bob = (self.swim_phase * 0.9).sin() * 0.14;
                            (err * 7.2 - self.vel.y * 0.22 + wave_bob)
                                .clamp(-0.85, Self::SWIM_ASCEND_SPEED)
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
                // Waterfall / vertical current pushes downward smoothly unless player actively swims up
                let current_vert = if input.jump_held && input.water_current.y < 0.0 {
                    0.0
                } else {
                    input.water_current.y * 0.65
                };
                let target_vy = base_target_vy + current_vert;

                let vert_rate = if input.jump_held || input.sneak {
                    8.5
                } else if active_pitch_swim || current_vert.abs() > 0.1 {
                    7.5
                } else {
                    5.2
                };
                let alpha_v = 1.0 - (-vert_rate * dt).exp();
                self.vel.y += (target_vy - self.vel.y) * alpha_v;

                // Responsive dolphin-hop onto 1-block riverbanks when pressing Space + forward at surface
                if input.jump_held
                    && !self.eyes_underwater
                    && wish.length_squared() > 0.04
                    && self.vel.y < 3.8
                {
                    if let Some(surface_y) = pre_water.surface_y {
                        if self.pos.y >= surface_y - 1.30 {
                            let wish_dir = wish.normalize();
                            let bank_probe = self.aabb().translate(wish_dir * 0.26);
                            collect_world_colliders(sampler, bank_probe, &mut colliders);
                            let hitting_bank = colliders.iter().any(|c| bank_probe.intersects(c));
                            if hitting_bank {
                                let landing_probe = Aabb::from_feet(
                                    Vec3::new(
                                        self.pos.x + wish_dir.x * 0.38,
                                        surface_y + 0.16,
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
            if input.jump_just_pressed && !toggled_by_double_tap {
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
            let wading = self.water_submersion >= 0.04;
            let mut target_horiz = wish * target_speed;
            if wading {
                // Shallow puddle wading: keep grounded walking & jumping with smooth drag + gentle lateral current
                target_horiz *= 1.0 - self.water_submersion * 0.45;
                let wade_current = Vec3::new(input.water_current.x, 0.0, input.water_current.z);
                target_horiz += wade_current * (self.water_submersion * 2.2);
            }

            let horiz_rate = if self.on_ground {
                let ground_block = sampler.get_block(IVec3::new(
                    self.pos.x.floor() as i32,
                    (self.pos.y - 0.06).floor() as i32,
                    self.pos.z.floor() as i32,
                ));
                let surface_friction = if ground_block.is_solid() {
                    ground_block.friction().clamp(0.65, 1.0)
                } else {
                    0.88
                };
                let base_rate = if wish.length_squared() > 0.01 {
                    18.0
                } else {
                    22.0
                };
                base_rate * surface_friction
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

            let was_on_ground = self.on_ground;
            let pre_impact_speed = (-self.vel.y).max(0.0);

            self.move_with_collision(
                sampler,
                self.vel * dt,
                self.on_ground && !self.sneaking,
                self.on_ground && self.sneaking,
                &mut colliders,
            );

            // Elastic landing squash proportional to touchdown speed (0.25..=1.0), silent on flat walking
            if !was_on_ground && self.on_ground && pre_impact_speed >= 2.2 {
                let t = ((pre_impact_speed - 2.2) / 14.0).clamp(0.0, 1.0);
                let spike = (0.25 + 0.75 * t).clamp(0.25, 1.0);
                self.landing_squash = self.landing_squash.max(spike);
            }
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
        if self.in_water || self.flying {
            self.landing_squash = 0.0;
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

        // Rhythmic swim stroke phase: gentle idle tread + faster stroke cadence while swimming
        if self.in_water && !self.flying {
            self.swim_phase += dt * (2.4 + self.vel.length() * 1.45);
            if self.swim_phase > std::f32::consts::TAU * 1024.0 {
                self.swim_phase -= std::f32::consts::TAU * 1024.0;
            }
        }

        // Smooth aerodynamic sprint-flight blend (0.0..=1.0)
        let sprint_fly_target = if self.flying && self.sprinting {
            1.0
        } else {
            0.0
        };
        self.sprint_fly_blend = (self.sprint_fly_blend
            + (sprint_fly_target - self.sprint_fly_blend) * (1.0 - (-8.0 * dt).exp()))
        .clamp(0.0, 1.0);
        if sprint_fly_target == 0.0 && self.sprint_fly_blend < 0.001 {
            self.sprint_fly_blend = 0.0;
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

        // Smooth 3rd-person camera pull-in / pull-out damping (instant pull-in, smooth glide back out)
        self.update_smooth_camera_distance(sampler, dt);
    }

    fn update_smooth_camera_distance<S: BlockSampler>(&mut self, sampler: &S, dt: f32) {
        let head = self.pos + Vec3::Y * (self.eye_height + self.step_visual_offset);
        let forward = self.look_direction();
        let target_dist = match self.camera_mode {
            CameraMode::ThirdPersonBack => {
                let back_dir = -forward;
                if let Some(hit) =
                    raycast_world_ex(sampler, head, back_dir, Self::TP_BACK_DIST, true, false)
                {
                    (hit.distance - 0.30).max(0.85)
                } else {
                    Self::TP_BACK_DIST
                }
            }
            CameraMode::ThirdPersonFront => {
                let front_dir = Vec3::new(
                    forward.x,
                    (-forward.y * 0.55 + 0.10).clamp(-0.65, 0.72),
                    forward.z,
                )
                .normalize_or_zero();
                let pivot = head - Vec3::Y * 0.24;
                if let Some(hit) =
                    raycast_world_ex(sampler, pivot, front_dir, Self::TP_FRONT_DIST, true, false)
                {
                    (hit.distance - 0.28).max(0.95)
                } else {
                    Self::TP_FRONT_DIST
                }
            }
            CameraMode::FirstPerson | CameraMode::Isometric => Self::TP_BACK_DIST,
        };

        if target_dist < self.cam_dist_smooth {
            // Instant pull-in prevents clipping into trees or walls
            self.cam_dist_smooth = target_dist;
        } else {
            // Smooth glide back out once the obstruction clears
            let pull_out_alpha = 1.0 - (-7.5 * dt).exp();
            self.cam_dist_smooth += (target_dist - self.cam_dist_smooth) * pull_out_alpha;
            if (target_dist - self.cam_dist_smooth).abs() < 0.002 {
                self.cam_dist_smooth = target_dist;
            }
        }
    }

    /// Gently pushes the player out along the minimum-penetration axis (`±X`, `±Z`, or `+Y <= 0.56 m`)
    /// if their `2 mm`-inset AABB overlaps any solid collider, never pushing downward into the floor.
    fn resolve_penetration<S: BlockSampler>(&mut self, sampler: &S, colliders: &mut Vec<Aabb>) {
        for _ in 0..3 {
            let cur = self.aabb();
            let inner = cur.inset(0.002);
            let search = Aabb {
                min: cur.min - Vec3::new(0.70, 0.05, 0.70),
                max: cur.max + Vec3::new(0.70, Self::STEP_UP_HEIGHT + 0.15, 0.70),
            };
            collect_world_colliders(sampler, search, colliders);

            let Some(&hit) = colliders.iter().find(|c| inner.intersects(c)) else {
                break;
            };

            let mut candidates: Vec<(f32, Vec3)> = Vec::with_capacity(5);
            let push_neg_x = hit.min.x - cur.max.x - 0.001;
            let push_pos_x = hit.max.x - cur.min.x + 0.001;
            let push_neg_z = hit.min.z - cur.max.z - 0.001;
            let push_pos_z = hit.max.z - cur.min.z + 0.001;
            let push_pos_y = hit.max.y - cur.min.y + 0.0001;

            if push_neg_x < 0.0 {
                candidates.push((push_neg_x.abs(), Vec3::new(push_neg_x, 0.0, 0.0)));
            }
            if push_pos_x > 0.0 {
                candidates.push((push_pos_x.abs(), Vec3::new(push_pos_x, 0.0, 0.0)));
            }
            if push_neg_z < 0.0 {
                candidates.push((push_neg_z.abs(), Vec3::new(0.0, 0.0, push_neg_z)));
            }
            if push_pos_z > 0.0 {
                candidates.push((push_pos_z.abs(), Vec3::new(0.0, 0.0, push_pos_z)));
            }
            if push_pos_y > 0.0 && push_pos_y <= Self::STEP_UP_HEIGHT {
                candidates.push((push_pos_y, Vec3::new(0.0, push_pos_y, 0.0)));
            }

            if candidates.is_empty() {
                break;
            }
            candidates.sort_by(|a, b| a.0.total_cmp(&b.0));

            // Prefer the smallest displacement that lands clear of all neighboring colliders
            let chosen = candidates
                .iter()
                .find(|&&(_, push)| {
                    let dest = cur.translate(push).inset(0.002);
                    !colliders.iter().any(|c| dest.intersects(c))
                })
                .map(|&(_, push)| push)
                .unwrap_or(candidates[0].1);

            self.pos += chosen;
            if chosen.x != 0.0 && self.vel.x * chosen.x < 0.0 {
                self.vel.x = 0.0;
            }
            if chosen.z != 0.0 && self.vel.z * chosen.z < 0.0 {
                self.vel.z = 0.0;
            }
            if chosen.y > 0.0 && self.vel.y < 0.0 {
                self.vel.y = 0.0;
            }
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
            .expanded(Vec3::new(0.0, Self::STEP_UP_HEIGHT + 0.25, 0.0))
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
                    let dest_aabb = start_aabb.translate(Vec3::new(sx, net_y, sz));
                    let dest_clear = !colliders
                        .iter()
                        .any(|c| dest_aabb.inset(0.001).intersects(c));
                    if net_y > 0.01 && net_y <= Self::STEP_UP_HEIGHT + 0.01 && dest_clear {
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
        let interp_cam_dist =
            self.prev_cam_dist_smooth + (self.cam_dist_smooth - self.prev_cam_dist_smooth) * alpha;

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
                let desired_dist = Self::TP_BACK_DIST;
                let back_dir = -forward;
                let live_dist = if let Some(hit) =
                    raycast_world_ex(sampler, head, back_dir, desired_dist, true, false)
                {
                    (hit.distance - 0.30).max(0.85)
                } else {
                    desired_dist
                };
                // Pull in immediately against live occlusion; glide smoothly back out via `interp_cam_dist`
                let dist = interp_cam_dist.clamp(0.85, desired_dist).min(live_dist);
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
                let desired_dist = Self::TP_FRONT_DIST;
                let front_dir = Vec3::new(
                    forward.x,
                    (-forward.y * 0.55 + 0.10).clamp(-0.65, 0.72),
                    forward.z,
                )
                .normalize_or_zero();
                let pivot = head - Vec3::Y * 0.24;
                let live_dist = if let Some(hit) =
                    raycast_world_ex(sampler, pivot, front_dir, desired_dist, true, false)
                {
                    (hit.distance - 0.28).max(0.95)
                } else {
                    desired_dist
                };
                let dist = interp_cam_dist.clamp(0.95, desired_dist).min(live_dist);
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

    #[test]
    fn coyote_time_and_jump_buffer_work_reliably() {
        /// Stone ledge for `x < 4`, open air drop for `x >= 4`.
        struct LedgeWorld;
        impl BlockSampler for LedgeWorld {
            fn get_block(&self, p: IVec3) -> BlockId {
                if p.y < 16 && p.x < 4 {
                    BlockId::STONE
                } else {
                    BlockId::AIR
                }
            }
        }

        let dt = 1.0 / 60.0;

        // 1. Coyote time: walking off ledge still allows jumping within 0.10s window
        let mut p = PlayerController::new(Vec3::new(3.5, 16.0, 0.5), 0.0, 0.0);
        for _ in 0..5 {
            p.step(&LedgeWorld, MoveInput::default(), dt);
        }
        assert!(p.on_ground);

        let mut left_ledge = false;
        for _ in 0..40 {
            p.step(
                &LedgeWorld,
                MoveInput {
                    forward: 1.0,
                    ..Default::default()
                },
                dt,
            );
            if !p.on_ground {
                left_ledge = true;
                break;
            }
        }
        assert!(left_ledge, "Player should walk off the ledge");
        // Advance 3 more ticks (~0.05s < 0.10s coyote window) then tap jump
        for _ in 0..3 {
            p.step(
                &LedgeWorld,
                MoveInput {
                    forward: 1.0,
                    ..Default::default()
                },
                dt,
            );
        }
        assert!(!p.on_ground);
        p.step(
            &LedgeWorld,
            MoveInput {
                forward: 1.0,
                jump_held: true,
                jump_just_pressed: true,
                ..Default::default()
            },
            dt,
        );
        assert!(
            p.vel.y > 6.0,
            "Coyote-time jump within 0.10s of leaving ledge must succeed (vel.y={})",
            p.vel.y
        );

        // 2. After coyote window expires (> 0.10s), mid-air jump must be rejected
        let mut p2 = PlayerController::new(Vec3::new(3.5, 16.0, 0.5), 0.0, 0.0);
        for _ in 0..5 {
            p2.step(&LedgeWorld, MoveInput::default(), dt);
        }
        while p2.on_ground {
            p2.step(
                &LedgeWorld,
                MoveInput {
                    forward: 1.0,
                    ..Default::default()
                },
                dt,
            );
        }
        for _ in 0..9 {
            p2.step(&LedgeWorld, MoveInput::default(), dt);
        }
        p2.step(
            &LedgeWorld,
            MoveInput {
                jump_held: true,
                jump_just_pressed: true,
                ..Default::default()
            },
            dt,
        );
        assert!(
            p2.vel.y < 0.0,
            "Mid-air jump after 0.10s coyote window must be rejected (vel.y={})",
            p2.vel.y
        );

        // 3. Jump buffer: pressing Space just before touching down triggers an automatic jump on landing
        let mut p3 = PlayerController::new(Vec3::new(0.5, 16.35, 0.5), 0.0, 0.0);
        p3.vel.y = -6.0; // ~0.05s from touching y=16.0 floor
        p3.step(
            &FlatFloor,
            MoveInput {
                jump_just_pressed: true,
                ..Default::default()
            },
            dt,
        );
        let mut buffered_jump_fired = false;
        for _ in 0..10 {
            p3.step(&FlatFloor, MoveInput::default(), dt);
            if p3.vel.y > 6.0 {
                buffered_jump_fired = true;
                break;
            }
        }
        assert!(
            buffered_jump_fired,
            "Buffered Space press right before landing must trigger jump on touchdown"
        );
    }

    #[test]
    fn smooth_crouch_eye_height_lerp_and_alpha_interpolation() {
        let world = FlatFloor;
        let dt = 1.0 / 60.0;
        let mut p = PlayerController::new(Vec3::new(0.5, 16.0, 0.5), 0.0, 0.0);
        for _ in 0..5 {
            p.step(&world, MoveInput::default(), dt);
        }
        assert!((p.eye_height - 1.62).abs() < 1e-4);

        // First sneak tick must glide smoothly downward rather than snapping instantly to 1.30
        p.step(
            &world,
            MoveInput {
                sneak: true,
                ..Default::default()
            },
            dt,
        );
        assert!(
            p.eye_height < 1.62 && p.eye_height > 1.35,
            "Crouch eye_height should ease smoothly on first tick (got {})",
            p.eye_height
        );
        let cam_mid = p.build_camera(&world, 0.5, 16.0 / 9.0, 78.0, false);
        let expected_mid = p.pos.y + 0.5 * (p.prev_eye_height + p.eye_height);
        assert!(
            (cam_mid.eye.y - expected_mid).abs() < 1e-4,
            "Camera eye.y must interpolate prev_eye_height -> eye_height by alpha"
        );

        // Settle cleanly onto 1.30 m sneaking eye height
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
            (p.eye_height - 1.30).abs() < 0.005,
            "Sneak eye_height should converge cleanly to 1.30m (got {})",
            p.eye_height
        );

        // Stand back up smoothly to 1.62 m
        for _ in 0..45 {
            p.step(&world, MoveInput::default(), dt);
        }
        assert!(
            (p.eye_height - 1.62).abs() < 0.005,
            "Standing eye_height should converge cleanly back to 1.62m (got {})",
            p.eye_height
        );
    }

    #[test]
    fn landing_squash_spikes_proportionally_and_decays_smoothly() {
        let world = FlatFloor;
        let dt = 1.0 / 60.0;

        // Flat walking must never trigger false landing squash
        let mut walker = PlayerController::new(Vec3::new(0.5, 16.0, 0.5), 0.0, 0.0);
        for _ in 0..30 {
            walker.step(
                &world,
                MoveInput {
                    forward: 1.0,
                    ..Default::default()
                },
                dt,
            );
            assert_eq!(walker.landing_squash, 0.0);
        }

        // Low drop vs high drop: higher impact produces stronger squash in 0.25..=1.0
        let measure_drop = |drop_height: f32| -> (f32, PlayerController) {
            let mut p = PlayerController::new(Vec3::new(0.5, 16.0 + drop_height, 0.5), 0.0, 0.0);
            let mut peak = 0.0f32;
            for _ in 0..90 {
                p.step(&world, MoveInput::default(), dt);
                peak = peak.max(p.landing_squash);
                if peak > 0.0 {
                    break;
                }
            }
            (peak, p)
        };

        let (small_peak, _) = measure_drop(0.6);
        let (big_peak, mut p_big) = measure_drop(4.5);
        assert!(
            (0.25..=1.0).contains(&small_peak),
            "Small drop squash should spike in 0.25..=1.0 (got {small_peak})"
        );
        assert!(
            (0.25..=1.0).contains(&big_peak) && big_peak > small_peak + 0.15,
            "Higher drop should spike stronger squash (small={small_peak}, big={big_peak})"
        );

        // Decays smoothly back toward 0.0 over ~0.22s and reaches exact 0.0 shortly after
        for _ in 0..14 {
            p_big.step(&world, MoveInput::default(), dt);
        }
        assert!(
            p_big.landing_squash < big_peak * 0.12,
            "landing_squash should mostly decay within ~0.22s (peak={big_peak}, now={})",
            p_big.landing_squash
        );
        for _ in 0..20 {
            p_big.step(&world, MoveInput::default(), dt);
        }
        assert_eq!(p_big.landing_squash, 0.0);
    }

    #[test]
    fn swim_phase_and_sprint_fly_blend_advance_cleanly() {
        let dt = 1.0 / 60.0;

        // 1. swim_phase advances when treading idle and faster while actively swimming
        let mut swimmer = PlayerController::new(Vec3::new(4.0, 14.0, 4.0), 0.0, 0.0);
        for _ in 0..30 {
            swimmer.step(&PondWorld, MoveInput::default(), dt);
        }
        let idle_phase = swimmer.swim_phase;
        assert!(
            idle_phase > 0.8,
            "swim_phase should advance gently while idle in water (got {idle_phase})"
        );

        let before_active = swimmer.swim_phase;
        for _ in 0..30 {
            swimmer.step(
                &PondWorld,
                MoveInput {
                    forward: 1.0,
                    sprint: true,
                    ..Default::default()
                },
                dt,
            );
        }
        let active_delta = swimmer.swim_phase - before_active;
        assert!(
            active_delta > idle_phase * 1.4,
            "Active swimming should drive faster swim_phase strokes (idle={idle_phase}, active={active_delta})"
        );

        // 2. sprint_fly_blend ramps smoothly 0.0 -> ~1.0 while sprint-flying and back to 0.0 on release
        let mut flyer = PlayerController::new(Vec3::new(0.5, 40.0, 0.5), 0.0, 0.0);
        flyer.flying = true;
        for _ in 0..45 {
            flyer.step(
                &FlatFloor,
                MoveInput {
                    forward: 1.0,
                    sprint: true,
                    ..Default::default()
                },
                dt,
            );
        }
        assert!(
            flyer.sprint_fly_blend > 0.95 && flyer.sprint_fly_blend <= 1.0,
            "sprint_fly_blend should approach 1.0 while sprint-flying (got {})",
            flyer.sprint_fly_blend
        );
        for _ in 0..60 {
            flyer.step(&FlatFloor, MoveInput::default(), dt);
        }
        assert!(
            flyer.sprint_fly_blend < 0.02,
            "sprint_fly_blend should smoothly return to 0.0 when cruise/idle (got {})",
            flyer.sprint_fly_blend
        );
    }

    #[test]
    fn third_person_camera_pulls_in_instantly_and_glides_out_smoothly() {
        /// Flat floor with a solid stone wall at `x == -2` blocking behind the player at x=0.5.
        struct WallBehindWorld;
        impl BlockSampler for WallBehindWorld {
            fn get_block(&self, p: IVec3) -> BlockId {
                if p.y < 16 || (p.x == -2 && p.y < 24) {
                    BlockId::STONE
                } else {
                    BlockId::AIR
                }
            }
        }

        let dt = 1.0 / 60.0;
        let mut p = PlayerController::new(Vec3::new(0.5, 16.0, 0.5), 0.0, 0.0);
        p.camera_mode = CameraMode::ThirdPersonBack;

        // 1. Wall at x=-2 (surface x=-1.0) is 1.5m behind player at x=0.5: instant pull-in!
        p.step(&WallBehindWorld, MoveInput::default(), dt);
        assert!(
            p.cam_dist_smooth <= 1.35,
            "3rd-person camera must pull in immediately near wall (got {})",
            p.cam_dist_smooth
        );
        let cam_near = p.build_camera(&WallBehindWorld, 1.0, 16.0 / 9.0, 78.0, false);
        assert!(
            cam_near.eye.x > -1.0,
            "Camera eye must never clip past the wall at x=-1.0 (eye.x={})",
            cam_near.eye.x
        );

        // 2. Move clear of the wall: camera glides smoothly back out rather than snapping to 4.4m!
        p.pos.x = 12.0;
        p.prev_pos.x = 12.0;
        let pulled_in = p.cam_dist_smooth;
        p.step(&WallBehindWorld, MoveInput::default(), dt);
        let after_one_tick = p.cam_dist_smooth;
        assert!(
            after_one_tick > pulled_in && after_one_tick < 2.5,
            "Pull-out should glide gradually after 1 tick (from {pulled_in} to {after_one_tick})"
        );

        // Mid-pull-out build_camera with frozen alpha stays bit-identical
        let frozen_a = p.build_camera(&WallBehindWorld, 0.42, 16.0 / 9.0, 78.0, false);
        let frozen_b = p.build_camera(&WallBehindWorld, 0.42, 16.0 / 9.0, 78.0, false);
        assert_eq!(
            frozen_a.view_proj.to_cols_array().map(f32::to_bits),
            frozen_b.view_proj.to_cols_array().map(f32::to_bits)
        );

        for _ in 0..55 {
            p.step(&WallBehindWorld, MoveInput::default(), dt);
        }
        assert!(
            (p.cam_dist_smooth - 4.4).abs() < 0.05,
            "Camera should glide smoothly all the way back out to 4.4m (got {})",
            p.cam_dist_smooth
        );
    }

    #[test]
    fn story_mode_forbids_flight_and_freeplay_double_tap_space_toggles_and_lands() {
        let world = FlatFloor;
        let dt = 1.0 / 60.0;

        // 1. Story mode (`with_game_mode(false)`): immediately forces flying OFF & ignores both F and double-tap Space
        let mut story_p = PlayerController::new(Vec3::new(0.5, 22.0, 0.5), 0.0, 0.0);
        story_p.flying = true;
        story_p.step(
            &world,
            MoveInput::default().with_game_mode(false).with_fly_toggle(true),
            dt,
        );
        assert!(
            !story_p.flying,
            "Story mode must immediately disable flight even if flying was true or toggle_fly pressed"
        );
        for _ in 0..4 {
            story_p.step(
                &world,
                MoveInput {
                    jump_held: true,
                    jump_just_pressed: true,
                    ..MoveInput::default().with_game_mode(false)
                },
                dt,
            );
            assert!(!story_p.flying, "Double-tap Space must never fly in Story mode");
        }

        // 2. Freeplay (`with_game_mode(true)`): double-tap Space toggles flight ON, then OFF
        let mut fp = PlayerController::new(Vec3::new(0.5, 16.0, 0.5), 0.0, 0.0);
        for _ in 0..5 {
            fp.step(&world, MoveInput::default().with_game_mode(true), dt);
        }
        assert!(fp.on_ground && !fp.flying);

        // First tap of Space: jumps normally and arms double-tap timer (0.32s)
        fp.step(
            &world,
            MoveInput {
                jump_held: true,
                jump_just_pressed: true,
                ..MoveInput::default().with_game_mode(true)
            },
            dt,
        );
        assert!(!fp.flying);
        assert!(fp.double_tap_space_timer > 0.25);

        // Wait 6 ticks (0.10s < 0.32s), then second tap of Space -> engages flight!
        for _ in 0..6 {
            fp.step(&world, MoveInput::default().with_game_mode(true), dt);
        }
        fp.step(
            &world,
            MoveInput {
                jump_held: true,
                jump_just_pressed: true,
                ..MoveInput::default().with_game_mode(true)
            },
            dt,
        );
        assert!(fp.flying, "Second Space tap within 0.32s in Freeplay must engage flight");
        assert!(!fp.on_ground);

        // Ascend a bit, then double-tap Space again -> disengages flight!
        for _ in 0..15 {
            fp.step(
                &world,
                MoveInput {
                    jump_held: true,
                    ..MoveInput::default().with_game_mode(true)
                },
                dt,
            );
        }
        fp.step(
            &world,
            MoveInput {
                jump_just_pressed: true,
                ..MoveInput::default().with_game_mode(true)
            },
            dt,
        );
        assert!(fp.flying, "First Space tap while flying should only arm double-tap timer");
        for _ in 0..5 {
            fp.step(&world, MoveInput::default().with_game_mode(true), dt);
        }
        fp.step(
            &world,
            MoveInput {
                jump_just_pressed: true,
                ..MoveInput::default().with_game_mode(true)
            },
            dt,
        );
        assert!(!fp.flying, "Second Space tap while flying must disengage flight");

        // 3. Freeplay floor disengage: flying down with Sneak onto solid ground smoothly exits flight
        fp.pos = Vec3::new(0.5, 17.5, 0.5);
        fp.prev_pos = fp.pos;
        fp.vel = Vec3::ZERO;
        fp.flying = true;
        for _ in 0..45 {
            fp.step(
                &world,
                MoveInput {
                    sneak: true,
                    ..MoveInput::default().with_game_mode(true)
                },
                dt,
            );
            if !fp.flying {
                break;
            }
        }
        assert!(
            !fp.flying && fp.on_ground,
            "Descending onto solid floor with Sneak in Freeplay must smoothly disengage flight (flying={}, on_ground={}, y={})",
            fp.flying,
            fp.on_ground,
            fp.pos.y
        );
    }

    #[test]
    fn water_current_carries_swimmer_and_surface_tread_stabilizes() {
        let world = PondWorld;
        let dt = 1.0 / 60.0;
        let mut p = PlayerController::new(Vec3::new(2.0, 14.2, 4.0), 0.0, 0.0);

        // Apply +X water current while holding Space to tread at the surface
        let start_x = p.pos.x;
        for _ in 0..60 {
            p.step(
                &world,
                MoveInput {
                    jump_held: true,
                    water_current: Vec3::new(1.0, 0.0, 0.0),
                    ..Default::default()
                },
                dt,
            );
        }
        assert!(p.in_water);
        assert!(
            p.pos.x > start_x + 1.1,
            "Water current should gently carry swimmer horizontally (from {start_x} to {})",
            p.pos.x
        );
        assert!(
            (p.pos.y - (15.86 - 0.90)).abs() < 0.20,
            "Archimedes surface treading should hold player smoothly near surface_y - 0.90 (got y={})",
            p.pos.y
        );
    }

    #[test]
    fn placement_guard_rejects_overlap_and_allows_flush_adjacent_or_overhead() {
        // Verify Aabb::inset never inverts even when eps exceeds half-extent
        let tiny = Aabb {
            min: Vec3::new(1.0, 2.0, 3.0),
            max: Vec3::new(1.001, 2.001, 3.001),
        };
        let inset_tiny = tiny.inset(0.002);
        assert!(inset_tiny.min.x <= inset_tiny.max.x);
        assert!(inset_tiny.min.y <= inset_tiny.max.y);
        assert!(inset_tiny.min.z <= inset_tiny.max.z);

        let mut p = PlayerController::new(Vec3::new(0.5, 16.0, 0.5), 0.0, 0.0);

        // Full solid cubes overlapping feet (y=16) or torso/head (y=17) must be rejected
        assert!(!p.can_place_block(IVec3::new(0, 16, 0), BlockId::STONE));
        assert!(!p.can_place_block(IVec3::new(0, 17, 0), BlockId::STONE));

        // Sculpted composites overlapping player body must also be strictly rejected
        assert!(!p.can_place_block(IVec3::new(0, 16, 0), BlockId::STONE_SLAB));
        assert!(!p.can_place_block(IVec3::new(0, 17, 0), BlockId::STONE_SLAB));
        assert!(!p.can_place_block(IVec3::new(0, 16, 0), BlockId::CARVED_PILLAR));
        assert!(!p.can_place_block(IVec3::new(0, 17, 0), BlockId::CARVED_PILLAR));
        assert!(!p.can_place_block(IVec3::new(0, 16, 0), BlockId::LANTERN_POST));
        assert!(!p.can_place_block(IVec3::new(0, 17, 0), BlockId::LANTERN_POST));

        // Non-solid blocks remain placeable
        assert!(p.can_place_block(IVec3::new(0, 16, 0), BlockId::WATER));
        assert!(p.can_place_block(IVec3::new(0, 16, 0), BlockId::FERN));

        // Overhead (y=18, above 17.80 head) and flush floor beneath feet (y=15, top=16.0) are allowed
        assert!(p.can_place_block(IVec3::new(0, 18, 0), BlockId::STONE));
        assert!(p.can_place_block(IVec3::new(0, 15, 0), BlockId::STONE));

        // Standing flush against x=1.0 (max.x == 1.000): placing adjacent block at x=1 is allowed!
        p.pos = Vec3::new(0.70, 16.0, 0.5);
        p.prev_pos = p.pos;
        assert!(p.can_place_block(IVec3::new(1, 16, 0), BlockId::STONE));
        assert!(p.can_place_block(IVec3::new(1, 16, 0), BlockId::STONE_SLAB));

        // Swept prev_pos -> pos guard blocks placing at previous tick footprint during motion (< 1m)
        p.prev_pos = Vec3::new(0.5, 16.0, 0.5);
        p.pos = Vec3::new(1.35, 16.0, 0.5);
        assert!(!p.can_place_block(IVec3::new(0, 16, 0), BlockId::STONE));
    }

    #[test]
    fn uncrouch_blocked_under_150cm_slab_and_step_up_blocked_under_200cm_ceiling() {
        let dt = 1.0 / 60.0;

        // 1. Exact 1.50 m headroom: STONE_SLAB floor at y=15 (top 15.50) + STONE ceiling at y=17 (bottom 17.00)
        struct LowClearanceWorld;
        impl BlockSampler for LowClearanceWorld {
            fn get_block(&self, p: IVec3) -> BlockId {
                if p.y < 15 {
                    BlockId::STONE
                } else if p.y == 15 {
                    BlockId::STONE_SLAB
                } else if p.y == 17 && p.x == 0 && p.z == 0 {
                    BlockId::STONE
                } else {
                    BlockId::AIR
                }
            }
        }

        let mut p = PlayerController::new(Vec3::new(0.5, 15.5, 0.5), 0.0, 0.0);
        p.current_height = p.sneak_height; // 1.48 m fits cleanly inside 1.50 m gap
        p.sneaking = true;
        // Release Sneak directly beneath the 1.50 m ceiling: must remain crouched!
        for _ in 0..15 {
            p.step(&LowClearanceWorld, MoveInput::default(), dt);
            assert!(
                p.sneaking && (p.current_height - p.sneak_height).abs() < 1e-4,
                "Uncrouch must stay blocked under 1.50 m slab clearance (sneaking={}, h={})",
                p.sneaking,
                p.current_height
            );
        }

        // Move clear of the low ceiling -> now standing up succeeds cleanly
        p.pos.x = 2.5;
        p.prev_pos.x = 2.5;
        p.step(&LowClearanceWorld, MoveInput::default(), dt);
        assert!(
            !p.sneaking && (p.current_height - p.stand_height).abs() < 1e-4,
            "Player should uncrouch smoothly once clear of low ceiling"
        );

        // 2. Step-up onto 0.5m STONE_SLAB at (1, 16, 0) under a 2.0m ceiling at (1, 18, 0) must be rejected
        struct LowStepCeilingWorld;
        impl BlockSampler for LowStepCeilingWorld {
            fn get_block(&self, p: IVec3) -> BlockId {
                if p.y < 16 {
                    BlockId::STONE
                } else if p.x == 1 && p.y == 16 && p.z == 0 {
                    BlockId::STONE_SLAB
                } else if (p.x == 0 || p.x == 1) && p.y == 18 && p.z == 0 {
                    BlockId::STONE
                } else {
                    BlockId::AIR
                }
            }
        }

        let mut stepper = PlayerController::new(Vec3::new(0.45, 16.0, 0.5), 0.0, 0.0);
        for _ in 0..5 {
            stepper.step(&LowStepCeilingWorld, MoveInput::default(), dt);
        }
        assert!(stepper.on_ground);
        for _ in 0..35 {
            stepper.step(
                &LowStepCeilingWorld,
                MoveInput {
                    forward: 1.0,
                    ..Default::default()
                },
                dt,
            );
        }
        assert!(
            stepper.pos.y < 16.05 && stepper.pos.x <= 0.71,
            "step_up onto 0.5m slab under 2.0m ceiling must be rejected (pos={:?})",
            stepper.pos
        );
    }

    #[test]
    fn resolve_penetration_pushes_out_minimum_axis_and_never_downward() {
        struct WallAndFloorWorld;
        impl BlockSampler for WallAndFloorWorld {
            fn get_block(&self, p: IVec3) -> BlockId {
                if p.y < 16 || (p.x == 1 && (16..=18).contains(&p.y) && p.z == 0) {
                    BlockId::STONE
                } else {
                    BlockId::AIR
                }
            }
        }

        let dt = 1.0 / 60.0;

        // 1. Overlapping 0.12 m into -X side of solid wall at x=1: pushed cleanly out along -X, never down
        let mut p = PlayerController::new(Vec3::new(0.82, 16.0, 0.5), 0.0, 0.0);
        p.step(&WallAndFloorWorld, MoveInput::default(), dt);
        assert!(
            p.aabb().max.x <= 1.0 + 1e-3,
            "resolve_penetration must push player out of wall (max.x={})",
            p.aabb().max.x
        );
        assert!(
            p.pos.y >= 15.999,
            "resolve_penetration must never push downward into the floor (y={})",
            p.pos.y
        );

        // 2. Feet embedded 0.18 m inside flat floor (<= 0.56 m): gently lifted up onto y=16.0
        let mut sunk = PlayerController::new(Vec3::new(-2.5, 15.82, 0.5), 0.0, 0.0);
        sunk.step(&WallAndFloorWorld, MoveInput::default(), dt);
        assert!(
            sunk.pos.y >= 15.999,
            "resolve_penetration should lift feet embedded <= 0.56m cleanly onto floor (y={})",
            sunk.pos.y
        );
    }

    #[test]
    fn shallow_puddle_wading_applies_drag_without_swimming_or_blocking_jump() {
        /// Flat stone floor at y < 16 with a shallow 12/64 (~0.23m) water puddle across y == 16.
        struct ShallowPuddleWorld;
        impl BlockSampler for ShallowPuddleWorld {
            fn get_block(&self, p: IVec3) -> BlockId {
                if p.y < 16 {
                    BlockId::STONE
                } else if p.y == 16 {
                    BlockId::WATER
                } else {
                    BlockId::AIR
                }
            }

            fn get_fluid_mass(&self, p: IVec3) -> u8 {
                if p.y == 16 {
                    1 // lowest flowing edge (0.10 + 1/8 * 0.78 = 0.1975 m shallow puddle)
                } else {
                    0
                }
            }
        }

        let dt = 1.0 / 60.0;
        let mut dry = PlayerController::new(Vec3::new(0.5, 16.0, 0.5), 0.0, 0.0);
        let mut wader = PlayerController::new(Vec3::new(0.5, 16.0, 0.5), 0.0, 0.0);

        for _ in 0..45 {
            let inp = MoveInput {
                forward: 1.0,
                ..Default::default()
            };
            dry.step(&FlatFloor, inp, dt);
            wader.step(&ShallowPuddleWorld, inp, dt);
        }

        assert!(
            !wader.in_water && !wader.eyes_underwater,
            "Shallow level-1 puddle must NOT enter floating swim mode (sub={})",
            wader.water_submersion
        );
        assert!(
            wader.water_submersion >= 0.08 && wader.water_submersion < 0.20,
            "Expected ~0.11 submersion in ~0.20m shallow puddle, got {}",
            wader.water_submersion
        );
        assert!(
            wader.on_ground,
            "Player wading through shallow puddle must remain grounded"
        );
        assert!(
            wader.vel.x < dry.vel.x - 0.15,
            "Shallow puddle wading must apply drag relative to dry ground (wader={}, dry={})",
            wader.vel.x,
            dry.vel.x
        );

        // Gentle lateral current pushes wader sideways without floating
        let z_before = wader.pos.z;
        for _ in 0..30 {
            wader.step(
                &ShallowPuddleWorld,
                MoveInput {
                    water_current: Vec3::new(0.0, 0.0, 1.5),
                    ..Default::default()
                },
                dt,
            );
        }
        assert!(
            wader.pos.z > z_before + 0.08,
            "Shallow puddle lateral current should gently nudge wader (z_before={z_before}, now={})",
            wader.pos.z
        );

        // Grounded jump out of shallow puddle works cleanly at full jump velocity!
        wader.step(
            &ShallowPuddleWorld,
            MoveInput {
                jump_held: true,
                jump_just_pressed: true,
                ..Default::default()
            },
            dt,
        );
        assert!(
            !wader.on_ground && wader.vel.y > 7.5,
            "Normal grounded jump must succeed cleanly from shallow puddle (vel.y={})",
            wader.vel.y
        );
    }

    #[test]
    fn deep_pond_equilibrium_and_3d_waterfall_current_push_player() {
        let world = PondWorld;
        let dt = 1.0 / 60.0;

        // 1. Deep pond 64/64 activates full swim mode and holds Archimedes equilibrium near 15.88 - 0.90
        let mut swimmer = PlayerController::new(Vec3::new(4.0, 14.0, 4.0), 0.0, 0.0);
        for _ in 0..75 {
            swimmer.step(
                &world,
                MoveInput {
                    jump_held: true,
                    ..Default::default()
                },
                dt,
            );
        }
        assert!(swimmer.in_water && !swimmer.eyes_underwater);
        let target_eq = 15.0 + FLUID_FULL_SURFACE_HEIGHT - 0.90;
        assert!(
            (swimmer.pos.y - target_eq).abs() < 0.18,
            "Deep pond Archimedes equilibrium should settle near {target_eq:.2}, got {:.3}",
            swimmer.pos.y
        );

        // 2. 3D waterfall current (+X, -Y, +Z) drags swimmer both horizontally AND downward faster than idle sink
        let mut still = PlayerController::new(Vec3::new(2.0, 14.8, 2.0), 0.0, 0.0);
        let mut waterfall = PlayerController::new(Vec3::new(2.0, 14.8, 2.0), 0.0, 0.0);
        for _ in 0..35 {
            still.step(&world, MoveInput::default(), dt);
            waterfall.step(
                &world,
                MoveInput {
                    water_current: Vec3::new(1.2, -3.5, 0.6),
                    ..Default::default()
                },
                dt,
            );
        }
        assert!(
            waterfall.pos.x > still.pos.x + 0.7 && waterfall.pos.z > still.pos.z + 0.3,
            "3D current must carry swimmer horizontally (still={:?}, waterfall={:?})",
            still.pos,
            waterfall.pos
        );
        assert!(
            waterfall.pos.y < still.pos.y - 0.55,
            "Waterfall -Y current must push swimmer downward faster than still idle sink (still.y={}, waterfall.y={})",
            still.pos.y,
            waterfall.pos.y
        );

        // 3. Actively holding Space swims upward even inside a downward waterfall current
        let low_y = waterfall.pos.y;
        for _ in 0..45 {
            waterfall.step(
                &world,
                MoveInput {
                    jump_held: true,
                    water_current: Vec3::new(0.0, -3.5, 0.0),
                    ..Default::default()
                },
                dt,
            );
        }
        assert!(
            waterfall.pos.y > low_y + 1.0,
            "Holding Space must swim upward cleanly even in a -Y waterfall (from {low_y} to {})",
            waterfall.pos.y
        );
    }

    #[test]
    fn is_point_in_water_respects_partial_fluid_levels() {
        struct PartialFluidWorld;
        impl BlockSampler for PartialFluidWorld {
            fn get_block(&self, p: IVec3) -> BlockId {
                if (p == IVec3::new(0, 16, 0)) || (p == IVec3::new(2, 16, 0)) {
                    BlockId::WATER
                } else {
                    BlockId::AIR
                }
            }

            fn get_fluid_mass(&self, p: IVec3) -> u8 {
                if p == IVec3::new(0, 16, 0) {
                    2 // flowing level 2 -> h = 0.10 + (2/8)*0.78 = 0.295 m
                } else if p == IVec3::new(2, 16, 0) {
                    devand_voxel::fluid::WATER_SOURCE // h = 0.88 m
                } else {
                    0
                }
            }
        }

        // Flowing level 2 (0.295 m)
        assert!(is_point_in_water(&PartialFluidWorld, Vec3::new(0.5, 16.25, 0.5)));
        assert!(!is_point_in_water(&PartialFluidWorld, Vec3::new(0.5, 16.34, 0.5)));

        // Full WATER_SOURCE cell (0.88 m)
        assert!(is_point_in_water(&PartialFluidWorld, Vec3::new(2.5, 16.85, 0.5)));
        assert!(!is_point_in_water(&PartialFluidWorld, Vec3::new(2.5, 16.92, 0.5)));

        // Dry air cell
        assert!(!is_point_in_water(&PartialFluidWorld, Vec3::new(4.5, 16.10, 0.5)));
    }
}
