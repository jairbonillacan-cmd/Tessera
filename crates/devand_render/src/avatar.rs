use bytemuck::{Pod, Zeroable};
use devand_voxel::BlockId;
use glam::{Mat4, Vec3};

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct AvatarVertex {
    pub pos: [f32; 3],
    pub normal: [f32; 3],
    pub color: [f32; 4], // rgb = linear albedo, a = emissive boost (0..1)
}

/// Complete animation snapshot passed each frame for rendering the articulated voxel explorer.
#[derive(Debug, Clone, Copy)]
pub struct AvatarRenderState {
    pub feet_pos: Vec3,
    pub body_yaw: f32,
    pub head_yaw: f32,
    pub head_pitch: f32,
    pub gait_phase: f32,
    pub gait_blend: f32,
    pub air_blend: f32,
    pub vel_y: f32,
    pub sneaking: bool,
    pub sprinting: bool,
    pub flying: bool,
    pub swing_progress: f32,
    pub elapsed_secs: f32,
    pub held_block: BlockId,
}

/// Builds a high-craft articulated voxel explorer with:
/// - Expressive head (hair crown, bangs, eyes with highlights, explorer goggles/headband)
/// - Emerald explorer tunic, leather belt with golden buckle, fluttering Amber scarf & backpack
/// - Articulated arms & legs with boots, walk/sprint swing, idle breathing, jump/fly pose,
///   head look tracking, right-arm break/place swing, and held hotbar block in hand!
pub fn build_animated_avatar(s: &AvatarRenderState) -> Vec<AvatarVertex> {
    let mut out = Vec::with_capacity(960);

    // Coordinate convention: local character +Z is FORWARD, +Y is UP, +X is LEFT.
    // Player yaw = 0 faces +X in world space, so rotate local +Z toward (cos(yaw), 0, sin(yaw)):
    let body_rot_y = Mat4::from_rotation_y(std::f32::consts::FRAC_PI_2 - s.body_yaw);

    // Subtle idle breathing & vertical walk/sprint bounce
    let breathe = (s.elapsed_secs * 2.4).sin();
    let walk_bob = if s.flying {
        (s.elapsed_secs * 2.8).sin() * 0.055
    } else {
        (s.gait_phase * 2.0).sin().abs() * 0.055 * s.gait_blend.min(1.2) * (1.0 - s.air_blend)
    };
    let crouch_drop = if s.sneaking { -0.22 } else { 0.0 };

    // Hip root transform (forward lean when sprinting, sneaking, or flying)
    let torso_lean = if s.flying {
        0.28 + s.gait_blend * 0.14
    } else if s.sneaking {
        0.34
    } else if s.sprinting {
        0.16 * s.gait_blend.min(1.0)
    } else {
        0.04 * s.gait_blend.min(1.0)
    };

    let root = Mat4::from_translation(s.feet_pos + Vec3::Y * (walk_bob + crouch_drop)) * body_rot_y;
    let hip_y = 0.72;

    // -------------------------------------------------------------------------
    // Articulated Legs (opposite sinusoidal walk/sprint swing + jump tuck + fly trail)
    // -------------------------------------------------------------------------
    let stride = s.gait_phase.sin() * (0.62 * s.gait_blend.min(1.35)) * (1.0 - s.air_blend);
    let air_leg_l = if s.flying {
        -0.32 + (s.elapsed_secs * 3.0).sin() * 0.08
    } else {
        s.air_blend * (if s.vel_y > 0.0 { 0.42 } else { -0.18 })
    };
    let air_leg_r = if s.flying {
        -0.46 - (s.elapsed_secs * 3.0).sin() * 0.08
    } else {
        s.air_blend * (if s.vel_y > 0.0 { -0.28 } else { 0.24 })
    };

    let leg_l_pitch = stride + air_leg_l;
    let leg_r_pitch = -stride + air_leg_r;

    let trouser_col = [0.085, 0.115, 0.180, 0.0];
    let boot_col = [0.160, 0.098, 0.058, 0.0];
    let boot_sole = [0.070, 0.055, 0.048, 0.0];

    for (x_off, pitch) in [(0.11f32, leg_l_pitch), (-0.11f32, leg_r_pitch)] {
        let leg_xf = root
            * Mat4::from_translation(Vec3::new(x_off, hip_y, 0.0))
            * Mat4::from_rotation_x(pitch);
        // Upper leg / trousers
        push_box(
            &mut out,
            leg_xf,
            Vec3::new(-0.095, -0.50, -0.095),
            Vec3::new(0.095, 0.02, 0.095),
            trouser_col,
        );
        // Sturdy explorer leather boot + sole
        push_box(
            &mut out,
            leg_xf,
            Vec3::new(-0.102, -0.68, -0.105),
            Vec3::new(0.102, -0.49, 0.125),
            boot_col,
        );
        push_box(
            &mut out,
            leg_xf,
            Vec3::new(-0.105, -0.72, -0.110),
            Vec3::new(0.105, -0.67, 0.132),
            boot_sole,
        );
    }

    // -------------------------------------------------------------------------
    // Torso, Belt, Backpack & Fluttering Amber Explorer Scarf
    // -------------------------------------------------------------------------
    let torso_xf = root
        * Mat4::from_translation(Vec3::new(0.0, hip_y, 0.0))
        * Mat4::from_rotation_x(torso_lean);

    // Emerald explorer tunic
    let tunic_col = [0.055, 0.340, 0.245, 0.0];
    let tunic_trim = [0.038, 0.240, 0.180, 0.0];
    push_box(
        &mut out,
        torso_xf,
        Vec3::new(-0.21, 0.0, -0.12),
        Vec3::new(0.21, 0.58 + breathe * 0.008, 0.12),
        tunic_col,
    );
    // Chest V-placket accent
    push_box(
        &mut out,
        torso_xf,
        Vec3::new(-0.07, 0.16, 0.115),
        Vec3::new(0.07, 0.54, 0.135),
        tunic_trim,
    );
    // Leather belt + warm gold buckle
    push_box(
        &mut out,
        torso_xf,
        Vec3::new(-0.222, 0.04, -0.132),
        Vec3::new(0.222, 0.13, 0.132),
        [0.180, 0.105, 0.055, 0.0],
    );
    push_box(
        &mut out,
        torso_xf,
        Vec3::new(-0.055, 0.035, 0.128),
        Vec3::new(0.055, 0.135, 0.148),
        [0.880, 0.620, 0.120, 0.0],
    );

    // Warm Amber Explorer Scarf collar + animated fluttering scarf tail on back!
    let scarf_col = [0.860, 0.440, 0.055, 0.0];
    let scarf_tip = [0.960, 0.620, 0.120, 0.0];
    push_box(
        &mut out,
        torso_xf,
        Vec3::new(-0.235, 0.50, -0.145),
        Vec3::new(0.235, 0.61, 0.155),
        scarf_col,
    );
    let flutter = 0.28
        + s.gait_blend * 0.42
        + if s.flying { 0.55 } else { 0.0 }
        + (s.elapsed_secs * (4.2 + s.gait_blend * 4.0)).sin() * (0.10 + 0.10 * s.gait_blend);
    let scarf_xf = torso_xf
        * Mat4::from_translation(Vec3::new(-0.06, 0.54, -0.14))
        * Mat4::from_rotation_x(-flutter);
    push_box(
        &mut out,
        scarf_xf,
        Vec3::new(-0.075, -0.34, -0.025),
        Vec3::new(0.075, 0.02, 0.025),
        scarf_col,
    );
    push_box(
        &mut out,
        scarf_xf,
        Vec3::new(-0.075, -0.44, -0.025),
        Vec3::new(0.075, -0.34, 0.025),
        scarf_tip,
    );

    // Explorer Backpack on back (with tiny glowing amber compass/lantern charm!)
    push_box(
        &mut out,
        torso_xf,
        Vec3::new(-0.16, 0.12, -0.26),
        Vec3::new(0.16, 0.50, -0.12),
        [0.260, 0.165, 0.092, 0.0],
    );
    push_box(
        &mut out,
        torso_xf,
        Vec3::new(-0.17, 0.42, -0.27),
        Vec3::new(0.17, 0.52, -0.13),
        [0.340, 0.220, 0.118, 0.0],
    );
    push_box(
        &mut out,
        torso_xf,
        Vec3::new(0.06, 0.16, -0.295),
        Vec3::new(0.13, 0.24, -0.245),
        [0.98, 0.68, 0.18, 0.75], // subtle glowing amber charm
    );

    // -------------------------------------------------------------------------
    // Expressive Articulated Head (tracks look yaw + pitch independently!)
    // -------------------------------------------------------------------------
    let rel_head_yaw = wrap_angle(s.head_yaw - s.body_yaw).clamp(-1.15, 1.15);
    let head_xf = torso_xf
        * Mat4::from_translation(Vec3::new(0.0, 0.60, 0.0))
        * Mat4::from_rotation_x(-torso_lean * 0.75) // Keep head upright when leaning/sneaking
        * Mat4::from_rotation_y(-rel_head_yaw)
        * Mat4::from_rotation_x(-s.head_pitch * 0.85);

    let skin_col = [0.600, 0.410, 0.295, 0.0];
    let hair_col = [0.095, 0.062, 0.044, 0.0];
    let eye_white = [0.88, 0.90, 0.94, 0.0];
    let eye_pupil = [0.03, 0.14, 0.12, 0.0]; // deep emerald-slate iris

    // Main head cube
    push_box(
        &mut out,
        head_xf,
        Vec3::new(-0.20, 0.0, -0.20),
        Vec3::new(0.20, 0.40, 0.20),
        skin_col,
    );
    // Hair cap + sculpted voxel bangs & sideburns
    push_box(
        &mut out,
        head_xf,
        Vec3::new(-0.218, 0.29, -0.218),
        Vec3::new(0.218, 0.43, 0.218),
        hair_col,
    );
    push_box(
        &mut out,
        head_xf,
        Vec3::new(-0.218, 0.06, -0.218),
        Vec3::new(0.218, 0.30, -0.14),
        hair_col,
    );
    // Side hair framing
    push_box(
        &mut out,
        head_xf,
        Vec3::new(-0.216, 0.14, -0.16),
        Vec3::new(-0.18, 0.30, 0.04),
        hair_col,
    );
    push_box(
        &mut out,
        head_xf,
        Vec3::new(0.18, 0.14, -0.16),
        Vec3::new(0.216, 0.30, 0.04),
        hair_col,
    );
    // Stylized front hair tuft
    push_box(
        &mut out,
        head_xf,
        Vec3::new(-0.16, 0.25, 0.195),
        Vec3::new(0.08, 0.32, 0.228),
        hair_col,
    );
    // Explorer headband / goggles resting on forehead (Amber + Brass lenses!)
    push_box(
        &mut out,
        head_xf,
        Vec3::new(-0.224, 0.285, -0.224),
        Vec3::new(0.224, 0.335, 0.224),
        [0.24, 0.14, 0.07, 0.0],
    );
    push_box(
        &mut out,
        head_xf,
        Vec3::new(-0.13, 0.28, 0.212),
        Vec3::new(-0.025, 0.355, 0.248),
        [0.92, 0.68, 0.20, 0.35],
    );
    push_box(
        &mut out,
        head_xf,
        Vec3::new(0.025, 0.28, 0.212),
        Vec3::new(0.13, 0.355, 0.248),
        [0.92, 0.68, 0.20, 0.35],
    );

    // Expressive eyes on front face (+Z) — clearly visible in Third-Person Front view!
    for &ex in &[-0.085f32, 0.085f32] {
        // Sclera
        push_box(
            &mut out,
            head_xf,
            Vec3::new(ex - 0.048, 0.145, 0.196),
            Vec3::new(ex + 0.048, 0.215, 0.209),
            eye_white,
        );
        // Iris / pupil slightly inward for natural focus
        let px = ex * 0.86;
        push_box(
            &mut out,
            head_xf,
            Vec3::new(px - 0.028, 0.148, 0.202),
            Vec3::new(px + 0.028, 0.210, 0.214),
            eye_pupil,
        );
        // Subtle eyebrow
        push_box(
            &mut out,
            head_xf,
            Vec3::new(ex - 0.052, 0.225, 0.198),
            Vec3::new(ex + 0.052, 0.248, 0.212),
            hair_col,
        );
    }

    // -------------------------------------------------------------------------
    // Articulated Left & Right Arms + Held Hotbar Block in Right Hand!
    // -------------------------------------------------------------------------
    let idle_sway = breathe * 0.045;
    let arm_walk = -stride * 0.85;
    let air_arm_raise = if s.flying {
        -0.22
    } else {
        s.air_blend * 0.35
    };

    // Right arm swing curve when breaking or placing a block
    let swing_angle = if s.swing_progress > 0.0 {
        (s.swing_progress * std::f32::consts::PI).sin() * 1.45
    } else {
        0.0
    };

    let left_arm_xf = torso_xf
        * Mat4::from_translation(Vec3::new(0.285, 0.52, 0.0))
        * Mat4::from_rotation_z(0.06 + idle_sway.abs() + air_arm_raise * 0.35)
        * Mat4::from_rotation_x(arm_walk - air_arm_raise);

    let right_arm_xf = torso_xf
        * Mat4::from_translation(Vec3::new(-0.285, 0.52, 0.0))
        * Mat4::from_rotation_z(-(0.06 + idle_sway.abs() + air_arm_raise * 0.35))
        * Mat4::from_rotation_x(-arm_walk - air_arm_raise - 0.22 - swing_angle);

    let glove_col = [0.20, 0.13, 0.08, 0.0];
    for arm_xf in [left_arm_xf, right_arm_xf] {
        // Tunic sleeve
        push_box(
            &mut out,
            arm_xf,
            Vec3::new(-0.075, -0.34, -0.075),
            Vec3::new(0.075, 0.05, 0.075),
            tunic_col,
        );
        // Forearm skin + leather glove cuff
        push_box(
            &mut out,
            arm_xf,
            Vec3::new(-0.070, -0.46, -0.070),
            Vec3::new(0.070, -0.33, 0.070),
            skin_col,
        );
        push_box(
            &mut out,
            arm_xf,
            Vec3::new(-0.078, -0.57, -0.078),
            Vec3::new(0.078, -0.44, 0.078),
            glove_col,
        );
    }

    // Miniature held block / sculpted lantern in the explorer's right hand matching the active hotbar slot!
    if !s.held_block.is_air() {
        let item_xf = right_arm_xf
            * Mat4::from_translation(Vec3::new(0.0, -0.58, 0.14))
            * Mat4::from_rotation_x(0.35)
            * Mat4::from_rotation_y(0.45);
        push_held_item_geometry(&mut out, item_xf, s.held_block, 1.0);
    }

    out
}

/// Snapshot for rendering a subtle First-Person held block or glowing Amber Lantern in the lower-right view.
#[derive(Debug, Clone, Copy)]
pub struct FirstPersonItemState {
    pub eye_pos: Vec3,
    pub forward: Vec3,
    pub held_block: BlockId,
    pub gait_phase: f32,
    pub gait_blend: f32,
    pub swing_progress: f32,
    pub elapsed_secs: f32,
}

/// Builds a crisp world-space First-Person held item positioned neatly inside the player's collision
/// radius (never clips walls, stays beyond zNear, glows & blooms in HDR when holding Amber Lantern).
pub fn build_first_person_held_item(s: &FirstPersonItemState) -> Vec<AvatarVertex> {
    if s.held_block.is_air() {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(256);

    let fwd = s.forward.normalize_or_zero();
    let world_up = if fwd.y.abs() > 0.96 { Vec3::Z } else { Vec3::Y };
    let right = fwd.cross(world_up).normalize_or_zero();
    let up = right.cross(fwd).normalize_or_zero();

    // Subtle walk bob + idle breathing + crisp break/place swing
    let bob_x = s.gait_phase.cos() * 0.009 * s.gait_blend.min(1.0);
    let bob_y = (s.gait_phase * 2.0).sin().abs() * -0.008 * s.gait_blend.min(1.0)
        + (s.elapsed_secs * 2.2).sin() * 0.0025;
    let swing = if s.swing_progress > 0.0 {
        (s.swing_progress * std::f32::consts::PI).sin()
    } else {
        0.0
    };

    let item_pos = s.eye_pos
        + fwd * (0.220 - swing * 0.030)
        + right * (0.168 + bob_x - swing * 0.036)
        + up * (-0.148 + bob_y + swing * 0.024);

    // Camera-aligned orthonormal basis + stylish presentation tilt
    let basis = Mat4::from_cols(
        right.extend(0.0),
        up.extend(0.0),
        (-fwd).extend(0.0),
        item_pos.extend(1.0),
    );
    let item_xf = basis
        * Mat4::from_rotation_y(-0.58 + swing * 0.55)
        * Mat4::from_rotation_x(0.24 - swing * 0.82)
        * Mat4::from_rotation_z(-0.08 + swing * 0.22);

    push_held_item_geometry(&mut out, item_xf, s.held_block, 0.34);
    out
}

fn push_held_item_geometry(
    out: &mut Vec<AvatarVertex>,
    item_xf: Mat4,
    block: BlockId,
    scale: f32,
) {
    let def = block.def();
    let lin = |c: u8| (c as f32 / 255.0).powf(2.2);
    let s = scale;

    if block == BlockId::AMBER_LANTERN {
        let iron = [0.025, 0.028, 0.036, 0.0];
        let amber_core = [1.0, 0.50, 0.10, 1.0];
        push_box(
            out,
            item_xf,
            Vec3::new(-0.095 * s, -0.115 * s, -0.095 * s),
            Vec3::new(0.095 * s, -0.082 * s, 0.095 * s),
            iron,
        );
        push_box(
            out,
            item_xf,
            Vec3::new(-0.098 * s, 0.082 * s, -0.098 * s),
            Vec3::new(0.098 * s, 0.115 * s, 0.098 * s),
            iron,
        );
        push_box(
            out,
            item_xf,
            Vec3::new(-0.055 * s, 0.115 * s, -0.055 * s),
            Vec3::new(0.055 * s, 0.145 * s, 0.055 * s),
            iron,
        );
        for &(cx, cz) in &[(-0.078, -0.078), (0.078, -0.078), (-0.078, 0.078), (0.078, 0.078)] {
            push_box(
                out,
                item_xf,
                Vec3::new((cx - 0.015) * s, -0.085 * s, (cz - 0.015) * s),
                Vec3::new((cx + 0.015) * s, 0.085 * s, (cz + 0.015) * s),
                iron,
            );
        }
        push_box(
            out,
            item_xf,
            Vec3::new(-0.068 * s, -0.080 * s, -0.068 * s),
            Vec3::new(0.068 * s, 0.080 * s, 0.068 * s),
            amber_core,
        );
    } else if block == BlockId::GRASS {
        // Multi-layered Grass cube (rich loam base + lush emerald turf cap!)
        push_box(
            out,
            item_xf,
            Vec3::new(-0.105 * s, -0.105 * s, -0.105 * s),
            Vec3::new(0.105 * s, 0.035 * s, 0.105 * s),
            [0.14, 0.075, 0.036, 0.0],
        );
        push_box(
            out,
            item_xf,
            Vec3::new(-0.108 * s, 0.032 * s, -0.108 * s),
            Vec3::new(0.108 * s, 0.108 * s, 0.108 * s),
            [0.085, 0.22, 0.055, 0.0],
        );
    } else if block == BlockId::STONE {
        // Sculpted carved ashlar stone block with recessed mortar band
        push_box(
            out,
            item_xf,
            Vec3::splat(-0.098 * s),
            Vec3::splat(0.098 * s),
            [0.095, 0.105, 0.118, 0.0],
        );
        push_box(
            out,
            item_xf,
            Vec3::new(-0.106 * s, 0.010 * s, -0.106 * s),
            Vec3::new(0.106 * s, 0.095 * s, 0.106 * s),
            [0.185, 0.198, 0.215, 0.0],
        );
        push_box(
            out,
            item_xf,
            Vec3::new(-0.106 * s, -0.095 * s, -0.106 * s),
            Vec3::new(0.106 * s, -0.010 * s, 0.106 * s),
            [0.165, 0.178, 0.195, 0.0],
        );
    } else if def.subvoxel {
        let item_col = [lin(def.hud_rgb[0]), lin(def.hud_rgb[1]), lin(def.hud_rgb[2]), 0.0];
        push_box(
            out,
            item_xf,
            Vec3::new(-0.035 * s, -0.08 * s, -0.035 * s),
            Vec3::new(0.035 * s, 0.10 * s, 0.035 * s),
            [0.12, 0.065, 0.032, 0.0],
        );
        push_box(
            out,
            item_xf,
            Vec3::new(-0.11 * s, 0.04 * s, -0.11 * s),
            Vec3::new(0.11 * s, 0.18 * s, 0.11 * s),
            item_col,
        );
    } else {
        let item_col = [lin(def.hud_rgb[0]), lin(def.hud_rgb[1]), lin(def.hud_rgb[2]), 0.0];
        push_box(
            out,
            item_xf,
            Vec3::splat(-0.105 * s),
            Vec3::splat(0.105 * s),
            item_col,
        );
    }
}

fn push_box(
    out: &mut Vec<AvatarVertex>,
    xf: Mat4,
    min: Vec3,
    max: Vec3,
    color: [f32; 4],
) {
    let corners = [
        Vec3::new(min.x, min.y, min.z),
        Vec3::new(max.x, min.y, min.z),
        Vec3::new(max.x, max.y, min.z),
        Vec3::new(min.x, max.y, min.z),
        Vec3::new(min.x, min.y, max.z),
        Vec3::new(max.x, min.y, max.z),
        Vec3::new(max.x, max.y, max.z),
        Vec3::new(min.x, max.y, max.z),
    ]
    .map(|p| xf.transform_point3(p).to_array());

    let faces: [([usize; 6], Vec3); 6] = [
        ([0, 3, 2, 0, 2, 1], Vec3::NEG_Z),
        ([4, 5, 6, 4, 6, 7], Vec3::Z),
        ([0, 1, 5, 0, 5, 4], Vec3::NEG_Y),
        ([3, 7, 6, 3, 6, 2], Vec3::Y),
        ([0, 4, 7, 0, 7, 3], Vec3::NEG_X),
        ([1, 2, 6, 1, 6, 5], Vec3::X),
    ];

    for (indices, local_n) in faces {
        let world_n = xf.transform_vector3(local_n).normalize_or_zero().to_array();
        for i in indices {
            out.push(AvatarVertex {
                pos: corners[i],
                normal: world_n,
                color,
            });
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
