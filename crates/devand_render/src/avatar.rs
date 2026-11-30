use bytemuck::{Pod, Zeroable};
use devand_core::config::{
    EyeStyle, FacialHairStyle, HairStyle, HeadgearStyle, OutfitStyle, PlayerSkinConfig,
};
use devand_voxel::block::{tiles, SubVoxelGrid, SUBVOXEL_CELL_SIZE, SUBVOXEL_RES};
use devand_voxel::BlockId;
use glam::{IVec3, Mat4, Vec3};

use crate::skin::{regions, SkinRegion};

/// Maximum vertex capacity of `avatar_vbuf` in `renderer.rs` (`24,576` vertices).
pub const AVATAR_MAX_VERTICES: usize = 24_576;

/// `AvatarVertex::tex_layer` sentinel for sampling `uSkinTex` (`64×64` player pixel-art skin).
pub const TEX_LAYER_SKIN: f32 = -1.0;

/// `AvatarVertex::tex_layer` sentinel for untextured solid/metallic accent geometry.
pub const TEX_LAYER_SOLID: f32 = -2.0;

/// Shared 52-byte vertex layout for the Skinned Explorer, First-Person Ergonomic Hand,
/// and Real `32×32` PBR Textured Held Blocks/Composites/Flora (`shaders/avatar.slang`).
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct AvatarVertex {
    pub pos: [f32; 3],    // location 0: offset 0  (12 B)
    pub normal: [f32; 3], // location 1: offset 12 (12 B)
    pub uv: [f32; 2],     // location 2: offset 24 (8 B)
    /// `rgb` = tint/AO multiplier (or linear albedo when `tex_layer < -1.5`);
    /// `a > 0`: HDR emissive boost; `a < 0`: leather/eye dielectric gloss (`-0.5..0`) or metallic (`-1..-0.5`).
    pub color: [f32; 4],  // location 3: offset 32 (16 B)
    /// `>= -0.5`: `uAlbedoArray` layer (`0..19`); `-1.0`: `uSkinTex`; `-2.0`: solid accent.
    pub tex_layer: f32,   // location 4: offset 48 (4 B)
}

/// Complete animation & customization snapshot passed each frame for rendering the 3rd-person Explorer.
#[derive(Debug, Clone)]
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
    /// True when the explorer is submerged / swimming in water.
    pub in_water: bool,
    /// Continuous swimming stroke phase driven by movement speed & water tread.
    pub swim_phase: f32,
    /// Elastic landing knee-compression squash (`0.0..=1.0`), peaking on touchdown and decaying smoothly.
    pub landing_squash: f32,
    /// Active player customization driving 3D hair style, scarf visibility, and backpack toggle.
    pub skin: PlayerSkinConfig,
}

impl Default for AvatarRenderState {
    fn default() -> Self {
        Self {
            feet_pos: Vec3::ZERO,
            body_yaw: 0.0,
            head_yaw: 0.0,
            head_pitch: 0.0,
            gait_phase: 0.0,
            gait_blend: 0.0,
            air_blend: 0.0,
            vel_y: 0.0,
            sneaking: false,
            sprinting: false,
            flying: false,
            swing_progress: 0.0,
            elapsed_secs: 0.0,
            held_block: BlockId::AIR,
            in_water: false,
            swim_phase: 0.0,
            landing_squash: 0.0,
            skin: PlayerSkinConfig::default(),
        }
    }
}

/// Snapshot for rendering the camera-locked First-Person ergonomic skinned hand + real `32×32` PBR held item.
#[derive(Debug, Clone)]
pub struct FirstPersonItemState {
    pub eye_pos: Vec3,
    pub forward: Vec3,
    pub held_block: BlockId,
    pub gait_phase: f32,
    pub gait_blend: f32,
    pub swing_progress: f32,
    pub elapsed_secs: f32,
    /// Smooth brief dip-and-raise transition (`0.0..=1.0`) when switching hotbar slots.
    pub equip_dip: f32,
    /// Active player customization (mirrors customized sleeve/glove skin cleanly).
    pub skin: PlayerSkinConfig,
}

impl Default for FirstPersonItemState {
    fn default() -> Self {
        Self {
            eye_pos: Vec3::ZERO,
            forward: Vec3::NEG_Z,
            held_block: BlockId::AIR,
            gait_phase: 0.0,
            gait_blend: 0.0,
            swing_progress: 0.0,
            elapsed_secs: 0.0,
            equip_dip: 0.0,
            skin: PlayerSkinConfig::default(),
        }
    }
}

// Clean neutral white multipliers (so the 64×64 pixel-art skin & 32×32 PBR tiles pop vibrantly!)
const TINT_MATTE: [f32; 4] = [1.0, 1.0, 1.0, 0.0];
const TINT_LEATHER: [f32; 4] = [1.0, 1.0, 1.0, -0.22];
const COL_BRONCE_SOLID: [f32; 4] = [0.46, 0.29, 0.12, -0.88];
const COL_GOLD_TRIM: [f32; 4] = [0.76, 0.52, 0.14, -0.88];
const COL_LEATHER_DARK: [f32; 4] = [0.065, 0.042, 0.028, -0.26];
const COL_IRON_SOLID: [f32; 4] = [0.022, 0.026, 0.032, -0.74];

#[inline]
fn srgb_to_linear_u8(c: u8) -> f32 {
    let s = (c as f32) / 255.0;
    s.powf(2.2)
}

/// Per-face `SkinRegion` mapping for a box: `[neg_z (back), pos_z (front), neg_y (bottom), pos_y (top), neg_x (right), pos_x (left)]`.
#[derive(Clone, Copy)]
struct BoxSkinUvs {
    back: SkinRegion,
    front: SkinRegion,
    bottom: SkinRegion,
    top: SkinRegion,
    right: SkinRegion,
    left: SkinRegion,
}

impl BoxSkinUvs {
    const fn uniform(r: SkinRegion) -> Self {
        Self {
            back: r,
            front: r,
            bottom: r,
            top: r,
            right: r,
            left: r,
        }
    }
}

/// Alias matching the Wave 2 contract naming (`build_avatar_mesh`).
#[inline]
pub fn build_avatar_mesh(s: &AvatarRenderState) -> Vec<AvatarVertex> {
    build_animated_avatar(s)
}

/// Builds the stylized, 64×64 pixel-art skinned Tessera v2 Explorer with:
/// - Charming *Hytale / Vintage Story* proportions, expressive blinking pixel-art face, optional
///   3D adventurer spectacles, and 7 distinct 3D hairstyles (`Windswept`, `ShortCrop`, `LongCloak`,
///   `Braided`, `Hooded`, `Spiky`, `None`)
/// - Pixel-art textured tunic, utility belt, optional waxed backpack + rolled bedroll + bronze compass,
///   and optional 4-segment dynamic billowing traveler scarf
/// - True 2-segment articulated arms (with standard / `slim_arms` proportions, real elbows, rolled
///   cuffs, gloved hands) and legs (real knees, grounded flat-planting ankles, laced boots)
/// - Real `32×32` PBR textured held block / hanging lantern / sculpted composite / cutout flora in right hand!
pub fn build_animated_avatar(s: &AvatarRenderState) -> Vec<AvatarVertex> {
    let mut out = Vec::with_capacity(2800);

    // Local character convention: +Z = FORWARD, +Y = UP, +X = CHARACTER LEFT.
    let body_rot_y = Mat4::from_rotation_y(std::f32::consts::FRAC_PI_2 - s.body_yaw);

    let t = s.elapsed_secs;
    let gait = s.gait_blend.clamp(0.0, 1.35);
    let gait_unit = gait.min(1.0);
    let air = s.air_blend.clamp(0.0, 1.0);
    let squash = s.landing_squash.clamp(0.0, 1.0);
    let squash_ease = squash * (2.0 - squash);
    let swim_active = s.in_water && !s.flying;
    let sneak_active = s.sneaking && !s.flying && !swim_active;
    let sprint_w = if s.sprinting { gait_unit } else { 0.0 };

    let breathe = (t * 2.35).sin();
    let breathe_chest = breathe * 0.008;

    let ground_weight = if s.flying || swim_active {
        0.0
    } else {
        1.0 - air
    };
    let walk_bob = if s.flying {
        (t * 2.6).sin() * 0.055 * (1.0 - 0.55 * gait_unit)
    } else if swim_active {
        (s.swim_phase + t * 1.4).sin() * 0.045
    } else {
        (s.gait_phase * 2.0).sin().abs() * (0.042 + 0.026 * sprint_w) * gait.min(1.2) * ground_weight
    };

    // Exact analytical 2-segment stance leg + ankle vertical drop so boots stay flat at `feet_pos.y`!
    const THIGH_LEN: f32 = 0.365;
    const ANKLE_LEN: f32 = 0.305;
    const FOOT_SOLE_H: f32 = 0.075;
    const LEG_STRAIGHT: f32 = THIGH_LEN + ANKLE_LEN + FOOT_SOLE_H; // 0.745m == hip_y

    let crouch_hip_base = if sneak_active { -0.78 } else { 0.0 };
    let crouch_knee_base = if sneak_active { 1.54 } else { 0.0 };
    let sq_hip_base = -0.64 * squash_ease * ground_weight;
    let sq_knee_base = 1.28 * squash_ease * ground_weight;

    let stance_hip = (crouch_hip_base * (1.0 - air) + sq_hip_base).clamp(-1.05, 0.0);
    let stance_knee = (crouch_knee_base * (1.0 - air) + sq_knee_base).clamp(0.0, 1.80);
    let stance_leg_h = THIGH_LEN * stance_hip.cos()
        + ANKLE_LEN * (stance_hip + stance_knee).cos()
        + FOOT_SOLE_H;
    let stance_drop = if !s.flying && !swim_active {
        -(LEG_STRAIGHT - stance_leg_h).max(0.0) * (1.0 - air * 0.85)
    } else {
        0.0
    };
    let swim_raise = if swim_active { 0.24 * gait_unit + 0.10 } else { 0.0 };

    let torso_lean = if s.flying {
        0.18 + gait_unit * (0.64 + 0.28 * if s.sprinting { 1.0 } else { 0.0 })
    } else if swim_active {
        0.48 + gait_unit * 0.72
    } else if sneak_active {
        0.36 + 0.04 * gait_unit
    } else {
        (0.045 + 0.195 * sprint_w) * gait_unit + 0.18 * squash_ease + air * 0.08
    };

    let swing_t = s.swing_progress.clamp(0.0, 1.0);
    let swing_arc = (swing_t * std::f32::consts::PI).sin();
    let swing_smooth = swing_arc * swing_arc * (3.0 - 2.0 * swing_arc);

    let stride_sin = s.gait_phase.sin();
    // Smooth classical *Contrapposto* weight when standing relaxed on solid ground!
    let contra_w = if ground_weight > 0.5 && gait_unit < 0.15 && !sneak_active && squash_ease < 0.10 {
        ((ground_weight - 0.5) * 2.0).clamp(0.0, 1.0)
            * (1.0 - gait_unit / 0.15).clamp(0.0, 1.0)
            * (1.0 - squash_ease / 0.10).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let contra_hip_flex = -0.22 * contra_w;
    let contra_knee_flex = 0.44 * contra_w;
    // Exact anatomical hip-drop on the relaxed contrapposto side so BOTH soles stay flat at `y = 0.0`!
    let contra_leg_h = THIGH_LEN * contra_hip_flex.cos()
        + ANKLE_LEN * (contra_hip_flex + contra_knee_flex).cos()
        + FOOT_SOLE_H;
    let contra_hip_drop = -(LEG_STRAIGHT - contra_leg_h).max(0.0);

    let torso_twist = if s.flying {
        0.0
    } else if swim_active {
        s.swim_phase.sin() * 0.14 * gait_unit
    } else {
        stride_sin * (0.085 + 0.065 * sprint_w) * gait_unit * ground_weight
            - swing_smooth * 0.18
            + 0.06 * contra_w
    };
    let torso_roll = -0.024 * contra_w;

    let root = Mat4::from_translation(
        s.feet_pos + Vec3::Y * (walk_bob + stance_drop + swim_raise),
    ) * body_rot_y;
    let hip_y = LEG_STRAIGHT;

    // -------------------------------------------------------------------------
    // 1. TRUE 2-SEGMENT SKINNED LEGS (Real Hips, Fuller Thighs, Boot Cuffs & Grounded Soles)
    // -------------------------------------------------------------------------
    let compute_leg_angles = |phase_offset: f32, is_left: bool| -> (f32, f32) {
        if s.flying {
            let flutter = (t * (3.0 + 3.0 * gait_unit) + phase_offset).sin() * (0.06 + 0.04 * gait_unit);
            let stagger = if is_left { 0.0 } else { 0.14 };
            let hip = 0.14 + gait_unit * (0.48 + if s.sprinting { 0.22 } else { 0.0 }) + stagger + flutter;
            let knee = 0.28 + (1.0 - gait_unit) * 0.24 + if is_left { 0.06 } else { 0.16 };
            return (hip, knee);
        }
        if swim_active {
            let kick_s = (s.swim_phase * 2.0 + phase_offset).sin();
            let kick_amp = 0.22 + 0.24 * gait_unit;
            let hip = 0.16 + gait_unit * 0.62 + kick_s * kick_amp;
            let knee = 0.28 + kick_s.max(0.0) * (0.48 + 0.26 * gait_unit) + (1.0 - gait_unit) * 0.22;
            return (hip, knee);
        }

        let p = s.gait_phase + phase_offset;
        let stride_amp = (0.56 + 0.34 * sprint_w) * gait.min(1.25) * ground_weight;
        let walk_hip = -p.sin() * stride_amp;
        let swing_lift = ((p + 0.55).cos()).max(0.0);
        let walk_knee = (0.06 + (0.58 + 0.42 * sprint_w) * swing_lift) * gait_unit * ground_weight
            + 0.02 * (1.0 - gait_unit) * ground_weight * (1.0 - contra_w);

        let (air_hip, air_knee) = if s.vel_y > 0.35 {
            if is_left { (-0.72, 1.04) } else { (0.22, 0.64) }
        } else if is_left {
            (-0.28, 0.46)
        } else {
            (0.14, 0.34)
        };

        let (c_hip, c_knee) = if !is_left {
            (contra_hip_flex, contra_knee_flex)
        } else {
            (0.0, 0.0)
        };

        let hip = walk_hip + air_hip * air + stance_hip + c_hip;
        let knee = (walk_knee + air_knee * air + stance_knee + c_knee).clamp(0.0, 1.85);
        (hip, knee)
    };

    for (x_off, phase_offset, is_left) in [
        (0.104f32, 0.0f32, true),
        (-0.104f32, std::f32::consts::PI, false),
    ] {
        let (hip_pitch, knee_flex) = compute_leg_angles(phase_offset, is_left);
        let hip_y_leg = if !is_left { hip_y + contra_hip_drop } else { hip_y };
        let thigh_xf = root
            * Mat4::from_translation(Vec3::new(x_off, hip_y_leg, 0.0))
            * Mat4::from_rotation_x(hip_pitch);

        let (leg_top, leg_bot, leg_r, leg_f, leg_l, leg_b) = if is_left {
            (
                regions::L_LEG_TOP,
                regions::L_LEG_BOTTOM,
                regions::L_LEG_RIGHT,
                regions::L_LEG_FRONT,
                regions::L_LEG_LEFT,
                regions::L_LEG_BACK,
            )
        } else {
            (
                regions::R_LEG_TOP,
                regions::R_LEG_BOTTOM,
                regions::R_LEG_RIGHT,
                regions::R_LEG_FRONT,
                regions::R_LEG_LEFT,
                regions::R_LEG_BACK,
            )
        };

        // Fuller upper thigh (±0.098m) tucked cleanly beneath the 3D tunic hem so hip never gaps!
        let thigh_uvs = BoxSkinUvs {
            back: leg_b.sub_y(0, 6),
            front: leg_f.sub_y(0, 6),
            bottom: leg_top,
            top: leg_top,
            right: leg_r.sub_y(0, 6),
            left: leg_l.sub_y(0, 6),
        };
        push_skinned_box(
            &mut out,
            thigh_xf,
            Vec3::new(-0.098, -THIGH_LEN, -0.098),
            Vec3::new(0.098, 0.045, 0.098),
            thigh_uvs,
            TINT_MATTE,
            0.90,
            0.98,
        );

        // Real articulated Knee Joint -> Shin, 3D Boot Cuff & Laced Leather Explorer Boot
        let shin_xf = thigh_xf
            * Mat4::from_translation(Vec3::new(0.0, -THIGH_LEN, 0.0))
            * Mat4::from_rotation_x(knee_flex);

        // Lower shin & laced boot shaft (rows 6..11 of the 12px leg texture!)
        let shin_uvs = BoxSkinUvs {
            back: leg_b.sub_y(6, 5),
            front: leg_f.sub_y(6, 5),
            bottom: leg_bot,
            top: leg_top,
            right: leg_r.sub_y(6, 5),
            left: leg_l.sub_y(6, 5),
        };
        push_skinned_box(
            &mut out,
            shin_xf,
            Vec3::new(-0.090, -ANKLE_LEN - 0.015, -0.090),
            Vec3::new(0.090, 0.025, 0.090),
            shin_uvs,
            TINT_LEATHER,
            0.94,
            0.88,
        );

        // Sculpted 3D Knee Pad + Burnished Gold/Brass Plate & Rear Strap on `shin_xf`
        if s.skin.outfit_style != OutfitStyle::MinimalSolid {
            // Wrap-around dark leather strap just below kneecap
            push_solid_box(
                &mut out,
                shin_xf,
                Vec3::new(-0.095, -0.048, -0.094),
                Vec3::new(0.095, -0.012, 0.096),
                COL_LEATHER_DARK,
            );
            // Outer shaped knee armor guard with gleaming center gold plate
            push_solid_box(
                &mut out,
                shin_xf,
                Vec3::new(-0.068, -0.064, 0.084),
                Vec3::new(0.068, 0.022, 0.112),
                COL_LEATHER_DARK,
            );
            push_solid_box(
                &mut out,
                shin_xf,
                Vec3::new(-0.048, -0.050, 0.098),
                Vec3::new(0.048, 0.010, 0.122),
                COL_GOLD_TRIM,
            );
        }

        // Sculpted 3D Turned-Down Boot Cuff Collar around upper boot shaft (±0.100m) + twin ankle straps
        let boot_cuff_uvs = BoxSkinUvs {
            back: leg_b.sub_y(7, 2),
            front: leg_f.sub_y(7, 2),
            bottom: leg_bot,
            top: leg_f.sub_y(7, 1),
            right: leg_r.sub_y(7, 2),
            left: leg_l.sub_y(7, 2),
        };
        push_skinned_box(
            &mut out,
            shin_xf,
            Vec3::new(-0.100, -0.205, -0.100),
            Vec3::new(0.100, -0.142, 0.100),
            boot_cuff_uvs,
            TINT_LEATHER,
            0.92,
            1.04,
        );
        if s.skin.outfit_style != OutfitStyle::MinimalSolid {
            push_solid_box(
                &mut out,
                shin_xf,
                Vec3::new(-0.096, -0.252, -0.096),
                Vec3::new(0.096, -0.228, 0.098),
                COL_LEATHER_DARK,
            );
            push_solid_box(
                &mut out,
                shin_xf,
                Vec3::new(-0.028, -0.256, 0.094),
                Vec3::new(0.028, -0.224, 0.108),
                COL_BRONCE_SOLID,
            );
        }

        // Articulated ankle pivot keeping BOTH boots planted flat at `y = 0.0` in idle/contrapposto/crouch/squash
        let ankle_pitch = if s.flying || swim_active {
            0.30
        } else {
            (-(hip_pitch + knee_flex) * ground_weight).clamp(-0.92, 0.42)
        };
        let boot_xf = shin_xf
            * Mat4::from_translation(Vec3::new(0.0, -ANKLE_LEN, 0.0))
            * Mat4::from_rotation_x(ankle_pitch);

        let boot_uvs = BoxSkinUvs {
            back: leg_b.sub_y(9, 3),
            front: leg_f.sub_y(9, 3),
            bottom: leg_bot,
            top: leg_f.sub_y(8, 2),
            right: leg_r.sub_y(9, 3),
            left: leg_l.sub_y(9, 3),
        };
        push_skinned_box(
            &mut out,
            boot_xf,
            Vec3::new(-0.098, -FOOT_SOLE_H + 0.018, -0.098),
            Vec3::new(0.098, 0.032, 0.152),
            boot_uvs,
            TINT_LEATHER,
            0.90,
            1.02,
        );
        // Chunky Dark-Leather Lugged Outsole planted strictly flush at `y = -FOOT_SOLE_H` (`0.0` world!)
        push_solid_box(
            &mut out,
            boot_xf,
            Vec3::new(-0.104, -FOOT_SOLE_H, -0.104),
            Vec3::new(0.104, -FOOT_SOLE_H + 0.022, 0.160),
            COL_LEATHER_DARK,
        );
    }

    // -------------------------------------------------------------------------
    // 2. SKINNED TORSO, 3D TUNIC HEM/BELT, OPTIONAL BACKPACK & BILLOWING SCARF
    // -------------------------------------------------------------------------
    let torso_xf = root
        * Mat4::from_translation(Vec3::new(0.0, hip_y, 0.0))
        * Mat4::from_rotation_x(torso_lean)
        * Mat4::from_rotation_y(torso_twist)
        * Mat4::from_rotation_z(torso_roll);

    let torso_uvs = BoxSkinUvs {
        back: regions::TORSO_BACK,
        front: regions::TORSO_FRONT,
        bottom: regions::TORSO_BOTTOM,
        top: regions::TORSO_TOP,
        right: regions::TORSO_RIGHT,
        left: regions::TORSO_LEFT,
    };
    push_skinned_box(
        &mut out,
        torso_xf,
        Vec3::new(-0.206, -0.035, -0.114),
        Vec3::new(0.206, 0.545 + breathe_chest, 0.114),
        torso_uvs,
        TINT_MATTE,
        0.92,
        1.02,
    );

    // 3D Sculpted Tunic Hem / Waist Belt + Side Hip Tasset Flaps sealing hip-leg junction cleanly!
    let hem_uvs = BoxSkinUvs {
        back: regions::TORSO_BACK.sub_y(8, 4),
        front: regions::TORSO_FRONT.sub_y(8, 4),
        bottom: regions::TORSO_BOTTOM,
        top: regions::TORSO_FRONT.sub_y(8, 1),
        right: regions::TORSO_RIGHT.sub_y(8, 4),
        left: regions::TORSO_LEFT.sub_y(8, 4),
    };
    push_skinned_box(
        &mut out,
        torso_xf,
        Vec3::new(-0.214, -0.095, -0.122),
        Vec3::new(0.214, 0.055, 0.122),
        hem_uvs,
        TINT_MATTE,
        0.90,
        1.02,
    );

    if s.skin.outfit_style != OutfitStyle::MinimalSolid {
        // Layered leather utility belt wrap + left/right hip tasset flaps + brass buckle!
        push_solid_box(
            &mut out,
            torso_xf,
            Vec3::new(-0.218, -0.014, -0.125),
            Vec3::new(0.218, 0.044, 0.125),
            COL_LEATHER_DARK,
        );
        push_solid_box(
            &mut out,
            torso_xf,
            Vec3::new(-0.044, -0.012, 0.118),
            Vec3::new(0.044, 0.048, 0.138),
            COL_BRONCE_SOLID,
        );
        for &sx in &[-1.0_f32, 1.0_f32] {
            let (x0, x1) = if sx < 0.0 { (-0.222, -0.132) } else { (0.132, 0.222) };
            push_skinned_box(
                &mut out,
                torso_xf,
                Vec3::new(x0, -0.122, -0.118),
                Vec3::new(x1, -0.012, 0.118),
                hem_uvs,
                TINT_MATTE,
                0.88,
                1.00,
            );
        }
    }

    // Subtle 3D side satchel on right hip (-X) mapped onto `LEATHER_STRAP`
    push_skinned_box(
        &mut out,
        torso_xf,
        Vec3::new(-0.244, -0.025, -0.062),
        Vec3::new(-0.200, 0.092, 0.068),
        BoxSkinUvs::uniform(regions::LEATHER_STRAP),
        TINT_LEATHER,
        0.92,
        1.02,
    );

    // Optional Sculpted Explorer Backpack (respects `s.skin.show_backpack`!)
    if s.skin.show_backpack {
        let pack_uvs = BoxSkinUvs {
            back: regions::BACKPACK_BODY,
            front: regions::BACKPACK_SIDE,
            bottom: regions::BACKPACK_SIDE,
            top: regions::BACKPACK_BODY.sub_y(0, 3),
            right: regions::BACKPACK_SIDE,
            left: regions::BACKPACK_SIDE,
        };
        push_skinned_box(
            &mut out,
            torso_xf,
            Vec3::new(-0.162, 0.115, -0.256),
            Vec3::new(0.162, 0.465, -0.112),
            pack_uvs,
            TINT_MATTE,
            0.90,
            1.02,
        );
        // Rolled Hueso sleeping bedroll strapped across top of pack
        push_skinned_box(
            &mut out,
            torso_xf,
            Vec3::new(-0.198, 0.458, -0.258),
            Vec3::new(0.198, 0.552, -0.146),
            BoxSkinUvs::uniform(regions::BACKPACK_BEDROLL),
            TINT_MATTE,
            0.92,
            1.04,
        );
        // Tiny hanging burnished Bronce compass trinket swaying with movement
        let trinket_sway = (t * (3.2 + gait_unit * 3.5)).sin() * (0.08 + 0.22 * gait_unit)
            + if s.flying { 0.45 } else { 0.0 };
        let trinket_xf = torso_xf
            * Mat4::from_translation(Vec3::new(-0.105, 0.135, -0.264))
            * Mat4::from_rotation_x(0.18 + trinket_sway.abs() * 0.55)
            * Mat4::from_rotation_z(trinket_sway * 0.5);
        push_solid_box(
            &mut out,
            trinket_xf,
            Vec3::new(-0.032, -0.064, -0.010),
            Vec3::new(0.032, 0.002, 0.010),
            COL_BRONCE_SOLID,
        );
    }

    // Optional Wrapped Traveler Scarf / Weathered Shoulder Mantle + 4-Segment Billowing Tail
    if s.skin.show_scarf {
        let scarf_uvs = BoxSkinUvs::uniform(regions::SCARF_WEAVE);
        // Sculpted draped shoulder mantle + collar wrap
        push_skinned_box(
            &mut out,
            torso_xf,
            Vec3::new(-0.232, 0.486 + breathe_chest, -0.144),
            Vec3::new(0.232, 0.580 + breathe_chest, 0.150),
            scarf_uvs,
            TINT_MATTE,
            0.90,
            1.04,
        );
        // Layered chest mantle lapels drooping slightly over upper tunic chest (Hytale adventurer mantle!)
        push_skinned_box(
            &mut out,
            torso_xf,
            Vec3::new(-0.246, 0.432 + breathe_chest, -0.134),
            Vec3::new(-0.045, 0.512 + breathe_chest, 0.134),
            scarf_uvs,
            TINT_MATTE,
            0.88,
            1.02,
        );
        push_skinned_box(
            &mut out,
            torso_xf,
            Vec3::new(0.045, 0.448 + breathe_chest, -0.134),
            Vec3::new(0.246, 0.512 + breathe_chest, 0.134),
            scarf_uvs,
            TINT_MATTE,
            0.88,
            1.02,
        );
        // Burnished Bronce scarf clasp pin
        push_solid_box(
            &mut out,
            torso_xf,
            Vec3::new(0.095, 0.492 + breathe_chest, 0.144),
            Vec3::new(0.148, 0.545 + breathe_chest, 0.168),
            COL_BRONCE_SOLID,
        );

        let pack_back_z = if s.skin.show_backpack { -0.248 } else { -0.145 };
        if s.skin.show_backpack {
            push_skinned_box(
                &mut out,
                torso_xf,
                Vec3::new(0.068, 0.512 + breathe_chest, pack_back_z),
                Vec3::new(0.188, 0.572 + breathe_chest, -0.125),
                scarf_uvs,
                TINT_MATTE,
                0.92,
                1.04,
            );
        }

        let fall_lift = if air > 0.05 && s.vel_y < 0.0 && !s.flying && !swim_active {
            (-s.vel_y * 0.055).clamp(0.0, 0.55) * air
        } else {
            0.0
        };
        let jump_tug = if air > 0.05 && s.vel_y > 0.0 && !s.flying && !swim_active {
            -(s.vel_y * 0.025).clamp(0.0, 0.14) * air
        } else {
            0.0
        };
        let scarf_base_billow = if s.flying {
            0.72 + gait_unit * (0.48 + if s.sprinting { 0.16 } else { 0.0 })
        } else if swim_active {
            0.52 + gait_unit * 0.46
        } else {
            0.22 + gait_unit * (0.44 + 0.34 * sprint_w) + fall_lift + jump_tug
        };
        let scarf_freq = if s.flying {
            7.5 + gait_unit * 5.0
        } else if swim_active {
            3.2 + gait_unit * 2.4
        } else {
            2.8 + gait_unit * (4.2 + 3.2 * sprint_w)
        };
        let scarf_wave_amp = if s.flying {
            0.16 + 0.12 * gait_unit
        } else if swim_active {
            0.18 + 0.10 * gait_unit
        } else {
            0.065 + gait_unit * (0.11 + 0.09 * sprint_w) + fall_lift * 0.18
        };

        let mut scarf_seg_xf = torso_xf
            * Mat4::from_translation(Vec3::new(0.126, 0.535 + breathe_chest, pack_back_z))
            * Mat4::from_rotation_x(scarf_base_billow.clamp(0.14, 1.48))
            * Mat4::from_rotation_z((t * (scarf_freq * 0.55)).sin() * (0.06 + 0.08 * gait_unit));

        for seg in 0..4usize {
            let seg_len = 0.112f32;
            let half_w = 0.062 - (seg as f32) * 0.004;
            let half_d = 0.018 - (seg as f32) * 0.002;
            if seg > 0 {
                let phase = t * scarf_freq - (seg as f32) * 1.12;
                let pitch_wave = phase.sin() * scarf_wave_amp * (0.75 + 0.18 * seg as f32);
                let yaw_wave = (phase * 0.72 + 0.6).cos() * (0.04 + 0.06 * gait_unit);
                scarf_seg_xf = scarf_seg_xf
                    * Mat4::from_translation(Vec3::new(0.0, -seg_len, 0.0))
                    * Mat4::from_rotation_x(pitch_wave)
                    * Mat4::from_rotation_z(yaw_wave);
            }
            let seg_reg = if seg == 3 {
                regions::SCARF_WEAVE.sub_y(4, 4)
            } else {
                regions::SCARF_WEAVE.sub_y(0, 6)
            };
            push_skinned_box(
                &mut out,
                scarf_seg_xf,
                Vec3::new(-half_w, -seg_len - 0.008, -half_d),
                Vec3::new(half_w, 0.008, half_d),
                BoxSkinUvs::uniform(seg_reg),
                TINT_MATTE,
                0.94,
                1.02,
            );
        }
    }

    // -------------------------------------------------------------------------
    // 3. EXPRESSIVE PIXEL-ART HEAD + BLINKING + 3D EARS/EYEBROWS/GLASSES + 7 3D HAIRSTYLES
    // -------------------------------------------------------------------------
    let rel_head_yaw = wrap_angle(s.head_yaw - s.body_yaw).clamp(-1.15, 1.15);
    let head_lean_comp = if swim_active || s.flying { 0.84 } else { 0.76 };
    let head_xf = torso_xf
        * Mat4::from_translation(Vec3::new(0.0, 0.562 + breathe_chest, 0.0))
        * Mat4::from_rotation_z(-torso_roll * 0.90)
        * Mat4::from_rotation_y(-torso_twist * 0.75)
        * Mat4::from_rotation_x(-torso_lean * head_lean_comp)
        * Mat4::from_rotation_y(-rel_head_yaw)
        * Mat4::from_rotation_x(-s.head_pitch * 0.85);

    // Subtle shaded neck plug so extreme pitches never show a gap
    push_skinned_box(
        &mut out,
        head_xf,
        Vec3::new(-0.072, -0.055, -0.070),
        Vec3::new(0.072, 0.042, 0.070),
        BoxSkinUvs::uniform(regions::HEAD_BOTTOM),
        TINT_MATTE,
        0.86,
        0.96,
    );

    // Periodic natural blinking (~0.13s every 3.85s, strictly driven by `elapsed_secs`!)
    let blink_phase = t.rem_euclid(3.85);
    let is_blinking = blink_phase < 0.13 && ((blink_phase / 0.13) * std::f32::consts::PI).sin() > 0.45;

    // Stylized charming *Hytale / Vintage Story* head (`0.432m` cube) mapped 1:1 onto 64×64 skin!
    let head_uvs = BoxSkinUvs {
        back: regions::HEAD_BACK,
        front: if is_blinking {
            regions::HEAD_BLINK_FACE
        } else {
            regions::HEAD_FRONT
        },
        bottom: regions::HEAD_BOTTOM,
        top: regions::HEAD_TOP,
        right: regions::HEAD_RIGHT,
        left: regions::HEAD_LEFT,
    };
    push_skinned_box(
        &mut out,
        head_xf,
        Vec3::new(-0.216, 0.005, -0.216),
        Vec3::new(0.216, 0.437, 0.216),
        head_uvs,
        TINT_MATTE,
        0.94,
        1.02,
    );

    let has_custom_png = !s.skin.custom_skin_path.trim().is_empty();

    // Sculpted 3D Nose Bridge + Rounded Tip (warm skin tone, subtle depth without Z-fighting)
    if !has_custom_png {
        let nose_uvs = BoxSkinUvs::uniform(regions::HEAD_BOTTOM.sub_y(1, 3));
        push_skinned_box(
            &mut out,
            head_xf,
            Vec3::new(-0.024, 0.146, 0.214),
            Vec3::new(0.024, 0.194, 0.236),
            nose_uvs,
            TINT_MATTE,
            0.94,
            1.04,
        );
    }

    // Sculpted 3D Skin-Tone Ears + Inner Concha Step (`±0.214..±0.238`, omitted cleanly on `Hooded`!)
    if s.skin.hair_style != HairStyle::Hooded {
        let ear_uvs = BoxSkinUvs::uniform(regions::HEAD_BOTTOM.sub_y(1, 4));
        for &sx in &[-1.0f32, 1.0f32] {
            let (ex0, ex1) = if sx > 0.0 { (0.214, 0.238) } else { (-0.238, -0.214) };
            push_skinned_box(
                &mut out,
                head_xf,
                Vec3::new(ex0, 0.144, -0.044),
                Vec3::new(ex1, 0.252, 0.040),
                ear_uvs,
                TINT_MATTE,
                0.90,
                1.04,
            );
            // Subtle shaded inner ear concha inset
            let (cx0, cx1) = if sx > 0.0 { (0.232, 0.241) } else { (-0.241, -0.232) };
            push_skinned_box(
                &mut out,
                head_xf,
                Vec3::new(cx0, 0.168, -0.020),
                Vec3::new(cx1, 0.228, 0.018),
                ear_uvs,
                TINT_MATTE,
                0.78,
                0.90,
            );
        }
    }

    // Layered 3D Hypixel / Hytale Eyes (Sclera, Vivid Iris, Deep Pupil & Glossy Catchlight;
    // hidden when blinking or using `EyeStyle::Visor`, and strictly non-emissive `a <= 0.0`!)
    if !has_custom_png && !is_blinking && s.skin.eye_style != EyeStyle::Visor {
        let iris_r = srgb_to_linear_u8(s.skin.eye_rgb[0]);
        let iris_g = srgb_to_linear_u8(s.skin.eye_rgb[1]);
        let iris_b = srgb_to_linear_u8(s.skin.eye_rgb[2]);
        let iris_col = [iris_r, iris_g, iris_b, -0.40];
        let sclera_col = [0.92, 0.94, 0.96, -0.32];
        let pupil_col = [0.014, 0.018, 0.026, -0.44];
        let catchlight_col = [1.0, 1.0, 1.0, -0.46];

        let (eye_y0, eye_y1) = match s.skin.eye_style {
            EyeStyle::Wide => (0.176, 0.258),
            EyeStyle::Determined => (0.184, 0.244),
            EyeStyle::Classic | EyeStyle::Visor => (0.180, 0.252),
        };

        for &sx in &[-1.0f32, 1.0f32] {
            let s_min = (sx * 0.052).min(sx * 0.162);
            let s_max = (sx * 0.052).max(sx * 0.162);
            push_solid_box(
                &mut out,
                head_xf,
                Vec3::new(s_min, eye_y0, 0.2165),
                Vec3::new(s_max, eye_y1, 0.2195),
                sclera_col,
            );

            // Vivid Iris centered slightly toward nose
            let i_min = (sx * 0.066).min(sx * 0.144);
            let i_max = (sx * 0.066).max(sx * 0.144);
            push_solid_box(
                &mut out,
                head_xf,
                Vec3::new(i_min, eye_y0 + 0.004, 0.2175),
                Vec3::new(i_max, eye_y1 - 0.004, 0.2210),
                iris_col,
            );

            // Deep Dark Pupil core
            let p_min = (sx * 0.084).min(sx * 0.126);
            let p_max = (sx * 0.084).max(sx * 0.126);
            push_solid_box(
                &mut out,
                head_xf,
                Vec3::new(p_min, eye_y0 + 0.014, 0.2185),
                Vec3::new(p_max, eye_y1 - 0.014, 0.2225),
                pupil_col,
            );

            // Glossy Specular Catchlight dot (upper-right corner of each eye)
            let c_center = sx * 0.118;
            push_solid_box(
                &mut out,
                head_xf,
                Vec3::new(c_center - 0.010, eye_y1 - 0.022, 0.2195),
                Vec3::new(c_center + 0.010, eye_y1 - 0.006, 0.2236),
                catchlight_col,
            );
        }
    }

    // Chunky Hytale-Style 3D Eyebrows (omitted on `HairStyle::None` & `EyeStyle::Visor`)
    if s.skin.hair_style != HairStyle::None && s.skin.eye_style != EyeStyle::Visor {
        let brow_uvs = BoxSkinUvs::uniform(regions::HAIR_SOLID);
        let brow_tilt = match s.skin.eye_style {
            EyeStyle::Determined => 0.12,
            EyeStyle::Wide => -0.05,
            EyeStyle::Classic | EyeStyle::Visor => 0.03,
        };
        let brow_y = match s.skin.eye_style {
            EyeStyle::Wide => 0.302,
            _ => 0.292,
        };
        for &sx in &[-1.0f32, 1.0f32] {
            let brow_xf = head_xf
                * Mat4::from_translation(Vec3::new(sx * 0.108, brow_y, 0.220))
                * Mat4::from_rotation_z(sx * brow_tilt);
            push_skinned_box(
                &mut out,
                brow_xf,
                Vec3::new(-0.056, -0.013, -0.005),
                Vec3::new(0.056, 0.013, 0.005),
                brow_uvs,
                TINT_MATTE,
                0.96,
                1.04,
            );
        }
    }

    // Sculpted 3D Facial Hair (`Stubble`, `Mustache`, `Handlebar`, `AdventurerBeard`)
    push_facial_hair_3d(&mut out, head_xf, s.skin.facial_hair);

    // Alpha-cutout 3D Hair / Hat Overlay shell (kept for hairstyles AND custom PNG hats;
    // omitted on pure procedural `HairStyle::None` for a razor-clean bare head!)
    if s.skin.hair_style != HairStyle::None || has_custom_png {
        let hair_ov_uvs = BoxSkinUvs {
            back: regions::HAIR_BACK,
            front: regions::HAIR_FRONT,
            bottom: regions::HAIR_BOTTOM,
            top: regions::HAIR_TOP,
            right: regions::HAIR_RIGHT,
            left: regions::HAIR_LEFT,
        };
        push_skinned_box(
            &mut out,
            head_xf,
            Vec3::new(-0.232, -0.006, -0.232),
            Vec3::new(0.232, 0.454, 0.232),
            hair_ov_uvs,
            TINT_MATTE,
            0.95,
            1.03,
        );
    }

    // 3D Headgear (`ForeheadGoggles`, `BrassMonocle`, `GogglesAndMonocle`, `Eyeglasses`, `ExplorerBandana`)
    // Plus backward-compatible `show_glasses` toggle!
    match s.skin.headgear {
        HeadgearStyle::None => {
            if s.skin.show_glasses {
                push_eyeglasses_3d(&mut out, head_xf);
            }
        }
        HeadgearStyle::Eyeglasses => push_eyeglasses_3d(&mut out, head_xf),
        HeadgearStyle::ForeheadGoggles => {
            push_forehead_goggles_3d(&mut out, head_xf);
            if s.skin.show_glasses {
                push_eyeglasses_3d(&mut out, head_xf);
            }
        }
        HeadgearStyle::BrassMonocle => {
            push_brass_monocle_3d(&mut out, head_xf);
            if s.skin.show_glasses {
                // Delicate left bronze temple lug
                push_solid_box(
                    &mut out,
                    head_xf,
                    Vec3::new(-0.227, 0.228, 0.12),
                    Vec3::new(-0.216, 0.240, 0.228),
                    COL_BRONCE_SOLID,
                );
            }
        }
        HeadgearStyle::GogglesAndMonocle => {
            push_forehead_goggles_3d(&mut out, head_xf);
            push_brass_monocle_3d(&mut out, head_xf);
        }
        HeadgearStyle::ExplorerBandana => {
            push_explorer_bandana_3d(&mut out, head_xf);
            if s.skin.show_glasses {
                push_eyeglasses_3d(&mut out, head_xf);
            }
        }
    }

    // 7 Distinct 3D Sculpted Hairstyles driven by `s.skin.hair_style`!
    let hair_solid_uvs = BoxSkinUvs::uniform(regions::HAIR_SOLID);
    match s.skin.hair_style {
        HairStyle::None => {}
        HairStyle::Spiky => {
            // 7 Layered Beveled / Tapered Hair Locks (crown, temples, downward forehead fringe & nape!)
            // Forehead & nape locks angle DOWNWARD flush along the skull (`PI - 0.15`), never poking out horizontally!
            let crown_locks: [(Vec3, f32, f32, f32, [f32; 2], [f32; 2], f32); 7] = [
                // 1. Primary left-crown crest sweeping up-back
                (Vec3::new(-0.075, 0.436, 0.045), -0.30, 0.20, 0.12, [0.068, 0.066], [0.018, 0.020], 0.125),
                // 2. Secondary right-crown spike fanning up-right
                (Vec3::new(0.082, 0.434, 0.025), -0.24, -0.26, -0.10, [0.064, 0.062], [0.016, 0.018], 0.118),
                // 3. Central-rear crest plume sweeping cleanly back
                (Vec3::new(0.004, 0.438, -0.082), -0.58, 0.04, 0.0, [0.082, 0.072], [0.022, 0.022], 0.132),
                // 4. Left temple layered sweep framing ear
                (Vec3::new(0.216, 0.345, 0.060), -0.18, -0.92, 0.16, [0.042, 0.056], [0.012, 0.018], 0.105),
                // 5. Right temple layered sweep framing ear
                (Vec3::new(-0.216, 0.345, 0.055), -0.18, 0.92, -0.16, [0.042, 0.056], [0.012, 0.018], 0.105),
                // 6. Asymmetric downward-swept forehead fringe flush against brow (`z: 0.216..0.242`)
                (Vec3::new(-0.032, 0.434, 0.224), std::f32::consts::PI - 0.14, 0.26, 0.0, [0.064, 0.016], [0.018, 0.008], 0.082),
                // 7. Layered nape flick sweeping cleanly downward-back at rear base of skull
                (Vec3::new(0.000, 0.210, -0.222), -(std::f32::consts::PI - 0.42), 0.0, 0.0, [0.092, 0.024], [0.028, 0.010], 0.088),
            ];
            for (pos, rx, rz, ry, base_h, tip_h, len) in crown_locks {
                let lxf = head_xf
                    * Mat4::from_translation(pos)
                    * Mat4::from_rotation_y(ry)
                    * Mat4::from_rotation_x(rx)
                    * Mat4::from_rotation_z(rz);
                push_tapered_skinned_lock(
                    &mut out,
                    lxf,
                    base_h,
                    tip_h,
                    len,
                    hair_solid_uvs,
                    TINT_MATTE,
                );
            }
        }
        HairStyle::Windswept => {
            // Tousled sunlit crown crest + flush stepped voxel bangs (`z: 0.214..0.240`, zero tilted wedges!)
            let crest_xf = head_xf
                * Mat4::from_translation(Vec3::new(0.018, 0.448, -0.008))
                * Mat4::from_rotation_z(-0.08)
                * Mat4::from_rotation_x(-0.07);
            push_skinned_box(
                &mut out,
                crest_xf,
                Vec3::new(-0.188, -0.018, -0.182),
                Vec3::new(0.188, 0.046, 0.186),
                hair_solid_uvs,
                TINT_MATTE,
                0.94,
                1.05,
            );
            // Flush stepped rectangular voxel bangs framing the parted hairline cleanly above the brows!
            push_skinned_box(
                &mut out,
                head_xf,
                Vec3::new(-0.222, 0.352, 0.214),
                Vec3::new(-0.025, 0.442, 0.240),
                hair_solid_uvs,
                TINT_MATTE,
                0.94,
                1.04,
            );
            push_skinned_box(
                &mut out,
                head_xf,
                Vec3::new(-0.032, 0.384, 0.214),
                Vec3::new(0.088, 0.444, 0.238),
                hair_solid_uvs,
                TINT_MATTE,
                0.95,
                1.04,
            );
            push_skinned_box(
                &mut out,
                head_xf,
                Vec3::new(0.082, 0.348, 0.214),
                Vec3::new(0.222, 0.442, 0.240),
                hair_solid_uvs,
                TINT_MATTE,
                0.94,
                1.04,
            );
            // Swept rear nape locks
            push_skinned_box(
                &mut out,
                head_xf,
                Vec3::new(-0.168, 0.178, -0.252),
                Vec3::new(0.095, 0.388, -0.212),
                hair_solid_uvs,
                TINT_MATTE,
                0.92,
                1.04,
            );
        }
        HairStyle::ShortCrop => {
            // Crisp sculpted cropped top crown + flush stepped frontal hairline band (`z: 0.214..0.236`)!
            push_skinned_box(
                &mut out,
                head_xf,
                Vec3::new(-0.208, 0.432, -0.205),
                Vec3::new(0.208, 0.468, 0.216),
                hair_solid_uvs,
                TINT_MATTE,
                0.96,
                1.04,
            );
            push_skinned_box(
                &mut out,
                head_xf,
                Vec3::new(-0.198, 0.386, 0.214),
                Vec3::new(0.198, 0.444, 0.236),
                hair_solid_uvs,
                TINT_MATTE,
                0.95,
                1.04,
            );
        }
        HairStyle::LongCloak => {
            // Flowing shoulder-length side locks + lush swaying back hair drape
            let hair_sway = 0.08 + gait_unit * 0.26 + (t * 3.0).sin() * 0.04;
            let back_xf = head_xf
                * Mat4::from_translation(Vec3::new(0.0, 0.22, -0.222))
                * Mat4::from_rotation_x(hair_sway);
            push_skinned_box(
                &mut out,
                back_xf,
                Vec3::new(-0.218, -0.34, -0.042),
                Vec3::new(0.218, 0.16, 0.025),
                hair_solid_uvs,
                TINT_MATTE,
                0.92,
                1.04,
            );
            for &sx in &[-1.0f32, 1.0f32] {
                push_skinned_box(
                    &mut out,
                    head_xf,
                    Vec3::new(sx * 0.212 - 0.030, -0.095, 0.035),
                    Vec3::new(sx * 0.212 + 0.030, 0.340, 0.165),
                    hair_solid_uvs,
                    TINT_MATTE,
                    0.92,
                    1.04,
                );
            }
        }
        HairStyle::Braided => {
            // Parted crown + sculpted 2-segment articulated back braid swaying cleanly!
            push_skinned_box(
                &mut out,
                head_xf,
                Vec3::new(-0.205, 0.432, -0.202),
                Vec3::new(0.205, 0.468, 0.195),
                hair_solid_uvs,
                TINT_MATTE,
                0.95,
                1.04,
            );
            let braid_sway = 0.14 + gait_unit * 0.35 + if s.flying { 0.45 } else { 0.0 };
            let braid_uvs = BoxSkinUvs::uniform(regions::BRAID_WEAVE);
            let b1_xf = head_xf
                * Mat4::from_translation(Vec3::new(0.0, 0.145, -0.228))
                * Mat4::from_rotation_x(braid_sway)
                * Mat4::from_rotation_z((t * 3.4).sin() * (0.05 + 0.08 * gait_unit));
            push_skinned_box(
                &mut out,
                b1_xf,
                Vec3::new(-0.058, -0.205, -0.042),
                Vec3::new(0.058, 0.045, 0.042),
                braid_uvs,
                TINT_MATTE,
                0.92,
                1.04,
            );
            let b2_xf = b1_xf
                * Mat4::from_translation(Vec3::new(0.0, -0.195, 0.0))
                * Mat4::from_rotation_x((t * 4.2 - 0.9).sin() * (0.08 + 0.10 * gait_unit));
            push_skinned_box(
                &mut out,
                b2_xf,
                Vec3::new(-0.044, -0.185, -0.032),
                Vec3::new(0.044, 0.015, 0.032),
                braid_uvs,
                TINT_MATTE,
                0.94,
                1.02,
            );
        }
        HairStyle::Hooded => {
            // Sculpted Explorer Adventure Hood with brow overhang, side cowl flaps & tapered rear point!
            let hood_uvs = BoxSkinUvs::uniform(regions::HOOD_CLOTH);
            push_skinned_box(
                &mut out,
                head_xf,
                Vec3::new(-0.246, 0.388, -0.252),
                Vec3::new(0.246, 0.478, 0.268),
                hood_uvs,
                TINT_MATTE,
                0.92,
                1.04,
            );
            push_skinned_box(
                &mut out,
                head_xf,
                Vec3::new(-0.246, 0.015, -0.262),
                Vec3::new(0.246, 0.415, -0.208),
                hood_uvs,
                TINT_MATTE,
                0.90,
                1.02,
            );
            for &sx in &[-1.0f32, 1.0f32] {
                push_skinned_box(
                    &mut out,
                    head_xf,
                    Vec3::new(sx * 0.228 - 0.024, 0.015, -0.248),
                    Vec3::new(sx * 0.228 + 0.024, 0.405, 0.242),
                    hood_uvs,
                    TINT_MATTE,
                    0.92,
                    1.02,
                );
            }
            // Tapered hood tail point behind crown
            let tip_xf = head_xf
                * Mat4::from_translation(Vec3::new(0.0, 0.34, -0.262))
                * Mat4::from_rotation_x(0.42);
            push_skinned_box(
                &mut out,
                tip_xf,
                Vec3::new(-0.145, -0.135, -0.115),
                Vec3::new(0.145, 0.085, 0.025),
                hood_uvs,
                TINT_MATTE,
                0.90,
                1.02,
            );
        }
    }

    // -------------------------------------------------------------------------
    // 4. TRUE 2-SEGMENT SKINNED ARMS (Real Elbows, Rolled Cuffs & Gloved Hands)
    // -------------------------------------------------------------------------
    let idle_sway = breathe * 0.042;
    let arm_walk = stride_sin * (0.56 + 0.40 * sprint_w) * gait.min(1.25) * ground_weight;

    let (l_sh_pitch, l_sh_roll, l_elbow) = if s.flying {
        let sweep = 0.28 + gait_unit * (0.42 + if s.sprinting { 0.18 } else { 0.0 });
        (sweep, 0.22 + 0.14 * gait_unit, -0.28 - 0.10 * (1.0 - gait_unit))
    } else if swim_active {
        let pull = s.swim_phase.sin();
        let sweep_out = 0.36 + (s.swim_phase.cos() * 0.5 + 0.5) * 0.52;
        (-1.15 * gait_unit - 0.35 + pull * (0.65 + 0.35 * gait_unit), sweep_out, -0.45 - pull.max(0.0) * 0.55)
    } else {
        let forward_factor = (-arm_walk).max(0.0);
        let sh_p = arm_walk - air * (if s.vel_y > 0.0 { 0.48 } else { 0.24 })
            - if sneak_active { 0.24 } else { 0.0 }
            + 0.045 * contra_w;
        let sh_r = 0.068 + 0.018 * contra_w + idle_sway.abs() + air * 0.24 + squash_ease * 0.16;
        let elb = -(0.18
            + 0.10 * contra_w
            + forward_factor * (0.68 + 0.36 * sprint_w)
            + if sneak_active { 0.36 } else { 0.0 }
            + air * 0.32
            + squash_ease * 0.28);
        (sh_p, sh_r, elb.clamp(-1.65, -0.10))
    };

    let hold_bias = if s.held_block.is_air() {
        0.0
    } else if s.held_block == BlockId::AMBER_LANTERN {
        0.48 // held higher so hanging lantern clears hip cleanly!
    } else {
        0.28
    };
    let (r_sh_pitch, r_sh_roll, r_elbow) = if s.flying {
        let sweep = 0.24 + gait_unit * (0.38 + if s.sprinting { 0.18 } else { 0.0 }) - hold_bias - swing_smooth * 1.15;
        (sweep, -(0.22 + 0.14 * gait_unit), -0.32 - hold_bias * 0.5 - swing_smooth * 0.45)
    } else if swim_active {
        let pull = (s.swim_phase + 0.35).sin();
        let sweep_out = -(0.36 + ((s.swim_phase + 0.35).cos() * 0.5 + 0.5) * 0.52);
        (
            -1.10 * gait_unit - 0.35 + pull * (0.62 + 0.34 * gait_unit) - swing_smooth * 0.85,
            sweep_out,
            -0.45 - pull.max(0.0) * 0.52 - swing_smooth * 0.35,
        )
    } else {
        let forward_factor = arm_walk.max(0.0);
        let sh_p = -arm_walk
            - air * (if s.vel_y > 0.0 { 0.42 } else { 0.20 })
            - if sneak_active { 0.24 } else { 0.0 }
            - hold_bias
            - 0.035 * contra_w
            - swing_smooth * 1.25;
        let sh_r = -(0.068 + 0.018 * contra_w + idle_sway.abs() + air * 0.22 + squash_ease * 0.16 - swing_smooth * 0.14);
        let elb = -(0.20
            + 0.09 * contra_w
            + hold_bias * 0.68
            + forward_factor * (0.62 + 0.34 * sprint_w)
            + if sneak_active { 0.36 } else { 0.0 }
            + air * 0.30
            + squash_ease * 0.28
            + swing_smooth * 0.42);
        (sh_p, sh_r, elb.clamp(-1.75, -0.10))
    };

    // Slim-arm scale (`~0.80×` Alex silhouette when `s.skin.slim_arms == true`!)
    let arm_w_scale = if s.skin.slim_arms { 0.80 } else { 1.00 };
    let sh_x = if s.skin.slim_arms { 0.264 } else { 0.278 };

    let build_arm = |out: &mut Vec<AvatarVertex>,
                     x_sh: f32,
                     sh_pitch: f32,
                     sh_roll: f32,
                     elbow_flex: f32,
                     is_left: bool|
     -> Mat4 {
        let upper_xf = torso_xf
            * Mat4::from_translation(Vec3::new(x_sh, 0.495 + breathe_chest, 0.0))
            * Mat4::from_rotation_z(sh_roll)
            * Mat4::from_rotation_x(sh_pitch);

        let (arm_top, arm_bot, arm_r, arm_f, arm_l, arm_b) = if is_left {
            (
                regions::L_ARM_TOP,
                regions::L_ARM_BOTTOM,
                regions::L_ARM_RIGHT,
                regions::L_ARM_FRONT,
                regions::L_ARM_LEFT,
                regions::L_ARM_BACK,
            )
        } else {
            (
                regions::R_ARM_TOP,
                regions::R_ARM_BOTTOM,
                regions::R_ARM_RIGHT,
                regions::R_ARM_FRONT,
                regions::R_ARM_LEFT,
                regions::R_ARM_BACK,
            )
        };

        let hw_up = 0.075 * arm_w_scale;
        let hw_lo = 0.070 * arm_w_scale;

        // Upper arm sleeve + rolled cuff (rows 0..6 of the 12px arm texture!)
        let upper_uvs = BoxSkinUvs {
            back: arm_b.sub_y(0, 6),
            front: arm_f.sub_y(0, 6),
            bottom: arm_top,
            top: arm_top,
            right: arm_r.sub_y(0, 6),
            left: arm_l.sub_y(0, 6),
        };
        push_skinned_box(
            out,
            upper_xf,
            Vec3::new(-hw_up, -0.265, -hw_up),
            Vec3::new(hw_up, 0.048, hw_up),
            upper_uvs,
            TINT_MATTE,
            0.90,
            1.02,
        );

        // Real Articulated Elbow -> Lower Sleeve + 3D Leather Wrist Bracer + Expressive Skin Hand!
        let forearm_xf = upper_xf
            * Mat4::from_translation(Vec3::new(0.0, -0.265, 0.0))
            * Mat4::from_rotation_x(elbow_flex);

        // Upper forearm segment (rows 5..7)
        let lo_sleeve_uvs = BoxSkinUvs {
            back: arm_b.sub_y(5, 2),
            front: arm_f.sub_y(5, 2),
            bottom: arm_bot,
            top: arm_top,
            right: arm_r.sub_y(5, 2),
            left: arm_l.sub_y(5, 2),
        };
        push_skinned_box(
            out,
            forearm_xf,
            Vec3::new(-hw_lo, -0.105, -hw_lo),
            Vec3::new(hw_lo, 0.025, hw_lo),
            lo_sleeve_uvs,
            TINT_MATTE,
            0.92,
            0.98,
        );

        // Sculpted 3D Leather Wrist Bracer Collar (rows 6..8, TINT_LEATHER!) + outer bronze rivet
        let bracer_hw = hw_lo + 0.007 * arm_w_scale;
        let bracer_uvs = BoxSkinUvs {
            back: arm_b.sub_y(6, 2),
            front: arm_f.sub_y(6, 2),
            bottom: arm_f.sub_y(6, 2),
            top: arm_f.sub_y(6, 2),
            right: arm_r.sub_y(6, 2),
            left: arm_l.sub_y(6, 2),
        };
        push_skinned_box(
            out,
            forearm_xf,
            Vec3::new(-bracer_hw, -0.178, -bracer_hw),
            Vec3::new(bracer_hw, -0.098, bracer_hw),
            bracer_uvs,
            TINT_LEATHER,
            0.94,
            1.02,
        );
        let (stud_x0, stud_x1) = if is_left {
            (bracer_hw - 0.004, bracer_hw + 0.009)
        } else {
            (-bracer_hw - 0.009, -bracer_hw + 0.004)
        };
        push_solid_box(
            out,
            forearm_xf,
            Vec3::new(stud_x0, -0.148, -0.012),
            Vec3::new(stud_x1, -0.126, 0.012),
            COL_BRONCE_SOLID,
        );

        // Expressive Warm-Skin 3rd-Person Hand: Sculpted Palm + Curled Fingers + Opposable Thumb (`TINT_MATTE`!)
        let palm_hw = hw_lo * 0.86;
        let palm_hd = hw_lo * 0.78;
        let palm_uvs = BoxSkinUvs {
            back: arm_b.sub_y(8, 2),
            front: arm_f.sub_y(8, 2),
            bottom: arm_bot,
            top: arm_bot,
            right: if is_left { regions::GLOVE_PALM } else { arm_r.sub_y(8, 2) },
            left: if is_left { arm_l.sub_y(8, 2) } else { regions::GLOVE_PALM },
        };
        push_skinned_box(
            out,
            forearm_xf,
            Vec3::new(-palm_hw, -0.252, -palm_hd),
            Vec3::new(palm_hw, -0.172, palm_hd),
            palm_uvs,
            TINT_MATTE,
            0.94,
            1.02,
        );

        // 4 distinct articulated fingers + opposable thumb in warm skin tone (scaled cleanly with `arm_w_scale`!)
        let inward_sign = if is_left { -1.0f32 } else { 1.0f32 };
        let fingers_xf = forearm_xf
            * Mat4::from_translation(Vec3::new(0.0, -0.250, 0.0))
            * Mat4::from_rotation_z(inward_sign * 0.22);
        let fingers_uvs = BoxSkinUvs {
            back: arm_b.sub_y(9, 3),
            front: arm_f.sub_y(9, 3),
            bottom: arm_bot,
            top: arm_f.sub_y(9, 2),
            right: if is_left { regions::GLOVE_PALM } else { arm_r.sub_y(9, 3) },
            left: if is_left { arm_l.sub_y(9, 3) } else { regions::GLOVE_PALM },
        };
        let finger_spans: [(f32, f32, f32); 4] = [
            (0.036, 0.058, 0.015),  // Index
            (0.012, 0.064, 0.016),  // Middle
            (-0.012, 0.058, 0.015), // Ring
            (-0.034, 0.048, 0.014), // Pinky
        ];
        let f_hw = palm_hw * 0.86;
        for (idx, &(z_off, f_len, f_rad)) in finger_spans.iter().enumerate() {
            let curl_pitch = 0.04 * idx as f32;
            let f_xf = fingers_xf * Mat4::from_rotation_z(inward_sign * curl_pitch);
            push_skinned_box(
                out,
                f_xf,
                Vec3::new(-f_hw * 0.72, -f_len, z_off * arm_w_scale - f_rad * arm_w_scale),
                Vec3::new(f_hw * 0.72, 0.008, z_off * arm_w_scale + f_rad * arm_w_scale),
                fingers_uvs,
                TINT_MATTE,
                0.92 - (idx as f32) * 0.015,
                1.00,
            );
        }

        // Articulated opposable thumb tucked cleanly on inner-forward edge of warm-skin hand
        let thumb_in = 0.032 * arm_w_scale;
        let thumb_out = 0.072 * arm_w_scale;
        let thumb_x0 = if is_left { -thumb_out } else { thumb_in };
        let thumb_x1 = if is_left { -thumb_in } else { thumb_out };
        push_skinned_box(
            out,
            forearm_xf,
            Vec3::new(thumb_x0, -0.264, 0.024 * arm_w_scale),
            Vec3::new(thumb_x1, -0.204, 0.074 * arm_w_scale),
            BoxSkinUvs::uniform(regions::R_ARM_RIGHT.sub_y(8, 3)),
            TINT_MATTE,
            0.94,
            1.02,
        );

        forearm_xf
    };

    let _left_forearm_xf = build_arm(&mut out, sh_x, l_sh_pitch, l_sh_roll, l_elbow, true);
    let right_forearm_xf = build_arm(&mut out, -sh_x, r_sh_pitch, r_sh_roll, r_elbow, false);

    // -------------------------------------------------------------------------
    // 5. REAL 32×32 PBR TEXTURED HELD ITEM IN EXPLORER'S RIGHT HAND
    // -------------------------------------------------------------------------
    if !s.held_block.is_air() {
        let pendulum = (s.gait_phase.sin() * 0.16 * gait_unit) + (t * 2.0).sin() * 0.03;
        build_third_person_held_item(&mut out, right_forearm_xf, s.held_block, pendulum);
    }

    out
}

/// Emits the real `32×32` PBR textured held item tucked cleanly into the 3rd-person Explorer's right hand.
pub fn build_third_person_held_item(
    out: &mut Vec<AvatarVertex>,
    right_forearm_xf: Mat4,
    block: BlockId,
    pendulum: f32,
) {
    if block.is_air() {
        return;
    }
    if block == BlockId::AMBER_LANTERN {
        // Gripped cleanly by its top wrought-iron handle bail so the glowing lantern hangs naturally!
        let bail_xf = right_forearm_xf
            * Mat4::from_translation(Vec3::new(0.0, -0.285, 0.105))
            * Mat4::from_rotation_x(0.45 + pendulum * 0.7)
            * Mat4::from_rotation_z(pendulum * 0.45);
        push_textured_hanging_lantern(out, bail_xf, 0.34);
    } else if block == BlockId::STICK {
        // Handcrafted gnarled branch stick held diagonally forward like an adventurer stave
        let stick_xf = right_forearm_xf
            * Mat4::from_translation(Vec3::new(-0.015, -0.275, 0.165))
            * Mat4::from_rotation_x(1.08)
            * Mat4::from_rotation_z(0.18);
        push_sculpted_stick(out, stick_xf, 0.56);
    } else if block.is_flora() {
        // Delicate botanical sprite pinched cleanly by the lower stem
        let flora_xf = right_forearm_xf
            * Mat4::from_translation(Vec3::new(0.0, -0.265, 0.145))
            * Mat4::from_rotation_x(0.55)
            * Mat4::from_rotation_y(0.35);
        push_textured_flora_sprite(out, flora_xf, block, 0.38);
    } else {
        // Real 32×32 PBR textured cube, half-slab, or sculpted composite cradled squarely in hand!
        let item_xf = right_forearm_xf
            * Mat4::from_translation(Vec3::new(-0.01, -0.290, 0.165))
            * Mat4::from_rotation_x(0.38)
            * Mat4::from_rotation_y(0.45);
        push_textured_held_block(out, item_xf, block, 0.35);
    }
}

/// Alias matching the Wave 2 contract naming (`build_first_person_mesh`).
#[inline]
pub fn build_first_person_mesh(
    s: &FirstPersonItemState,
    cam_eye: Vec3,
    cam_view: Mat4,
) -> Vec<AvatarVertex> {
    build_first_person_held_item_locked(s, cam_eye, cam_view)
}

/// Builds the strictly camera-locked First-Person **Ergonomic Skinned Adventurer Hand + Real `32×32`
/// PBR Textured Held Item** anchored to `cam_view` so:
/// - Looking straight up/down (`±89°`) NEVER flips, clips, or snaps!
/// - Empty hand renders a relaxed breathing adventurer hand that swings crisply when punching/mining!
/// - Full blocks, slabs & architectural composites use **real `32×32` PBR `uAlbedoArray` textures**
///   cradled ergonomically from below/behind-right by an articulated gloved palm, curled fingers &
///   thumb wrapping cleanly over the front-right edge, with the customized sleeve sloping diagonally
///   into the bottom-right corner of the viewport!
/// - Lanterns hang naturally by their top wrought-iron bail gripped cleanly from above with pendulum sway!
/// - Botanical flora renders as crisp crossed double-sided `32×32` alpha-tested pixel-art quads pinched
///   by the lower stem!
pub fn build_first_person_held_item_locked(
    s: &FirstPersonItemState,
    cam_eye: Vec3,
    cam_view: Mat4,
) -> Vec<AvatarVertex> {
    let cam_right = cam_view.row(0).truncate().normalize_or_zero();
    let cam_up = cam_view.row(1).truncate().normalize_or_zero();
    let cam_forward = (-cam_view.row(2).truncate()).normalize_or_zero();
    build_first_person_item_in_basis(s, cam_eye, cam_right, cam_up, cam_forward)
}

/// Backwards-compatible wrapper using a stable fallback basis when `camera.view` is unavailable.
pub fn build_first_person_held_item(s: &FirstPersonItemState) -> Vec<AvatarVertex> {
    let fwd = s.forward.normalize_or_zero();
    let safe_fwd = if fwd.length_squared() < 1e-6 { Vec3::NEG_Z } else { fwd };
    let world_up = if safe_fwd.y.abs() > 0.995 { Vec3::Z } else { Vec3::Y };
    let right = safe_fwd.cross(world_up).normalize_or_zero();
    let up = right.cross(safe_fwd).normalize_or_zero();
    build_first_person_item_in_basis(s, s.eye_pos, right, up, safe_fwd)
}

fn build_first_person_item_in_basis(
    s: &FirstPersonItemState,
    eye_pos: Vec3,
    right: Vec3,
    up: Vec3,
    fwd: Vec3,
) -> Vec<AvatarVertex> {
    let mut out = Vec::with_capacity(900);

    // Strictly bounded walk bob (<= 0.016 m even at extreme sprint-flight!) and silky C1 swing arc
    let bob_blend = s.gait_blend.clamp(0.0, 1.0);
    let bob_x = (s.gait_phase.cos() * 0.011 * bob_blend).clamp(-0.016, 0.016);
    let bob_y = (((s.gait_phase * 2.0).sin().abs() * -0.009 * bob_blend)
        + (s.elapsed_secs * 2.1).sin() * 0.004)
        .clamp(-0.016, 0.016);

    let swing_t = s.swing_progress.clamp(0.0, 1.0);
    let swing = (swing_t * std::f32::consts::PI).sin().clamp(0.0, 1.0);
    let swing_curve = swing * swing * (3.0 - 2.0 * swing);

    let dip = s.equip_dip.clamp(0.0, 1.0);
    let dip_ease = dip * dip * (3.0 - 2.0 * dip);
    let dip_drop = dip_ease * 0.165;
    let dip_pitch = -dip_ease * 0.28;
    let breath_ripple = (s.elapsed_secs * 2.1).sin();

    // -------------------------------------------------------------------------
    // POSE A: EMPTY 5-FINGER ADVENTURER HAND (Natural 3/4 dorsal-radial ready stance!)
    // Forearm enters diagonally from lower-right; thumb sits in upper-left foreground while
    // 4 naturally semi-flexed fingers curl inward — alive and expressive, never a flat paddle!
    // -------------------------------------------------------------------------
    if s.held_block.is_air() {
        let hand_anchor = eye_pos
            + fwd * (0.58 - swing_curve * 0.12)
            + right * (0.28 + bob_x - swing_curve * 0.11)
            + up * (-0.27 + bob_y + swing_curve * 0.06 - dip_drop);

        let basis = Mat4::from_cols(
            right.extend(0.0),
            up.extend(0.0),
            (-fwd).extend(0.0),
            hand_anchor.extend(1.0),
        );
        // `arm_xf` local `+Y = palm`, `-Y = dorsum`, `+X = thumb`: `Rz(1.74)` turns the hand
        // to a natural 3/4 dorsal-radial side view with the thumb in upper-left foreground!
        let arm_xf = basis
            * Mat4::from_rotation_y(0.42 - swing_curve * 0.28)
            * Mat4::from_rotation_x(0.18 - swing_curve * 0.44 - dip_pitch * 0.65)
            * Mat4::from_rotation_z(1.74 - swing_curve * 0.22);
        push_ergonomic_fp_arm_and_hand(
            &mut out,
            arm_xf,
            FpGripStyle::RelaxedOpen,
            s.skin.slim_arms,
            breath_ripple,
        );
        return out;
    }

    // -------------------------------------------------------------------------
    // POSE C: HANGING AMBER LANTERN (Forearm enters upper-right BEHIND glass plane!)
    // 4 articulated fingers wrap around the top horizontal iron bail bar while thumb
    // closes neatly underneath — warm glowing amber glass stays 100% unobstructed!
    // -------------------------------------------------------------------------
    if s.held_block == BlockId::AMBER_LANTERN {
        let grip_pos = eye_pos
            + fwd * (0.68 - swing_curve * 0.07)
            + right * (0.34 + bob_x - swing_curve * 0.06)
            + up * (-0.05 + bob_y - swing_curve * 0.02 - dip_drop);

        let basis = Mat4::from_cols(
            right.extend(0.0),
            up.extend(0.0),
            (-fwd).extend(0.0),
            grip_pos.extend(1.0),
        );

        // Natural gentle lantern pendulum suspended cleanly from top wrought-iron handle bail!
        let pend_z = (s.gait_phase.sin() * 0.11 * bob_blend) + (s.elapsed_secs * 1.9).sin() * 0.025;
        let pend_x = swing_curve * 0.26 + (s.gait_phase * 2.0).cos() * 0.04 * bob_blend;
        let lantern_xf = basis
            * Mat4::from_rotation_y(-0.46 + swing_curve * 0.16)
            * Mat4::from_rotation_x(0.05 - pend_x + dip_pitch * 0.45)
            * Mat4::from_rotation_z(pend_z);
        push_textured_hanging_lantern(&mut out, lantern_xf, 0.26);

        // Forearm enters from upper-right BEHIND the lantern plane (y >= -0.08, z behind glass front!)
        // so the sleeve/bracer NEVER crosses in front of the warm glowing amber glass!
        let arm_xf = basis
            * Mat4::from_translation(Vec3::new(0.082, 0.016, -0.014))
            * Mat4::from_rotation_y(1.22 - swing_curve * 0.14)
            * Mat4::from_rotation_x(-0.14 - swing_curve * 0.22 - dip_pitch * 0.40)
            * Mat4::from_rotation_z(2.22);
        push_ergonomic_fp_arm_and_hand(
            &mut out,
            arm_xf,
            FpGripStyle::LanternBail,
            s.skin.slim_arms,
            breath_ripple,
        );
        return out;
    }

    // -------------------------------------------------------------------------
    // POSE C2: WOODEN BRANCH STICK (Pinch/Tool Grip — Natural Tapered 3D Branch Rod)
    // -------------------------------------------------------------------------
    if s.held_block == BlockId::STICK {
        let hand_pos = eye_pos
            + fwd * (0.60 - swing_curve * 0.08)
            + right * (0.31 + bob_x - swing_curve * 0.07)
            + up * (-0.23 + bob_y - swing_curve * 0.03 - dip_drop);

        let basis = Mat4::from_cols(
            right.extend(0.0),
            up.extend(0.0),
            (-fwd).extend(0.0),
            hand_pos.extend(1.0),
        );
        let arm_xf = basis
            * Mat4::from_rotation_y(0.46 - swing_curve * 0.18)
            * Mat4::from_rotation_x(0.24 - swing_curve * 0.36 - dip_pitch * 0.48)
            * Mat4::from_rotation_z(1.24 - swing_curve * 0.10);
        push_ergonomic_fp_arm_and_hand(
            &mut out,
            arm_xf,
            FpGripStyle::PinchStem,
            s.skin.slim_arms,
            breath_ripple,
        );

        let stick_scale = 0.50f32;
        let pinch_world = fp_pinch_contact_point(arm_xf, s.skin.slim_arms);
        let pinch_local = basis.inverse().transform_point3(pinch_world);
        let stick_rot = Mat4::from_rotation_y(-0.22 + swing_curve * 0.20)
            * Mat4::from_rotation_x(-0.34 - swing_curve * 0.46 + dip_pitch)
            * Mat4::from_rotation_z(0.26);
        let grip_offset = stick_rot.transform_vector3(Vec3::new(0.0, 0.24 * stick_scale, 0.0));
        let stick_xf = basis * Mat4::from_translation(pinch_local + grip_offset) * stick_rot;
        push_sculpted_stick(&mut out, stick_xf, stick_scale);
        return out;
    }

    // -------------------------------------------------------------------------
    // POSE D: BOTANICAL FLORA SPECIMEN (Exact Index-Tip + Thumb-Tip Lower-Stem Pinch!)
    // Middle/Ring/Pinky flex naturally into the warm palm while index & thumb pinch
    // the exact lower stem anchor with ZERO floating gap!
    // -------------------------------------------------------------------------
    if s.held_block.is_flora() {
        let hand_pos = eye_pos
            + fwd * (0.62 - swing_curve * 0.08)
            + right * (0.31 + bob_x - swing_curve * 0.07)
            + up * (-0.24 + bob_y - swing_curve * 0.025 - dip_drop);

        let basis = Mat4::from_cols(
            right.extend(0.0),
            up.extend(0.0),
            (-fwd).extend(0.0),
            hand_pos.extend(1.0),
        );
        let arm_xf = basis
            * Mat4::from_rotation_y(0.48 - swing_curve * 0.18)
            * Mat4::from_rotation_x(0.28 - swing_curve * 0.30 - dip_pitch * 0.48)
            * Mat4::from_rotation_z(1.26 - swing_curve * 0.10);
        push_ergonomic_fp_arm_and_hand(
            &mut out,
            arm_xf,
            FpGripStyle::PinchStem,
            s.skin.slim_arms,
            breath_ripple,
        );

        // Compute exact 3D pinch point directly between Index fingertip & Thumb tip!
        // Tilt blossoms gently forward & upward so foliage never overlaps the wrist/bracer!
        let flora_scale = 0.32f32;
        let pinch_world = fp_pinch_contact_point(arm_xf, s.skin.slim_arms);
        let pinch_local = basis.inverse().transform_point3(pinch_world);
        let flora_rot = Mat4::from_rotation_y(-0.24 + swing_curve * 0.24)
            * Mat4::from_rotation_x(-0.10 - swing_curve * 0.38 + dip_pitch)
            * Mat4::from_rotation_z(0.10);
        // Anchor lower stem (`y = -0.38 * flora_scale`) directly at the exact pinch contact point!
        let stem_offset = flora_rot.transform_vector3(Vec3::new(0.0, 0.38 * flora_scale, 0.0));
        let flora_xf = basis * Mat4::from_translation(pinch_local + stem_offset) * flora_rot;
        push_textured_flora_sprite(&mut out, flora_xf, s.held_block, flora_scale);
        return out;
    }

    // -------------------------------------------------------------------------
    // POSE B: FULL CUBE, HALF-HEIGHT STONE SLAB, WATER OR SCULPTED COMPOSITE
    // Elegant `0.255m` 3/4 hero block cradled tightly against the lower-right exterior:
    // warm palm supports the lower-right bevel, 4 flexed fingers cup underneath/along the
    // lower-right edge, and the 2-phalanx thumb braces the lower front-right corner with
    // ZERO interior penetration on full `1.0` cubes, `STONE_SLAB` (`y <= 0`), and composites!
    // -------------------------------------------------------------------------
    let item_pos = eye_pos
        + fwd * (0.68 - swing_curve * 0.08)
        + right * (0.29 + bob_x - swing_curve * 0.07)
        + up * (-0.18 + bob_y - swing_curve * 0.028 - dip_drop);

    let basis = Mat4::from_cols(
        right.extend(0.0),
        up.extend(0.0),
        (-fwd).extend(0.0),
        item_pos.extend(1.0),
    );
    let item_xf = basis
        * Mat4::from_rotation_y(-0.58 + swing_curve * 0.34)
        * Mat4::from_rotation_x(0.22 - swing_curve * 0.48 + dip_pitch)
        * Mat4::from_rotation_z(-0.06 + swing_curve * 0.12);

    let block_scale = 0.255f32;
    let half_b = 0.5 * block_scale; // 0.1275m
    push_textured_held_block(&mut out, item_xf, s.held_block, block_scale);

    // Attach hand tightly against the lower-right exterior corner so flexed palm, 4 fingers
    // and thumb visibly cradle the block/slab with strictly positive exterior clearance!
    let arm_xf = item_xf
        * Mat4::from_translation(Vec3::new(half_b + 0.056, -half_b - 0.064, 0.062))
        * Mat4::from_rotation_y(0.48)
        * Mat4::from_rotation_x(-0.14)
        * Mat4::from_rotation_z(0.62);
    push_ergonomic_fp_arm_and_hand(
        &mut out,
        arm_xf,
        FpGripStyle::CradleBlock,
        s.skin.slim_arms,
        breath_ripple,
    );

    out
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FpGripStyle {
    RelaxedOpen,
    CradleBlock,
    LanternBail,
    PinchStem,
}

/// Computes the exact 3D pinch point midway between the Index fingertip and Thumb tip
/// for `FpGripStyle::PinchStem`, anchoring held flora stems with zero floating gap.
fn fp_pinch_contact_point(arm_xf: Mat4, slim_arms: bool) -> Vec3 {
    let (idx_tip, th_tip) = fp_pinch_fingertips(arm_xf, slim_arms);
    (idx_tip + th_tip) * 0.5
}

fn fp_pinch_fingertips(arm_xf: Mat4, slim_arms: bool) -> (Vec3, Vec3) {
    let ws = if slim_arms { 0.82 } else { 1.00 };
    // Exact kinematics matching `FpGripStyle::PinchStem` index & thumb in `push_ergonomic_fp_arm_and_hand`
    let idx_xf = arm_xf
        * Mat4::from_translation(Vec3::new(0.039 * ws, 0.0, -0.080))
        * Mat4::from_rotation_y(0.06)
        * Mat4::from_rotation_x(0.62)
        * Mat4::from_translation(Vec3::new(0.0, 0.0, -0.044))
        * Mat4::from_rotation_x(0.84);
    let idx_tip = idx_xf.transform_point3(Vec3::new(0.0, 0.008 * ws, -0.030));

    let th_xf = arm_xf
        * Mat4::from_translation(Vec3::new(0.048 * ws, 0.008 * ws, -0.034))
        * Mat4::from_rotation_y(0.16)
        * Mat4::from_rotation_x(0.30)
        * Mat4::from_rotation_z(0.66)
        * Mat4::from_translation(Vec3::new(0.0, 0.0, -0.042))
        * Mat4::from_rotation_x(0.32);
    let th_tip = th_xf.transform_point3(Vec3::new(0.0, 0.008 * ws, -0.030));

    (idx_tip, th_tip)
}

/// Builds the anatomically sculpted **5-Finger First-Person Adventurer Hand & Forearm**:
/// - Solid sleeve (`±0.068*ws × ±0.062*ws`) + 3D rolled cuff (`±0.073*ws × ±0.067*ws`) (`TINT_MATTE`)
/// - Short 3D leather wrist bracer (`±0.061*ws × ±0.055*ws`, `TINT_LEATHER`) + 3D bronze rivet
/// - Wide sculpted warm-skin palm (`±0.054*ws × 0.082 × ±0.019*ws`, `GLOVE_PALM`, `TINT_MATTE`) + knuckles
/// - 4 individually articulated fingers (`Index`, `Middle`, `Ring`, `Pinky`), 2 phalanges each (`TINT_MATTE`)
/// - Articulated 2-phalanx opposable thumb on the radial edge (`TINT_MATTE`)
///
/// Local right-hand frame of `arm_xf`:
/// `-Z` = distal (toward fingertips), `+Z` = proximal (forearm toward elbow),
/// `+Y` = palmar face (warm palm), `-Y` = dorsum (knuckles/back of hand),
/// `+X` = radial (thumb/index side), `-X` = ulnar (pinky side).
fn push_ergonomic_fp_arm_and_hand(
    out: &mut Vec<AvatarVertex>,
    arm_xf: Mat4,
    grip: FpGripStyle,
    slim_arms: bool,
    breath_ripple: f32,
) {
    // Rotate `+Y` -> `+Z` (toward elbow) and `-Y` -> `-Z` (toward hand) so `R_ARM_*` vertical rows `0..12` align!
    let along_arm = arm_xf * Mat4::from_rotation_x(std::f32::consts::FRAC_PI_2);
    let ws = if slim_arms { 0.82 } else { 1.00 };

    // 1. Solid Forearm Sleeve (`±0.068*ws × ±0.062*ws`, `R_ARM_*` rows `0..5`, `TINT_MATTE`)
    let sleeve_len = match grip {
        FpGripStyle::LanternBail => 0.410,
        FpGripStyle::CradleBlock => 0.295,
        FpGripStyle::RelaxedOpen => 0.345,
        FpGripStyle::PinchStem => 0.345,
    };
    let sleeve_uvs = BoxSkinUvs {
        back: regions::R_ARM_BACK.sub_y(0, 5),
        front: regions::R_ARM_FRONT.sub_y(0, 5),
        bottom: regions::R_ARM_FRONT.sub_y(4, 1),
        top: regions::R_ARM_TOP,
        right: regions::R_ARM_RIGHT.sub_y(0, 5),
        left: regions::R_ARM_LEFT.sub_y(0, 5),
    };
    push_skinned_box(
        out,
        along_arm,
        Vec3::new(-0.068 * ws, 0.116, -0.062 * ws),
        Vec3::new(0.068 * ws, sleeve_len, 0.062 * ws),
        sleeve_uvs,
        TINT_MATTE,
        0.94,
        1.02,
    );

    // 2. Sculpted 3D Folded Cuff Rim (`±0.073*ws × ±0.067*ws`, row `5`, `TINT_MATTE`)
    let cuff_cap = regions::R_ARM_FRONT.sub_y(5, 1);
    let cuff_uvs = BoxSkinUvs {
        back: regions::R_ARM_BACK.sub_y(5, 1),
        front: regions::R_ARM_FRONT.sub_y(5, 1),
        bottom: cuff_cap,
        top: cuff_cap,
        right: regions::R_ARM_RIGHT.sub_y(5, 1),
        left: regions::R_ARM_LEFT.sub_y(5, 1),
    };
    push_skinned_box(
        out,
        along_arm,
        Vec3::new(-0.073 * ws, 0.084, -0.067 * ws),
        Vec3::new(0.073 * ws, 0.120, 0.067 * ws),
        cuff_uvs,
        TINT_MATTE,
        0.96,
        1.04,
    );

    // 3. Short 3D Leather Wrist Bracer (`±0.061*ws × ±0.055*ws`, rows `6..8`, `TINT_LEATHER`) + 3D Bronze Rivet
    let bracer_cap = regions::R_ARM_FRONT.sub_y(6, 2);
    let bracer_uvs = BoxSkinUvs {
        back: regions::R_ARM_BACK.sub_y(6, 2),
        front: regions::R_ARM_FRONT.sub_y(6, 2),
        bottom: bracer_cap,
        top: bracer_cap,
        right: regions::R_ARM_RIGHT.sub_y(6, 2),
        left: regions::R_ARM_LEFT.sub_y(6, 2),
    };
    push_skinned_box(
        out,
        along_arm,
        Vec3::new(-0.061 * ws, 0.010, -0.055 * ws),
        Vec3::new(0.061 * ws, 0.088, 0.055 * ws),
        bracer_uvs,
        TINT_LEATHER,
        0.96,
        1.02,
    );
    // Burnished 3D bronze rivet on radial-outer side of wrist bracer
    push_solid_box(
        out,
        along_arm,
        Vec3::new(0.056 * ws, 0.038, -0.011),
        Vec3::new(0.068 * ws, 0.058, 0.011),
        COL_BRONCE_SOLID,
    );
    // Subtle matching bronze clasp stud on dorsal wrist bracer
    push_solid_box(
        out,
        along_arm,
        Vec3::new(-0.011, 0.038, 0.050 * ws),
        Vec3::new(0.011, 0.058, 0.062 * ws),
        COL_BRONCE_SOLID,
    );

    // Smooth warm-skin wrist bridge connecting bracer cleanly into palm (zero seam gap!)
    push_skinned_box(
        out,
        along_arm,
        Vec3::new(-0.048 * ws, -0.006, -0.022 * ws),
        Vec3::new(0.048 * ws, 0.014, 0.022 * ws),
        BoxSkinUvs::uniform(regions::R_ARM_BOTTOM),
        TINT_MATTE,
        0.94,
        1.00,
    );

    // 4. Wide Sculpted Warm-Skin Palm (`±0.054*ws × 0.082 × ±0.019*ws`, `TINT_MATTE`!)
    // In `arm_xf` space: `+Y` (top) = warm palm (`GLOVE_PALM`), `-Y` (bottom) = dorsum (`R_ARM_FRONT.sub_y(8, 2)`).
    let palm_uvs = BoxSkinUvs {
        back: regions::R_ARM_FRONT.sub_y(8, 1),   // -Z distal knuckle rim
        front: regions::R_ARM_BOTTOM,             // +Z wrist base
        bottom: regions::R_ARM_FRONT.sub_y(8, 2), // -Y dorsal back of hand
        top: regions::GLOVE_PALM,                 // +Y warm human palm!
        right: regions::R_ARM_LEFT.sub_y(8, 2),   // -X ulnar (pinky edge)
        left: regions::R_ARM_RIGHT.sub_y(8, 2),   // +X radial (thumb edge)
    };
    push_skinned_box(
        out,
        arm_xf,
        Vec3::new(-0.054 * ws, -0.019 * ws, -0.082),
        Vec3::new(0.054 * ws, 0.019 * ws, 0.002),
        palm_uvs,
        TINT_MATTE,
        0.94,
        1.03,
    );

    // Soft sculpted thenar eminence (anatomical thumb-base muscle pad on palmar `+X, +Y` face)
    push_skinned_box(
        out,
        arm_xf,
        Vec3::new(0.012 * ws, 0.012 * ws, -0.052),
        Vec3::new(0.052 * ws, 0.026 * ws, -0.004),
        BoxSkinUvs::uniform(regions::GLOVE_PALM),
        TINT_MATTE,
        0.96,
        1.03,
    );

    // 5. Four Individually Articulated Fingers (`Index`, `Middle`, `Ring`, `Pinky`) — 2 Phalanges Each!
    // Anatomical cascade: Middle longest, Index & Ring balanced, Pinky shortest & tucked slightly proximal.
    struct FingerSpec {
        x: f32,
        z_mcp: f32,
        hw: f32,
        ht: f32,
        prox_len: f32,
        dist_len: f32,
        splay_y: f32,
    }
    let fingers: [FingerSpec; 4] = [
        // 0: Index (radial +X)
        FingerSpec { x: 0.039 * ws, z_mcp: -0.080, hw: 0.0104 * ws, ht: 0.0098 * ws, prox_len: 0.044, dist_len: 0.034, splay_y: -0.045 },
        // 1: Middle (longest!)
        FingerSpec { x: 0.013 * ws, z_mcp: -0.082, hw: 0.0108 * ws, ht: 0.0102 * ws, prox_len: 0.050, dist_len: 0.038, splay_y: 0.000 },
        // 2: Ring
        FingerSpec { x: -0.013 * ws, z_mcp: -0.080, hw: 0.0102 * ws, ht: 0.0096 * ws, prox_len: 0.045, dist_len: 0.034, splay_y: 0.035 },
        // 3: Pinky (ulnar -X, shortest!)
        FingerSpec { x: -0.038 * ws, z_mcp: -0.075, hw: 0.0092 * ws, ht: 0.0088 * ws, prox_len: 0.036, dist_len: 0.028, splay_y: 0.075 },
    ];

    let b_cur = breath_ripple * 0.045;
    // Per-finger `(mcp_curl, pip_curl, extra_splay_y)` for each ergonomic grip (positive curl bends toward palm `+Y`!)
    let finger_poses: [(f32, f32, f32); 4] = match grip {
        FpGripStyle::RelaxedOpen => [
            // Natural relaxed semi-flexed ready arch (index poised, pinky gently tucked!)
            (0.56 + b_cur, 0.62 + b_cur * 0.6, -0.02),
            (0.66 + b_cur, 0.72 + b_cur * 0.6, 0.00),
            (0.77 + b_cur, 0.83 + b_cur * 0.6, 0.02),
            (0.88 + b_cur, 0.94 + b_cur * 0.6, 0.04),
        ],
        FpGripStyle::CradleBlock => [
            // Strongly flexed fingers cupping tightly under/around the lower-right edge of blocks & slabs!
            (0.68, 0.72, -0.02),
            (0.74, 0.78, 0.00),
            (0.80, 0.84, 0.02),
            (0.86, 0.90, 0.04),
        ],
        FpGripStyle::LanternBail => [
            // Firmly hooked around the top horizontal wrought-iron bail bar!
            (0.88, 1.08, 0.02),
            (0.92, 1.12, 0.00),
            (0.94, 1.10, -0.02),
            (0.96, 1.06, -0.04),
        ],
        FpGripStyle::PinchStem => [
            // Index curves cleanly back to meet thumb tip tightly around the lower stem; Middle/Ring/Pinky flexed!
            (0.62, 0.84, 0.105),
            (0.96, 0.92, 0.00),
            (1.06, 0.96, 0.02),
            (1.14, 1.00, 0.04),
        ],
    };

    // Sample clean interior `2×2` warm-skin pixels (omitting dark outer edge texels so fingers have zero stripes!)
    let finger_skin_clean = SkinRegion::new(regions::R_ARM_FRONT.x + 1, regions::R_ARM_FRONT.y + 9, 2, 2);
    let prox_uvs = BoxSkinUvs {
        back: finger_skin_clean,
        front: finger_skin_clean,
        bottom: finger_skin_clean,
        top: regions::GLOVE_PALM,
        right: finger_skin_clean,
        left: finger_skin_clean,
    };
    let dist_uvs = BoxSkinUvs {
        back: finger_skin_clean,
        front: finger_skin_clean,
        bottom: finger_skin_clean,
        top: regions::GLOVE_PALM,
        right: finger_skin_clean,
        left: finger_skin_clean,
    };
    let knuckle_uvs = BoxSkinUvs::uniform(SkinRegion::new(
        regions::R_ARM_FRONT.x + 1,
        regions::R_ARM_FRONT.y + 8,
        2,
        1,
    ));

    for (i, f) in fingers.iter().enumerate() {
        let (mcp_curl, pip_curl, extra_splay) = finger_poses[i];

        // Sculpted relief knuckle bump on dorsal distal edge (`-Y`)
        push_skinned_box(
            out,
            arm_xf,
            Vec3::new(f.x - f.hw * 0.95, -0.024 * ws, f.z_mcp - 0.008),
            Vec3::new(f.x + f.hw * 0.95, -0.013 * ws, f.z_mcp + 0.012),
            knuckle_uvs,
            TINT_MATTE,
            0.96,
            1.04,
        );

        // Proximal phalanx (`MCP` -> `PIP`)
        let prox_xf = arm_xf
            * Mat4::from_translation(Vec3::new(f.x, 0.0, f.z_mcp))
            * Mat4::from_rotation_y(f.splay_y + extra_splay)
            * Mat4::from_rotation_x(mcp_curl);
        push_skinned_box(
            out,
            prox_xf,
            Vec3::new(-f.hw, -f.ht, -f.prox_len - 0.003),
            Vec3::new(f.hw, f.ht, 0.007),
            prox_uvs,
            TINT_MATTE,
            0.94,
            1.03,
        );

        // Distal phalanx (`PIP` -> tapered warm fingertip!)
        let dist_xf = prox_xf
            * Mat4::from_translation(Vec3::new(0.0, 0.0, -f.prox_len))
            * Mat4::from_rotation_x(pip_curl);
        let dhw = f.hw * 0.88;
        let dht = f.ht * 0.86;
        push_skinned_box(
            out,
            dist_xf,
            Vec3::new(-dhw, -dht, -f.dist_len),
            Vec3::new(dhw, dht, 0.006),
            dist_uvs,
            TINT_MATTE,
            0.92,
            1.02,
        );
    }

    // 6. Articulated 2-Phalanx Opposable Thumb on the Radial Edge (`+X`, `TINT_MATTE`!)
    let (th_pos, th_ry, th_rx, th_rz, th_dist_rx) = match grip {
        FpGripStyle::RelaxedOpen => (
            // Upper-left foreground radial thumb curving naturally toward the semi-flexed index!
            Vec3::new(0.048 * ws, 0.008 * ws, -0.028),
            0.06,
            0.30 + b_cur * 0.5,
            0.68,
            0.36,
        ),
        FpGripStyle::CradleBlock => (
            // Embraces the front-right lower bevel cleanly outside full cubes & below STONE_SLAB top!
            Vec3::new(0.048 * ws, 0.008 * ws, -0.024),
            -0.36,
            0.12,
            0.46,
            0.16,
        ),
        FpGripStyle::LanternBail => (
            // Closed firmly under/front of the top horizontal wrought-iron bail bar!
            Vec3::new(0.048 * ws, 0.012 * ws, -0.028),
            0.22,
            0.58,
            0.84,
            0.52,
        ),
        FpGripStyle::PinchStem => (
            // Matches `fp_pinch_fingertips` identically to meet the Index fingertip right on the flora stem!
            Vec3::new(0.048 * ws, 0.008 * ws, -0.034),
            0.16,
            0.30,
            0.66,
            0.32,
        ),
    };

    let thumb_skin_clean = SkinRegion::new(regions::R_ARM_RIGHT.x + 1, regions::R_ARM_RIGHT.y + 9, 2, 2);
    let thumb_prox_uvs = BoxSkinUvs {
        back: thumb_skin_clean,
        front: thumb_skin_clean,
        bottom: thumb_skin_clean,
        top: regions::GLOVE_PALM,
        right: thumb_skin_clean,
        left: thumb_skin_clean,
    };
    let thumb_dist_uvs = BoxSkinUvs {
        back: thumb_skin_clean,
        front: thumb_skin_clean,
        bottom: thumb_skin_clean,
        top: regions::GLOVE_PALM,
        right: thumb_skin_clean,
        left: thumb_skin_clean,
    };

    let th_prox_xf = arm_xf
        * Mat4::from_translation(th_pos)
        * Mat4::from_rotation_y(th_ry)
        * Mat4::from_rotation_x(th_rx)
        * Mat4::from_rotation_z(th_rz);
    push_skinned_box(
        out,
        th_prox_xf,
        Vec3::new(-0.0125 * ws, -0.0115 * ws, -0.044),
        Vec3::new(0.0125 * ws, 0.0115 * ws, 0.008),
        thumb_prox_uvs,
        TINT_MATTE,
        0.95,
        1.03,
    );

    let th_dist_xf = th_prox_xf
        * Mat4::from_translation(Vec3::new(0.0, 0.0, -0.042))
        * Mat4::from_rotation_x(th_dist_rx);
    push_skinned_box(
        out,
        th_dist_xf,
        Vec3::new(-0.0108 * ws, -0.0098 * ws, -0.034),
        Vec3::new(0.0108 * ws, 0.0098 * ws, 0.006),
        thumb_dist_uvs,
        TINT_MATTE,
        0.94,
        1.03,
    );
}

// =========================================================================
// REAL 32×32 PBR TEXTURED HELD BLOCKS, COMPOSITES, LANTERN & FLORA
// =========================================================================

/// Emits a real `32×32` PBR textured block, half-slab, or sculpted architectural composite
/// centered in `[-0.5..+0.5] * scale` using exact `devand_voxel::BlockId` tile layers!
fn push_textured_held_block(
    out: &mut Vec<AvatarVertex>,
    xf: Mat4,
    block: BlockId,
    scale: f32,
) {
    let def = block.def();

    // 1. Sculpted Architectural Composites & Branch Cluster: exact 1:1 `SubVoxelGrid` with face culling!
    if let Some(grid) = SubVoxelGrid::for_block(block, IVec3::ZERO) {
        push_textured_subvoxel_grid(out, xf, &grid, scale);
        return;
    }

    // 2. Water block: 0.86m recessed pond water height textured with real `tiles::WATER`
    if block == BlockId::WATER {
        push_voxel_textured_box(
            out,
            xf,
            Vec3::new(-0.50, -0.50, -0.50) * scale,
            Vec3::new(0.50, 0.36, 0.50) * scale,
            [
                tiles::WATER,
                tiles::WATER,
                tiles::WATER,
                tiles::WATER,
                tiles::WATER,
                tiles::WATER,
            ],
            [0.0, 0.0, 1.0, 1.0],
            [0.0, 0.14, 1.0, 1.0],
        );
        return;
    }

    // 3. Standard Full 1.0 × 1.0 × 1.0 Voxel Cube (`Grass`, `Dirt`, `ForestPath`, `Stone`, `MossyStone`, `Wood`, etc.)
    // Uses exact `tile_top`, `tile_side`, `tile_bottom` so Grass has green top + overhang sides + dirt bottom!
    let half = 0.5 * scale;
    push_voxel_textured_box(
        out,
        xf,
        Vec3::splat(-half),
        Vec3::splat(half),
        [
            def.tile_side,   // -Z
            def.tile_side,   // +Z
            def.tile_bottom, // -Y
            def.tile_top,    // +Y
            def.tile_side,   // -X
            def.tile_side,   // +X
        ],
        [0.0, 0.0, 1.0, 1.0],
        [0.0, 0.0, 1.0, 1.0],
    );
}

/// Emits a handcrafted tapered 3D wooden branch stick (`BlockId::STICK`) centered in `[-0.5..+0.5]*scale`
/// vertically along +Y, complete with rugged bark sides, warm cut end-grain caps, and a side twig knot.
fn push_sculpted_stick(out: &mut Vec<AvatarVertex>, xf: Mat4, scale: f32) {
    let bark = [tiles::BRANCH_BARK; 6];
    let bark_end = [
        tiles::BRANCH_BARK,
        tiles::BRANCH_BARK,
        tiles::WOOD_TOP,
        tiles::WOOD_TOP,
        tiles::BRANCH_BARK,
        tiles::BRANCH_BARK,
    ];
    // Lower handle shaft
    push_voxel_textured_box(
        out,
        xf,
        Vec3::new(-0.075, -0.50, -0.075) * scale,
        Vec3::new(0.075, 0.02, 0.075) * scale,
        bark_end,
        [0.25, 0.25, 0.75, 0.75],
        [0.10, 0.0, 0.38, 0.55],
    );
    // Gently crooked upper branch shaft
    let upper_xf = xf * Mat4::from_rotation_z(-0.11) * Mat4::from_rotation_x(0.06);
    push_voxel_textured_box(
        out,
        upper_xf,
        Vec3::new(-0.065, 0.00, -0.065) * scale,
        Vec3::new(0.065, 0.48, 0.065) * scale,
        bark_end,
        [0.25, 0.25, 0.75, 0.75],
        [0.38, 0.05, 0.64, 0.55],
    );
    // Small gnarled side twig stub near upper-middle joint
    let twig_xf = upper_xf
        * Mat4::from_translation(Vec3::new(0.03, 0.19, 0.0) * scale)
        * Mat4::from_rotation_z(-0.78);
    push_voxel_textured_box(
        out,
        twig_xf,
        Vec3::new(-0.042, 0.0, -0.042) * scale,
        Vec3::new(0.042, 0.20, 0.042) * scale,
        bark,
        [0.25, 0.25, 0.75, 0.75],
        [0.18, 0.18, 0.38, 0.58],
    );
}

/// Emits a real `32×32` PBR textured hanging Amber Lantern suspended from local `(0, 0, 0)` (the top bail grip!).
fn push_textured_hanging_lantern(out: &mut Vec<AvatarVertex>, bail_xf: Mat4, scale: f32) {
    let s = scale;
    // Wrought-iron top bail handle (gripped cleanly at y = 0!)
    push_solid_box(
        out,
        bail_xf,
        Vec3::new(-0.24, -0.04, -0.045) * s,
        Vec3::new(0.24, 0.045, 0.045) * s,
        COL_IRON_SOLID,
    );
    // Left & right bail arms connecting down to the lantern iron crown
    for &sx in &[-0.22f32, 0.22f32] {
        push_solid_box(
            out,
            bail_xf,
            Vec3::new(sx - 0.035, -0.24, -0.035) * s,
            Vec3::new(sx + 0.035, 0.01, 0.035) * s,
            COL_IRON_SOLID,
        );
    }
    // Forged iron pagoda cap collar
    push_solid_box(
        out,
        bail_xf,
        Vec3::new(-0.34, -0.32, -0.34) * s,
        Vec3::new(0.34, -0.22, 0.34) * s,
        COL_IRON_SOLID,
    );
    // Main hanging lantern cube textured with real `32×32` PBR `tiles::AMBER_LANTERN`
    // (`uAlbedoArray` + `uNormalArray` + `uMaterialArray` emissive flame core & metallic frame!)
    let tile = tiles::AMBER_LANTERN;
    push_voxel_textured_box(
        out,
        bail_xf,
        Vec3::new(-0.44, -1.16, -0.44) * s,
        Vec3::new(0.44, -0.30, 0.44) * s,
        [tile, tile, tile, tile, tile, tile],
        [0.0, 0.0, 1.0, 1.0],
        [0.0, 0.0, 1.0, 1.0],
    );
}

/// Emits crisp crossed double-sided `32×32` alpha-tested pixel-art quads for held botanical flora!
fn push_textured_flora_sprite(
    out: &mut Vec<AvatarVertex>,
    xf: Mat4,
    block: BlockId,
    scale: f32,
) {
    let tile_layer = block.def().tile_side as f32;
    let half_w = 0.48 * scale;
    let y0 = -0.50 * scale;
    let y1 = 0.50 * scale;

    for &rot_y in &[std::f32::consts::FRAC_PI_4, -std::f32::consts::FRAC_PI_4] {
        let qxf = xf * Mat4::from_rotation_y(rot_y);
        let p_bl = qxf.transform_point3(Vec3::new(-half_w, y0, 0.0)).to_array();
        let p_br = qxf.transform_point3(Vec3::new(half_w, y0, 0.0)).to_array();
        let p_tr = qxf.transform_point3(Vec3::new(half_w, y1, 0.0)).to_array();
        let p_tl = qxf.transform_point3(Vec3::new(-half_w, y1, 0.0)).to_array();

        let n_front = qxf.transform_vector3(Vec3::Z).normalize_or_zero().to_array();
        let n_back = qxf.transform_vector3(Vec3::NEG_Z).normalize_or_zero().to_array();

        let front_verts = [
            (p_bl, [0.0, 1.0]),
            (p_br, [1.0, 1.0]),
            (p_tr, [1.0, 0.0]),
            (p_bl, [0.0, 1.0]),
            (p_tr, [1.0, 0.0]),
            (p_tl, [0.0, 0.0]),
        ];
        for (pos, uv) in front_verts {
            out.push(AvatarVertex {
                pos,
                normal: n_front,
                uv,
                color: TINT_MATTE,
                tex_layer: tile_layer,
            });
        }

        let back_verts = [
            (p_br, [0.0, 1.0]),
            (p_bl, [1.0, 1.0]),
            (p_tl, [1.0, 0.0]),
            (p_br, [0.0, 1.0]),
            (p_tl, [1.0, 0.0]),
            (p_tr, [0.0, 0.0]),
        ];
        for (pos, uv) in back_verts {
            out.push(AvatarVertex {
                pos,
                normal: n_back,
                uv,
                color: TINT_MATTE,
                tex_layer: tile_layer,
            });
        }
    }
}

/// Emits face-culled real `32×32` PBR textured quads directly from `devand_voxel::SubVoxelGrid`
/// with world-proportional UVs (`0.25` UV step per sub-voxel cell so bricks & timber match placed blocks 1:1!).
fn push_textured_subvoxel_grid(
    out: &mut Vec<AvatarVertex>,
    xf: Mat4,
    grid: &SubVoxelGrid,
    scale: f32,
) {
    let cell = SUBVOXEL_CELL_SIZE; // 0.25

    for y in 0..SUBVOXEL_RES {
        for z in 0..SUBVOXEL_RES {
            for x in 0..SUBVOXEL_RES {
                let c = grid.get(x, y, z);
                if !c.is_filled() {
                    continue;
                }
                let x0 = (x as f32 * cell - 0.5) * scale;
                let y0 = (y as f32 * cell - 0.5) * scale;
                let z0 = (z as f32 * cell - 0.5) * scale;
                let x1 = x0 + cell * scale;
                let y1 = y0 + cell * scale;
                let z1 = z0 + cell * scale;

                let u_x0 = x as f32 * cell;
                let u_x1 = (x + 1) as f32 * cell;
                let u_z0 = z as f32 * cell;
                let u_z1 = (z + 1) as f32 * cell;
                // V runs top-to-bottom: y=3 -> v=0.0..0.25, y=0 -> v=0.75..1.0
                let v_top = (SUBVOXEL_RES - 1 - y) as f32 * cell;
                let v_bot = (SUBVOXEL_RES - y) as f32 * cell;

                let filled_at = |nx: i32, ny: i32, nz: i32| -> bool {
                    if nx < 0
                        || ny < 0
                        || nz < 0
                        || nx >= SUBVOXEL_RES as i32
                        || ny >= SUBVOXEL_RES as i32
                        || nz >= SUBVOXEL_RES as i32
                    {
                        false
                    } else {
                        grid.get(nx as usize, ny as usize, nz as usize).is_filled()
                    }
                };

                let corners = [
                    Vec3::new(x0, y0, z0),
                    Vec3::new(x1, y0, z0),
                    Vec3::new(x1, y1, z0),
                    Vec3::new(x0, y1, z0),
                    Vec3::new(x0, y0, z1),
                    Vec3::new(x1, y0, z1),
                    Vec3::new(x1, y1, z1),
                    Vec3::new(x0, y1, z1),
                ]
                .map(|p| xf.transform_point3(p).to_array());

                // Emit only exposed exterior faces (eliminates internal overdraw & Z-fighting!)
                // Face indices match `SubVoxelCell::tile_for_face`: 0=+X, 1=-X, 2=+Y, 3=-Y, 4=+Z, 5=-Z
                let neighbors: [((i32, i32, i32), usize, [usize; 6], Vec3, [[f32; 2]; 4], f32); 6] = [
                    // +X
                    (
                        (1, 0, 0),
                        0,
                        [1, 2, 6, 1, 6, 5],
                        Vec3::X,
                        [[u_z1, v_bot], [u_z1, v_top], [u_z0, v_top], [u_z0, v_bot]],
                        0.96,
                    ),
                    // -X
                    (
                        (-1, 0, 0),
                        1,
                        [0, 4, 7, 0, 7, 3],
                        Vec3::NEG_X,
                        [[u_z0, v_bot], [u_z1, v_bot], [u_z1, v_top], [u_z0, v_top]],
                        0.93,
                    ),
                    // +Y
                    (
                        (0, 1, 0),
                        2,
                        [3, 7, 6, 3, 6, 2],
                        Vec3::Y,
                        [[u_x0, u_z0], [u_x0, u_z1], [u_x1, u_z1], [u_x1, u_z0]],
                        1.02,
                    ),
                    // -Y
                    (
                        (0, -1, 0),
                        3,
                        [0, 1, 5, 0, 5, 4],
                        Vec3::NEG_Y,
                        [[u_x0, u_z1], [u_x1, u_z1], [u_x1, u_z0], [u_x0, u_z0]],
                        0.86,
                    ),
                    // +Z
                    (
                        (0, 0, 1),
                        4,
                        [4, 5, 6, 4, 6, 7],
                        Vec3::Z,
                        [[u_x0, v_bot], [u_x1, v_bot], [u_x1, v_top], [u_x0, v_top]],
                        0.98,
                    ),
                    // -Z
                    (
                        (0, 0, -1),
                        5,
                        [0, 3, 2, 0, 2, 1],
                        Vec3::NEG_Z,
                        [[u_x1, v_bot], [u_x1, v_top], [u_x0, v_top], [u_x0, v_bot]],
                        0.94,
                    ),
                ];

                for ((dx, dy, dz), face_id, tri_idx, local_n, q_uv, shade) in neighbors {
                    if filled_at(x as i32 + dx, y as i32 + dy, z as i32 + dz) {
                        continue;
                    }
                    let tile = c.tile_for_face(face_id) as f32;
                    let world_n = xf.transform_vector3(local_n).normalize_or_zero().to_array();
                    let col = [shade, shade, shade, 0.0];
                    // Map the 6 triangle indices onto the 4 quad UV slots `[0, 1, 2, 0, 2, 3]`
                    let quad_uvs = [q_uv[0], q_uv[1], q_uv[2], q_uv[0], q_uv[2], q_uv[3]];
                    for (slot, &ci) in tri_idx.iter().enumerate() {
                        out.push(AvatarVertex {
                            pos: corners[ci],
                            normal: world_n,
                            uv: quad_uvs[slot],
                            color: col,
                            tex_layer: tile,
                        });
                    }
                }
            }
        }
    }
}

// =========================================================================
// Low-Level Oriented Box Emitters (Skinned `uSkinTex`, PBR `uAlbedoArray`, Solid)
// =========================================================================

fn push_skinned_box(
    out: &mut Vec<AvatarVertex>,
    xf: Mat4,
    min: Vec3,
    max: Vec3,
    uvs: BoxSkinUvs,
    tint: [f32; 4],
    ao_bottom: f32,
    ao_top: f32,
) {
    let corners = [
        Vec3::new(min.x, min.y, min.z), // 0: bottom
        Vec3::new(max.x, min.y, min.z), // 1: bottom
        Vec3::new(max.x, max.y, min.z), // 2: top
        Vec3::new(min.x, max.y, min.z), // 3: top
        Vec3::new(min.x, min.y, max.z), // 4: bottom
        Vec3::new(max.x, min.y, max.z), // 5: bottom
        Vec3::new(max.x, max.y, max.z), // 6: top
        Vec3::new(min.x, max.y, max.z), // 7: top
    ]
    .map(|p| xf.transform_point3(p).to_array());

    let corner_ao = [
        ao_bottom, ao_bottom, ao_top, ao_top, ao_bottom, ao_bottom, ao_top, ao_top,
    ];

    // Exact CCW faces + verified top-to-bottom (`v0 -> v1`), left-to-right (`u0 -> u1`) UVs!
    // Subtle bright per-face shading `[0.92..1.04]` keeps 64×64 pixel art vibrant and readable.
    let faces: [([usize; 6], Vec3, SkinRegion, f32); 6] = [
        ([0, 3, 2, 0, 2, 1], Vec3::NEG_Z, uvs.back, 0.94),
        ([4, 5, 6, 4, 6, 7], Vec3::Z, uvs.front, 1.00),
        ([0, 1, 5, 0, 5, 4], Vec3::NEG_Y, uvs.bottom, 0.88),
        ([3, 7, 6, 3, 6, 2], Vec3::Y, uvs.top, 1.04),
        ([0, 4, 7, 0, 7, 3], Vec3::NEG_X, uvs.right, 0.94),
        ([1, 2, 6, 1, 6, 5], Vec3::X, uvs.left, 0.98),
    ];

    for (face_i, (indices, local_n, region, shade)) in faces.into_iter().enumerate() {
        let [u0, v0, u1, v1] = region.uv_rect();
        // Per-face 4-corner UV table matching the exact corner order of `indices = [a, b, c, a, c, d]`
        let q_uv: [[f32; 2]; 4] = match face_i {
            0 => [[u1, v1], [u1, v0], [u0, v0], [u0, v1]], // -Z (0,3,2,1)
            1 => [[u0, v1], [u1, v1], [u1, v0], [u0, v0]], // +Z (4,5,6,7)
            2 => [[u0, v1], [u1, v1], [u1, v0], [u0, v0]], // -Y (0,1,5,4)
            3 => [[u0, v0], [u0, v1], [u1, v1], [u1, v0]], // +Y (3,7,6,2)
            4 => [[u0, v1], [u1, v1], [u1, v0], [u0, v0]], // -X (0,4,7,3)
            _ => [[u1, v1], [u1, v0], [u0, v0], [u0, v1]], // +X (1,2,6,5)
        };
        let tri_uvs = [q_uv[0], q_uv[1], q_uv[2], q_uv[0], q_uv[2], q_uv[3]];
        let world_n = xf.transform_vector3(local_n).normalize_or_zero().to_array();
        for (slot, ci) in indices.into_iter().enumerate() {
            let f = shade * corner_ao[ci];
            out.push(AvatarVertex {
                pos: corners[ci],
                normal: world_n,
                uv: tri_uvs[slot],
                color: [tint[0] * f, tint[1] * f, tint[2] * f, tint[3]],
                tex_layer: TEX_LAYER_SKIN,
            });
        }
    }
}

/// Emits a tapered beveled hair lock frustum (`y = -0.014..length`, tapering from `base_half_xz`
/// down to crisp pointed `tip_half_xz`) with exact analytical outward face normals!
fn push_tapered_skinned_lock(
    out: &mut Vec<AvatarVertex>,
    xf: Mat4,
    base_half_xz: [f32; 2],
    tip_half_xz: [f32; 2],
    length: f32,
    uvs: BoxSkinUvs,
    tint: [f32; 4],
) {
    let bx = base_half_xz[0];
    let bz = base_half_xz[1];
    let tx = tip_half_xz[0];
    let tz = tip_half_xz[1];
    let y0 = -0.014f32;
    let y1 = length;

    let corners_v = [
        Vec3::new(-bx, y0, -bz), // 0: base
        Vec3::new(bx, y0, -bz),  // 1: base
        Vec3::new(tx, y1, -tz),  // 2: tip
        Vec3::new(-tx, y1, -tz), // 3: tip
        Vec3::new(-bx, y0, bz),  // 4: base
        Vec3::new(bx, y0, bz),   // 5: base
        Vec3::new(tx, y1, tz),   // 6: tip
        Vec3::new(-tx, y1, tz),  // 7: tip
    ]
    .map(|p| xf.transform_point3(p));

    let corner_ao = [0.92f32, 0.92, 1.05, 1.05, 0.92, 0.92, 1.05, 1.05];
    let faces: [([usize; 6], SkinRegion, f32); 6] = [
        ([0, 3, 2, 0, 2, 1], uvs.back, 0.94),
        ([4, 5, 6, 4, 6, 7], uvs.front, 1.00),
        ([0, 1, 5, 0, 5, 4], uvs.bottom, 0.88),
        ([3, 7, 6, 3, 6, 2], uvs.top, 1.06),
        ([0, 4, 7, 0, 7, 3], uvs.right, 0.94),
        ([1, 2, 6, 1, 6, 5], uvs.left, 0.98),
    ];

    for (face_i, (indices, region, shade)) in faces.into_iter().enumerate() {
        let [u0, v0, u1, v1] = region.uv_rect();
        let q_uv: [[f32; 2]; 4] = match face_i {
            0 => [[u1, v1], [u1, v0], [u0, v0], [u0, v1]],
            1 => [[u0, v1], [u1, v1], [u1, v0], [u0, v0]],
            2 => [[u0, v1], [u1, v1], [u1, v0], [u0, v0]],
            3 => [[u0, v0], [u0, v1], [u1, v1], [u1, v0]],
            4 => [[u0, v1], [u1, v1], [u1, v0], [u0, v0]],
            _ => [[u1, v1], [u1, v0], [u0, v0], [u0, v1]],
        };
        let tri_uvs = [q_uv[0], q_uv[1], q_uv[2], q_uv[0], q_uv[2], q_uv[3]];
        let e1 = corners_v[indices[1]] - corners_v[indices[0]];
        let e2 = corners_v[indices[2]] - corners_v[indices[0]];
        let world_n = e1.cross(e2).normalize_or_zero().to_array();
        for (slot, ci) in indices.into_iter().enumerate() {
            let f = shade * corner_ao[ci];
            out.push(AvatarVertex {
                pos: corners_v[ci].to_array(),
                normal: world_n,
                uv: tri_uvs[slot],
                color: [tint[0] * f, tint[1] * f, tint[2] * f, tint[3]],
                tex_layer: TEX_LAYER_SKIN,
            });
        }
    }
}

fn push_voxel_textured_box(
    out: &mut Vec<AvatarVertex>,
    xf: Mat4,
    min: Vec3,
    max: Vec3,
    face_tiles: [u8; 6], // [-Z, +Z, -Y, +Y, -X, +X]
    top_bot_uv: [f32; 4],
    side_uv: [f32; 4],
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

    let faces: [([usize; 6], Vec3, f32); 6] = [
        ([0, 3, 2, 0, 2, 1], Vec3::NEG_Z, 0.94),
        ([4, 5, 6, 4, 6, 7], Vec3::Z, 0.98),
        ([0, 1, 5, 0, 5, 4], Vec3::NEG_Y, 0.86),
        ([3, 7, 6, 3, 6, 2], Vec3::Y, 1.02),
        ([0, 4, 7, 0, 7, 3], Vec3::NEG_X, 0.93),
        ([1, 2, 6, 1, 6, 5], Vec3::X, 0.96),
    ];

    for (face_i, (indices, local_n, shade)) in faces.into_iter().enumerate() {
        let [u0, v0, u1, v1] = if face_i == 2 || face_i == 3 {
            top_bot_uv
        } else {
            side_uv
        };
        let q_uv: [[f32; 2]; 4] = match face_i {
            0 => [[u1, v1], [u1, v0], [u0, v0], [u0, v1]],
            1 => [[u0, v1], [u1, v1], [u1, v0], [u0, v0]],
            2 => [[u0, v1], [u1, v1], [u1, v0], [u0, v0]],
            3 => [[u0, v0], [u0, v1], [u1, v1], [u1, v0]],
            4 => [[u0, v1], [u1, v1], [u1, v0], [u0, v0]],
            _ => [[u1, v1], [u1, v0], [u0, v0], [u0, v1]],
        };
        let tri_uvs = [q_uv[0], q_uv[1], q_uv[2], q_uv[0], q_uv[2], q_uv[3]];
        let world_n = xf.transform_vector3(local_n).normalize_or_zero().to_array();
        let tile = face_tiles[face_i] as f32;
        let col = [shade, shade, shade, 0.0];
        for (slot, ci) in indices.into_iter().enumerate() {
            out.push(AvatarVertex {
                pos: corners[ci],
                normal: world_n,
                uv: tri_uvs[slot],
                color: col,
                tex_layer: tile,
            });
        }
    }
}

fn push_solid_box(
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

    let faces: [([usize; 6], Vec3, f32); 6] = [
        ([0, 3, 2, 0, 2, 1], Vec3::NEG_Z, 0.92),
        ([4, 5, 6, 4, 6, 7], Vec3::Z, 0.98),
        ([0, 1, 5, 0, 5, 4], Vec3::NEG_Y, 0.80),
        ([3, 7, 6, 3, 6, 2], Vec3::Y, 1.06),
        ([0, 4, 7, 0, 7, 3], Vec3::NEG_X, 0.90),
        ([1, 2, 6, 1, 6, 5], Vec3::X, 0.96),
    ];

    for (indices, local_n, shade) in faces {
        let world_n = xf.transform_vector3(local_n).normalize_or_zero().to_array();
        let fc = [color[0] * shade, color[1] * shade, color[2] * shade, color[3]];
        for ci in indices {
            out.push(AvatarVertex {
                pos: corners[ci],
                normal: world_n,
                uv: [0.5, 0.5],
                color: fc,
                tex_layer: TEX_LAYER_SOLID,
            });
        }
    }
}

fn push_facial_hair_3d(out: &mut Vec<AvatarVertex>, head_xf: Mat4, style: FacialHairStyle) {
    let beard_uvs = BoxSkinUvs::uniform(regions::HAIR_SOLID);
    match style {
        FacialHairStyle::None => {}
        FacialHairStyle::Stubble => {
            push_skinned_box(
                out,
                head_xf,
                Vec3::new(-0.220, 0.004, 0.020),
                Vec3::new(0.220, 0.105, 0.222),
                beard_uvs,
                TINT_MATTE,
                0.86,
                0.96,
            );
        }
        FacialHairStyle::Mustache => {
            for &sx in &[-1.0_f32, 1.0_f32] {
                let x0 = (sx * 0.012).min(sx * 0.118);
                let x1 = (sx * 0.012).max(sx * 0.118);
                push_skinned_box(
                    out,
                    head_xf,
                    Vec3::new(x0, 0.112, 0.215),
                    Vec3::new(x1, 0.146, 0.244),
                    beard_uvs,
                    TINT_MATTE,
                    0.94,
                    1.04,
                );
            }
        }
        FacialHairStyle::Handlebar => {
            for &sx in &[-1.0_f32, 1.0_f32] {
                let x0 = (sx * 0.010).min(sx * 0.128);
                let x1 = (sx * 0.010).max(sx * 0.128);
                push_skinned_box(
                    out,
                    head_xf,
                    Vec3::new(x0, 0.112, 0.215),
                    Vec3::new(x1, 0.146, 0.246),
                    beard_uvs,
                    TINT_MATTE,
                    0.94,
                    1.04,
                );
                let cx0 = (sx * 0.108).min(sx * 0.150);
                let cx1 = (sx * 0.108).max(sx * 0.150);
                push_skinned_box(
                    out,
                    head_xf,
                    Vec3::new(cx0, 0.124, 0.220),
                    Vec3::new(cx1, 0.172, 0.244),
                    beard_uvs,
                    TINT_MATTE,
                    0.96,
                    1.06,
                );
            }
        }
        FacialHairStyle::AdventurerBeard => {
            // Iconic chunky Hypixel / Hytale stylized adventurer beard + sideburns + full mustache
            // Sideburn cheek frames connecting cleanly up toward hairline
            for &sx in &[-1.0_f32, 1.0_f32] {
                let sx0 = (sx * 0.168).min(sx * 0.228);
                let sx1 = (sx * 0.168).max(sx * 0.228);
                push_skinned_box(
                    out,
                    head_xf,
                    Vec3::new(sx0, 0.018, 0.045),
                    Vec3::new(sx1, 0.228, 0.228),
                    beard_uvs,
                    TINT_MATTE,
                    0.90,
                    1.02,
                );
            }
            // Lower jaw & thick chin wrap cascading down cleanly
            push_skinned_box(
                out,
                head_xf,
                Vec3::new(-0.228, -0.028, 0.095),
                Vec3::new(0.228, 0.116, 0.244),
                beard_uvs,
                TINT_MATTE,
                0.92,
                1.02,
            );
            // Layered chin beard tuft for rich sculpted depth
            push_skinned_box(
                out,
                head_xf,
                Vec3::new(-0.146, -0.046, 0.168),
                Vec3::new(0.146, 0.068, 0.252),
                beard_uvs,
                TINT_MATTE,
                0.94,
                1.04,
            );
            // Twin-wing sculpted mustache framing smiling mouth cleanly
            for &sx in &[-1.0_f32, 1.0_f32] {
                let mx0 = (sx * 0.016).min(sx * 0.172);
                let mx1 = (sx * 0.016).max(sx * 0.172);
                push_skinned_box(
                    out,
                    head_xf,
                    Vec3::new(mx0, 0.112, 0.214),
                    Vec3::new(mx1, 0.150, 0.252),
                    beard_uvs,
                    TINT_MATTE,
                    0.95,
                    1.05,
                );
            }
        }
    }
}

fn push_forehead_goggles_3d(out: &mut Vec<AvatarVertex>, head_xf: Mat4) {
    // Dark leather strap wrapping crown proudly around hair & forehead
    push_solid_box(
        out,
        head_xf,
        Vec3::new(-0.242, 0.340, -0.242),
        Vec3::new(0.242, 0.388, 0.240),
        COL_LEATHER_DARK,
    );
    // Center burnished brass strap bridge
    push_solid_box(
        out,
        head_xf,
        Vec3::new(-0.042, 0.348, 0.236),
        Vec3::new(0.042, 0.386, 0.272),
        COL_BRONCE_SOLID,
    );
    let glass_col = [0.22, 0.48, 0.62, -0.44];
    let glint_col = [0.92, 0.96, 1.0, -0.46];
    for &sx in &[-1.0_f32, 1.0_f32] {
        let xmin = (sx * 0.036).min(sx * 0.192);
        let xmax = (sx * 0.036).max(sx * 0.192);
        let z0 = 0.232;
        let z1 = 0.280;
        let rim = 0.020;
        // Chunky burnished brass goggle barrel walls (top, bottom, outer, inner)
        push_solid_box(out, head_xf, Vec3::new(xmin, 0.404, z0), Vec3::new(xmax, 0.424, z1), COL_BRONCE_SOLID);
        push_solid_box(out, head_xf, Vec3::new(xmin, 0.314, z0), Vec3::new(xmax, 0.334, z1), COL_BRONCE_SOLID);
        let (ox0, ox1) = if sx > 0.0 { (xmax - rim, xmax) } else { (xmin, xmin + rim) };
        push_solid_box(out, head_xf, Vec3::new(ox0, 0.314, z0), Vec3::new(ox1, 0.424, z1), COL_BRONCE_SOLID);
        let (ix0, ix1) = if sx > 0.0 { (xmin, xmin + rim) } else { (xmax - rim, xmax) };
        push_solid_box(out, head_xf, Vec3::new(ix0, 0.314, z0), Vec3::new(ix1, 0.424, z1), COL_BRONCE_SOLID);
        // Leather cushion backing + glossy sky-slate lens + crisp highlight glint
        push_solid_box(out, head_xf, Vec3::new(xmin + 0.012, 0.326, 0.224), Vec3::new(xmax - 0.012, 0.412, 0.244), COL_LEATHER_DARK);
        push_solid_box(out, head_xf, Vec3::new(xmin + 0.016, 0.332, 0.244), Vec3::new(xmax - 0.016, 0.406, 0.270), glass_col);
        push_solid_box(out, head_xf, Vec3::new(xmax - 0.044, 0.382, 0.266), Vec3::new(xmax - 0.022, 0.400, 0.274), glint_col);
    }
}

fn push_brass_monocle_3d(out: &mut Vec<AvatarVertex>, head_xf: Mat4) {
    // Burnished gold monocle worn over character's left eye (`+X`) + glowing glossy azure lens
    let z0 = 0.225_f32;
    let z1 = 0.244_f32;
    let rim = 0.015_f32;
    let x0 = 0.044_f32;
    let x1 = 0.168_f32;
    let y0 = 0.166_f32;
    let y1 = 0.270_f32;
    push_solid_box(out, head_xf, Vec3::new(x0, y1 - rim, z0), Vec3::new(x1, y1, z1), COL_GOLD_TRIM);
    push_solid_box(out, head_xf, Vec3::new(x0, y0, z0), Vec3::new(x1, y0 + rim, z1), COL_GOLD_TRIM);
    push_solid_box(out, head_xf, Vec3::new(x0, y0, z0), Vec3::new(x0 + rim, y1, z1), COL_GOLD_TRIM);
    push_solid_box(out, head_xf, Vec3::new(x1 - rim, y0, z0), Vec3::new(x1, y1, z1), COL_GOLD_TRIM);
    // Side brass hinge lug + hanging chain stud
    push_solid_box(out, head_xf, Vec3::new(x1 - 0.004, 0.204, z0), Vec3::new(x1 + 0.016, 0.228, z1), COL_GOLD_TRIM);
    push_solid_box(out, head_xf, Vec3::new(x1 + 0.002, 0.128, z0), Vec3::new(x1 + 0.012, 0.206, z0 + 0.010), COL_GOLD_TRIM);
    // Vivid glossy azure crystal lens (strictly `a <= 0.0`!) + specular glint
    push_solid_box(out, head_xf, Vec3::new(x0 + rim, y0 + rim, z0 + 0.002), Vec3::new(x1 - rim, y1 - rim, z1 - 0.004), [0.12, 0.56, 0.94, -0.45]);
    push_solid_box(out, head_xf, Vec3::new(x1 - 0.040, y1 - 0.036, z1 - 0.005), Vec3::new(x1 - 0.020, y1 - 0.020, z1 + 0.001), [0.95, 0.99, 1.0, -0.46]);
}

fn push_eyeglasses_3d(out: &mut Vec<AvatarVertex>, head_xf: Mat4) {
    let z0 = 0.222_f32;
    let z1 = 0.233_f32;
    let rim = 0.011_f32;
    push_solid_box(
        out,
        head_xf,
        Vec3::new(-0.042, 0.228, z0),
        Vec3::new(0.042, 0.228 + rim, z1),
        COL_BRONCE_SOLID,
    );
    for &sx in &[-1.0_f32, 1.0_f32] {
        let x_in = sx * 0.038;
        let x_out = sx * 0.180;
        let (xmin, xmax) = if x_in < x_out { (x_in, x_out) } else { (x_out, x_in) };
        push_solid_box(out, head_xf, Vec3::new(xmin, 0.271, z0), Vec3::new(xmax, 0.271 + rim, z1), COL_BRONCE_SOLID);
        push_solid_box(out, head_xf, Vec3::new(xmin, 0.152, z0), Vec3::new(xmax, 0.152 + rim, z1), COL_BRONCE_SOLID);
        let (ox0, ox1) = if sx > 0.0 { (xmax - rim, xmax) } else { (xmin, xmin + rim) };
        push_solid_box(out, head_xf, Vec3::new(ox0, 0.152, z0), Vec3::new(ox1, 0.282, z1), COL_BRONCE_SOLID);
        let (ix0, ix1) = if sx > 0.0 { (xmin, xmin + rim) } else { (xmax - rim, xmax) };
        push_solid_box(out, head_xf, Vec3::new(ix0, 0.152, z0), Vec3::new(ix1, 0.282, z1), COL_BRONCE_SOLID);
        let (hx0, hx1) = if sx > 0.0 { (xmax - 0.004, 0.227) } else { (-0.227, xmin + 0.004) };
        push_solid_box(out, head_xf, Vec3::new(hx0, 0.232, z0), Vec3::new(hx1, 0.232 + rim, z1), COL_BRONCE_SOLID);
        let (tx0, tx1) = if sx > 0.0 { (0.216, 0.227) } else { (-0.227, -0.216) };
        push_solid_box(out, head_xf, Vec3::new(tx0, 0.232, -0.012), Vec3::new(tx1, 0.232 + rim, z1), COL_BRONCE_SOLID);
    }
}

fn push_explorer_bandana_3d(out: &mut Vec<AvatarVertex>, head_xf: Mat4) {
    let band_uvs = BoxSkinUvs::uniform(regions::SCARF_WEAVE);
    push_skinned_box(
        out,
        head_xf,
        Vec3::new(-0.235, 0.304, -0.235),
        Vec3::new(0.235, 0.368, 0.235),
        band_uvs,
        TINT_MATTE,
        0.92,
        1.04,
    );
    // Rear bandana knot + trailing cloth tails
    push_skinned_box(
        out,
        head_xf,
        Vec3::new(-0.042, 0.296, -0.268),
        Vec3::new(0.042, 0.362, -0.228),
        band_uvs,
        TINT_MATTE,
        0.90,
        1.02,
    );
    for &sx in &[-1.0_f32, 1.0_f32] {
        let tail_xf = head_xf
            * Mat4::from_translation(Vec3::new(sx * 0.032, 0.316, -0.258))
            * Mat4::from_rotation_x(0.45)
            * Mat4::from_rotation_z(sx * 0.28);
        push_skinned_box(
            out,
            tail_xf,
            Vec3::new(-0.022, -0.145, -0.012),
            Vec3::new(0.022, 0.010, 0.012),
            band_uvs,
            TINT_MATTE,
            0.92,
            1.02,
        );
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

/// Vertex budget for batched 3D PBR dropped item entities on the ground + pickup zip animations.
pub const DROPPED_ITEM_MAX_VERTICES: usize = 24_576;

/// Visual transform, skylight & stack size of a single 3D dropped item rendered via `avatar_pipeline`.
#[derive(Debug, Clone, Copy)]
pub struct DroppedItemVisual {
    pub block: BlockId,
    pub count: u32,
    pub world_pos: Vec3,
    pub yaw_rad: f32,
    pub scale: f32,
    pub sky_light: f32,
}

/// Builds a batched 3D PBR vertex mesh for all visible dropped items (spinning & bobbing mini-blocks,
/// sculpted sub-voxel composites, glowing hanging mini-lanterns, and crossed alpha-cutout flora).
/// Renders Minecraft-inspired multi-item visual stacks:
/// - `1` -> 1 mini-item
/// - `2..=15` -> 2 clustered copies
/// - `16..=31` -> 3 clustered copies
/// - `32+` -> 4 clustered copies
pub fn build_dropped_items_mesh(items: &[DroppedItemVisual]) -> Vec<AvatarVertex> {
    if items.is_empty() {
        return Vec::new();
    }
    const STACK_OFFSETS: [(Vec3, f32); 4] = [
        (Vec3::ZERO, 0.0),
        (Vec3::new(0.068, 0.022, -0.052), 0.38),
        (Vec3::new(-0.062, 0.044, 0.048), -0.44),
        (Vec3::new(0.015, 0.072, 0.062), 0.72),
    ];

    let mut out = Vec::with_capacity((items.len() * 144).min(DROPPED_ITEM_MAX_VERTICES));
    for item in items {
        if item.block.is_air() || item.count == 0 || item.scale <= 0.01 {
            continue;
        }
        let copies: usize = match item.count {
            0..=1 => 1,
            2..=15 => 2,
            16..=31 => 3,
            _ => 4,
        };
        let scale_clamped = item.scale.clamp(0.05, 1.5);
        let base_scale = 0.27 * scale_clamped;
        let spin_rot = Mat4::from_rotation_y(item.yaw_rad);

        for &(raw_off, yaw_off) in STACK_OFFSETS.iter().take(copies) {
            if out.len() + 900 > DROPPED_ITEM_MAX_VERTICES {
                return out;
            }
            let world_off = spin_rot.transform_vector3(raw_off * scale_clamped);
            let center = item.world_pos + world_off;
            let xf = Mat4::from_translation(center) * Mat4::from_rotation_y(item.yaw_rad + yaw_off);
            let vert_start = out.len();

            if item.block == BlockId::AMBER_LANTERN {
                let lantern_scale = base_scale * 0.92;
                let bail_xf = xf * Mat4::from_translation(Vec3::Y * (0.58 * lantern_scale));
                push_textured_hanging_lantern(&mut out, bail_xf, lantern_scale);
            } else if item.block == BlockId::STICK {
                let stick_xf = xf
                    * Mat4::from_translation(Vec3::Y * (0.08 * base_scale))
                    * Mat4::from_rotation_z(0.68)
                    * Mat4::from_rotation_x(0.24);
                push_sculpted_stick(&mut out, stick_xf, base_scale * 1.48);
            } else if item.block.is_flora() {
                push_textured_flora_sprite(&mut out, xf, item.block, base_scale * 1.32);
            } else {
                push_textured_held_block(&mut out, xf, item.block, base_scale);
            }

            // Encode per-item real-world skylight (0..=15) into `tex_layer` for shader L6 gating
            let sky_u4 = (item.sky_light.clamp(0.0, 1.0) * 15.0).round() as u32;
            for v in &mut out[vert_start..] {
                if v.tex_layer >= -0.5 {
                    let tile = (v.tex_layer.round() as u32).min(255);
                    v.tex_layer = (256 + tile + sky_u4 * 256) as f32;
                } else if v.tex_layer <= -1.6 {
                    v.tex_layer = -(10 + sky_u4 as i32) as f32;
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use devand_core::config::{ScarfColor, SkinPreset};

    fn assert_valid_avatar_mesh(verts: &[AvatarVertex], label: &str) {
        assert!(!verts.is_empty(), "{label}: mesh must not be empty");
        assert_eq!(verts.len() % 3, 0, "{label}: vertex count must be multiple of 3");
        assert!(
            verts.len() <= 16_000,
            "{label}: vertex count {} exceeded 16,000 target headroom (buffer max = {AVATAR_MAX_VERTICES})",
            verts.len()
        );
        for (idx, v) in verts.iter().enumerate() {
            assert!(v.pos.iter().all(|c| c.is_finite()), "{label}: non-finite pos at {idx}");
            assert!(v.normal.iter().all(|c| c.is_finite()), "{label}: non-finite normal at {idx}");
            assert!(v.uv.iter().all(|c| c.is_finite()), "{label}: non-finite uv at {idx}");
            assert!(v.color.iter().all(|c| c.is_finite()), "{label}: non-finite color at {idx}");
            assert!(v.tex_layer.is_finite(), "{label}: non-finite tex_layer at {idx}");
            let n_len = Vec3::from_array(v.normal).length();
            assert!((n_len - 1.0).abs() < 0.02, "{label}: unnormalized normal (len={n_len}) at {idx}");
        }
    }

    #[test]
    fn avatar_vertex_layout_is_exact_52_byte_shared_contract() {
        assert_eq!(std::mem::size_of::<AvatarVertex>(), 52);
        assert_eq!(std::mem::offset_of!(AvatarVertex, pos), 0);
        assert_eq!(std::mem::offset_of!(AvatarVertex, normal), 12);
        assert_eq!(std::mem::offset_of!(AvatarVertex, uv), 24);
        assert_eq!(std::mem::offset_of!(AvatarVertex, color), 32);
        assert_eq!(std::mem::offset_of!(AvatarVertex, tex_layer), 48);
    }

    #[test]
    fn skinned_explorer_supports_all_animations_presets_hairstyles_and_options() {
        let base = AvatarRenderState {
            feet_pos: Vec3::new(12.0, 16.0, -4.0),
            body_yaw: 0.45,
            head_yaw: 0.72,
            head_pitch: -0.18,
            held_block: BlockId::LANTERN_POST,
            ..Default::default()
        };

        // Verify all 8 presets & all 7 hairstyles produce valid skinned meshes
        for &preset in SkinPreset::SELECTABLE {
            let mut skin = PlayerSkinConfig::default();
            skin.apply_preset(preset);
            let verts = build_animated_avatar(&AvatarRenderState {
                skin,
                elapsed_secs: 1.5,
                ..base.clone()
            });
            assert_valid_avatar_mesh(&verts, preset.label());
            assert!(
                verts.iter().any(|v| (v.tex_layer - TEX_LAYER_SKIN).abs() < 0.01),
                "Preset {:?} must emit skinned vertices (tex_layer == -1.0)",
                preset
            );
            assert!(
                verts.iter().any(|v| v.tex_layer >= -0.5),
                "Held LANTERN_POST must emit real 32x32 PBR textured vertices (tex_layer >= 0)"
            );
        }

        for &style in HairStyle::ALL {
            let mut skin = PlayerSkinConfig::default();
            skin.hair_style = style;
            let verts = build_animated_avatar(&AvatarRenderState {
                skin,
                held_block: BlockId::AIR,
                elapsed_secs: 1.5,
                ..base.clone()
            });
            assert_valid_avatar_mesh(&verts, style.label());
            assert!(
                verts.iter().all(|v| v.color[3] <= 0.0),
                "Bare explorer ({:?}) must contain ZERO emissive vertices for cave compliance",
                style
            );
        }

        // Verify scarf, backpack, glasses, and slim_arms toggles work cleanly!
        // Use `body_yaw = FRAC_PI_2` so local +X (left/right shoulders) maps straight to world +X!
        let aligned_yaw = std::f32::consts::FRAC_PI_2;
        let full = build_animated_avatar(&AvatarRenderState {
            body_yaw: aligned_yaw,
            head_yaw: aligned_yaw,
            held_block: BlockId::AIR,
            ..Default::default()
        });
        let no_scarf = build_animated_avatar(&AvatarRenderState {
            body_yaw: aligned_yaw,
            head_yaw: aligned_yaw,
            held_block: BlockId::AIR,
            skin: PlayerSkinConfig {
                show_scarf: false,
                ..Default::default()
            },
            ..Default::default()
        });
        assert!(no_scarf.len() < full.len(), "show_scarf=false must hide scarf geometry");

        let minimal = build_animated_avatar(&AvatarRenderState {
            body_yaw: aligned_yaw,
            head_yaw: aligned_yaw,
            held_block: BlockId::AIR,
            skin: PlayerSkinConfig {
                hair_style: HairStyle::None,
                show_scarf: false,
                scarf_color: ScarfColor::None,
                show_backpack: false,
                ..Default::default()
            },
            ..Default::default()
        });
        assert!(minimal.len() < no_scarf.len());

        let with_glasses = build_animated_avatar(&AvatarRenderState {
            body_yaw: aligned_yaw,
            head_yaw: aligned_yaw,
            held_block: BlockId::AIR,
            skin: PlayerSkinConfig {
                show_glasses: true,
                slim_arms: true,
                ..Default::default()
            },
            ..Default::default()
        });
        assert_valid_avatar_mesh(&with_glasses, "glasses_and_slim_arms");
        assert!(with_glasses.len() > full.len(), "3D glasses should emit rim/bridge geometry");

        // Verify slim_arms noticeably narrows arm x-extent relative to standard arms
        let std_max_x = full.iter().map(|v| v.pos[0].abs()).fold(0.0f32, f32::max);
        let slim_max_x = with_glasses.iter().map(|v| v.pos[0].abs()).fold(0.0f32, f32::max);
        assert!(
            slim_max_x < std_max_x - 0.02,
            "slim_arms should visibly slim outer arm silhouette (std={std_max_x:.4}, slim={slim_max_x:.4})"
        );

        // Verify blinking swaps head front UV onto `HEAD_BLINK_FACE` (x=0..8, y=0..8 -> u < 0.13, v < 0.13)
        let open_v = build_animated_avatar(&AvatarRenderState {
            elapsed_secs: 1.5,
            ..Default::default()
        });
        let blink_v = build_animated_avatar(&AvatarRenderState {
            elapsed_secs: 3.85 + 0.065,
            ..Default::default()
        });
        let has_blink_uv = |vs: &[AvatarVertex]| {
            vs.iter().any(|v| {
                (v.tex_layer - TEX_LAYER_SKIN).abs() < 0.01 && v.uv[0] < 0.125 && v.uv[1] < 0.125
            })
        };
        assert!(!has_blink_uv(&open_v), "Open-eye frame should not sample HEAD_BLINK_FACE");
        assert!(has_blink_uv(&blink_v), "Blink peak frame must sample HEAD_BLINK_FACE");

        // Verify 3D anatomical toggles: ears (omitted on Hooded), eyebrows (omitted on None/Visor),
        // and front bronze belt buckle (omitted on MinimalSolid)!
        let hooded = build_animated_avatar(&AvatarRenderState {
            body_yaw: aligned_yaw,
            head_yaw: aligned_yaw,
            held_block: BlockId::AIR,
            skin: PlayerSkinConfig {
                hair_style: HairStyle::Hooded,
                ..Default::default()
            },
            ..Default::default()
        });
        assert_valid_avatar_mesh(&hooded, "hooded_no_ears");

        let visor = build_animated_avatar(&AvatarRenderState {
            body_yaw: aligned_yaw,
            head_yaw: aligned_yaw,
            held_block: BlockId::AIR,
            skin: PlayerSkinConfig {
                eye_style: EyeStyle::Visor,
                ..Default::default()
            },
            ..Default::default()
        });
        assert!(visor.len() < full.len(), "EyeStyle::Visor must omit 3D eyebrows");

        let minimal_outfit = build_animated_avatar(&AvatarRenderState {
            body_yaw: aligned_yaw,
            head_yaw: aligned_yaw,
            held_block: BlockId::AIR,
            skin: PlayerSkinConfig {
                outfit_style: OutfitStyle::MinimalSolid,
                ..Default::default()
            },
            ..Default::default()
        });
        assert!(
            minimal_outfit.len() < full.len(),
            "OutfitStyle::MinimalSolid must omit 3D bronze belt buckle"
        );

        // Verify all Hypixel-style 3D FacialHairStyle & HeadgearStyle variants emit valid non-emissive meshes!
        for &fh in FacialHairStyle::ALL {
            let mut skin = PlayerSkinConfig::default();
            skin.facial_hair = fh;
            let v = build_animated_avatar(&AvatarRenderState {
                body_yaw: aligned_yaw,
                head_yaw: aligned_yaw,
                held_block: BlockId::AIR,
                skin,
                ..Default::default()
            });
            assert_valid_avatar_mesh(&v, fh.label());
            assert!(v.iter().all(|vx| vx.color[3] <= 0.0));
        }
        for &hg in HeadgearStyle::ALL {
            let mut skin = PlayerSkinConfig::default();
            skin.headgear = hg;
            let v = build_animated_avatar(&AvatarRenderState {
                body_yaw: aligned_yaw,
                head_yaw: aligned_yaw,
                held_block: BlockId::AIR,
                skin,
                ..Default::default()
            });
            assert_valid_avatar_mesh(&v, hg.label());
            assert!(v.iter().all(|vx| vx.color[3] <= 0.0));
            let min_y = v.iter().map(|vx| vx.pos[1]).fold(f32::INFINITY, f32::min);
            assert!(min_y >= -0.020 && min_y <= 0.020, "{hg:?}: boots drifted off y=0 (min_y={min_y:.4})");
        }

        // Verify frontal bangs on Windswept/ShortCrop/Spiky stay flush against the forehead (no visor horns!)
        for &style in &[HairStyle::Windswept, HairStyle::ShortCrop, HairStyle::Spiky] {
            let v = build_animated_avatar(&AvatarRenderState {
                body_yaw: aligned_yaw,
                head_yaw: aligned_yaw,
                held_block: BlockId::AIR,
                skin: PlayerSkinConfig {
                    hair_style: style,
                    show_glasses: false,
                    ..Default::default()
                },
                ..Default::default()
            });
            let head_max_z = v
                .iter()
                .filter(|vx| vx.pos[1] > 1.48)
                .map(|vx| vx.pos[2])
                .fold(f32::NEG_INFINITY, f32::max);
            assert!(
                head_max_z <= 0.258,
                "{style:?} forehead bangs must lie flush against the brow without protruding horns (max_z={head_max_z:.4})"
            );
        }

        // Verify ground contact for BOTH feet in contrapposto idle, sneak, and landing squash!
        for (label, st) in [
            ("idle_contrapposto_ground", AvatarRenderState { body_yaw: aligned_yaw, head_yaw: aligned_yaw, elapsed_secs: 1.0, ..Default::default() }),
            ("sneak_ground", AvatarRenderState { body_yaw: aligned_yaw, head_yaw: aligned_yaw, sneaking: true, elapsed_secs: 1.0, ..Default::default() }),
            ("squash_ground", AvatarRenderState { body_yaw: aligned_yaw, head_yaw: aligned_yaw, landing_squash: 1.0, elapsed_secs: 1.0, ..Default::default() }),
        ] {
            let v = build_animated_avatar(&st);
            assert_valid_avatar_mesh(&v, label);
            let min_y_left = v.iter().filter(|vx| vx.pos[0] > 0.0).map(|vx| vx.pos[1]).fold(f32::INFINITY, f32::min);
            let min_y_right = v.iter().filter(|vx| vx.pos[0] < 0.0).map(|vx| vx.pos[1]).fold(f32::INFINITY, f32::min);
            assert!(
                min_y_left >= -0.020 && min_y_left <= 0.020 && min_y_right >= -0.020 && min_y_right <= 0.020,
                "{label}: BOTH boot soles must rest cleanly on y=0 (left={min_y_left:.4}, right={min_y_right:.4})"
            );
        }

        // Verify swim & sprint-fly states produce valid finite animated geometry
        let swim_a = build_animated_avatar(&AvatarRenderState {
            in_water: true,
            swim_phase: 0.0,
            gait_blend: 1.0,
            ..Default::default()
        });
        let swim_b = build_animated_avatar(&AvatarRenderState {
            in_water: true,
            swim_phase: 1.6,
            gait_blend: 1.0,
            ..Default::default()
        });
        assert_valid_avatar_mesh(&swim_a, "swim_a");
        assert_valid_avatar_mesh(&swim_b, "swim_b");
        let fly = build_animated_avatar(&AvatarRenderState {
            flying: true,
            sprinting: true,
            gait_blend: 1.0,
            held_block: BlockId::AMBER_LANTERN,
            ..Default::default()
        });
        assert_valid_avatar_mesh(&fly, "fly_sprint");
    }

    #[test]
    fn first_person_empty_hand_blocks_lantern_composites_and_flora_all_use_real_textures() {
        // 1. Empty hand renders sculpted 5-finger skinned hand + bronze wrist rivets (zero PBR block layers!)
        let empty_hand = build_first_person_held_item(&FirstPersonItemState {
            eye_pos: Vec3::new(0.0, 18.0, 0.0),
            forward: Vec3::NEG_Z,
            held_block: BlockId::AIR,
            ..Default::default()
        });
        assert_valid_avatar_mesh(&empty_hand, "fp_empty_5finger_hand");
        assert!(empty_hand.iter().all(|v| v.tex_layer < -0.5), "Empty hand must not emit block tiles");
        assert!(
            empty_hand.iter().any(|v| (v.tex_layer - TEX_LAYER_SKIN).abs() < 0.01 && v.color[3].abs() < 0.001),
            "5-finger hand skin/palm/fingers must use natural TINT_MATTE (alpha == 0.0)"
        );
        assert!(
            empty_hand.iter().any(|v| (v.tex_layer - TEX_LAYER_SOLID).abs() < 0.01),
            "Wrist bracer must include 3D bronze rivet accents"
        );
        // Verify majority of skinned vertices (sleeve + cuff + palm + 5 digits) use TINT_MATTE, only bracer uses TINT_LEATHER!
        let skin_matte_n = empty_hand
            .iter()
            .filter(|v| (v.tex_layer - TEX_LAYER_SKIN).abs() < 0.01 && v.color[3].abs() < 0.001)
            .count();
        let skin_leather_n = empty_hand
            .iter()
            .filter(|v| (v.tex_layer - TEX_LAYER_SKIN).abs() < 0.01 && v.color[3] < -0.05)
            .count();
        assert_eq!(skin_leather_n, 36, "Only the short wrist bracer box (36 verts) should use TINT_LEATHER");
        assert!(skin_matte_n >= 600, "Sculpted 5-finger hand must emit >=600 matte skinned verts (got {skin_matte_n})");

        // 2. Every inventory item emits BOTH real 32x32 PBR textured vertices AND skinned hand vertices!
        let test_blocks = [
            BlockId::GRASS,
            BlockId::DIRT,
            BlockId::STONE,
            BlockId::WOOD,
            BlockId::AMBER_LANTERN,
            BlockId::BRANCH_CLUSTER,
            BlockId::WATER,
            BlockId::FOREST_PATH,
            BlockId::MOSSY_STONE,
            BlockId::GRASS_TUFT,
            BlockId::FERN,
            BlockId::BLUEBELL,
            BlockId::MUSHROOM,
            BlockId::CARVED_PILLAR,
            BlockId::LANTERN_POST,
            BlockId::TIMBER_BEAM,
            BlockId::STONE_SLAB,
            BlockId::MOSSY_PLINTH,
        ];
        for b in test_blocks {
            let verts = build_first_person_held_item(&FirstPersonItemState {
                eye_pos: Vec3::new(0.0, 18.0, 0.0),
                forward: Vec3::NEG_Z,
                held_block: b,
                ..Default::default()
            });
            assert_eq!(verts.len() % 3, 0);
            assert!(
                verts.iter().any(|v| v.tex_layer >= -0.5),
                "Held {:?} must emit real 32x32 PBR textured geometry (tex_layer >= 0)",
                b
            );
            assert!(
                verts.iter().any(|v| (v.tex_layer - TEX_LAYER_SKIN).abs() < 0.01),
                "Held {:?} must include the ergonomic skinned adventurer hand",
                b
            );
            if b == BlockId::GRASS {
                // Verify Grass uses GRASS_TOP (0), GRASS_SIDE (1), and DIRT (2)!
                assert!(verts.iter().any(|v| (v.tex_layer - tiles::GRASS_TOP as f32).abs() < 0.01));
                assert!(verts.iter().any(|v| (v.tex_layer - tiles::GRASS_SIDE as f32).abs() < 0.01));
                assert!(verts.iter().any(|v| (v.tex_layer - tiles::DIRT as f32).abs() < 0.01));
            }
            if b == BlockId::AMBER_LANTERN {
                assert!(verts.iter().any(|v| (v.tex_layer - tiles::AMBER_LANTERN as f32).abs() < 0.01));
            }
        }
    }

    #[test]
    fn camera_locked_ergonomic_hand_and_blocks_stay_bounded_and_visible_at_extreme_pitch() {
        let eye = Vec3::new(120.0, 210.0, -85.0);
        let tan_half_y = (39.0f32).to_radians().tan();
        let tan_half_x = tan_half_y * (16.0 / 9.0);

        for &pitch_deg in &[-89.0f32, -45.0, 0.0, 45.0, 89.0] {
            let pitch = pitch_deg.to_radians();
            let yaw = 0.75f32;
            let fwd = Vec3::new(
                pitch.cos() * yaw.cos(),
                pitch.sin(),
                pitch.cos() * yaw.sin(),
            )
            .normalize();
            let view = Mat4::look_at_rh(eye, eye + fwd, Vec3::Y);

            for &block in &[
                BlockId::AIR,
                BlockId::GRASS,
                BlockId::STONE_SLAB,
                BlockId::CARVED_PILLAR,
                BlockId::AMBER_LANTERN,
                BlockId::FERN,
            ] {
                let verts = build_first_person_held_item_locked(
                    &FirstPersonItemState {
                        eye_pos: Vec3::ZERO, // deliberately stale; must lock to `cam_eye`!
                        forward: fwd,
                        held_block: block,
                        gait_phase: 17.3,
                        gait_blend: 5.0,
                        swing_progress: 0.0,
                        elapsed_secs: 42.0,
                        equip_dip: 0.0,
                        skin: PlayerSkinConfig::default(),
                    },
                    eye,
                    view,
                );
                assert!(!verts.is_empty());

                let mut visible_hand_verts = 0usize;
                for v in &verts {
                    let pv = view.transform_point3(Vec3::from_array(v.pos));
                    assert!(pv.is_finite(), "Non-finite FP vertex ({block:?}) at {pitch_deg}°");
                    assert!(
                        pv.z < -0.22 && pv.z > -1.35,
                        "FP vertex drifted in depth (z={}) for {block:?} at {pitch_deg}°",
                        pv.z
                    );
                    assert!(
                        pv.x > -0.05 && pv.x < 0.92,
                        "FP vertex drifted horizontally (x={}) for {block:?} at {pitch_deg}°",
                        pv.x
                    );
                    assert!(
                        pv.y < 0.25 && pv.y > -0.92,
                        "FP vertex drifted vertically (y={}) for {block:?} at {pitch_deg}°",
                        pv.y
                    );
                    if (v.tex_layer - TEX_LAYER_SKIN).abs() < 0.01 {
                        let d = -pv.z;
                        let ndc_x = pv.x / (d * tan_half_x);
                        let ndc_y = pv.y / (d * tan_half_y);
                        if ndc_x >= 0.12 && ndc_x <= 0.99 && ndc_y >= -0.99 && ndc_y <= 0.10 {
                            visible_hand_verts += 1;
                        }
                    }
                }
                assert!(
                    visible_hand_verts >= 100,
                    "Skinned ergonomic hand must be clearly visible inside 78° FOV for {block:?} at {pitch_deg}° (got {visible_hand_verts} verts)"
                );
            }
        }

        // 1. Verify ZERO penetration of ALL 5 digits + palm + bracer into cubes, slabs & composites!
        let view0 = Mat4::look_at_rh(Vec3::ZERO, Vec3::NEG_Z, Vec3::Y);
        let item_pos0 = Vec3::NEG_Z * 0.68 + Vec3::X * 0.29 + Vec3::Y * -0.18;
        let basis0 = Mat4::from_translation(item_pos0);
        let item_xf0 = basis0
            * Mat4::from_rotation_y(-0.58)
            * Mat4::from_rotation_x(0.22)
            * Mat4::from_rotation_z(-0.06);
        let inv_item = item_xf0.inverse();
        let half_b = 0.255 * 0.5; // 0.1275m
        for &slim in &[false, true] {
            for &block in &[
                BlockId::GRASS,
                BlockId::STONE_SLAB,
                BlockId::CARVED_PILLAR,
                BlockId::MOSSY_PLINTH,
            ] {
                let mut skin = PlayerSkinConfig::default();
                skin.slim_arms = slim;
                let verts = build_first_person_held_item_locked(
                    &FirstPersonItemState {
                        held_block: block,
                        skin,
                        ..Default::default()
                    },
                    Vec3::ZERO,
                    view0,
                );
                assert_valid_avatar_mesh(&verts, "fp_cradle_block");
                let mut min_surface_dist = f32::INFINITY;
                for v in verts.iter().filter(|v| v.tex_layer < -0.5) {
                    let p = inv_item.transform_point3(Vec3::from_array(v.pos));
                    let inside_cube = p.x.abs() < (half_b - 0.001)
                        && p.y.abs() < (half_b - 0.001)
                        && p.z.abs() < (half_b - 0.001);
                    assert!(
                        !inside_cube,
                        "5-finger hand vertex (slim={slim}) penetrated held {block:?} interior at item-local {p:?} (half_b={half_b:.4})"
                    );
                    if block == BlockId::STONE_SLAB {
                        let over_slab_top = p.x.abs() < (half_b + 0.002)
                            && p.z.abs() < (half_b + 0.002)
                            && p.y > -0.008;
                        assert!(
                            !over_slab_top,
                            "5-finger hand vertex (slim={slim}) poked above Stone Slab top face (y<=0) at item-local {p:?}"
                        );
                    }
                    let q = p.abs() - Vec3::splat(half_b);
                    let dist = q.max(Vec3::ZERO).length();
                    min_surface_dist = min_surface_dist.min(dist);
                }
                assert!(
                    min_surface_dist < 0.020,
                    "Cradled hand (slim={slim}, {block:?}) drifted too far from block exterior (min_dist={min_surface_dist:.4}m)"
                );
            }
        }

        // 2. Verify AMBER_LANTERN warm glass stays 100% unobstructed by the upper-right forearm!
        let lantern_verts = build_first_person_held_item_locked(
            &FirstPersonItemState {
                held_block: BlockId::AMBER_LANTERN,
                ..Default::default()
            },
            Vec3::ZERO,
            view0,
        );
        assert_valid_avatar_mesh(&lantern_verts, "fp_amber_lantern");
        let glass_top_y = lantern_verts
            .iter()
            .filter(|v| (v.tex_layer - tiles::AMBER_LANTERN as f32).abs() < 0.01)
            .map(|v| v.pos[1])
            .fold(f32::NEG_INFINITY, f32::max);
        let glass_front_z = lantern_verts
            .iter()
            .filter(|v| (v.tex_layer - tiles::AMBER_LANTERN as f32).abs() < 0.01)
            .map(|v| v.pos[2])
            .fold(f32::NEG_INFINITY, f32::max);
        let glass_min_x = lantern_verts
            .iter()
            .filter(|v| (v.tex_layer - tiles::AMBER_LANTERN as f32).abs() < 0.01)
            .map(|v| v.pos[0])
            .fold(f32::INFINITY, f32::min);
        let glass_max_x = lantern_verts
            .iter()
            .filter(|v| (v.tex_layer - tiles::AMBER_LANTERN as f32).abs() < 0.01)
            .map(|v| v.pos[0])
            .fold(f32::NEG_INFINITY, f32::max);
        for v in lantern_verts.iter().filter(|v| (v.tex_layer - TEX_LAYER_SKIN).abs() < 0.01) {
            let blocks_glass = v.pos[1] < glass_top_y - 0.015
                && v.pos[0] > glass_min_x
                && v.pos[0] < glass_max_x
                && v.pos[2] > glass_front_z - 0.04;
            assert!(
                !blocks_glass,
                "Lantern forearm/hand occluded warm amber lantern glass at {:?} (glass top_y={glass_top_y:.3}, front_z={glass_front_z:.3})",
                v.pos
            );
        }

        // 3. Verify PinchStem flora lower stem passes cleanly between index & thumb (ZERO floating gap!)
        let fern_verts = build_first_person_held_item_locked(
            &FirstPersonItemState {
                held_block: BlockId::FERN,
                ..Default::default()
            },
            Vec3::ZERO,
            view0,
        );
        assert_valid_avatar_mesh(&fern_verts, "fp_pinch_fern");
        let hand_pos0 = Vec3::NEG_Z * 0.62 + Vec3::X * 0.31 + Vec3::Y * -0.24;
        let arm_xf0 = Mat4::from_translation(hand_pos0)
            * Mat4::from_rotation_y(0.48)
            * Mat4::from_rotation_x(0.28)
            * Mat4::from_rotation_z(1.26);
        let (idx_tip, th_tip) = fp_pinch_fingertips(arm_xf0, false);
        let pinch_gap = idx_tip.distance(th_tip);
        let pinch_pt = (idx_tip + th_tip) * 0.5;
        let min_flora_to_pinch = fern_verts
            .iter()
            .filter(|v| v.tex_layer >= -0.5)
            .map(|v| Vec3::from_array(v.pos).distance(pinch_pt))
            .fold(f32::INFINITY, f32::min);
        let min_hand_to_pinch = fern_verts
            .iter()
            .filter(|v| (v.tex_layer - TEX_LAYER_SKIN).abs() < 0.01)
            .map(|v| Vec3::from_array(v.pos).distance(pinch_pt))
            .fold(f32::INFINITY, f32::min);
        assert!(
            pinch_gap < 0.030 && min_hand_to_pinch < 0.020 && min_flora_to_pinch < 0.19,
            "Pinched flora stem must sit tightly between index & thumb tips (pinch_gap={pinch_gap:.4}, hand_dist={min_hand_to_pinch:.4}, flora_dist={min_flora_to_pinch:.4})"
        );
    }

    #[test]
    fn dropped_items_mesh_builds_single_stacks_composites_lanterns_and_flora() {
        let v1 = build_dropped_items_mesh(&[DroppedItemVisual {
            block: BlockId::STONE,
            count: 1,
            world_pos: Vec3::new(0.0, 16.25, 0.0),
            yaw_rad: 0.4,
            scale: 1.0,
            sky_light: 1.0,
        }]);
        let v8 = build_dropped_items_mesh(&[DroppedItemVisual {
            block: BlockId::STONE,
            count: 8,
            world_pos: Vec3::new(0.0, 16.25, 0.0),
            yaw_rad: 0.4,
            scale: 1.0,
            sky_light: 1.0,
        }]);
        let v24 = build_dropped_items_mesh(&[DroppedItemVisual {
            block: BlockId::STONE,
            count: 24,
            world_pos: Vec3::new(0.0, 16.25, 0.0),
            yaw_rad: 0.4,
            scale: 1.0,
            sky_light: 1.0,
        }]);
        let v64 = build_dropped_items_mesh(&[DroppedItemVisual {
            block: BlockId::STONE,
            count: 64,
            world_pos: Vec3::new(0.0, 16.25, 0.0),
            yaw_rad: 0.4,
            scale: 1.0,
            sky_light: 1.0,
        }]);
        assert_eq!(v1.len(), 36, "Single cube drop should emit 36 vertices");
        assert_eq!(v8.len(), 72, "Stack of 8 should emit 2 visual cubes (72 verts)");
        assert_eq!(v24.len(), 108, "Stack of 24 should emit 3 visual cubes (108 verts)");
        assert_eq!(v64.len(), 144, "Stack of 64 should emit 4 visual cubes (144 verts)");

        let mixed = build_dropped_items_mesh(&[
            DroppedItemVisual {
                block: BlockId::AMBER_LANTERN,
                count: 1,
                world_pos: Vec3::new(1.0, 16.25, 0.0),
                yaw_rad: 0.2,
                scale: 1.0,
                sky_light: 1.0,
            },
            DroppedItemVisual {
                block: BlockId::CARVED_PILLAR,
                count: 18,
                world_pos: Vec3::new(2.0, 16.25, 0.0),
                yaw_rad: 1.1,
                scale: 1.0,
                sky_light: 0.5,
            },
            DroppedItemVisual {
                block: BlockId::BLUEBELL,
                count: 3,
                world_pos: Vec3::new(3.0, 16.25, 0.0),
                yaw_rad: 2.0,
                scale: 1.0,
                sky_light: 0.0,
            },
        ]);
        assert!(!mixed.is_empty());
        assert_eq!(mixed.len() % 3, 0);
        assert!(mixed.len() <= DROPPED_ITEM_MAX_VERTICES);
        for v in &mixed {
            assert!(v.pos.iter().all(|c| c.is_finite()));
            assert!(v.normal.iter().all(|c| c.is_finite()));
        }
    }
}
