use bytemuck::{Pod, Zeroable};
use devand_voxel::EmitterLight;
use glam::{Mat4, Vec3, Vec4};

pub const MAX_POINT_LIGHTS: usize = 64;
#[cfg(target_os = "macos")]
pub const SHADOW_MAP_SIZE: u32 = 1024;
#[cfg(not(target_os = "macos"))]
pub const SHADOW_MAP_SIZE: u32 = 2048;
/// Tighter Near CSM cascade ortho radius (24m -> ~2.34 cm/texel on 2048^2!) for razor-sharp
/// shadows on trees, stone arches, and sculpted composite blocks.
pub const SHADOW_NEAR_RADIUS: f32 = 24.0;
pub const SHADOW_NEAR_RADIUS_ULTRA: f32 = 20.0;
pub const SHADOW_FAR_RADIUS: f32 = 148.0;
pub const SHADOW_FAR_RADIUS_ULTRA: f32 = 156.0;

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct PointLightGpu {
    pub pos_radius: [f32; 4],
    pub color_intensity: [f32; 4],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct FrameUniforms {
    pub view_proj: [[f32; 4]; 4],
    pub inv_view_proj: [[f32; 4]; 4],
    pub light_view_proj_near: [[f32; 4]; 4],
    pub light_view_proj_far: [[f32; 4]; 4],
    pub camera_pos: [f32; 4],
    pub sun_dir: [f32; 4],
    pub sky_zenith: [f32; 4],
    pub sky_horizon: [f32; 4],
    pub params: [f32; 4],
    pub cloud_params: [f32; 4],
    /// x = bloom strength, y = sharpen strength, z = time-of-day factor, w = underwaterFactor (0.0..1.0)
    pub post_params: [f32; 4],
    /// x = shader_tier (0=Fast,1=Std,2=Cinematic), y = shadow_tier (0..4), z = cloud_tier (0..3), w = player_sky_light (0..1)
    pub quality_params: [f32; 4],
    /// xyz = world-space AABB min of actively mined block/composite/tree cell, w = progress (0.0..=1.0; 0 = inactive)
    pub mining_box_min: [f32; 4],
    /// xyz = world-space AABB max of actively mined target, w = hit_pulse (0.0..=1.0 strike tremor)
    pub mining_box_max: [f32; 4],
    pub lights: [PointLightGpu; MAX_POINT_LIGHTS],
}

impl Default for FrameUniforms {
    fn default() -> Self {
        Self {
            view_proj: Mat4::IDENTITY.to_cols_array_2d(),
            inv_view_proj: Mat4::IDENTITY.to_cols_array_2d(),
            light_view_proj_near: Mat4::IDENTITY.to_cols_array_2d(),
            light_view_proj_far: Mat4::IDENTITY.to_cols_array_2d(),
            camera_pos: [0.0; 4],
            sun_dir: [0.4, 0.7, 0.5, 2.2],
            sky_zenith: [0.05, 0.22, 0.79, 90.0],
            sky_horizon: [0.47, 0.72, 0.96, 240.0],
            params: [0.0, 0.88, 0.85, 1.04],
            cloud_params: [94.0, 1.45, 0.68, SHADOW_NEAR_RADIUS - 2.5],
            post_params: [0.42, 0.45, 0.5, 0.0],
            quality_params: [2.0, 3.0, 3.0, 1.0],
            mining_box_min: [0.0; 4],
            mining_box_max: [0.0; 4],
            lights: [PointLightGpu::zeroed(); MAX_POINT_LIGHTS],
        }
    }
}

/// Computes physically-inspired sun vector & twilight/daylight sky colors from elevation & azimuth.
pub fn eval_sun_atmosphere(elevation_deg: f32, azimuth_deg: f32) -> (Vec3, f32, Vec3, Vec3) {
    let elev = elevation_deg.to_radians();
    let azim = azimuth_deg.to_radians();
    let sun_dir = Vec3::new(
        elev.cos() * azim.cos(),
        elev.sin(),
        elev.cos() * azim.sin(),
    )
    .normalize();

    let day_t = ((sun_dir.y + 0.08) / 0.45).clamp(0.0, 1.0);
    let sunset_t = (1.0 - ((sun_dir.y - 0.08).abs() / 0.30).clamp(0.0, 1.0))
        * ((sun_dir.y + 0.16) / 0.24).clamp(0.0, 1.0);

    let night_zenith = Vec3::new(0.008, 0.018, 0.056);
    let day_zenith = Vec3::new(0.048, 0.215, 0.790);
    let zenith = night_zenith.lerp(day_zenith, day_t);

    let night_horizon = Vec3::new(0.024, 0.042, 0.105);
    let day_horizon = Vec3::new(0.47, 0.72, 0.96);
    let sunset_horizon = Vec3::new(0.98, 0.54, 0.24);
    let horizon = night_horizon
        .lerp(day_horizon, day_t)
        .lerp(sunset_horizon, sunset_t * 0.78);

    let sun_intensity = 0.25 + 2.75 * day_t;
    (sun_dir, sun_intensity, zenith, horizon)
}

/// Builds a texel-snapped orthographic directional shadow cascade centered around `focus_pos`.
pub fn build_cascade_view_proj(focus_pos: Vec3, sun_dir: Vec3, radius: f32) -> Mat4 {
    let dir = if sun_dir.y > 0.08 {
        sun_dir.normalize()
    } else {
        Vec3::new(sun_dir.x, 0.14, sun_dir.z).normalize()
    };

    let depth_dist = (radius * 2.4).max(116.0);
    let light_pos = focus_pos + dir * depth_dist;
    let up = if dir.y.abs() > 0.95 { Vec3::Z } else { Vec3::Y };
    let view = Mat4::look_at_rh(light_pos, focus_pos, up);

    let mut proj = Mat4::orthographic_rh(-radius, radius, -radius, radius, 0.5, depth_dist * 2.15);
    proj.y_axis.y *= -1.0;

    let vp = proj * view;
    let shadow_origin = vp * Vec4::new(0.0, 0.0, 0.0, 1.0);
    let half_res = (SHADOW_MAP_SIZE as f32) * 0.5;
    let sx = shadow_origin.x * half_res;
    let sy = shadow_origin.y * half_res;
    let snap_x = (sx.round() - sx) / half_res;
    let snap_y = (sy.round() - sy) / half_res;

    let mut snapped_proj = proj;
    snapped_proj.w_axis.x += snap_x;
    snapped_proj.w_axis.y += snap_y;
    snapped_proj * view
}

pub fn pack_point_lights(
    camera_pos: Vec3,
    emitters: &[EmitterLight],
    out: &mut [PointLightGpu; MAX_POINT_LIGHTS],
) -> usize {
    let mut ranked: Vec<(f32, &EmitterLight)> = emitters
        .iter()
        .map(|l| (l.world_pos.distance_squared(camera_pos), l))
        .filter(|(d2, l)| *d2 < (l.radius + 95.0).powi(2))
        .collect();
    ranked.sort_by(|a, b| a.0.total_cmp(&b.0));
    ranked.truncate(MAX_POINT_LIGHTS);

    for (i, (_, l)) in ranked.iter().enumerate() {
        out[i] = PointLightGpu {
            pos_radius: [l.world_pos.x, l.world_pos.y, l.world_pos.z, l.radius],
            color_intensity: [l.color.x, l.color.y, l.color.z, 3.6],
        };
    }
    ranked.len()
}
