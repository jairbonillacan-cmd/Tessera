use crate::aabb::{collect_world_colliders, sweep_axis, Aabb};
use devand_voxel::{raycast_world_ex, BlockSampler};
use glam::{Mat4, Vec3};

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

/// High-craft deterministic 60 Hz voxel movement controller + procedural animation parameters:
/// - Swept AABB against 1m voxels, 0.25m sub-voxels, and sculpted tree trunks
/// - Smooth step-up (0.56m), coyote time, jump buffer, sneak edge-lock, smooth flight
/// - 4 Camera Modes: First Person, Third Person (Back), Third Person (Front), Isometric
/// - Smooth body yaw follow, walk/sprint gait cycle, airborne blend, and block-interaction arm swing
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
    pub camera_mode: CameraMode,

    pub coyote_timer: f32,
    pub jump_buffer_timer: f32,
    pub double_tap_space_timer: f32,

    pub bob_phase: f32,
    pub bob_blend: f32,
    pub fov_offset: f32,
    pub prev_fov_offset: f32,
}

impl PlayerController {
    const WALK_SPEED: f32 = 5.4;
    const SPRINT_SPEED: f32 = 8.1;
    const SNEAK_SPEED: f32 = 2.45;
    const FLY_SPEED: f32 = 13.0;
    const FLY_SPRINT_SPEED: f32 = 24.0;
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
            camera_mode: CameraMode::FirstPerson,
            coyote_timer: 0.0,
            jump_buffer_timer: 0.0,
            double_tap_space_timer: 0.0,
            bob_phase: 0.0,
            bob_blend: 0.0,
            fov_offset: 0.0,
            prev_fov_offset: 0.0,
        }
    }

    pub fn trigger_arm_swing(&mut self) {
        self.swing_progress = 0.001;
    }

    pub fn aabb(&self) -> Aabb {
        Aabb::from_feet(self.pos, self.half_width, self.current_height)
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

    pub fn step<S: BlockSampler>(&mut self, sampler: &S, input: MoveInput, dt: f32) {
        self.prev_pos = self.pos;
        self.prev_eye_height = self.eye_height;
        self.prev_step_visual_offset = self.step_visual_offset;
        self.prev_fov_offset = self.fov_offset;
        self.prev_body_yaw = self.body_yaw;

        self.step_visual_offset *= (-16.0 * dt).exp();
        if self.step_visual_offset.abs() < 0.001 {
            self.step_visual_offset = 0.0;
        }

        // Advance right-arm block-break/place swing animation
        if self.swing_progress > 0.0 {
            self.swing_progress += dt * 4.4;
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
        }

        let forward_flat = Vec3::new(self.yaw.cos(), 0.0, self.yaw.sin()).normalize_or_zero();
        let right_flat = Vec3::new(-forward_flat.z, 0.0, forward_flat.x);
        let mut wish = forward_flat * input.forward + right_flat * input.right;
        if wish.length_squared() > 1.0 {
            wish = wish.normalize();
        }

        self.sneaking = input.sneak && !self.flying;
        self.sprinting = input.sprint && input.forward > 0.2 && !self.sneaking;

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
            let vertical = (input.fly_up as i32 - input.fly_down as i32) as f32;
            let target_vel = wish * speed + Vec3::Y * (vertical * speed * 0.72);
            let accel = 1.0 - (-11.0 * dt).exp();
            self.vel = self.vel.lerp(target_vel, accel);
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

        // Gait cycle phase & smooth walk/sprint/air blends
        let gait_target = if self.flying {
            0.0
        } else {
            (horiz_speed / Self::WALK_SPEED).clamp(0.0, 1.45)
        };
        self.gait_blend += (gait_target - self.gait_blend) * (1.0 - (-12.0 * dt).exp());
        if horiz_speed > 0.25 && !self.flying {
            self.gait_phase += dt * (4.6 + horiz_speed * 1.15);
        }

        let air_target = if !self.on_ground && !self.flying { 1.0 } else { 0.0 };
        self.air_blend += (air_target - self.air_blend) * (1.0 - (-10.0 * dt).exp());

        // FOV widening & first-person head-bob
        let target_fov_offset = if self.flying && input.sprint && horiz_speed > 8.0 {
            10.0
        } else if self.sprinting && horiz_speed > 5.8 {
            7.5
        } else {
            0.0
        };
        self.fov_offset += (target_fov_offset - self.fov_offset) * (1.0 - (-10.0 * dt).exp());

        let bob_target = if self.on_ground && !self.flying && horiz_speed > 0.4 {
            (horiz_speed / Self::WALK_SPEED).clamp(0.0, 1.35)
        } else {
            0.0
        };
        self.bob_blend += (bob_target - self.bob_blend) * (1.0 - (-12.0 * dt).exp());
        if bob_target > 0.05 {
            self.bob_phase += dt * (7.2 + horiz_speed * 0.55);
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
            .expanded(Vec3::new(0.0, Self::STEP_UP_HEIGHT + 0.15, 0.0));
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
        if (dy - delta.y).abs() > 1e-4 {
            if delta.y < 0.0 {
                self.on_ground = true;
            }
            self.vel.y = 0.0;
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

        let head = interp_pos + Vec3::Y * (interp_eye + interp_step);
        let forward = self.look_direction();

        match self.camera_mode {
            CameraMode::FirstPerson => {
                let mut eye = head;
                if head_bob_enabled && self.bob_blend > 0.01 {
                    let right = forward.cross(Vec3::Y).normalize_or_zero();
                    let bob_y = (self.bob_phase * 2.0).sin() * 0.042 * self.bob_blend;
                    let bob_x = self.bob_phase.cos() * 0.028 * self.bob_blend;
                    eye += Vec3::Y * bob_y + right * bob_x;
                }
                let fov = (base_fov_deg + interp_fov).clamp(50.0, 115.0).to_radians();
                let view = Mat4::look_to_rh(eye, forward, Vec3::Y);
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
                let fov = (base_fov_deg + interp_fov * 0.55).clamp(50.0, 110.0).to_radians();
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
            CameraMode::ThirdPersonFront => {
                // Front-facing selfie/showcase camera looking straight back at the explorer's face!
                let desired_dist = 3.85;
                let front_dir = Vec3::new(forward.x, (-forward.y * 0.55 + 0.10).clamp(-0.65, 0.72), forward.z)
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
}
