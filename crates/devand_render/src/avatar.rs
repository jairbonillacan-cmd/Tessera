use bytemuck::{Pod, Zeroable};
use devand_voxel::block::tiles;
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
///   head look tracking, right-arm break/place swing, and real 1:1-proportioned 3D held items in hand!
pub fn build_animated_avatar(s: &AvatarRenderState) -> Vec<AvatarVertex> {
    let mut out = Vec::with_capacity(1600);

    // Coordinate convention: local character +Z is FORWARD, +Y is UP, +X is LEFT.
    let body_rot_y = Mat4::from_rotation_y(std::f32::consts::FRAC_PI_2 - s.body_yaw);

    let breathe = (s.elapsed_secs * 2.4).sin();
    let walk_bob = if s.flying {
        (s.elapsed_secs * 2.8).sin() * 0.055
    } else {
        (s.gait_phase * 2.0).sin().abs() * 0.055 * s.gait_blend.min(1.2) * (1.0 - s.air_blend)
    };
    let crouch_drop = if s.sneaking { -0.22 } else { 0.0 };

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

    // Articulated Legs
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
        push_box(&mut out, leg_xf, Vec3::new(-0.095, -0.50, -0.095), Vec3::new(0.095, 0.02, 0.095), trouser_col);
        push_box(&mut out, leg_xf, Vec3::new(-0.102, -0.68, -0.105), Vec3::new(0.102, -0.49, 0.125), boot_col);
        push_box(&mut out, leg_xf, Vec3::new(-0.105, -0.72, -0.110), Vec3::new(0.105, -0.67, 0.132), boot_sole);
    }

    // Torso, Belt, Backpack & Fluttering Amber Scarf
    let torso_xf = root
        * Mat4::from_translation(Vec3::new(0.0, hip_y, 0.0))
        * Mat4::from_rotation_x(torso_lean);

    let tunic_col = [0.055, 0.340, 0.245, 0.0];
    let tunic_trim = [0.038, 0.240, 0.180, 0.0];
    push_box(&mut out, torso_xf, Vec3::new(-0.21, 0.0, -0.12), Vec3::new(0.21, 0.58 + breathe * 0.008, 0.12), tunic_col);
    push_box(&mut out, torso_xf, Vec3::new(-0.07, 0.16, 0.115), Vec3::new(0.07, 0.54, 0.135), tunic_trim);
    push_box(&mut out, torso_xf, Vec3::new(-0.222, 0.04, -0.132), Vec3::new(0.222, 0.13, 0.132), [0.180, 0.105, 0.055, 0.0]);
    push_box(&mut out, torso_xf, Vec3::new(-0.055, 0.035, 0.128), Vec3::new(0.055, 0.135, 0.148), [0.880, 0.620, 0.120, 0.0]);

    let scarf_col = [0.860, 0.440, 0.055, 0.0];
    let scarf_tip = [0.960, 0.620, 0.120, 0.0];
    push_box(&mut out, torso_xf, Vec3::new(-0.235, 0.50, -0.145), Vec3::new(0.235, 0.61, 0.155), scarf_col);
    let flutter = 0.28
        + s.gait_blend * 0.42
        + if s.flying { 0.55 } else { 0.0 }
        + (s.elapsed_secs * (4.2 + s.gait_blend * 4.0)).sin() * (0.10 + 0.10 * s.gait_blend);
    let scarf_xf = torso_xf
        * Mat4::from_translation(Vec3::new(-0.06, 0.54, -0.14))
        * Mat4::from_rotation_x(-flutter);
    push_box(&mut out, scarf_xf, Vec3::new(-0.075, -0.34, -0.025), Vec3::new(0.075, 0.02, 0.025), scarf_col);
    push_box(&mut out, scarf_xf, Vec3::new(-0.075, -0.44, -0.025), Vec3::new(0.075, -0.34, 0.025), scarf_tip);

    push_box(&mut out, torso_xf, Vec3::new(-0.16, 0.12, -0.26), Vec3::new(0.16, 0.50, -0.12), [0.260, 0.165, 0.092, 0.0]);
    push_box(&mut out, torso_xf, Vec3::new(-0.17, 0.42, -0.27), Vec3::new(0.17, 0.52, -0.13), [0.340, 0.220, 0.118, 0.0]);
    push_box(&mut out, torso_xf, Vec3::new(0.06, 0.16, -0.295), Vec3::new(0.13, 0.24, -0.245), [0.98, 0.68, 0.18, 0.75]);

    // Expressive Articulated Head
    let rel_head_yaw = wrap_angle(s.head_yaw - s.body_yaw).clamp(-1.15, 1.15);
    let head_xf = torso_xf
        * Mat4::from_translation(Vec3::new(0.0, 0.60, 0.0))
        * Mat4::from_rotation_x(-torso_lean * 0.75)
        * Mat4::from_rotation_y(-rel_head_yaw)
        * Mat4::from_rotation_x(-s.head_pitch * 0.85);

    let skin_col = [0.600, 0.410, 0.295, 0.0];
    let hair_col = [0.095, 0.062, 0.044, 0.0];
    let eye_white = [0.88, 0.90, 0.94, 0.0];
    let eye_pupil = [0.03, 0.14, 0.12, 0.0];

    push_box(&mut out, head_xf, Vec3::new(-0.20, 0.0, -0.20), Vec3::new(0.20, 0.40, 0.20), skin_col);
    push_box(&mut out, head_xf, Vec3::new(-0.218, 0.29, -0.218), Vec3::new(0.218, 0.43, 0.218), hair_col);
    push_box(&mut out, head_xf, Vec3::new(-0.218, 0.06, -0.218), Vec3::new(0.218, 0.30, -0.14), hair_col);
    push_box(&mut out, head_xf, Vec3::new(-0.216, 0.14, -0.16), Vec3::new(-0.18, 0.30, 0.04), hair_col);
    push_box(&mut out, head_xf, Vec3::new(0.18, 0.14, -0.16), Vec3::new(0.216, 0.30, 0.04), hair_col);
    push_box(&mut out, head_xf, Vec3::new(-0.16, 0.25, 0.195), Vec3::new(0.08, 0.32, 0.228), hair_col);
    push_box(&mut out, head_xf, Vec3::new(-0.224, 0.285, -0.224), Vec3::new(0.224, 0.335, 0.224), [0.24, 0.14, 0.07, 0.0]);
    push_box(&mut out, head_xf, Vec3::new(-0.13, 0.28, 0.212), Vec3::new(-0.025, 0.355, 0.248), [0.92, 0.68, 0.20, 0.35]);
    push_box(&mut out, head_xf, Vec3::new(0.025, 0.28, 0.212), Vec3::new(0.13, 0.355, 0.248), [0.92, 0.68, 0.20, 0.35]);

    for &ex in &[-0.085f32, 0.085f32] {
        push_box(&mut out, head_xf, Vec3::new(ex - 0.048, 0.145, 0.196), Vec3::new(ex + 0.048, 0.215, 0.209), eye_white);
        let px = ex * 0.86;
        push_box(&mut out, head_xf, Vec3::new(px - 0.028, 0.148, 0.202), Vec3::new(px + 0.028, 0.210, 0.214), eye_pupil);
        push_box(&mut out, head_xf, Vec3::new(ex - 0.052, 0.225, 0.198), Vec3::new(ex + 0.052, 0.248, 0.212), hair_col);
    }

    // Articulated Left & Right Arms + 1:1-Proportioned Held Object in Right Hand
    let idle_sway = breathe * 0.045;
    let arm_walk = -stride * 0.85;
    let air_arm_raise = if s.flying { -0.22 } else { s.air_blend * 0.35 };
    let swing_t = s.swing_progress.clamp(0.0, 1.0);
    let swing_angle = (swing_t * std::f32::consts::PI).sin() * 1.35;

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
        push_box(&mut out, arm_xf, Vec3::new(-0.075, -0.34, -0.075), Vec3::new(0.075, 0.05, 0.075), tunic_col);
        push_box(&mut out, arm_xf, Vec3::new(-0.070, -0.46, -0.070), Vec3::new(0.070, -0.33, 0.070), skin_col);
        push_box(&mut out, arm_xf, Vec3::new(-0.078, -0.57, -0.078), Vec3::new(0.078, -0.44, 0.078), glove_col);
    }

    if !s.held_block.is_air() {
        let item_xf = right_arm_xf
            * Mat4::from_translation(Vec3::new(0.0, -0.56, 0.18))
            * Mat4::from_rotation_x(0.32)
            * Mat4::from_rotation_y(0.45);
        // Normalized 1.0m block space scaled to crisp 0.36m explorer hand scale
        push_held_item_geometry(&mut out, item_xf, s.held_block, 0.36);
    }

    out
}

/// Snapshot for rendering a camera-locked First-Person 3D held object in the lower-right foreground.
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

/// Builds a strictly camera-locked First-Person 3D held object anchored to the exact orthonormal
/// camera view matrix (`cam_view`) so:
/// - Looking straight up/down (`±89°`) NEVER flips or snaps the held object (zero gimbal singularity!).
/// - Sprinting/flying at 40 m/s or spamming rapid break/place clicks NEVER drifts or launches the
///   object off-screen (tightly clamped bob `<= 0.018 m` and bounded swing arc `<= 0.13 m`).
/// - Every block, lantern, composite architectural piece, slab, and flora specimen shares exact
///   **1:1 real-world relative proportions** (1m cube = `1.0 × 1.0 × 1.0`, slab = `1.0 × 0.5 × 1.0`, etc.)!
pub fn build_first_person_held_item_locked(
    s: &FirstPersonItemState,
    cam_eye: Vec3,
    cam_view: Mat4,
) -> Vec<AvatarVertex> {
    if s.held_block.is_air() {
        return Vec::new();
    }
    // Extract exact orthonormal camera basis straight from `camera.view` rows (zero cross-product singularity!)
    let cam_right = cam_view.row(0).truncate().normalize_or_zero();
    let cam_up = cam_view.row(1).truncate().normalize_or_zero();
    let cam_forward = (-cam_view.row(2).truncate()).normalize_or_zero();

    build_first_person_item_in_basis(s, cam_eye, cam_right, cam_up, cam_forward)
}

/// Backwards-compatible wrapper using a stable fallback basis when `camera.view` is unavailable.
pub fn build_first_person_held_item(s: &FirstPersonItemState) -> Vec<AvatarVertex> {
    if s.held_block.is_air() {
        return Vec::new();
    }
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
    let mut out = Vec::with_capacity(960);

    // Strictly bounded walk bob (<= 0.018 m even at 40 m/s sprint-flight!) and smooth bounded swing arc!
    let bob_blend = s.gait_blend.clamp(0.0, 1.0);
    let bob_x = (s.gait_phase.cos() * 0.012 * bob_blend).clamp(-0.018, 0.018);
    let bob_y = (((s.gait_phase * 2.0).sin().abs() * -0.010 * bob_blend)
        + (s.elapsed_secs * 2.0).sin() * 0.004)
        .clamp(-0.018, 0.018);

    let swing_t = s.swing_progress.clamp(0.0, 1.0);
    let swing = (swing_t * std::f32::consts::PI).sin().clamp(0.0, 1.0);
    let swing_curve = swing * swing * (3.0 - 2.0 * swing); // silky C1 ease-in/out

    // Comfortable foreground camera-space anchor (~0.74 m in front of eye with true 1:1-proportioned
    // `0.34 m` viewmodel scale -> reads as a solid full-sized real block, rendered in viewmodel depth
    // range `[0.0..0.05]` so it NEVER clips walls even inside tight 1-block caves!)
    let item_pos = eye_pos
        + fwd * (0.74 - swing_curve * 0.085)
        + right * (0.45 + bob_x - swing_curve * 0.075)
        + up * (-0.36 + bob_y - swing_curve * 0.032);

    let basis = Mat4::from_cols(
        right.extend(0.0),
        up.extend(0.0),
        (-fwd).extend(0.0),
        item_pos.extend(1.0),
    );
    let item_xf = basis
        * Mat4::from_rotation_y(-0.56 + swing_curve * 0.36)
        * Mat4::from_rotation_x(0.20 - swing_curve * 0.54)
        * Mat4::from_rotation_z(-0.05 + swing_curve * 0.14);

    // Every item is authored in exact 1:1 normalized 1.0-meter block coordinates (`[-0.5..+0.5]`),
    // scaled uniformly so full blocks, half-slabs, pillars, lanterns & flora show true relative sizes!
    push_held_item_geometry(&mut out, item_xf, s.held_block, 0.34);
    out
}

#[inline]
fn srgb_u8_to_lin(c: u8) -> f32 {
    (c as f32 / 255.0).powf(2.2)
}

#[inline]
fn scale_rgb(col: [f32; 4], factor: f32) -> [f32; 4] {
    [
        (col[0] * factor).max(0.0),
        (col[1] * factor).max(0.0),
        (col[2] * factor).max(0.0),
        col[3],
    ]
}

/// Emits a detailed 3D model authored in exact **1:1 real-world block coordinates (`[-0.5..+0.5]`)**
/// so every full block (`1.0m`), half-slab (`0.5m`), pillar, lantern post, crossbeam, lantern,
/// water cube, and flora specimen displays accurate real-world proportions!
fn push_held_item_geometry(
    out: &mut Vec<AvatarVertex>,
    item_xf: Mat4,
    block: BlockId,
    scale: f32,
) {
    let def = block.def();
    let key = def.key;
    let s = scale;
    let hud_lin = [
        srgb_u8_to_lin(def.hud_rgb[0]),
        srgb_u8_to_lin(def.hud_rgb[1]),
        srgb_u8_to_lin(def.hud_rgb[2]),
        0.0,
    ];

    // 1. Sculpted Architectural Composite Blocks (exact 1:1 match to world placed geometry!)
    if key.contains("lantern_post") {
        build_3d_lantern_post(out, item_xf, s);
        return;
    }
    if key.contains("carved_pillar") || key.contains("pillar") {
        build_3d_carved_pillar(out, item_xf, s);
        return;
    }
    if key.contains("timber_beam") || key.contains("beam") {
        build_3d_timber_beam(out, item_xf, s);
        return;
    }
    if key.contains("stone_slab") || key.contains("slab") {
        build_3d_stone_slab(out, item_xf, s);
        return;
    }
    if key.contains("mossy_plinth") || key.contains("plinth") {
        build_3d_mossy_plinth(out, item_xf, s);
        return;
    }

    // 2. AMBER LANTERN: exact 1:1 full-block iron-caged leaded-glass lantern!
    if block == BlockId::AMBER_LANTERN || key.contains("lantern") {
        build_3d_lantern_full(out, item_xf, s);
        return;
    }

    // 3. CLEAR WATER: 1:1 crystalline turquoise water cube (recessed 0.86m water height!)
    if block == BlockId::WATER || key == "water" {
        build_3d_water_block(out, item_xf, s);
        return;
    }

    // 4. FLORA & BOTANICAL 3D SPECIMENS (exact real proportions relative to 1m block!)
    if key.contains("mushroom") || def.tile_top == tiles::FLORA_MUSHROOM {
        build_3d_mushroom(out, item_xf, s);
        return;
    }
    if key.contains("bluebell") || key.contains("flower") || def.tile_top == tiles::FLORA_BLUEBELL {
        build_3d_bluebell(out, item_xf, s);
        return;
    }
    if key.contains("fern") || def.tile_top == tiles::FLORA_FERN {
        build_3d_fern(out, item_xf, s);
        return;
    }
    if key.contains("tuft")
        || key.contains("tall_grass")
        || def.tile_top == tiles::FLORA_GRASS_TUFT
    {
        build_3d_grass_tuft(out, item_xf, s);
        return;
    }
    if block == BlockId::BRANCH_CLUSTER || key.contains("sapling") || key.contains("branch") {
        build_3d_sapling_branch(out, item_xf, s, hud_lin);
        return;
    }

    // 5. FULL 1.0 x 1.0 x 1.0 VOXEL BLOCKS
    if block == BlockId::GRASS || key == "grass" {
        build_3d_grass_block(out, item_xf, s);
    } else if block == BlockId::DIRT || key == "dirt" {
        build_3d_dirt_block(out, item_xf, s);
    } else if block == BlockId::FOREST_PATH || key.contains("path") {
        build_3d_forest_path_block(out, item_xf, s);
    } else if block == BlockId::MOSSY_STONE || key.contains("mossy") {
        build_3d_stone_block(out, item_xf, s, true);
    } else if block == BlockId::STONE || key == "stone" || key.contains("brick") {
        build_3d_stone_block(out, item_xf, s, false);
    } else if key.contains("plank") {
        build_3d_planks_block(out, item_xf, s, hud_lin);
    } else if block == BlockId::WOOD || key.contains("log") || key.contains("wood") {
        build_3d_oak_log_block(out, item_xf, s);
    } else if key.contains("leaf") || key.contains("leaves") || key.contains("needle") {
        build_3d_leaves_block(out, item_xf, s, hud_lin);
    } else {
        let emissive = if def.emission[0] + def.emission[1] + def.emission[2] > 0.05 {
            0.85
        } else {
            0.0
        };
        let core = [hud_lin[0], hud_lin[1], hud_lin[2], emissive];
        build_3d_beveled_block(out, item_xf, s, core);
    }
}

// =========================================================================
// 1:1 Sculpted Architectural Composite Blocks (`[-0.5..+0.5]` = 1.0 meter)
// =========================================================================

fn build_3d_carved_pillar(out: &mut Vec<AvatarVertex>, xf: Mat4, s: f32) {
    let mortar = [0.068, 0.075, 0.085, 0.0];
    let stone_a = [0.195, 0.208, 0.226, 0.0];
    let stone_b = [0.162, 0.175, 0.192, 0.0];
    let stone_hi = [0.232, 0.242, 0.258, 0.0];

    // Broad stepped plinth base (1.0 x 0.18 x 1.0 -> 0.78 x 0.12)
    push_shaded_box(out, xf, Vec3::new(-0.46, -0.50, -0.46) * s, Vec3::new(0.46, -0.34, 0.46) * s, stone_b);
    push_shaded_box(out, xf, Vec3::new(-0.37, -0.34, -0.37) * s, Vec3::new(0.37, -0.24, 0.37) * s, stone_a);
    // Fluted core shaft with carved vertical corner ribs
    push_shaded_box(out, xf, Vec3::new(-0.26, -0.24, -0.26) * s, Vec3::new(0.26, 0.24, 0.26) * s, mortar);
    push_shaded_box(out, xf, Vec3::new(-0.30, -0.24, -0.18) * s, Vec3::new(0.30, 0.24, 0.18) * s, stone_a);
    push_shaded_box(out, xf, Vec3::new(-0.18, -0.24, -0.30) * s, Vec3::new(0.18, 0.24, 0.30) * s, stone_a);
    // Stepped architectural capital crown
    push_shaded_box(out, xf, Vec3::new(-0.38, 0.24, -0.38) * s, Vec3::new(0.38, 0.35, 0.38) * s, stone_a);
    push_shaded_box(out, xf, Vec3::new(-0.48, 0.35, -0.48) * s, Vec3::new(0.48, 0.50, 0.48) * s, stone_hi);
}

fn build_3d_lantern_post(out: &mut Vec<AvatarVertex>, xf: Mat4, s: f32) {
    let stone_base = [0.160, 0.174, 0.190, 0.0];
    let stone_cap = [0.215, 0.228, 0.244, 0.0];
    let iron = [0.032, 0.038, 0.048, 0.0];
    let amber_core = [1.0, 0.54, 0.12, 0.96];
    let amber_heart = [1.0, 0.82, 0.32, 1.0];

    // Heavy stone base pedestal + vertical post
    push_shaded_box(out, xf, Vec3::new(-0.42, -0.50, -0.42) * s, Vec3::new(0.42, -0.32, 0.42) * s, stone_base);
    push_shaded_box(out, xf, Vec3::new(-0.22, -0.32, -0.22) * s, Vec3::new(0.22, -0.02, 0.22) * s, stone_cap);
    push_shaded_box(out, xf, Vec3::new(-0.34, -0.02, -0.34) * s, Vec3::new(0.34, 0.06, 0.34) * s, iron);

    // Sculpted glowing lantern housing + 4 iron corner struts
    for &(cx, cz) in &[(-0.26, -0.26), (0.26, -0.26), (-0.26, 0.26), (0.26, 0.26)] {
        push_box(out, xf, Vec3::new(cx - 0.045, 0.05, cz - 0.045) * s, Vec3::new(cx + 0.045, 0.36, cz + 0.045) * s, iron);
    }
    push_box(out, xf, Vec3::new(-0.21, 0.06, -0.21) * s, Vec3::new(0.21, 0.35, 0.21) * s, amber_core);
    push_box(out, xf, Vec3::new(-0.12, 0.12, -0.23) * s, Vec3::new(0.12, 0.29, 0.23) * s, amber_heart);
    push_box(out, xf, Vec3::new(-0.23, 0.12, -0.12) * s, Vec3::new(0.23, 0.29, 0.12) * s, amber_heart);

    // Overhanging carved stone pagoda hood
    push_shaded_box(out, xf, Vec3::new(-0.46, 0.35, -0.46) * s, Vec3::new(0.46, 0.44, 0.46) * s, stone_cap);
    push_shaded_box(out, xf, Vec3::new(-0.26, 0.44, -0.26) * s, Vec3::new(0.26, 0.50, 0.26) * s, stone_base);
}

fn build_3d_timber_beam(out: &mut Vec<AvatarVertex>, xf: Mat4, s: f32) {
    let oak_dark = [0.115, 0.068, 0.036, 0.0];
    let oak_mid = [0.195, 0.122, 0.064, 0.0];
    let oak_end = [0.340, 0.225, 0.112, 0.0];
    let iron = [0.036, 0.040, 0.050, 0.0];

    // Main horizontal carved oak crossbeam spanning full 1.0m width
    push_shaded_box(out, xf, Vec3::new(-0.50, 0.04, -0.22) * s, Vec3::new(0.50, 0.46, 0.22) * s, oak_mid);
    push_box(out, xf, Vec3::new(-0.505, 0.09, -0.17) * s, Vec3::new(0.505, 0.41, 0.17) * s, oak_end);
    // Forged iron reinforcing bands
    push_box(out, xf, Vec3::new(-0.32, 0.02, -0.24) * s, Vec3::new(-0.24, 0.48, 0.24) * s, iron);
    push_box(out, xf, Vec3::new(0.24, 0.02, -0.24) * s, Vec3::new(0.32, 0.48, 0.24) * s, iron);
    // Sturdy carved support brackets underneath both ends
    push_shaded_box(out, xf, Vec3::new(-0.48, -0.34, -0.18) * s, Vec3::new(-0.28, 0.06, 0.18) * s, oak_dark);
    push_shaded_box(out, xf, Vec3::new(0.28, -0.34, -0.18) * s, Vec3::new(0.48, 0.06, 0.18) * s, oak_dark);
    push_shaded_box(out, xf, Vec3::new(-0.30, -0.18, -0.16) * s, Vec3::new(-0.14, 0.05, 0.16) * s, oak_mid);
    push_shaded_box(out, xf, Vec3::new(0.14, -0.18, -0.16) * s, Vec3::new(0.30, 0.05, 0.16) * s, oak_mid);
}

fn build_3d_stone_slab(out: &mut Vec<AvatarVertex>, xf: Mat4, s: f32) {
    // True 1:1 half-height (0.50m tall, 1.0m wide/deep) carved ashlar stone slab!
    let mortar = [0.065, 0.072, 0.082, 0.0];
    let stone_a = [0.198, 0.212, 0.230, 0.0];
    let stone_b = [0.165, 0.178, 0.195, 0.0];
    let stone_hi = [0.232, 0.244, 0.260, 0.0];

    push_box(out, xf, Vec3::new(-0.46, -0.50, -0.46) * s, Vec3::new(0.46, -0.02, 0.46) * s, mortar);
    push_shaded_box(out, xf, Vec3::new(-0.50, -0.50, -0.50) * s, Vec3::new(0.04, -0.04, 0.50) * s, stone_b);
    push_shaded_box(out, xf, Vec3::new(0.08, -0.50, -0.50) * s, Vec3::new(0.50, -0.04, 0.50) * s, stone_a);
    // Crisp beveled upper slab surface sitting at exact Y = 0.0 (half block height!)
    push_shaded_box(out, xf, Vec3::new(-0.47, -0.06, -0.47) * s, Vec3::new(0.47, 0.00, 0.47) * s, stone_hi);
}

fn build_3d_mossy_plinth(out: &mut Vec<AvatarVertex>, xf: Mat4, s: f32) {
    let stone_a = [0.182, 0.196, 0.212, 0.0];
    let stone_b = [0.148, 0.162, 0.176, 0.0];
    let moss_main = [0.072, 0.228, 0.066, 0.0];
    let moss_hi = [0.115, 0.300, 0.084, 0.0];

    // Heavy tiered stone ruin plinth
    push_shaded_box(out, xf, Vec3::new(-0.50, -0.50, -0.50) * s, Vec3::new(0.50, -0.14, 0.50) * s, stone_b);
    push_shaded_box(out, xf, Vec3::new(-0.39, -0.14, -0.39) * s, Vec3::new(0.39, 0.28, 0.39) * s, stone_a);
    push_shaded_box(out, xf, Vec3::new(-0.44, 0.28, -0.44) * s, Vec3::new(0.44, 0.44, 0.44) * s, stone_a);
    // Lush draped moss cap & creeping side vines
    push_shaded_box(out, xf, Vec3::new(-0.46, 0.42, -0.46) * s, Vec3::new(0.46, 0.50, 0.46) * s, moss_main);
    push_box(out, xf, Vec3::new(-0.34, 0.48, -0.28) * s, Vec3::new(0.28, 0.53, 0.34) * s, moss_hi);
    push_box(out, xf, Vec3::new(-0.46, 0.14, 0.10) * s, Vec3::new(0.08, 0.44, 0.47) * s, moss_main);
    push_box(out, xf, Vec3::new(0.14, -0.22, -0.51) * s, Vec3::new(0.51, -0.06, -0.08) * s, moss_main);
}

// =========================================================================
// Full 1.0m Voxel Blocks & Amber Lantern (`[-0.5..+0.5]` = 1.0 meter)
// =========================================================================

fn build_3d_lantern_full(out: &mut Vec<AvatarVertex>, xf: Mat4, s: f32) {
    // 1:1 full-block wrought-iron & leaded-glass Amber Lantern matching placed world block!
    let iron = [0.028, 0.032, 0.042, 0.0];
    let iron_hi = [0.058, 0.066, 0.080, 0.0];
    let brass = [0.46, 0.31, 0.11, 0.0];
    let amber_outer = [1.0, 0.46, 0.08, 0.90];
    let amber_heart = [1.0, 0.80, 0.30, 1.0];

    // Full 1.0m base & top wrought-iron frames
    push_shaded_box(out, xf, Vec3::new(-0.50, -0.50, -0.50) * s, Vec3::new(0.50, -0.37, 0.50) * s, iron);
    push_shaded_box(out, xf, Vec3::new(-0.50, 0.37, -0.50) * s, Vec3::new(0.50, 0.50, 0.50) * s, iron);
    // 4 stout corner iron pillars
    for &(cx, cz) in &[(-0.43, -0.43), (0.43, -0.43), (-0.43, 0.43), (0.43, 0.43)] {
        push_box(out, xf, Vec3::new(cx - 0.07, -0.38, cz - 0.07) * s, Vec3::new(cx + 0.07, 0.38, cz + 0.07) * s, iron);
    }
    // Leaded-bronze cross mullions matching the 32x32 Amber Lantern texture!
    push_box(out, xf, Vec3::new(-0.45, -0.03, -0.45) * s, Vec3::new(0.45, 0.03, -0.37) * s, brass);
    push_box(out, xf, Vec3::new(-0.45, -0.03, 0.37) * s, Vec3::new(0.45, 0.03, 0.45) * s, brass);
    push_box(out, xf, Vec3::new(-0.45, -0.03, -0.39) * s, Vec3::new(-0.37, 0.03, 0.39) * s, brass);
    push_box(out, xf, Vec3::new(0.37, -0.03, -0.39) * s, Vec3::new(0.45, 0.03, 0.39) * s, brass);
    // Top subtle bronze collar & ring cap
    push_box(out, xf, Vec3::new(-0.26, 0.50, -0.26) * s, Vec3::new(0.26, 0.55, 0.26) * s, iron_hi);

    // Blazing HDR molten-amber crystal core
    push_box(out, xf, Vec3::new(-0.38, -0.37, -0.38) * s, Vec3::new(0.38, 0.37, 0.38) * s, amber_outer);
    push_box(out, xf, Vec3::new(-0.20, -0.22, -0.40) * s, Vec3::new(0.20, 0.22, 0.40) * s, amber_heart);
    push_box(out, xf, Vec3::new(-0.40, -0.22, -0.20) * s, Vec3::new(0.40, 0.22, 0.20) * s, amber_heart);
}

fn build_3d_grass_block(out: &mut Vec<AvatarVertex>, xf: Mat4, s: f32) {
    let loam_deep = [0.105, 0.056, 0.028, 0.0];
    let loam_mid = [0.155, 0.086, 0.042, 0.0];
    let pebble = [0.20, 0.19, 0.17, 0.0];
    let turf_main = [0.082, 0.245, 0.054, 0.0];
    let turf_hi = [0.125, 0.315, 0.072, 0.0];
    let turf_edge = [0.062, 0.195, 0.044, 0.0];

    push_shaded_box(out, xf, Vec3::new(-0.48, -0.50, -0.48) * s, Vec3::new(0.48, -0.14, 0.48) * s, loam_deep);
    push_shaded_box(out, xf, Vec3::new(-0.49, -0.15, -0.49) * s, Vec3::new(0.49, 0.20, 0.49) * s, loam_mid);
    push_box(out, xf, Vec3::new(-0.26, -0.28, 0.47) * s, Vec3::new(-0.08, -0.14, 0.51) * s, pebble);
    push_box(out, xf, Vec3::new(0.47, -0.34, -0.16) * s, Vec3::new(0.51, -0.20, 0.04) * s, pebble);

    // Full 1.0m turf crown with crisp organic fringe drips
    push_shaded_box(out, xf, Vec3::new(-0.50, 0.19, -0.50) * s, Vec3::new(0.50, 0.50, 0.50) * s, turf_main);
    push_box(out, xf, Vec3::new(-0.38, 0.49, -0.36) * s, Vec3::new(0.36, 0.525, 0.38) * s, turf_hi);
    push_box(out, xf, Vec3::new(-0.42, 0.06, 0.48) * s, Vec3::new(-0.16, 0.21, 0.515) * s, turf_edge);
    push_box(out, xf, Vec3::new(0.08, 0.10, 0.48) * s, Vec3::new(0.34, 0.21, 0.515) * s, turf_edge);
    push_box(out, xf, Vec3::new(0.48, 0.07, -0.34) * s, Vec3::new(0.515, 0.21, -0.04) * s, turf_edge);
    push_box(out, xf, Vec3::new(-0.515, 0.09, 0.04) * s, Vec3::new(-0.48, 0.21, 0.32) * s, turf_edge);
}

fn build_3d_dirt_block(out: &mut Vec<AvatarVertex>, xf: Mat4, s: f32) {
    let deep = [0.098, 0.054, 0.028, 0.0];
    let mid = [0.148, 0.082, 0.042, 0.0];
    let light = [0.195, 0.115, 0.060, 0.0];
    let pebble = [0.21, 0.20, 0.19, 0.0];

    push_shaded_box(out, xf, Vec3::splat(-0.47 * s), Vec3::splat(0.47 * s), deep);
    push_shaded_box(out, xf, Vec3::new(-0.50, -0.49, -0.50) * s, Vec3::new(0.50, -0.06, 0.50) * s, mid);
    push_shaded_box(out, xf, Vec3::new(-0.50, 0.02, -0.50) * s, Vec3::new(0.50, 0.49, 0.50) * s, mid);
    push_box(out, xf, Vec3::new(-0.40, 0.47, -0.40) * s, Vec3::new(0.40, 0.515, 0.40) * s, light);
    push_box(out, xf, Vec3::new(-0.30, -0.24, 0.48) * s, Vec3::new(-0.10, -0.08, 0.52) * s, pebble);
    push_box(out, xf, Vec3::new(0.10, 0.12, 0.48) * s, Vec3::new(0.30, 0.28, 0.52) * s, light);
}

fn build_3d_forest_path_block(out: &mut Vec<AvatarVertex>, xf: Mat4, s: f32) {
    let soil = [0.135, 0.075, 0.038, 0.0];
    let path_top = [0.220, 0.138, 0.062, 0.0];
    let leaf_gold = [0.460, 0.255, 0.055, 0.0];
    let leaf_russet = [0.340, 0.125, 0.042, 0.0];
    let stone = [0.215, 0.210, 0.195, 0.0];

    push_shaded_box(out, xf, Vec3::new(-0.49, -0.50, -0.49) * s, Vec3::new(0.49, 0.26, 0.49) * s, soil);
    push_shaded_box(out, xf, Vec3::new(-0.50, 0.25, -0.50) * s, Vec3::new(0.50, 0.49, 0.50) * s, path_top);
    push_box(out, xf, Vec3::new(-0.34, 0.48, -0.30) * s, Vec3::new(-0.04, 0.52, 0.06) * s, stone);
    push_box(out, xf, Vec3::new(0.08, 0.48, 0.04) * s, Vec3::new(0.36, 0.52, 0.34) * s, stone);
    push_box(out, xf, Vec3::new(-0.26, 0.49, 0.16) * s, Vec3::new(-0.04, 0.525, 0.36) * s, leaf_gold);
    push_box(out, xf, Vec3::new(0.08, 0.49, -0.34) * s, Vec3::new(0.32, 0.525, -0.10) * s, leaf_russet);
}

fn build_3d_stone_block(out: &mut Vec<AvatarVertex>, xf: Mat4, s: f32, mossy: bool) {
    let mortar = [0.065, 0.072, 0.082, 0.0];
    let stone_a = [0.195, 0.208, 0.226, 0.0];
    let stone_b = [0.158, 0.172, 0.190, 0.0];
    let stone_c = [0.222, 0.232, 0.246, 0.0];
    let moss_main = [0.075, 0.225, 0.068, 0.0];
    let moss_hi = [0.115, 0.295, 0.085, 0.0];

    push_box(out, xf, Vec3::splat(-0.46 * s), Vec3::splat(0.46 * s), mortar);
    // Staggered dressed ashlar courses spanning full 1.0m cube
    push_shaded_box(out, xf, Vec3::new(-0.50, -0.50, -0.50) * s, Vec3::new(0.06, -0.03, 0.50) * s, stone_b);
    push_shaded_box(out, xf, Vec3::new(0.11, -0.50, -0.50) * s, Vec3::new(0.50, -0.03, 0.50) * s, stone_a);
    push_shaded_box(out, xf, Vec3::new(-0.50, 0.03, -0.50) * s, Vec3::new(-0.10, 0.49, 0.50) * s, stone_c);
    push_shaded_box(out, xf, Vec3::new(-0.04, 0.03, -0.50) * s, Vec3::new(0.50, 0.49, 0.50) * s, stone_a);
    push_shaded_box(out, xf, Vec3::new(-0.44, 0.47, -0.44) * s, Vec3::new(0.44, 0.515, 0.44) * s, stone_c);

    if mossy {
        push_box(out, xf, Vec3::new(-0.515, 0.28, 0.06) * s, Vec3::new(0.14, 0.52, 0.515) * s, moss_main);
        push_box(out, xf, Vec3::new(-0.44, 0.50, 0.14) * s, Vec3::new(0.06, 0.54, 0.44) * s, moss_hi);
        push_box(out, xf, Vec3::new(0.14, 0.34, -0.515) * s, Vec3::new(0.515, 0.515, -0.08) * s, moss_main);
        push_box(out, xf, Vec3::new(0.04, -0.08, 0.47) * s, Vec3::new(0.32, 0.10, 0.515) * s, moss_main);
    }
}

fn build_3d_oak_log_block(out: &mut Vec<AvatarVertex>, xf: Mat4, s: f32) {
    let bark_dark = [0.082, 0.048, 0.026, 0.0];
    let bark_mid = [0.135, 0.082, 0.044, 0.0];
    let sapwood = [0.385, 0.258, 0.128, 0.0];
    let heartwood = [0.275, 0.168, 0.078, 0.0];
    let pith = [0.180, 0.102, 0.046, 0.0];

    push_shaded_box(out, xf, Vec3::new(-0.46, -0.50, -0.46) * s, Vec3::new(0.46, 0.50, 0.46) * s, bark_dark);
    for &off in &[-0.34f32, -0.06f32, 0.22f32] {
        push_box(out, xf, Vec3::new(off, -0.49, 0.45) * s, Vec3::new(off + 0.17, 0.49, 0.51) * s, bark_mid);
        push_box(out, xf, Vec3::new(off, -0.49, -0.51) * s, Vec3::new(off + 0.17, 0.49, -0.45) * s, bark_mid);
        push_box(out, xf, Vec3::new(0.45, -0.49, off) * s, Vec3::new(0.51, 0.49, off + 0.17) * s, bark_mid);
        push_box(out, xf, Vec3::new(-0.51, -0.49, off) * s, Vec3::new(-0.45, 0.49, off + 0.17) * s, bark_mid);
    }
    push_box(out, xf, Vec3::new(-0.40, 0.49, -0.40) * s, Vec3::new(0.40, 0.515, 0.40) * s, sapwood);
    push_box(out, xf, Vec3::new(-0.26, 0.505, -0.26) * s, Vec3::new(0.26, 0.525, 0.26) * s, heartwood);
    push_box(out, xf, Vec3::new(-0.11, 0.515, -0.11) * s, Vec3::new(0.11, 0.535, 0.11) * s, pith);
}

fn build_3d_planks_block(out: &mut Vec<AvatarVertex>, xf: Mat4, s: f32, base: [f32; 4]) {
    let seam = scale_rgb(base, 0.42);
    let board_a = scale_rgb(base, 1.06);
    let board_b = scale_rgb(base, 0.88);
    let nail = [0.06, 0.065, 0.072, 0.0];

    push_box(out, xf, Vec3::splat(-0.47 * s), Vec3::splat(0.47 * s), seam);
    for (i, &(y0, y1)) in [(-0.50f32, -0.20f32), (-0.15, 0.15), (0.20, 0.50)].iter().enumerate() {
        let col = if i % 2 == 0 { board_a } else { board_b };
        push_shaded_box(out, xf, Vec3::new(-0.50, y0, -0.50) * s, Vec3::new(0.50, y1, 0.50) * s, col);
    }
    push_box(out, xf, Vec3::new(-0.36, 0.30, 0.49) * s, Vec3::new(-0.28, 0.38, 0.52) * s, nail);
    push_box(out, xf, Vec3::new(0.28, -0.38, 0.49) * s, Vec3::new(0.36, -0.30, 0.52) * s, nail);
}

fn build_3d_leaves_block(out: &mut Vec<AvatarVertex>, xf: Mat4, s: f32, base: [f32; 4]) {
    let core = scale_rgb(base, 0.58);
    let mid = scale_rgb(base, 0.96);
    let hi = scale_rgb(base, 1.28);

    push_shaded_box(out, xf, Vec3::splat(-0.42 * s), Vec3::splat(0.42 * s), core);
    let clusters: [(Vec3, Vec3, bool); 6] = [
        (Vec3::new(-0.50, -0.20, -0.32), Vec3::new(0.14, 0.36, 0.50), false),
        (Vec3::new(-0.10, -0.46, -0.50), Vec3::new(0.50, 0.24, 0.28), false),
        (Vec3::new(-0.42, 0.14, -0.46), Vec3::new(0.46, 0.50, 0.34), true),
        (Vec3::new(-0.22, 0.30, -0.20), Vec3::new(0.32, 0.54, 0.40), true),
        (Vec3::new(-0.52, -0.40, -0.15), Vec3::new(-0.08, 0.14, 0.46), false),
        (Vec3::new(0.10, -0.12, 0.06), Vec3::new(0.52, 0.46, 0.50), true),
    ];
    for (mn, mx, bright) in clusters {
        push_shaded_box(out, xf, mn * s, mx * s, if bright { hi } else { mid });
    }
}

fn build_3d_water_block(out: &mut Vec<AvatarVertex>, xf: Mat4, s: f32) {
    // 1:1 water block height (0.86m matching `mesher.rs` recessed pond surface!)
    let deep_teal = [0.018, 0.135, 0.210, 0.04];
    let mid_aqua = [0.038, 0.265, 0.365, 0.08];
    let crest_cyan = [0.110, 0.480, 0.560, 0.16];
    let foam_glint = [0.520, 0.820, 0.900, 0.26];

    push_shaded_box(out, xf, Vec3::new(-0.48, -0.50, -0.48) * s, Vec3::new(0.48, 0.04, 0.48) * s, deep_teal);
    push_shaded_box(out, xf, Vec3::new(-0.50, 0.02, -0.50) * s, Vec3::new(0.50, 0.30, 0.50) * s, mid_aqua);
    push_box(out, xf, Vec3::new(-0.49, 0.29, -0.46) * s, Vec3::new(-0.06, 0.37, 0.36) * s, crest_cyan);
    push_box(out, xf, Vec3::new(0.04, 0.29, -0.24) * s, Vec3::new(0.49, 0.39, 0.48) * s, crest_cyan);
    push_box(out, xf, Vec3::new(-0.36, 0.36, -0.20) * s, Vec3::new(-0.12, 0.42, 0.18) * s, foam_glint);
    push_box(out, xf, Vec3::new(0.16, 0.38, 0.04) * s, Vec3::new(0.40, 0.43, 0.34) * s, foam_glint);
}

// =========================================================================
// 1:1 Real-World-Proportioned Botanical Flora & Branch Cluster
// =========================================================================

fn build_3d_sapling_branch(out: &mut Vec<AvatarVertex>, xf: Mat4, s: f32, leaf_tint: [f32; 4]) {
    let bark = [0.125, 0.070, 0.036, 0.0];
    let bark_hi = [0.165, 0.098, 0.052, 0.0];
    let leaf_emerald = if leaf_tint[1] > 0.05 { leaf_tint } else { [0.065, 0.245, 0.075, 0.0] };
    let leaf_lime = scale_rgb(leaf_emerald, 1.32);
    let leaf_gold = [0.460, 0.275, 0.045, 0.0];

    // Exact 1:1 sub-voxel branch proportions (0.25m trunk + 0.25m leaf clusters inside 1m cell!)
    push_shaded_box(out, xf, Vec3::new(-0.12, -0.50, -0.12) * s, Vec3::new(0.12, 0.24, 0.12) * s, bark);
    let twig_l = xf * Mat4::from_translation(Vec3::new(-0.08, 0.02, 0.0) * s) * Mat4::from_rotation_z(0.55);
    push_box(out, twig_l, Vec3::new(-0.07, 0.0, -0.07) * s, Vec3::new(0.07, 0.38, 0.07) * s, bark);
    let twig_r = xf * Mat4::from_translation(Vec3::new(0.08, 0.08, 0.05) * s) * Mat4::from_rotation_z(-0.48) * Mat4::from_rotation_x(0.24);
    push_box(out, twig_r, Vec3::new(-0.065, 0.0, -0.065) * s, Vec3::new(0.065, 0.36, 0.065) * s, bark_hi);

    push_shaded_box(out, xf, Vec3::new(-0.46, 0.16, -0.34) * s, Vec3::new(0.16, 0.50, 0.34) * s, leaf_emerald);
    push_shaded_box(out, xf, Vec3::new(-0.10, 0.24, -0.40) * s, Vec3::new(0.48, 0.54, 0.38) * s, leaf_lime);
    push_shaded_box(out, xf, Vec3::new(-0.26, 0.44, -0.24) * s, Vec3::new(0.28, 0.66, 0.26) * s, leaf_lime);
    push_box(out, xf, Vec3::new(0.18, 0.34, 0.14) * s, Vec3::new(0.50, 0.56, 0.44) * s, leaf_gold);
}

fn build_3d_mushroom(out: &mut Vec<AvatarVertex>, xf: Mat4, s: f32) {
    let stem = [0.64, 0.56, 0.44, 0.0];
    let gills = [0.46, 0.36, 0.28, 0.0];
    let cap_red = [0.58, 0.048, 0.035, 0.0];
    let cap_hi = [0.72, 0.075, 0.048, 0.0];
    let spot = [0.88, 0.84, 0.74, 0.0];

    // Real woodland mushroom pair scale (~0.52m tall matching ground flora prop)
    push_shaded_box(out, xf, Vec3::new(-0.10, -0.50, -0.10) * s, Vec3::new(0.10, -0.08, 0.10) * s, stem);
    push_box(out, xf, Vec3::new(-0.24, -0.10, -0.24) * s, Vec3::new(0.24, -0.03, 0.24) * s, gills);
    push_shaded_box(out, xf, Vec3::new(-0.30, -0.04, -0.30) * s, Vec3::new(0.30, 0.12, 0.30) * s, cap_red);
    push_shaded_box(out, xf, Vec3::new(-0.22, 0.11, -0.22) * s, Vec3::new(0.22, 0.22, 0.22) * s, cap_hi);
    push_box(out, xf, Vec3::new(-0.20, 0.08, 0.18) * s, Vec3::new(-0.08, 0.16, 0.28) * s, spot);
    push_box(out, xf, Vec3::new(0.10, 0.06, 0.18) * s, Vec3::new(0.22, 0.14, 0.28) * s, spot);
    push_box(out, xf, Vec3::new(-0.06, 0.21, -0.06) * s, Vec3::new(0.06, 0.26, 0.06) * s, spot);
}

fn build_3d_bluebell(out: &mut Vec<AvatarVertex>, xf: Mat4, s: f32) {
    let stem = [0.048, 0.210, 0.062, 0.0];
    let leaf = [0.068, 0.265, 0.074, 0.0];
    let bell_deep = [0.085, 0.165, 0.640, 0.0];
    let bell_hi = [0.185, 0.305, 0.860, 0.04];

    push_box(out, xf, Vec3::new(-0.045, -0.50, -0.045) * s, Vec3::new(0.045, 0.04, 0.045) * s, stem);
    let upper = xf * Mat4::from_translation(Vec3::new(0.0, 0.02, 0.0) * s) * Mat4::from_rotation_z(-0.26);
    push_box(out, upper, Vec3::new(-0.04, 0.0, -0.04) * s, Vec3::new(0.04, 0.34, 0.04) * s, stem);

    for &(ang_y, ang_z) in &[(0.3f32, 0.50f32), (2.4, 0.54), (-1.5, 0.46)] {
        let lf = xf * Mat4::from_translation(Vec3::new(0.0, -0.44, 0.0) * s) * Mat4::from_rotation_y(ang_y) * Mat4::from_rotation_z(ang_z);
        push_box(out, lf, Vec3::new(-0.06, 0.0, -0.025) * s, Vec3::new(0.06, 0.34, 0.025) * s, leaf);
    }
    for &(pos, tilt) in &[
        (Vec3::new(0.08, 0.30, 0.06), -0.75f32),
        (Vec3::new(0.16, 0.16, -0.07), -0.95f32),
        (Vec3::new(-0.04, 0.12, 0.10), 0.70f32),
    ] {
        let bf = xf * Mat4::from_translation(pos * s) * Mat4::from_rotation_z(tilt);
        push_shaded_box(out, bf, Vec3::new(-0.09, -0.10, -0.09) * s, Vec3::new(0.09, 0.06, 0.09) * s, bell_deep);
        push_box(out, bf, Vec3::new(-0.115, -0.16, -0.115) * s, Vec3::new(0.115, -0.08, 0.115) * s, bell_hi);
    }
}

fn build_3d_fern(out: &mut Vec<AvatarVertex>, xf: Mat4, s: f32) {
    let rhizome = [0.11, 0.065, 0.035, 0.0];
    let frond_dark = [0.038, 0.185, 0.055, 0.0];
    let frond_mid = [0.064, 0.265, 0.075, 0.0];
    let frond_tip = [0.110, 0.340, 0.088, 0.0];

    push_box(out, xf, Vec3::new(-0.12, -0.50, -0.12) * s, Vec3::new(0.12, -0.36, 0.12) * s, rhizome);
    for i in 0..5 {
        let yaw = i as f32 * (std::f32::consts::TAU / 5.0) + 0.2;
        let tilt = if i % 2 == 0 { 0.54 } else { 0.74 };
        let base_f = xf * Mat4::from_translation(Vec3::new(0.0, -0.40, 0.0) * s) * Mat4::from_rotation_y(yaw) * Mat4::from_rotation_z(tilt);
        push_box(out, base_f, Vec3::new(-0.04, 0.0, -0.11) * s, Vec3::new(0.04, 0.26, 0.11) * s, frond_dark);
        let mid_f = base_f * Mat4::from_translation(Vec3::new(0.0, 0.24, 0.0) * s) * Mat4::from_rotation_z(0.26);
        push_box(out, mid_f, Vec3::new(-0.035, 0.0, -0.14) * s, Vec3::new(0.035, 0.28, 0.14) * s, frond_mid);
        let tip_f = mid_f * Mat4::from_translation(Vec3::new(0.0, 0.26, 0.0) * s) * Mat4::from_rotation_z(0.28);
        push_box(out, tip_f, Vec3::new(-0.025, 0.0, -0.08) * s, Vec3::new(0.025, 0.20, 0.08) * s, frond_tip);
    }
}

fn build_3d_grass_tuft(out: &mut Vec<AvatarVertex>, xf: Mat4, s: f32) {
    let soil = [0.125, 0.070, 0.036, 0.0];
    let blade_a = [0.068, 0.240, 0.056, 0.0];
    let blade_b = [0.115, 0.320, 0.074, 0.0];
    let blade_c = [0.165, 0.365, 0.082, 0.0];

    push_box(out, xf, Vec3::new(-0.20, -0.50, -0.20) * s, Vec3::new(0.20, -0.38, 0.20) * s, soil);
    let blades: [(Vec3, f32, f32, f32, [f32; 4]); 7] = [
        (Vec3::new(-0.14, -0.40, -0.08), 0.25, 0.30, 0.64, blade_a),
        (Vec3::new(0.12, -0.40, -0.10), -0.32, 0.22, 0.68, blade_b),
        (Vec3::new(0.0, -0.40, 0.11), 0.14, -0.28, 0.74, blade_c),
        (Vec3::new(-0.08, -0.40, 0.14), 0.42, -0.18, 0.56, blade_b),
        (Vec3::new(0.15, -0.40, 0.08), -0.40, -0.22, 0.60, blade_a),
        (Vec3::new(-0.02, -0.40, -0.15), -0.10, 0.36, 0.66, blade_c),
        (Vec3::new(0.02, -0.40, 0.0), 0.05, 0.06, 0.78, blade_b),
    ];
    for (pos, rz, rx, h, col) in blades {
        let bf = xf * Mat4::from_translation(pos * s) * Mat4::from_rotation_z(rz) * Mat4::from_rotation_x(rx);
        push_box(out, bf, Vec3::new(-0.04, 0.0, -0.03) * s, Vec3::new(0.04, h, 0.03) * s, col);
    }
}

fn build_3d_beveled_block(out: &mut Vec<AvatarVertex>, xf: Mat4, s: f32, col: [f32; 4]) {
    let dark = scale_rgb(col, 0.72);
    let hi = scale_rgb(col, 1.14);
    push_shaded_box(out, xf, Vec3::splat(-0.46 * s), Vec3::splat(0.46 * s), dark);
    push_shaded_box(out, xf, Vec3::new(-0.50, -0.42, -0.42) * s, Vec3::new(0.50, 0.42, 0.42) * s, col);
    push_shaded_box(out, xf, Vec3::new(-0.42, -0.50, -0.42) * s, Vec3::new(0.42, 0.50, 0.42) * s, hi);
    push_shaded_box(out, xf, Vec3::new(-0.42, -0.42, -0.50) * s, Vec3::new(0.42, 0.42, 0.50) * s, col);
}

fn push_shaded_box(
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
        ([0, 3, 2, 0, 2, 1], Vec3::NEG_Z, 0.90),
        ([4, 5, 6, 4, 6, 7], Vec3::Z, 0.96),
        ([0, 1, 5, 0, 5, 4], Vec3::NEG_Y, 0.74),
        ([3, 7, 6, 3, 6, 2], Vec3::Y, 1.12),
        ([0, 4, 7, 0, 7, 3], Vec3::NEG_X, 0.86),
        ([1, 2, 6, 1, 6, 5], Vec3::X, 1.00),
    ];

    for (indices, local_n, shade) in faces {
        let world_n = xf.transform_vector3(local_n).normalize_or_zero().to_array();
        let fc = scale_rgb(color, shade);
        for i in indices {
            out.push(AvatarVertex {
                pos: corners[i],
                normal: world_n,
                color: fc,
            });
        }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn held_items_build_detailed_multi_part_3d_meshes() {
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
                gait_phase: 0.0,
                gait_blend: 0.0,
                swing_progress: 0.0,
                elapsed_secs: 0.0,
            });
            assert!(
                verts.len() >= 144,
                "Held item {:?} has only {} verts — expected multi-part 3D model!",
                b,
                verts.len()
            );
            assert_eq!(verts.len() % 3, 0);
            if b == BlockId::AMBER_LANTERN || b == BlockId::LANTERN_POST {
                assert!(
                    verts.iter().any(|v| v.color[3] > 0.5),
                    "Held emissive item {:?} must contain HDR emissive crystal vertices",
                    b
                );
            }
        }
    }

    #[test]
    fn camera_locked_held_model_stays_strictly_bounded_at_extreme_pitch_and_high_speed() {
        let eye = Vec3::new(120.0, 210.0, -85.0);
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

            // Simulate extreme sprint-flight gait_blend = 5.0 & rapid click overflow swing = 2.5
            let verts = build_first_person_held_item_locked(
                &FirstPersonItemState {
                    eye_pos: Vec3::ZERO, // deliberately stale eye_pos; locked helper must anchor to cam_eye!
                    forward: fwd,
                    held_block: BlockId::AMBER_LANTERN,
                    gait_phase: 17.3,
                    gait_blend: 5.0,
                    swing_progress: 0.5,
                    elapsed_secs: 42.0,
                },
                eye,
                view,
            );
            assert!(!verts.is_empty());

            // Verify EVERY vertex stays strictly inside the lower-right foreground cone in view space!
            let mut min_view_z = f32::INFINITY;
            let mut max_view_z = f32::NEG_INFINITY;
            for v in &verts {
                let p_view = view.transform_point3(Vec3::from_array(v.pos));
                assert!(p_view.is_finite(), "Non-finite vertex at pitch {pitch_deg}°");
                // In RH view space, forward is -Z; held model must stay strictly ahead of near plane!
                assert!(
                    p_view.z < -0.25 && p_view.z > -1.35,
                    "Held vertex drifted in depth (z={}) at pitch {pitch_deg}°",
                    p_view.z
                );
                assert!(
                    p_view.x > 0.0 && p_view.x < 0.85,
                    "Held vertex drifted horizontally (x={}) at pitch {pitch_deg}°",
                    p_view.x
                );
                assert!(
                    p_view.y < 0.15 && p_view.y > -0.85,
                    "Held vertex drifted vertically (y={}) at pitch {pitch_deg}°",
                    p_view.y
                );
                min_view_z = min_view_z.min(p_view.z);
                max_view_z = max_view_z.max(p_view.z);
            }
            assert!(max_view_z - min_view_z > 0.25, "Expected full-scale 1:1 3D depth span");
        }
    }
}
