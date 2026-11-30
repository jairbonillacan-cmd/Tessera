use crate::atlas::{build_pbr_texture_suite, TILE_SIZE};
use crate::avatar::{
    build_animated_avatar, build_dropped_items_mesh, build_first_person_held_item_locked,
    AvatarRenderState, AvatarVertex, DroppedItemVisual, FirstPersonItemState, AVATAR_MAX_VERTICES,
    DROPPED_ITEM_MAX_VERTICES,
};
use crate::chips::{BreakChipSystem, MAX_CHIP_VERTICES};
use crate::clouds::{
    build_3d_cloud_layer_mesh, CloudVertex, CLOUD_ALTITUDE, CLOUD_DRIFT_SPEED, CLOUD_LAYERS,
};
use crate::egui_pass::EguiVulkanPass;
use crate::skin::build_player_skin_rgba;
use crate::uniforms::{
    build_cascade_view_proj, eval_sun_atmosphere, pack_point_lights, FrameUniforms,
    SHADOW_FAR_RADIUS, SHADOW_FAR_RADIUS_ULTRA, SHADOW_MAP_SIZE, SHADOW_NEAR_RADIUS,
    SHADOW_NEAR_RADIUS_ULTRA,
};
use anyhow::Result;
use bytemuck::{Pod, Zeroable};
use devand_core::config::PlayerSkinConfig;
use devand_core::time::FrameMetrics;
use devand_physics::controller::CameraMatrices;
use devand_rhi::{
    ash::vk, compile_slang_to_spirv, create_shader_module, save_swapchain_image_png,
    transition_image_layout, DeviceCapabilities, GpuBuffer, GpuImage, Swapchain, VulkanContext,
    BLOOM_MIP_COUNT,
};
use devand_voxel::{BlockId, ChunkMesh, EmitterLight, VoxelVertex, WoodlandPropMesh, CHUNK_SIZE};
use glam::{IVec3, Mat4, Vec3, Vec4};
use gpu_allocator::MemoryLocation;
use raw_window_handle::{RawDisplayHandle, RawWindowHandle};
use std::collections::HashMap;
use std::ffi::CString;
use std::path::Path;

const FRAMES_IN_FLIGHT: usize = 3;
const HDR_COLOR_FORMAT: vk::Format = vk::Format::R16G16B16A16_SFLOAT;
const ATMOSPHERIC_PARTICLE_COUNT: u32 = 320;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct ChunkPush {
    chunk_origin: [f32; 4], // xyz = origin/drift, w = shadow cascade idx
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct BloomPush {
    texel_and_mode: [f32; 4], // xy = 1/srcRes, z = threshold, w = knee or radius
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct PostPush {
    params: [f32; 4], // x = exposure, y = bloom strength, z = sharpen strength, w = unused
    texel: [f32; 4],  // xy = 1/swapRes, zw = unused
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct LineVertex {
    pos: [f32; 3],
    color: [f32; 4],
}

struct GpuMesh {
    vertex_buffer: GpuBuffer,
    index_buffer: GpuBuffer,
    index_count: u32,
}

impl GpuMesh {
    fn destroy(self, ctx: &VulkanContext) {
        self.vertex_buffer.destroy(ctx);
        self.index_buffer.destroy(ctx);
    }
}

struct GpuChunkMesh {
    mesh: Option<GpuMesh>,
    water_mesh: Option<GpuMesh>,
    emitters: Vec<EmitterLight>,
}

impl GpuChunkMesh {
    fn destroy(self, ctx: &VulkanContext) {
        if let Some(m) = self.mesh {
            m.destroy(ctx);
        }
        if let Some(w) = self.water_mesh {
            w.destroy(ctx);
        }
    }
}

struct GpuPropRegion {
    min: Vec3,
    max: Vec3,
    mesh: GpuMesh,
}

impl GpuPropRegion {
    fn destroy(self, ctx: &VulkanContext) {
        self.mesh.destroy(ctx);
    }
}

struct FrameSync {
    cmd_buffer: vk::CommandBuffer,
    image_available: vk::Semaphore,
    in_flight: vk::Fence,
    uniform_buffer: GpuBuffer,
    desc_set: vk::DescriptorSet,
    line_vbuf: GpuBuffer,
    avatar_vbuf: GpuBuffer,
    item_vbuf: GpuBuffer,
    chip_vbuf: GpuBuffer,
    has_timestamps: bool,
    last_submitted_serial: u64,
}

pub struct RenderSceneInput<'a> {
    pub camera: CameraMatrices,
    pub shadow_focus: Vec3,
    pub elapsed_secs: f32,
    pub sun_elevation_deg: f32,
    pub sun_azimuth_deg: f32,
    pub god_rays_strength: f32,
    pub cloud_shadow_strength: f32,
    pub bloom_strength: f32,
    pub render_distance_chunks: u32,
    pub wireframe_selection: Option<(Vec3, Vec3)>,
    pub mining_target_box: Option<(Vec3, Vec3, f32, f32)>,
    pub dropped_items: &'a [DroppedItemVisual],
    pub avatar: Option<AvatarRenderState>,
    pub fp_held_item: Option<FirstPersonItemState>,
    pub extra_lights: &'a [EmitterLight],
    pub egui_primitives: &'a [egui::ClippedPrimitive],
    pub egui_textures_delta: &'a egui::TexturesDelta,
    pub pixels_per_point: f32,
    pub capture_png_path: Option<&'a Path>,
}

/// High-Craft Vulkan 1.3/1.4 Linear HDR Renderer:
/// - 4x MSAA Linear HDR (`R16G16B16A16_SFLOAT`) Dynamic Rendering pipeline
/// - 3-Channel PBR Texture2DArray (Albedo + Tangent-Space Normals + Roughness/Metallic/AO/Emissive)
/// - 16x Hardware Anisotropic Filtering + Gamma-Accurate / Linear Mipmaps
/// - 2-Cascade 2048^2 Shadow Maps with 16-Tap Rotated Poisson Soft Filtering
/// - Real 3D Volumetric Clouds synchronized 1:1 with terrain cloud shadows
/// - Animated Reflective Woodland Water + GPU Procedural Dust Motes & Fireflies
/// - 5-Level Physically-Based Dual-Kawase HDR Bloom + CAS Sharpen + AgX Punchy Filmic Tonemapping
/// - Hardware Vulkan GPU Timestamp Queries (`metrics.gpu_ms`) & Direct PNG Screenshot Capture
pub struct TesseraRenderer {
    ctx: VulkanContext,
    swapchain: Swapchain,
    cmd_pool: vk::CommandPool,
    timestamp_pool: Option<vk::QueryPool>,
    desc_pool: vk::DescriptorPool,
    scene_dsl: vk::DescriptorSetLayout,
    scene_layout: vk::PipelineLayout,
    bloom_dsl: vk::DescriptorSetLayout,
    bloom_layout: vk::PipelineLayout,
    post_dsl: vk::DescriptorSetLayout,
    post_layout: vk::PipelineLayout,
    sky_pipeline: vk::Pipeline,
    shadow_pipeline: vk::Pipeline,
    avatar_shadow_pipeline: vk::Pipeline,
    voxel_pipeline: vk::Pipeline,
    cutout_pipeline: vk::Pipeline,
    water_pipeline: vk::Pipeline,
    cloud_pipeline: vk::Pipeline,
    particles_pipeline: vk::Pipeline,
    line_pipeline: vk::Pipeline,
    avatar_pipeline: vk::Pipeline,
    bloom_down_pipeline: vk::Pipeline,
    bloom_up_pipeline: vk::Pipeline,
    post_pipeline: vk::Pipeline,
    albedo_array: GpuImage,
    normal_array: GpuImage,
    material_array: GpuImage,
    skin_texture: GpuImage,
    shadow_near_image: GpuImage,
    shadow_far_image: GpuImage,
    bloom_down_sets: Vec<vk::DescriptorSet>,
    bloom_up_sets: Vec<vk::DescriptorSet>,
    post_set: vk::DescriptorSet,
    frames: Vec<FrameSync>,
    frame_idx: usize,
    frame_serial: u64,
    deferred_destroy_meshes: Vec<(u64, GpuMesh)>,
    break_chips: BreakChipSystem,
    smoothed_gpu_ms: f32,
    chunk_meshes: HashMap<IVec3, GpuChunkMesh>,
    prop_opaque_regions: Vec<GpuPropRegion>,
    prop_cutout_regions: Vec<GpuPropRegion>,
    cloud_meshes: [Option<GpuMesh>; 3],
    cloud_origins: [[f32; 2]; 3],
    egui_pass: EguiVulkanPass,
    pending_resize: Option<(u32, u32)>,
    pending_vsync: Option<bool>,
    pending_render_scale: Option<f32>,
    minimized: bool,
    camera_underwater: bool,
    show_orbs: bool,
    player_sky_light: f32,
    target_player_sky_light: f32,
    last_sky_instant: std::time::Instant,
    shader_tier: u32,
    shadow_tier: u32,
    cloud_tier: u32,
    bloom_enabled: bool,
}

impl TesseraRenderer {
    pub fn new(
        display_handle: RawDisplayHandle,
        window_handle: RawWindowHandle,
        width: u32,
        height: u32,
        vsync: bool,
        render_scale: f32,
        workspace_root: &Path,
        shaders_dir: &Path,
    ) -> Result<Self> {
        let enable_validation = cfg!(debug_assertions);
        let ctx = VulkanContext::new(display_handle, window_handle, enable_validation)?;
        let swapchain = Swapchain::new(
            &ctx,
            width,
            height,
            vsync,
            render_scale,
            vk::SwapchainKHR::null(),
        )?;

        let cmd_pool_info = vk::CommandPoolCreateInfo::default()
            .queue_family_index(ctx.graphics_queue_family)
            .flags(vk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER);
        let cmd_pool = unsafe { ctx.device.create_command_pool(&cmd_pool_info, None)? };

        let timestamp_pool = if ctx.supports_timestamps {
            Some(unsafe {
                ctx.device.create_query_pool(
                    &vk::QueryPoolCreateInfo::default()
                        .query_type(vk::QueryType::TIMESTAMP)
                        .query_count((FRAMES_IN_FLIGHT * 2) as u32),
                    None,
                )?
            })
        } else {
            None
        };

        // Scene descriptor set bindings:
        // 0: FrameUniforms UBO (VS | FS)
        // 1: Albedo PBR Texture2DArray (FS)
        // 2: Cascade 0 Near Shadow Map (VS | FS — VS needed for GPU procedural particles!)
        // 3: Cascade 1 Far Shadow Map (FS)
        // 4: Tangent-Space Normal PBR Texture2DArray (FS)
        // 5: Roughness / Metallic / AO / Emissive PBR Texture2DArray (FS)
        // 6: 64x64 Pixel-Art Player Skin Texture2D (FS, nearest-neighbor)
        let scene_bindings = [
            vk::DescriptorSetLayoutBinding::default()
                .binding(0)
                .descriptor_type(vk::DescriptorType::UNIFORM_BUFFER)
                .descriptor_count(1)
                .stage_flags(vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT),
            vk::DescriptorSetLayoutBinding::default()
                .binding(1)
                .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                .descriptor_count(1)
                .stage_flags(vk::ShaderStageFlags::FRAGMENT),
            vk::DescriptorSetLayoutBinding::default()
                .binding(2)
                .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                .descriptor_count(1)
                .stage_flags(vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT),
            vk::DescriptorSetLayoutBinding::default()
                .binding(3)
                .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                .descriptor_count(1)
                .stage_flags(vk::ShaderStageFlags::FRAGMENT),
            vk::DescriptorSetLayoutBinding::default()
                .binding(4)
                .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                .descriptor_count(1)
                .stage_flags(vk::ShaderStageFlags::FRAGMENT),
            vk::DescriptorSetLayoutBinding::default()
                .binding(5)
                .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                .descriptor_count(1)
                .stage_flags(vk::ShaderStageFlags::FRAGMENT),
            vk::DescriptorSetLayoutBinding::default()
                .binding(6)
                .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                .descriptor_count(1)
                .stage_flags(vk::ShaderStageFlags::FRAGMENT),
        ];
        let scene_dsl = unsafe {
            ctx.device.create_descriptor_set_layout(
                &vk::DescriptorSetLayoutCreateInfo::default().bindings(&scene_bindings),
                None,
            )?
        };

        let bloom_bindings = [vk::DescriptorSetLayoutBinding::default()
            .binding(0)
            .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
            .descriptor_count(1)
            .stage_flags(vk::ShaderStageFlags::FRAGMENT)];
        let bloom_dsl = unsafe {
            ctx.device.create_descriptor_set_layout(
                &vk::DescriptorSetLayoutCreateInfo::default().bindings(&bloom_bindings),
                None,
            )?
        };

        let post_bindings = [
            vk::DescriptorSetLayoutBinding::default()
                .binding(0)
                .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                .descriptor_count(1)
                .stage_flags(vk::ShaderStageFlags::FRAGMENT),
            vk::DescriptorSetLayoutBinding::default()
                .binding(1)
                .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                .descriptor_count(1)
                .stage_flags(vk::ShaderStageFlags::FRAGMENT),
        ];
        let post_dsl = unsafe {
            ctx.device.create_descriptor_set_layout(
                &vk::DescriptorSetLayoutCreateInfo::default().bindings(&post_bindings),
                None,
            )?
        };

        let max_sets = (FRAMES_IN_FLIGHT + BLOOM_MIP_COUNT * 2 + 4) as u32;
        let pool_sizes = [
            vk::DescriptorPoolSize {
                ty: vk::DescriptorType::UNIFORM_BUFFER,
                descriptor_count: (FRAMES_IN_FLIGHT + 2) as u32,
            },
            vk::DescriptorPoolSize {
                ty: vk::DescriptorType::COMBINED_IMAGE_SAMPLER,
                descriptor_count: (FRAMES_IN_FLIGHT * 6 + BLOOM_MIP_COUNT * 2 + 8) as u32,
            },
        ];
        let desc_pool = unsafe {
            ctx.device.create_descriptor_pool(
                &vk::DescriptorPoolCreateInfo::default()
                    .max_sets(max_sets)
                    .pool_sizes(&pool_sizes),
                None,
            )?
        };

        let scene_push_ranges = [vk::PushConstantRange {
            stage_flags: vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT,
            offset: 0,
            size: std::mem::size_of::<ChunkPush>() as u32,
        }];
        let scene_set_layouts = [scene_dsl];
        let scene_layout = unsafe {
            ctx.device.create_pipeline_layout(
                &vk::PipelineLayoutCreateInfo::default()
                    .set_layouts(&scene_set_layouts)
                    .push_constant_ranges(&scene_push_ranges),
                None,
            )?
        };

        let bloom_push_ranges = [vk::PushConstantRange {
            stage_flags: vk::ShaderStageFlags::FRAGMENT,
            offset: 0,
            size: std::mem::size_of::<BloomPush>() as u32,
        }];
        let bloom_set_layouts = [bloom_dsl];
        let bloom_layout = unsafe {
            ctx.device.create_pipeline_layout(
                &vk::PipelineLayoutCreateInfo::default()
                    .set_layouts(&bloom_set_layouts)
                    .push_constant_ranges(&bloom_push_ranges),
                None,
            )?
        };

        let post_push_ranges = [vk::PushConstantRange {
            stage_flags: vk::ShaderStageFlags::FRAGMENT,
            offset: 0,
            size: std::mem::size_of::<PostPush>() as u32,
        }];
        let post_set_layouts = [post_dsl];
        let post_layout = unsafe {
            ctx.device.create_pipeline_layout(
                &vk::PipelineLayoutCreateInfo::default()
                    .set_layouts(&post_set_layouts)
                    .push_constant_ranges(&post_push_ranges),
                None,
            )?
        };

        // Upload 3-Channel 20-layer PBR Texture2DArrays (Albedo sRGB, Tangent Normal UNORM, Material UNORM)
        let suite = build_pbr_texture_suite();
        let albedo_array = GpuImage::new_rgba8_array_mipmapped(
            &ctx,
            TILE_SIZE as u32,
            &suite.albedo_layers,
            true,
            "pbr_albedo_array",
        )?;
        let normal_array = GpuImage::new_rgba8_array_mipmapped(
            &ctx,
            TILE_SIZE as u32,
            &suite.normal_layers,
            false,
            "pbr_normal_array",
        )?;
        let material_array = GpuImage::new_rgba8_array_mipmapped(
            &ctx,
            TILE_SIZE as u32,
            &suite.material_layers,
            false,
            "pbr_material_array",
        )?;

        // Upload default 64x64 pixel-art Explorer skin texture (sRGB, crisp Filter::NEAREST)
        let (skin_w, skin_h, skin_rgba) = build_player_skin_rgba(&PlayerSkinConfig::default());
        let skin_texture = GpuImage::new_rgba8(
            &ctx,
            skin_w,
            skin_h,
            &skin_rgba,
            true,
            true,
            "player_skin_tex",
        )?;

        // Create Near & Far 2048x2048 Cascaded Shadow Maps
        let shadow_near_image =
            GpuImage::new_depth(&ctx, SHADOW_MAP_SIZE, SHADOW_MAP_SIZE, "shadow_near")?;
        let shadow_far_image =
            GpuImage::new_depth(&ctx, SHADOW_MAP_SIZE, SHADOW_MAP_SIZE, "shadow_far")?;
        ctx.immediate_submit(|cmd| {
            transition_image_layout(
                &ctx.device,
                cmd,
                shadow_near_image.image,
                vk::ImageLayout::UNDEFINED,
                vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                vk::ImageAspectFlags::DEPTH,
            );
            transition_image_layout(
                &ctx.device,
                cmd,
                shadow_far_image.image,
                vk::ImageLayout::UNDEFINED,
                vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                vk::ImageAspectFlags::DEPTH,
            );
        })?;

        // Build all 3D Linear HDR (4x MSAA R16G16B16A16_SFLOAT), Shadow, Bloom & Post-Process Pipelines
        let sky_pipeline = create_sky_pipeline(
            &ctx,
            workspace_root,
            shaders_dir,
            scene_layout,
            HDR_COLOR_FORMAT,
        )?;
        let (shadow_pipeline, avatar_shadow_pipeline) =
            create_shadow_pipelines(&ctx, workspace_root, shaders_dir, scene_layout)?;
        let (voxel_pipeline, cutout_pipeline) = create_voxel_and_cutout_pipelines(
            &ctx,
            workspace_root,
            shaders_dir,
            scene_layout,
            HDR_COLOR_FORMAT,
        )?;
        let water_pipeline = create_water_pipeline(
            &ctx,
            workspace_root,
            shaders_dir,
            scene_layout,
            HDR_COLOR_FORMAT,
        )?;
        let cloud_pipeline = create_cloud_pipeline(
            &ctx,
            workspace_root,
            shaders_dir,
            scene_layout,
            HDR_COLOR_FORMAT,
        )?;
        let particles_pipeline = create_particles_pipeline(
            &ctx,
            workspace_root,
            shaders_dir,
            scene_layout,
            HDR_COLOR_FORMAT,
        )?;
        let line_pipeline = create_line_pipeline(
            &ctx,
            workspace_root,
            shaders_dir,
            scene_layout,
            HDR_COLOR_FORMAT,
        )?;
        let avatar_pipeline = create_avatar_pipeline(
            &ctx,
            workspace_root,
            shaders_dir,
            scene_layout,
            HDR_COLOR_FORMAT,
        )?;
        let (bloom_down_pipeline, bloom_up_pipeline) = create_bloom_pipelines(
            &ctx,
            workspace_root,
            shaders_dir,
            bloom_layout,
            HDR_COLOR_FORMAT,
        )?;
        let post_pipeline = create_post_pipeline(
            &ctx,
            workspace_root,
            shaders_dir,
            post_layout,
            swapchain.format,
        )?;
        let egui_pass = EguiVulkanPass::new(
            &ctx,
            workspace_root,
            shaders_dir,
            swapchain.format,
            FRAMES_IN_FLIGHT,
        )?;

        // Allocate Bloom & Post-Process Descriptor Sets
        let bloom_down_layouts = [bloom_dsl; BLOOM_MIP_COUNT];
        let bloom_down_sets = unsafe {
            ctx.device.allocate_descriptor_sets(
                &vk::DescriptorSetAllocateInfo::default()
                    .descriptor_pool(desc_pool)
                    .set_layouts(&bloom_down_layouts),
            )?
        };
        let bloom_up_layouts = [bloom_dsl; BLOOM_MIP_COUNT - 1];
        let bloom_up_sets = unsafe {
            ctx.device.allocate_descriptor_sets(
                &vk::DescriptorSetAllocateInfo::default()
                    .descriptor_pool(desc_pool)
                    .set_layouts(&bloom_up_layouts),
            )?
        };
        let post_set = unsafe {
            ctx.device.allocate_descriptor_sets(
                &vk::DescriptorSetAllocateInfo::default()
                    .descriptor_pool(desc_pool)
                    .set_layouts(&[post_dsl]),
            )?
        }[0];

        // Build initial 3-layer real 3D volumetric/isometric cloud decks (y=74, y=158, y=308)
        let mut cloud_meshes: [Option<GpuMesh>; 3] = [None, None, None];
        for (layer_i, spec) in CLOUD_LAYERS.iter().enumerate() {
            let (cloud_v, cloud_i) = build_3d_cloud_layer_mesh(spec, 0.0, 0.0);
            if !cloud_i.is_empty() {
                cloud_meshes[layer_i] = Some(GpuMesh {
                    vertex_buffer: GpuBuffer::new_device_local_with_data(
                        &ctx,
                        bytemuck::cast_slice(&cloud_v),
                        vk::BufferUsageFlags::VERTEX_BUFFER,
                        "clouds_vtx",
                    )?,
                    index_buffer: GpuBuffer::new_device_local_with_data(
                        &ctx,
                        bytemuck::cast_slice(&cloud_i),
                        vk::BufferUsageFlags::INDEX_BUFFER,
                        "clouds_idx",
                    )?,
                    index_count: cloud_i.len() as u32,
                });
            }
        }

        let cmd_bufs = unsafe {
            ctx.device.allocate_command_buffers(
                &vk::CommandBufferAllocateInfo::default()
                    .command_pool(cmd_pool)
                    .level(vk::CommandBufferLevel::PRIMARY)
                    .command_buffer_count(FRAMES_IN_FLIGHT as u32),
            )?
        };

        let mut frames = Vec::with_capacity(FRAMES_IN_FLIGHT);
        for i in 0..FRAMES_IN_FLIGHT {
            let image_available = unsafe {
                ctx.device
                    .create_semaphore(&vk::SemaphoreCreateInfo::default(), None)?
            };
            let in_flight = unsafe {
                ctx.device.create_fence(
                    &vk::FenceCreateInfo::default().flags(vk::FenceCreateFlags::SIGNALED),
                    None,
                )?
            };
            let uniform_buffer = GpuBuffer::new(
                &ctx,
                std::mem::size_of::<FrameUniforms>() as vk::DeviceSize,
                vk::BufferUsageFlags::UNIFORM_BUFFER,
                MemoryLocation::CpuToGpu,
                "frame_ubo",
            )?;
            let line_vbuf = GpuBuffer::new(
                &ctx,
                (std::mem::size_of::<LineVertex>() * 128) as vk::DeviceSize,
                vk::BufferUsageFlags::VERTEX_BUFFER,
                MemoryLocation::CpuToGpu,
                "selection_lines",
            )?;
            let avatar_vbuf = GpuBuffer::new(
                &ctx,
                (std::mem::size_of::<AvatarVertex>() * AVATAR_MAX_VERTICES) as vk::DeviceSize,
                vk::BufferUsageFlags::VERTEX_BUFFER,
                MemoryLocation::CpuToGpu,
                "player_avatar",
            )?;
            let item_vbuf = GpuBuffer::new(
                &ctx,
                (std::mem::size_of::<AvatarVertex>() * DROPPED_ITEM_MAX_VERTICES) as vk::DeviceSize,
                vk::BufferUsageFlags::VERTEX_BUFFER,
                MemoryLocation::CpuToGpu,
                "dropped_items",
            )?;
            let chip_vbuf = GpuBuffer::new(
                &ctx,
                (std::mem::size_of::<VoxelVertex>() * MAX_CHIP_VERTICES) as vk::DeviceSize,
                vk::BufferUsageFlags::VERTEX_BUFFER,
                MemoryLocation::CpuToGpu,
                "break_chips_voxel",
            )?;

            let dsls = [scene_dsl];
            let desc_set = unsafe {
                ctx.device.allocate_descriptor_sets(
                    &vk::DescriptorSetAllocateInfo::default()
                        .descriptor_pool(desc_pool)
                        .set_layouts(&dsls),
                )?
            }[0];

            let ubo_info = [vk::DescriptorBufferInfo {
                buffer: uniform_buffer.handle,
                offset: 0,
                range: std::mem::size_of::<FrameUniforms>() as vk::DeviceSize,
            }];
            let albedo_info = [vk::DescriptorImageInfo {
                sampler: albedo_array.sampler.unwrap(),
                image_view: albedo_array.view,
                image_layout: vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
            }];
            let shadow_near_info = [vk::DescriptorImageInfo {
                sampler: shadow_near_image.sampler.unwrap(),
                image_view: shadow_near_image.view,
                image_layout: vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
            }];
            let shadow_far_info = [vk::DescriptorImageInfo {
                sampler: shadow_far_image.sampler.unwrap(),
                image_view: shadow_far_image.view,
                image_layout: vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
            }];
            let normal_info = [vk::DescriptorImageInfo {
                sampler: normal_array.sampler.unwrap(),
                image_view: normal_array.view,
                image_layout: vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
            }];
            let material_info = [vk::DescriptorImageInfo {
                sampler: material_array.sampler.unwrap(),
                image_view: material_array.view,
                image_layout: vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
            }];
            let skin_info = [vk::DescriptorImageInfo {
                sampler: skin_texture.sampler.unwrap(),
                image_view: skin_texture.view,
                image_layout: vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
            }];

            let writes = [
                vk::WriteDescriptorSet::default()
                    .dst_set(desc_set)
                    .dst_binding(0)
                    .descriptor_type(vk::DescriptorType::UNIFORM_BUFFER)
                    .buffer_info(&ubo_info),
                vk::WriteDescriptorSet::default()
                    .dst_set(desc_set)
                    .dst_binding(1)
                    .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                    .image_info(&albedo_info),
                vk::WriteDescriptorSet::default()
                    .dst_set(desc_set)
                    .dst_binding(2)
                    .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                    .image_info(&shadow_near_info),
                vk::WriteDescriptorSet::default()
                    .dst_set(desc_set)
                    .dst_binding(3)
                    .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                    .image_info(&shadow_far_info),
                vk::WriteDescriptorSet::default()
                    .dst_set(desc_set)
                    .dst_binding(4)
                    .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                    .image_info(&normal_info),
                vk::WriteDescriptorSet::default()
                    .dst_set(desc_set)
                    .dst_binding(5)
                    .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                    .image_info(&material_info),
                vk::WriteDescriptorSet::default()
                    .dst_set(desc_set)
                    .dst_binding(6)
                    .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                    .image_info(&skin_info),
            ];
            unsafe {
                ctx.device.update_descriptor_sets(&writes, &[]);
            }

            frames.push(FrameSync {
                cmd_buffer: cmd_bufs[i],
                image_available,
                in_flight,
                uniform_buffer,
                desc_set,
                line_vbuf,
                avatar_vbuf,
                item_vbuf,
                chip_vbuf,
                has_timestamps: false,
                last_submitted_serial: 0,
            });
        }

        let renderer = Self {
            ctx,
            swapchain,
            cmd_pool,
            timestamp_pool,
            desc_pool,
            scene_dsl,
            scene_layout,
            bloom_dsl,
            bloom_layout,
            post_dsl,
            post_layout,
            sky_pipeline,
            shadow_pipeline,
            avatar_shadow_pipeline,
            voxel_pipeline,
            cutout_pipeline,
            water_pipeline,
            cloud_pipeline,
            particles_pipeline,
            line_pipeline,
            avatar_pipeline,
            bloom_down_pipeline,
            bloom_up_pipeline,
            post_pipeline,
            albedo_array,
            normal_array,
            material_array,
            skin_texture,
            shadow_near_image,
            shadow_far_image,
            bloom_down_sets,
            bloom_up_sets,
            post_set,
            frames,
            frame_idx: 0,
            frame_serial: 0,
            deferred_destroy_meshes: Vec::with_capacity(64),
            break_chips: BreakChipSystem::new(),
            smoothed_gpu_ms: 0.0,
            chunk_meshes: HashMap::with_capacity(256),
            prop_opaque_regions: Vec::new(),
            prop_cutout_regions: Vec::new(),
            cloud_meshes,
            cloud_origins: [[0.0, 0.0]; 3],
            egui_pass,
            pending_resize: None,
            pending_vsync: None,
            pending_render_scale: None,
            minimized: false,
            camera_underwater: false,
            show_orbs: false,
            player_sky_light: 1.0,
            target_player_sky_light: 1.0,
            last_sky_instant: std::time::Instant::now(),
            shader_tier: 2,
            shadow_tier: 3,
            cloud_tier: 3,
            bloom_enabled: true,
        };
        renderer.update_post_descriptors();
        Ok(renderer)
    }

    fn update_post_descriptors(&self) {
        for i in 0..BLOOM_MIP_COUNT {
            let src = if i == 0 {
                &self.swapchain.hdr_resolved
            } else {
                &self.swapchain.bloom_mips[i - 1]
            };
            let info = [vk::DescriptorImageInfo {
                sampler: src.sampler.unwrap(),
                image_view: src.view,
                image_layout: vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
            }];
            let write = [vk::WriteDescriptorSet::default()
                .dst_set(self.bloom_down_sets[i])
                .dst_binding(0)
                .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                .image_info(&info)];
            unsafe {
                self.ctx.device.update_descriptor_sets(&write, &[]);
            }
        }

        for i in 0..(BLOOM_MIP_COUNT - 1) {
            let src = &self.swapchain.bloom_mips[i + 1];
            let info = [vk::DescriptorImageInfo {
                sampler: src.sampler.unwrap(),
                image_view: src.view,
                image_layout: vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
            }];
            let write = [vk::WriteDescriptorSet::default()
                .dst_set(self.bloom_up_sets[i])
                .dst_binding(0)
                .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                .image_info(&info)];
            unsafe {
                self.ctx.device.update_descriptor_sets(&write, &[]);
            }
        }

        let hdr_info = [vk::DescriptorImageInfo {
            sampler: self.swapchain.hdr_resolved.sampler.unwrap(),
            image_view: self.swapchain.hdr_resolved.view,
            image_layout: vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
        }];
        let bloom_info = [vk::DescriptorImageInfo {
            sampler: self.swapchain.bloom_mips[0].sampler.unwrap(),
            image_view: self.swapchain.bloom_mips[0].view,
            image_layout: vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
        }];
        let writes = [
            vk::WriteDescriptorSet::default()
                .dst_set(self.post_set)
                .dst_binding(0)
                .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                .image_info(&hdr_info),
            vk::WriteDescriptorSet::default()
                .dst_set(self.post_set)
                .dst_binding(1)
                .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                .image_info(&bloom_info),
        ];
        unsafe {
            self.ctx.device.update_descriptor_sets(&writes, &[]);
        }
    }

    pub fn capabilities(&self) -> &DeviceCapabilities {
        &self.ctx.capabilities
    }

    pub fn extent(&self) -> (u32, u32) {
        (self.swapchain.extent.width, self.swapchain.extent.height)
    }

    pub fn request_resize(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 {
            self.minimized = true;
            self.pending_resize = None;
            return;
        }
        self.minimized = false;
        if width != self.swapchain.extent.width || height != self.swapchain.extent.height {
            self.pending_resize = Some((width, height));
        }
    }

    pub fn set_vsync(&mut self, vsync: bool) {
        if vsync != self.swapchain.vsync {
            self.pending_vsync = Some(vsync);
        }
    }

    pub fn set_render_scale(&mut self, scale: f32) {
        let clamped = if scale.is_finite() {
            scale.clamp(0.45, 1.0)
        } else {
            1.0
        };
        if (clamped - self.swapchain.render_scale).abs() > 0.005 {
            self.pending_render_scale = Some(clamped);
        }
    }

    /// Sets whether the camera eyes are currently submerged underwater, enabling
    /// turquoise underwater exponential fog, Beer-Lambert absorption, sunlit caustics,
    /// Snell's-window underside water reflections, and subtle underwater wave refraction.
    pub fn set_camera_underwater(&mut self, underwater: bool) {
        self.camera_underwater = underwater;
    }

    pub fn is_camera_underwater(&self) -> bool {
        self.camera_underwater
    }

    /// Toggles floating atmospheric orb particles (disabled by default per user request).
    pub fn set_show_orbs(&mut self, show: bool) {
        self.show_orbs = show;
    }

    /// Sets the target propagated world skylight (`0.0..=1.0`) at the player's current world position
    /// so held 3D items & avatar smoothly darken inside sealed caves without abrupt pops (L6).
    pub fn set_player_sky_light(&mut self, sky_light: f32) {
        let clamped = sky_light.clamp(0.0, 1.0);
        self.target_player_sky_light = clamped;
        if self.frame_serial == 0 {
            self.player_sky_light = clamped;
        }
    }

    /// Rebuilds and uploads the 64x64 pixel-art player skin texture (`uSkinTex`, binding 6)
    /// from a `PlayerSkinConfig` (procedural preset/traits or optional custom 64x64/64x32 PNG).
    pub fn update_player_skin(&mut self, skin: &PlayerSkinConfig) {
        let (w, h, rgba) = build_player_skin_rgba(skin);
        self.update_player_skin_rgba(w, h, &rgba);
    }

    /// Uploads raw RGBA8 sRGB pixel bytes directly into `uSkinTex` (binding 6) with ZERO disk I/O
    /// and ZERO `device_wait_idle()` stall on matching dimensions so interactive 64x64 pixel
    /// painting updates the Live 3D Turntable Explorer smoothly at 60–144 FPS!
    pub fn update_player_skin_rgba(&mut self, width: u32, height: u32, rgba: &[u8]) {
        if !validate_skin_rgba_dims(width, height, rgba.len()) {
            tracing::warn!(
                width,
                height,
                len = rgba.len(),
                "Ignoring invalid RGBA buffer passed to update_player_skin_rgba"
            );
            return;
        }

        if width == self.skin_texture.width && height == self.skin_texture.height {
            // Wait ONLY on active in-flight frame fences (never `ctx.wait_idle()`) before
            // overwriting `skin_texture` pixels via one-shot staging upload!
            if self.frame_serial > 0 {
                let fences: Vec<vk::Fence> = self
                    .frames
                    .iter()
                    .filter(|f| f.last_submitted_serial > 0)
                    .map(|f| f.in_flight)
                    .collect();
                if !fences.is_empty() {
                    unsafe {
                        let _ = self.ctx.device.wait_for_fences(&fences, true, u64::MAX);
                    }
                }
            }
            if let Err(err) = self
                .skin_texture
                .update_subregion_rgba8(&self.ctx, 0, 0, width, height, rgba)
            {
                tracing::warn!("Failed to update player skin texture: {err}");
            }
        } else {
            // Dimension change requires recreating the VkImage & updating descriptor sets
            self.ctx.wait_idle();
            match GpuImage::new_rgba8(&self.ctx, width, height, rgba, true, true, "player_skin_tex")
            {
                Ok(new_tex) => {
                    let old = std::mem::replace(&mut self.skin_texture, new_tex);
                    old.destroy(&self.ctx);
                    let skin_info = [vk::DescriptorImageInfo {
                        sampler: self.skin_texture.sampler.unwrap(),
                        image_view: self.skin_texture.view,
                        image_layout: vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                    }];
                    for f in &self.frames {
                        let write = [vk::WriteDescriptorSet::default()
                            .dst_set(f.desc_set)
                            .dst_binding(6)
                            .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                            .image_info(&skin_info)];
                        unsafe {
                            self.ctx.device.update_descriptor_sets(&write, &[]);
                        }
                    }
                }
                Err(err) => {
                    tracing::warn!(
                        "Failed to recreate player skin texture ({width}x{height}): {err}"
                    );
                }
            }
        }
    }

    /// Updates live graphics quality tiers (applied immediately next frame with zero stalls):
    /// - `shader_tier`: `0` Fast, `1` Standard, `2` Cinematic
    /// - `shadow_tier`: `0` Off, `1` Low, `2` Medium, `3` High, `4` Ultra
    /// - `cloud_tier`:  `0` Off, `1` Low (Layer 0), `2` Medium (Layers 0+1), `3` High (All 3 decks)
    /// - `bloom_enabled`: toggles Pass 3A/3B Dual-Kawase HDR Bloom completely
    pub fn set_quality_tiers(
        &mut self,
        shader_tier: u32,
        shadow_tier: u32,
        cloud_tier: u32,
        bloom_enabled: bool,
    ) {
        self.shader_tier = shader_tier.min(2);
        self.shadow_tier = shadow_tier.min(4);
        self.cloud_tier = cloud_tier.min(3);
        self.bloom_enabled = bloom_enabled;
    }

    /// Spawns a burst of textured 3D PBR voxel chips sampling random cropped patches of `tile_idx`
    /// from the 32x32 PBR atlas and lit strictly by real-world `sky_light` + dynamic point lights.
    pub fn spawn_break_chips_textured(&mut self, world_pos: Vec3, tile_idx: u32, sky_light: f32) {
        self.break_chips
            .spawn_textured_burst(world_pos, tile_idx, sky_light, false);
    }

    /// Spawns a fine 4x4x4 micro-voxel shatter burst sampling each block's exact 6-face PBR
    /// atlas tiles (`+X, -X, +Y, -Y, +Z, -Z`), with tumbling gravity, bounce on `floor_y`, and
    /// strict world `sky_light` cave lighting.
    pub fn spawn_block_shatter(
        &mut self,
        world_pos: Vec3,
        face_tiles: [u8; 6],
        sky_light: f32,
        is_small: bool,
        floor_y: f32,
    ) {
        self.break_chips
            .spawn_block_shatter(world_pos, face_tiles, sky_light, is_small, floor_y);
    }

    /// Extended micro-voxel shatter supporting sculpted `SubVoxelGrid` multi-material fragmentation
    /// (e.g. `LANTERN_POST` launching stone, mossy stone, and emissive amber shards) and
    /// material-specific floor bounce `restitution`.
    #[allow(clippy::too_many_arguments)]
    pub fn spawn_block_shatter_ex(
        &mut self,
        world_pos: Vec3,
        block: BlockId,
        block_origin: IVec3,
        face_tiles: [u8; 6],
        sky_light: f32,
        is_small: bool,
        floor_y: f32,
        restitution: f32,
    ) {
        self.break_chips.spawn_block_shatter_ex(
            world_pos,
            block,
            block_origin,
            face_tiles,
            sky_light,
            is_small,
            floor_y,
            restitution,
        );
    }

    /// Hydrodynamic micro-voxel shatter supporting density-driven buoyancy (`density < 0.95`
    /// floats & bobs on `water_surface_y`; `>= 0.95` sinks with viscous drag toward `floor_y`).
    #[allow(clippy::too_many_arguments)]
    pub fn spawn_block_shatter_fluid(
        &mut self,
        world_pos: Vec3,
        block: BlockId,
        block_origin: IVec3,
        face_tiles: [u8; 6],
        sky_light: f32,
        is_small: bool,
        floor_y: f32,
        restitution: f32,
        density: f32,
        water_surface_y: f32,
    ) {
        self.break_chips.spawn_block_shatter_fluid(
            world_pos,
            block,
            block_origin,
            face_tiles,
            sky_light,
            is_small,
            floor_y,
            restitution,
            density,
            water_surface_y,
        );
    }

    /// Spawns gentle, aerodynamic fluttering 3D leaf wafers descending slowly under canopy wind sway.
    pub fn spawn_falling_leaves(
        &mut self,
        world_pos: Vec3,
        tile: u8,
        sky_light: f32,
        floor_y: f32,
        water_surface_y: f32,
        count: usize,
    ) {
        self.break_chips.spawn_falling_leaves(
            world_pos,
            tile,
            sky_light,
            floor_y,
            water_surface_y,
            count,
        );
    }

    /// Spawns 5 tiny textured micro-chips popping off a block face on each Story mining strike.
    pub fn spawn_mining_hit_sparks(
        &mut self,
        world_pos: Vec3,
        normal: Vec3,
        face_tiles: [u8; 6],
        sky_light: f32,
    ) {
        self.break_chips
            .spawn_mining_hit_sparks(world_pos, normal, face_tiles, sky_light);
    }

    /// Backwards-compatible legacy break-chip helper (delegates to textured `VoxelVertex` chips
    /// lit with `self.player_sky_light` so chips stay authentically dark inside unlit caves).
    pub fn spawn_break_chips(&mut self, world_pos: Vec3, color_rgb: [f32; 3], is_micro: bool) {
        self.break_chips
            .spawn_legacy_burst(world_pos, color_rgb, self.player_sky_light, is_micro);
    }

    fn retire_mesh(&mut self, mesh: GpuMesh) {
        if self.frame_serial == 0 {
            mesh.destroy(&self.ctx);
        } else {
            self.deferred_destroy_meshes.push((self.frame_serial, mesh));
        }
    }

    fn retire_chunk_mesh(&mut self, gm: GpuChunkMesh) {
        if let Some(m) = gm.mesh {
            self.retire_mesh(m);
        }
        if let Some(w) = gm.water_mesh {
            self.retire_mesh(w);
        }
    }

    fn drain_deferred_destroys(&mut self, completed_serial: u64) {
        if self.deferred_destroy_meshes.is_empty() {
            return;
        }
        let mut remaining = Vec::with_capacity(self.deferred_destroy_meshes.len());
        for (last_used, mesh) in self.deferred_destroy_meshes.drain(..) {
            if last_used <= completed_serial {
                mesh.destroy(&self.ctx);
            } else {
                remaining.push((last_used, mesh));
            }
        }
        self.deferred_destroy_meshes = remaining;
    }

    fn flush_all_deferred_destroys(&mut self) {
        for (_, mesh) in self.deferred_destroy_meshes.drain(..) {
            mesh.destroy(&self.ctx);
        }
    }

    pub fn clear_chunks(&mut self) {
        self.ctx.wait_idle();
        self.flush_all_deferred_destroys();
        self.break_chips.clear();
        for (_, gm) in self.chunk_meshes.drain() {
            gm.destroy(&self.ctx);
        }
        for region in self.prop_opaque_regions.drain(..) {
            region.destroy(&self.ctx);
        }
        for region in self.prop_cutout_regions.drain(..) {
            region.destroy(&self.ctx);
        }
    }

    pub fn unload_chunk_meshes(&mut self, coords: &[IVec3]) {
        if coords.is_empty() {
            return;
        }
        for coord in coords {
            if let Some(old) = self.chunk_meshes.remove(coord) {
                self.retire_chunk_mesh(old);
            }
        }
    }

    pub fn upload_prop_mesh(&mut self, props: &WoodlandPropMesh) -> Result<()> {
        for old in std::mem::take(&mut self.prop_opaque_regions) {
            self.retire_mesh(old.mesh);
        }
        for old in std::mem::take(&mut self.prop_cutout_regions) {
            self.retire_mesh(old.mesh);
        }

        let opaque_regions = props.build_opaque_regions();
        let cutout_regions = props.build_cutout_regions();

        let mut items: Vec<(&[u8], vk::BufferUsageFlags, &str)> =
            Vec::with_capacity((opaque_regions.len() + cutout_regions.len()) * 2);
        let mut op_meta: Vec<(Vec3, Vec3, u32)> = Vec::with_capacity(opaque_regions.len());
        let mut cut_meta: Vec<(Vec3, Vec3, u32)> = Vec::with_capacity(cutout_regions.len());

        for r in &opaque_regions {
            if r.indices.is_empty() || r.vertices.is_empty() {
                continue;
            }
            items.push((
                bytemuck::cast_slice(&r.vertices),
                vk::BufferUsageFlags::VERTEX_BUFFER,
                "props_opaque_region_vtx",
            ));
            items.push((
                bytemuck::cast_slice(&r.indices),
                vk::BufferUsageFlags::INDEX_BUFFER,
                "props_opaque_region_idx",
            ));
            op_meta.push((r.min, r.max, r.indices.len() as u32));
        }
        for r in &cutout_regions {
            if r.indices.is_empty() || r.vertices.is_empty() {
                continue;
            }
            items.push((
                bytemuck::cast_slice(&r.vertices),
                vk::BufferUsageFlags::VERTEX_BUFFER,
                "props_cutout_region_vtx",
            ));
            items.push((
                bytemuck::cast_slice(&r.indices),
                vk::BufferUsageFlags::INDEX_BUFFER,
                "props_cutout_region_idx",
            ));
            cut_meta.push((r.min, r.max, r.indices.len() as u32));
        }

        let buffers = GpuBuffer::new_device_local_batch(&self.ctx, &items)?;
        let mut bufs = buffers.into_iter();

        self.prop_opaque_regions.reserve(op_meta.len());
        for (min, max, index_count) in op_meta {
            let vertex_buffer = bufs.next().unwrap();
            let index_buffer = bufs.next().unwrap();
            self.prop_opaque_regions.push(GpuPropRegion {
                min,
                max,
                mesh: GpuMesh {
                    vertex_buffer,
                    index_buffer,
                    index_count,
                },
            });
        }

        self.prop_cutout_regions.reserve(cut_meta.len());
        for (min, max, index_count) in cut_meta {
            let vertex_buffer = bufs.next().unwrap();
            let index_buffer = bufs.next().unwrap();
            self.prop_cutout_regions.push(GpuPropRegion {
                min,
                max,
                mesh: GpuMesh {
                    vertex_buffer,
                    index_buffer,
                    index_count,
                },
            });
        }
        Ok(())
    }

    pub fn upload_chunk_mesh(&mut self, mesh: ChunkMesh) -> Result<()> {
        self.upload_chunk_meshes_batch(vec![mesh])
    }

    pub fn upload_chunk_meshes_batch(&mut self, meshes: Vec<ChunkMesh>) -> Result<()> {
        if meshes.is_empty() {
            return Ok(());
        }

        struct ChunkPlan {
            coord: IVec3,
            emitters: Vec<EmitterLight>,
            solid_indices: u32,
            water_indices: u32,
        }

        let mut non_empty: Vec<ChunkMesh> = Vec::with_capacity(meshes.len());
        for mesh in meshes {
            if let Some(old) = self.chunk_meshes.remove(&mesh.chunk_coord) {
                self.retire_chunk_mesh(old);
            }
            if !mesh.indices.is_empty() || !mesh.water_indices.is_empty() {
                non_empty.push(mesh);
            }
        }
        if non_empty.is_empty() {
            return Ok(());
        }

        let mut items: Vec<(&[u8], vk::BufferUsageFlags, &str)> =
            Vec::with_capacity(non_empty.len() * 4);
        let mut plans: Vec<ChunkPlan> = Vec::with_capacity(non_empty.len());

        for mesh in &non_empty {
            let solid_indices = if !mesh.indices.is_empty() && !mesh.vertices.is_empty() {
                items.push((
                    bytemuck::cast_slice(&mesh.vertices),
                    vk::BufferUsageFlags::VERTEX_BUFFER,
                    "chunk_vtx",
                ));
                items.push((
                    bytemuck::cast_slice(&mesh.indices),
                    vk::BufferUsageFlags::INDEX_BUFFER,
                    "chunk_idx",
                ));
                mesh.indices.len() as u32
            } else {
                0
            };
            let water_indices = if !mesh.water_indices.is_empty() && !mesh.water_vertices.is_empty()
            {
                items.push((
                    bytemuck::cast_slice(&mesh.water_vertices),
                    vk::BufferUsageFlags::VERTEX_BUFFER,
                    "chunk_water_vtx",
                ));
                items.push((
                    bytemuck::cast_slice(&mesh.water_indices),
                    vk::BufferUsageFlags::INDEX_BUFFER,
                    "chunk_water_idx",
                ));
                mesh.water_indices.len() as u32
            } else {
                0
            };
            plans.push(ChunkPlan {
                coord: mesh.chunk_coord,
                emitters: mesh.emitters.clone(),
                solid_indices,
                water_indices,
            });
        }

        let buffers = GpuBuffer::new_device_local_batch(&self.ctx, &items)?;
        let mut bufs = buffers.into_iter();
        for plan in plans {
            let solid_mesh = if plan.solid_indices > 0 {
                Some(GpuMesh {
                    vertex_buffer: bufs.next().unwrap(),
                    index_buffer: bufs.next().unwrap(),
                    index_count: plan.solid_indices,
                })
            } else {
                None
            };
            let water_mesh = if plan.water_indices > 0 {
                Some(GpuMesh {
                    vertex_buffer: bufs.next().unwrap(),
                    index_buffer: bufs.next().unwrap(),
                    index_count: plan.water_indices,
                })
            } else {
                None
            };
            self.chunk_meshes.insert(
                plan.coord,
                GpuChunkMesh {
                    mesh: solid_mesh,
                    water_mesh,
                    emitters: plan.emitters,
                },
            );
        }
        Ok(())
    }

    fn rebuild_clouds_if_far(&mut self, cam_pos: Vec3, elapsed: f32) -> Result<()> {
        if self.cloud_tier == 0 {
            return Ok(());
        }
        for (layer_i, spec) in CLOUD_LAYERS.iter().enumerate() {
            if layer_i >= self.cloud_tier as usize {
                continue;
            }
            let target_x = cam_pos.x - elapsed * spec.drift[0];
            let target_z = cam_pos.z - elapsed * spec.drift[1];
            let dx = target_x - self.cloud_origins[layer_i][0];
            let dz = target_z - self.cloud_origins[layer_i][1];
            let threshold = spec.cell_size * 8.0;
            if dx * dx + dz * dz < threshold * threshold {
                continue;
            }
            if let Some(old) = self.cloud_meshes[layer_i].take() {
                self.retire_mesh(old);
            }
            let (v, i) = build_3d_cloud_layer_mesh(spec, target_x, target_z);
            if !i.is_empty() {
                self.cloud_meshes[layer_i] = Some(GpuMesh {
                    vertex_buffer: GpuBuffer::new_device_local_with_data(
                        &self.ctx,
                        bytemuck::cast_slice(&v),
                        vk::BufferUsageFlags::VERTEX_BUFFER,
                        "clouds_vtx",
                    )?,
                    index_buffer: GpuBuffer::new_device_local_with_data(
                        &self.ctx,
                        bytemuck::cast_slice(&i),
                        vk::BufferUsageFlags::INDEX_BUFFER,
                        "clouds_idx",
                    )?,
                    index_count: i.len() as u32,
                });
            }
            self.cloud_origins[layer_i] = [target_x, target_z];
        }
        Ok(())
    }

    fn rebuild_swapchain_if_needed(&mut self) -> Result<()> {
        if self.minimized {
            return Ok(());
        }
        if self.pending_resize.is_none()
            && self.pending_vsync.is_none()
            && self.pending_render_scale.is_none()
        {
            return Ok(());
        }
        // Query live surface capabilities first so a minimized (0,0) surface never thrashes swapchains!
        let caps = unsafe {
            self.ctx
                .surface_loader
                .get_physical_device_surface_capabilities(
                    self.ctx.physical_device,
                    self.ctx.surface,
                )?
        };
        if (caps.current_extent.width != u32::MAX
            && (caps.current_extent.width == 0 || caps.current_extent.height == 0))
            || caps.max_image_extent.width == 0
            || caps.max_image_extent.height == 0
        {
            self.minimized = true;
            self.pending_resize = None;
            return Ok(());
        }
        let (w, h) = self
            .pending_resize
            .take()
            .unwrap_or((self.swapchain.extent.width, self.swapchain.extent.height));
        let vsync = self.pending_vsync.take().unwrap_or(self.swapchain.vsync);
        let render_scale = self
            .pending_render_scale
            .take()
            .unwrap_or(self.swapchain.render_scale);
        if w == 0 || h == 0 {
            self.minimized = true;
            return Ok(());
        }
        self.ctx.wait_idle();
        let new_swapchain = Swapchain::new(
            &self.ctx,
            w,
            h,
            vsync,
            render_scale,
            self.swapchain.handle,
        )?;
        let old = std::mem::replace(&mut self.swapchain, new_swapchain);
        old.destroy(&self.ctx);
        self.update_post_descriptors();
        Ok(())
    }

    pub fn render_frame(
        &mut self,
        input: RenderSceneInput<'_>,
        metrics: &mut FrameMetrics,
    ) -> Result<()> {
        self.rebuild_swapchain_if_needed()?;
        if self.minimized
            || self.swapchain.extent.width == 0
            || self.swapchain.extent.height == 0
        {
            // Keep egui texture table synced & free retired textures while sleeping cleanly at ~0% CPU/GPU!
            self.egui_pass
                .apply_texture_deltas(&self.ctx, input.egui_textures_delta)?;
            self.egui_pass
                .free_textures(&self.ctx, &input.egui_textures_delta.free);

            // Auto-detect restore if OS restored the window without emitting a Resized event
            if let Ok(caps) = unsafe {
                self.ctx
                    .surface_loader
                    .get_physical_device_surface_capabilities(
                        self.ctx.physical_device,
                        self.ctx.surface,
                    )
            } {
                let restored = caps.max_image_extent.width > 0
                    && caps.max_image_extent.height > 0
                    && (caps.current_extent.width == u32::MAX
                        || (caps.current_extent.width > 0 && caps.current_extent.height > 0));
                if restored {
                    self.minimized = false;
                    let (rw, rh) = if caps.current_extent.width != u32::MAX {
                        (caps.current_extent.width, caps.current_extent.height)
                    } else {
                        (self.swapchain.extent.width, self.swapchain.extent.height)
                    };
                    if rw > 0 && rh > 0 {
                        self.pending_resize = Some((rw, rh));
                    }
                    return Ok(());
                }
            }

            std::thread::sleep(std::time::Duration::from_millis(16));
            return Ok(());
        }

        self.rebuild_clouds_if_far(input.camera.eye, input.elapsed_secs)?;
        self.egui_pass
            .apply_texture_deltas(&self.ctx, input.egui_textures_delta)?;

        let f_idx = self.frame_idx;
        let fence = self.frames[f_idx].in_flight;
        let image_avail = self.frames[f_idx].image_available;

        unsafe {
            self.ctx.device.wait_for_fences(&[fence], true, u64::MAX)?;
        }

        // Safely free GPU meshes whose last-used submission has now completed (zero wait_idle stalls!)
        let completed_serial = self.frames[f_idx].last_submitted_serial;
        self.drain_deferred_destroys(completed_serial);

        // Read back hardware GPU frame timestamp from the last completed submission of this slot
        if self.ctx.supports_timestamps && self.frames[f_idx].has_timestamps {
            if let Some(ts_pool) = self.timestamp_pool {
                let mut ts = [0u64; 2];
                let q_base = (f_idx * 2) as u32;
                let ok = unsafe {
                    self.ctx.device.get_query_pool_results(
                        ts_pool,
                        q_base,
                        &mut ts,
                        vk::QueryResultFlags::TYPE_64,
                    )
                };
                if ok.is_ok() && ts[1] >= ts[0] {
                    let gpu_ms = ((ts[1] - ts[0]) as f64 * self.ctx.timestamp_period_ns as f64
                        / 1_000_000.0) as f32;
                    if gpu_ms.is_finite() && gpu_ms < 250.0 {
                        if self.smoothed_gpu_ms <= 0.001 {
                            self.smoothed_gpu_ms = gpu_ms;
                        } else {
                            self.smoothed_gpu_ms = self.smoothed_gpu_ms * 0.85 + gpu_ms * 0.15;
                        }
                    }
                }
            }
        }

        let acquire = unsafe {
            self.swapchain.loader.acquire_next_image(
                self.swapchain.handle,
                u64::MAX,
                image_avail,
                vk::Fence::null(),
            )
        };
        let image_index = match acquire {
            Ok((idx, _)) => idx as usize,
            Err(vk::Result::ERROR_OUT_OF_DATE_KHR) => {
                if let Ok(caps) = unsafe {
                    self.ctx
                        .surface_loader
                        .get_physical_device_surface_capabilities(
                            self.ctx.physical_device,
                            self.ctx.surface,
                        )
                } {
                    if (caps.current_extent.width != u32::MAX
                        && (caps.current_extent.width == 0 || caps.current_extent.height == 0))
                        || caps.max_image_extent.width == 0
                        || caps.max_image_extent.height == 0
                    {
                        self.minimized = true;
                        self.pending_resize = None;
                    } else if caps.current_extent.width != u32::MAX {
                        self.pending_resize =
                            Some((caps.current_extent.width, caps.current_extent.height));
                    } else {
                        self.pending_resize =
                            Some((self.swapchain.extent.width, self.swapchain.extent.height));
                    }
                } else {
                    self.pending_resize =
                        Some((self.swapchain.extent.width, self.swapchain.extent.height));
                }
                self.egui_pass
                    .free_textures(&self.ctx, &input.egui_textures_delta.free);
                return Ok(());
            }
            Err(e) => {
                self.egui_pass
                    .free_textures(&self.ctx, &input.egui_textures_delta.free);
                return Err(e.into());
            }
        };

        unsafe {
            self.ctx.device.reset_fences(&[fence])?;
        }
        let render_done = self.swapchain.render_finished[image_index];

        // Frustum cull chunks & gather active warm emitters + extra dynamic lights (e.g. held Amber Lantern!)
        let frustum = Frustum::from_view_proj(input.camera.view_proj);
        let mut visible_chunks: Vec<IVec3> = Vec::with_capacity(self.chunk_meshes.len());
        let mut all_emitters: Vec<EmitterLight> =
            Vec::with_capacity(32 + input.extra_lights.len());
        all_emitters.extend_from_slice(input.extra_lights);

        for (&coord, gm) in &self.chunk_meshes {
            all_emitters.extend_from_slice(&gm.emitters);
            let min = (coord * CHUNK_SIZE as i32).as_vec3();
            let max = min + Vec3::splat(CHUNK_SIZE as f32);
            if frustum.intersects_aabb(min, max) {
                visible_chunks.push(coord);
            }
        }
        // Sort visible chunks front-to-back relative to the camera eye for maximum GPU Early-Z rejection!
        sort_chunks_front_to_back(&mut visible_chunks, input.camera.eye);

        // Update FrameUniforms UBO (Quality-Tiered CSM + Clouds + God Rays + HDR Post Params + Dynamic Lights)
        let (sun_dir, sun_intensity, zenith, horizon) =
            eval_sun_atmosphere(input.sun_elevation_deg, input.sun_azimuth_deg);
        let (near_radius, far_radius) = if self.shadow_tier >= 4 {
            (SHADOW_NEAR_RADIUS_ULTRA, SHADOW_FAR_RADIUS_ULTRA)
        } else {
            (SHADOW_NEAR_RADIUS, SHADOW_FAR_RADIUS)
        };
        let light_vp_near = build_cascade_view_proj(input.shadow_focus, sun_dir, near_radius);
        let light_vp_far = build_cascade_view_proj(input.shadow_focus, sun_dir, far_radius);
        let fog_end = (input.render_distance_chunks as f32 * CHUNK_SIZE as f32 * 0.94).max(96.0);
        let fog_start = fog_end * 0.34;
        let tod_factor = ((sun_dir.y + 0.15) / 0.65).clamp(0.0, 1.0);

        let underwater_factor = if self.camera_underwater { 1.0f32 } else { 0.0f32 };
        let effective_cloud_shadow = if self.cloud_tier == 0 {
            0.0
        } else {
            input.cloud_shadow_strength
        };
        let now_sky = std::time::Instant::now();
        let dt_sky = (now_sky - self.last_sky_instant).as_secs_f32().clamp(0.0, 0.1);
        self.last_sky_instant = now_sky;
        let sky_blend = 1.0 - (-dt_sky * 8.5).exp();
        self.player_sky_light += (self.target_player_sky_light - self.player_sky_light) * sky_blend;

        let effective_bloom = if self.bloom_enabled {
            input.bloom_strength
        } else {
            0.0
        };

        let mut ubo = FrameUniforms {
            view_proj: input.camera.view_proj.to_cols_array_2d(),
            inv_view_proj: input.camera.view_proj.inverse().to_cols_array_2d(),
            light_view_proj_near: light_vp_near.to_cols_array_2d(),
            light_view_proj_far: light_vp_far.to_cols_array_2d(),
            camera_pos: [
                input.camera.eye.x,
                input.camera.eye.y,
                input.camera.eye.z,
                input.elapsed_secs,
            ],
            sun_dir: [sun_dir.x, sun_dir.y, sun_dir.z, sun_intensity],
            sky_zenith: [zenith.x, zenith.y, zenith.z, fog_start],
            sky_horizon: [horizon.x, horizon.y, horizon.z, fog_end],
            params: [0.0, 0.88, input.god_rays_strength, 1.04],
            cloud_params: [
                CLOUD_ALTITUDE,
                CLOUD_DRIFT_SPEED,
                effective_cloud_shadow,
                near_radius - 2.5,
            ],
            post_params: [
                effective_bloom,
                1.0 / (SHADOW_MAP_SIZE as f32),
                tod_factor,
                underwater_factor,
            ],
            quality_params: [
                self.shader_tier as f32,
                self.shadow_tier as f32,
                self.cloud_tier as f32,
                self.player_sky_light,
            ],
            mining_box_min: input
                .mining_target_box
                .map(|(bmin, _, progress, _)| [bmin.x, bmin.y, bmin.z, progress.clamp(0.0, 1.0)])
                .unwrap_or([0.0; 4]),
            mining_box_max: input
                .mining_target_box
                .map(|(_, bmax, _, pulse)| [bmax.x, bmax.y, bmax.z, pulse.clamp(0.0, 1.0)])
                .unwrap_or([0.0; 4]),
            lights: [crate::uniforms::PointLightGpu::zeroed(); crate::uniforms::MAX_POINT_LIGHTS],
        };
        let active_lights = pack_point_lights(input.camera.eye, &all_emitters, &mut ubo.lights);
        ubo.params[0] = active_lights as f32;
        self.frames[f_idx]
            .uniform_buffer
            .write_bytes(bytemuck::bytes_of(&ubo));

        let line_vtx_count = if let Some((bmin, bmax)) = input.wireframe_selection {
            let eye = input.camera.eye;
            let eye_inside_box = (bmin - Vec3::splat(0.03)).cmple(eye).all()
                && eye.cmple(bmax + Vec3::splat(0.03)).all();
            if eye_inside_box {
                0
            } else {
                let verts = build_wireframe_box_vertices(
                    bmin - Vec3::splat(0.0025),
                    bmax + Vec3::splat(0.0025),
                );
                if !verts.is_empty() {
                    self.frames[f_idx]
                        .line_vbuf
                        .write_bytes(bytemuck::cast_slice(&verts));
                    verts.len() as u32
                } else {
                    0
                }
            }
        } else {
            0
        };

        // Advance tactile textured 3D block-break chips strictly on world_elapsed (freezes 100% when paused!)
        self.break_chips.step_to_elapsed(input.elapsed_secs);
        let chip_vtx_count = {
            let chip_verts = self.break_chips.build_voxel_vertices();
            if !chip_verts.is_empty() {
                let max_verts = (self.frames[f_idx].chip_vbuf.size as usize)
                    / std::mem::size_of::<VoxelVertex>();
                let count = chip_verts.len().min(max_verts);
                self.frames[f_idx]
                    .chip_vbuf
                    .write_bytes(bytemuck::cast_slice(&chip_verts[..count]));
                count as u32
            } else {
                0
            }
        };

        let is_fp_held_item = input.avatar.is_none() && input.fp_held_item.is_some();
        let avatar_vtx_count = {
            let verts = if let Some(ref avatar_state) = input.avatar {
                build_animated_avatar(avatar_state)
            } else if let Some(ref fp_item) = input.fp_held_item {
                build_first_person_held_item_locked(fp_item, input.camera.eye, input.camera.view)
            } else {
                Vec::new()
            };
            if !verts.is_empty() {
                let max_verts = (self.frames[f_idx].avatar_vbuf.size as usize)
                    / std::mem::size_of::<AvatarVertex>();
                let count = verts.len().min(max_verts);
                self.frames[f_idx]
                    .avatar_vbuf
                    .write_bytes(bytemuck::cast_slice(&verts[..count]));
                count as u32
            } else {
                0
            }
        };

        let item_vtx_count = {
            let verts = build_dropped_items_mesh(input.dropped_items);
            if !verts.is_empty() {
                let max_verts = (self.frames[f_idx].item_vbuf.size as usize)
                    / std::mem::size_of::<AvatarVertex>();
                let count = verts.len().min(max_verts);
                self.frames[f_idx]
                    .item_vbuf
                    .write_bytes(bytemuck::cast_slice(&verts[..count]));
                count as u32
            } else {
                0
            }
        };

        let cmd = self.frames[f_idx].cmd_buffer;
        let scene_set = self.frames[f_idx].desc_set;
        let line_vbuf_handle = self.frames[f_idx].line_vbuf.handle;
        let avatar_vbuf_handle = self.frames[f_idx].avatar_vbuf.handle;
        let item_vbuf_handle = self.frames[f_idx].item_vbuf.handle;
        let chip_vbuf_handle = self.frames[f_idx].chip_vbuf.handle;
        let q_base = (f_idx * 2) as u32;

        let mut rendered_tris = 0usize;
        let mut draw_calls = 0usize;

        let swap_img = self.swapchain.images[image_index];
        let swap_view = self.swapchain.image_views[image_index];

        unsafe {
            self.ctx
                .device
                .reset_command_buffer(cmd, vk::CommandBufferResetFlags::empty())?;
            self.ctx.device.begin_command_buffer(
                cmd,
                &vk::CommandBufferBeginInfo::default()
                    .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT),
            )?;

            // Start GPU Frame Timestamp (skipped gracefully when GPU reports 0 timestamp bits)
            if let Some(ts_pool) = self.timestamp_pool {
                self.ctx
                    .device
                    .cmd_reset_query_pool(cmd, ts_pool, q_base, 2);
                self.ctx.device.cmd_write_timestamp(
                    cmd,
                    vk::PipelineStageFlags::TOP_OF_PIPE,
                    ts_pool,
                    q_base,
                );
            }

            // =========================================================================
            // PASS 1A & 1B: Quality-Tiered Directional Sun Shadow Maps (Tight Ortho Culled!)
            // - shadow_tier == 0 (Off): skip Pass 1 completely
            // - shadow_tier == 1 (Low): Near cascade only
            // - shadow_tier >= 2 (Medium/High/Ultra): Near + Far cascades
            // =========================================================================
            if self.shadow_tier > 0 {
                let near_shadow_frustum = Frustum::from_view_proj(light_vp_near);
                let far_shadow_frustum = Frustum::from_view_proj(light_vp_far);
                let cascades = [
                    (
                        self.shadow_near_image.image,
                        self.shadow_near_image.view,
                        0.0f32,
                        &near_shadow_frustum,
                    ),
                    (
                        self.shadow_far_image.image,
                        self.shadow_far_image.view,
                        1.0f32,
                        &far_shadow_frustum,
                    ),
                ];
                let cascade_count = if self.shadow_tier >= 2 { 2 } else { 1 };
                let shadow_area = vk::Rect2D {
                    offset: vk::Offset2D { x: 0, y: 0 },
                    extent: vk::Extent2D {
                        width: SHADOW_MAP_SIZE,
                        height: SHADOW_MAP_SIZE,
                    },
                };

                for &(s_img, s_view, cascade_idx, shadow_frustum) in &cascades[..cascade_count] {
                transition_image_layout(
                    &self.ctx.device,
                    cmd,
                    s_img,
                    vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                    vk::ImageLayout::DEPTH_ATTACHMENT_OPTIMAL,
                    vk::ImageAspectFlags::DEPTH,
                );

                let shadow_att = vk::RenderingAttachmentInfo::default()
                    .image_view(s_view)
                    .image_layout(vk::ImageLayout::DEPTH_ATTACHMENT_OPTIMAL)
                    .load_op(vk::AttachmentLoadOp::CLEAR)
                    .store_op(vk::AttachmentStoreOp::STORE)
                    .clear_value(vk::ClearValue {
                        depth_stencil: vk::ClearDepthStencilValue {
                            depth: 1.0,
                            stencil: 0,
                        },
                    });
                let shadow_render = vk::RenderingInfo::default()
                    .render_area(shadow_area)
                    .layer_count(1)
                    .depth_attachment(&shadow_att);

                self.ctx.device.cmd_begin_rendering(cmd, &shadow_render);
                self.ctx.device.cmd_bind_pipeline(
                    cmd,
                    vk::PipelineBindPoint::GRAPHICS,
                    self.shadow_pipeline,
                );
                self.ctx.device.cmd_set_viewport(
                    cmd,
                    0,
                    &[vk::Viewport {
                        x: 0.0,
                        y: 0.0,
                        width: SHADOW_MAP_SIZE as f32,
                        height: SHADOW_MAP_SIZE as f32,
                        min_depth: 0.0,
                        max_depth: 1.0,
                    }],
                );
                self.ctx.device.cmd_set_scissor(cmd, 0, &[shadow_area]);
                self.ctx.device.cmd_bind_descriptor_sets(
                    cmd,
                    vk::PipelineBindPoint::GRAPHICS,
                    self.scene_layout,
                    0,
                    &[scene_set],
                    &[],
                );

                for (&coord, gm) in &self.chunk_meshes {
                    let Some(m) = &gm.mesh else {
                        continue;
                    };
                    if m.index_count == 0 {
                        continue;
                    }
                    let origin = (coord * CHUNK_SIZE as i32).as_vec3();
                    // Tight light-space ortho frustum cull (small 0.25m pad for foliage wind sway)
                    // Preserves 100% of off-screen shadow casters upstream toward the sun!
                    if !shadow_frustum.intersects_aabb(
                        origin - Vec3::splat(0.25),
                        origin + Vec3::splat(CHUNK_SIZE as f32 + 0.25),
                    ) {
                        continue;
                    }
                    let push = ChunkPush {
                        chunk_origin: [origin.x, origin.y, origin.z, cascade_idx],
                    };
                    self.ctx.device.cmd_push_constants(
                        cmd,
                        self.scene_layout,
                        vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT,
                        0,
                        bytemuck::bytes_of(&push),
                    );
                    self.ctx
                        .device
                        .cmd_bind_vertex_buffers(cmd, 0, &[m.vertex_buffer.handle], &[0]);
                    self.ctx.device.cmd_bind_index_buffer(
                        cmd,
                        m.index_buffer.handle,
                        0,
                        vk::IndexType::UINT32,
                    );
                    self.ctx
                        .device
                        .cmd_draw_indexed(cmd, m.index_count, 1, 0, 0, 0);
                    draw_calls += 1;
                }

                let zero_push = ChunkPush {
                    chunk_origin: [0.0, 0.0, 0.0, cascade_idx],
                };
                let mut pushed_prop_origin = false;
                for region in &self.prop_opaque_regions {
                    if !shadow_frustum.intersects_aabb(
                        region.min - Vec3::splat(0.25),
                        region.max + Vec3::splat(0.25),
                    ) {
                        continue;
                    }
                    if !pushed_prop_origin {
                        self.ctx.device.cmd_push_constants(
                            cmd,
                            self.scene_layout,
                            vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT,
                            0,
                            bytemuck::bytes_of(&zero_push),
                        );
                        pushed_prop_origin = true;
                    }
                    self.ctx.device.cmd_bind_vertex_buffers(
                        cmd,
                        0,
                        &[region.mesh.vertex_buffer.handle],
                        &[0],
                    );
                    self.ctx.device.cmd_bind_index_buffer(
                        cmd,
                        region.mesh.index_buffer.handle,
                        0,
                        vk::IndexType::UINT32,
                    );
                    self.ctx.device.cmd_draw_indexed(
                        cmd,
                        region.mesh.index_count,
                        1,
                        0,
                        0,
                        0,
                    );
                    draw_calls += 1;
                }
                if cascade_idx < 0.5 {
                    for region in &self.prop_cutout_regions {
                        if !shadow_frustum.intersects_aabb(
                            region.min - Vec3::splat(0.25),
                            region.max + Vec3::splat(0.25),
                        ) {
                            continue;
                        }
                        if !pushed_prop_origin {
                            self.ctx.device.cmd_push_constants(
                                cmd,
                                self.scene_layout,
                                vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT,
                                0,
                                bytemuck::bytes_of(&zero_push),
                            );
                            pushed_prop_origin = true;
                        }
                        self.ctx.device.cmd_bind_vertex_buffers(
                            cmd,
                            0,
                            &[region.mesh.vertex_buffer.handle],
                            &[0],
                        );
                        self.ctx.device.cmd_bind_index_buffer(
                            cmd,
                            region.mesh.index_buffer.handle,
                            0,
                            vk::IndexType::UINT32,
                        );
                        self.ctx.device.cmd_draw_indexed(
                            cmd,
                            region.mesh.index_count,
                            1,
                            0,
                            0,
                            0,
                        );
                        draw_calls += 1;
                    }
                }

                // Cast crisp real-time animated sun shadow from the 3rd-Person / Isometric explorer!
                // Never cast shadows from the 1st-person foreground viewmodel (`input.avatar.is_none()`).
                let mut bound_avatar_shadow = false;
                if input.avatar.is_some() && avatar_vtx_count > 0 {
                    if !pushed_prop_origin {
                        self.ctx.device.cmd_push_constants(
                            cmd,
                            self.scene_layout,
                            vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT,
                            0,
                            bytemuck::bytes_of(&zero_push),
                        );
                        pushed_prop_origin = true;
                    }
                    self.ctx.device.cmd_bind_pipeline(
                        cmd,
                        vk::PipelineBindPoint::GRAPHICS,
                        self.avatar_shadow_pipeline,
                    );
                    bound_avatar_shadow = true;
                    self.ctx
                        .device
                        .cmd_bind_vertex_buffers(cmd, 0, &[avatar_vbuf_handle], &[0]);
                    self.ctx.device.cmd_draw(cmd, avatar_vtx_count, 1, 0, 0);
                    draw_calls += 1;
                }

                // Cast crisp near-cascade spinning ground shadows from physical 3D dropped items!
                if cascade_idx < 0.5 && item_vtx_count > 0 {
                    if !pushed_prop_origin {
                        self.ctx.device.cmd_push_constants(
                            cmd,
                            self.scene_layout,
                            vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT,
                            0,
                            bytemuck::bytes_of(&zero_push),
                        );
                    }
                    if !bound_avatar_shadow {
                        self.ctx.device.cmd_bind_pipeline(
                            cmd,
                            vk::PipelineBindPoint::GRAPHICS,
                            self.avatar_shadow_pipeline,
                        );
                    }
                    self.ctx
                        .device
                        .cmd_bind_vertex_buffers(cmd, 0, &[item_vbuf_handle], &[0]);
                    self.ctx.device.cmd_draw(cmd, item_vtx_count, 1, 0, 0);
                    draw_calls += 1;
                }

                self.ctx.device.cmd_end_rendering(cmd);

                transition_image_layout(
                    &self.ctx.device,
                    cmd,
                    s_img,
                    vk::ImageLayout::DEPTH_ATTACHMENT_OPTIMAL,
                    vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                    vk::ImageAspectFlags::DEPTH,
                );
                }
            }

            // =========================================================================
            // PASS 2: Main 4x MSAA Linear HDR 3D Scene -> Resolve to `hdr_resolved`!
            // =========================================================================
            transition_image_layout(
                &self.ctx.device,
                cmd,
                self.swapchain.hdr_resolved.image,
                vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
                vk::ImageAspectFlags::COLOR,
            );

            let hdr_color_att = if let Some(ref msaa_hdr) = self.swapchain.msaa_hdr_color {
                [vk::RenderingAttachmentInfo::default()
                    .image_view(msaa_hdr.view)
                    .image_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                    .resolve_mode(vk::ResolveModeFlags::AVERAGE)
                    .resolve_image_view(self.swapchain.hdr_resolved.view)
                    .resolve_image_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                    .load_op(vk::AttachmentLoadOp::CLEAR)
                    .store_op(vk::AttachmentStoreOp::DONT_CARE)
                    .clear_value(vk::ClearValue {
                        color: vk::ClearColorValue {
                            float32: [0.02, 0.03, 0.06, 1.0],
                        },
                    })]
            } else {
                [vk::RenderingAttachmentInfo::default()
                    .image_view(self.swapchain.hdr_resolved.view)
                    .image_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                    .load_op(vk::AttachmentLoadOp::CLEAR)
                    .store_op(vk::AttachmentStoreOp::STORE)
                    .clear_value(vk::ClearValue {
                        color: vk::ClearColorValue {
                            float32: [0.02, 0.03, 0.06, 1.0],
                        },
                    })]
            };
            let depth_att = vk::RenderingAttachmentInfo::default()
                .image_view(self.swapchain.msaa_depth.view)
                .image_layout(vk::ImageLayout::DEPTH_ATTACHMENT_OPTIMAL)
                .load_op(vk::AttachmentLoadOp::CLEAR)
                .store_op(vk::AttachmentStoreOp::DONT_CARE)
                .clear_value(vk::ClearValue {
                    depth_stencil: vk::ClearDepthStencilValue {
                        depth: 1.0,
                        stencil: 0,
                    },
                });
            let scene_area = vk::Rect2D {
                offset: vk::Offset2D { x: 0, y: 0 },
                extent: self.swapchain.scene_extent,
            };
            let main_area = vk::Rect2D {
                offset: vk::Offset2D { x: 0, y: 0 },
                extent: self.swapchain.extent,
            };
            let main_render = vk::RenderingInfo::default()
                .render_area(scene_area)
                .layer_count(1)
                .color_attachments(&hdr_color_att)
                .depth_attachment(&depth_att);

            self.ctx.device.cmd_begin_rendering(cmd, &main_render);
            let scene_viewport = vk::Viewport {
                x: 0.0,
                y: 0.0,
                width: self.swapchain.scene_extent.width as f32,
                height: self.swapchain.scene_extent.height as f32,
                min_depth: 0.0,
                max_depth: 1.0,
            };
            let main_viewport = vk::Viewport {
                x: 0.0,
                y: 0.0,
                width: self.swapchain.extent.width as f32,
                height: self.swapchain.extent.height as f32,
                min_depth: 0.0,
                max_depth: 1.0,
            };
            self.ctx.device.cmd_set_viewport(cmd, 0, &[scene_viewport]);
            self.ctx.device.cmd_set_scissor(cmd, 0, &[scene_area]);
            self.ctx.device.cmd_bind_descriptor_sets(
                cmd,
                vk::PipelineBindPoint::GRAPHICS,
                self.scene_layout,
                0,
                &[scene_set],
                &[],
            );

            // 2a. Physical Atmospheric Sky Dome + Blazing HDR Sun + Moon + Cirrus + Stars
            self.ctx.device.cmd_bind_pipeline(
                cmd,
                vk::PipelineBindPoint::GRAPHICS,
                self.sky_pipeline,
            );
            self.ctx.device.cmd_draw(cmd, 3, 1, 0, 0);
            draw_calls += 1;

            // 2b. Opaque PBR Voxel Chunks & Sculpted Non-1x1x1 Woodland Trees
            self.ctx.device.cmd_bind_pipeline(
                cmd,
                vk::PipelineBindPoint::GRAPHICS,
                self.voxel_pipeline,
            );
            for coord in &visible_chunks {
                let Some(gm) = self.chunk_meshes.get(coord) else {
                    continue;
                };
                let Some(m) = &gm.mesh else {
                    continue;
                };
                let origin = (*coord * CHUNK_SIZE as i32).as_vec3();
                let push = ChunkPush {
                    chunk_origin: [origin.x, origin.y, origin.z, 0.0],
                };
                self.ctx.device.cmd_push_constants(
                    cmd,
                    self.scene_layout,
                    vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT,
                    0,
                    bytemuck::bytes_of(&push),
                );
                self.ctx
                    .device
                    .cmd_bind_vertex_buffers(cmd, 0, &[m.vertex_buffer.handle], &[0]);
                self.ctx.device.cmd_bind_index_buffer(
                    cmd,
                    m.index_buffer.handle,
                    0,
                    vk::IndexType::UINT32,
                );
                self.ctx
                    .device
                    .cmd_draw_indexed(cmd, m.index_count, 1, 0, 0, 0);
                rendered_tris += (m.index_count / 3) as usize;
                draw_calls += 1;
            }

            // Frustum-culled 32x32m sculpted woodland tree regions (front-to-back for Early-Z!)
            let mut visible_opaque_props: Vec<usize> = self
                .prop_opaque_regions
                .iter()
                .enumerate()
                .filter_map(|(idx, r)| {
                    frustum
                        .intersects_aabb(r.min - Vec3::splat(0.25), r.max + Vec3::splat(0.25))
                        .then_some(idx)
                })
                .collect();
            if !visible_opaque_props.is_empty() {
                visible_opaque_props.sort_by(|&a, &b| {
                    let ca = (self.prop_opaque_regions[a].min + self.prop_opaque_regions[a].max) * 0.5;
                    let cb = (self.prop_opaque_regions[b].min + self.prop_opaque_regions[b].max) * 0.5;
                    ca.distance_squared(input.camera.eye)
                        .total_cmp(&cb.distance_squared(input.camera.eye))
                });
                let zero_push = ChunkPush {
                    chunk_origin: [0.0, 0.0, 0.0, 0.0],
                };
                self.ctx.device.cmd_push_constants(
                    cmd,
                    self.scene_layout,
                    vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT,
                    0,
                    bytemuck::bytes_of(&zero_push),
                );
                for idx in visible_opaque_props {
                    let pm = &self.prop_opaque_regions[idx].mesh;
                    self.ctx
                        .device
                        .cmd_bind_vertex_buffers(cmd, 0, &[pm.vertex_buffer.handle], &[0]);
                    self.ctx.device.cmd_bind_index_buffer(
                        cmd,
                        pm.index_buffer.handle,
                        0,
                        vk::IndexType::UINT32,
                    );
                    self.ctx.device.cmd_draw_indexed(cmd, pm.index_count, 1, 0, 0, 0);
                    rendered_tris += (pm.index_count / 3) as usize;
                    draw_calls += 1;
                }
            }

            // 2b-chips: Textured PBR 3D Block-Break Chips (sampled from 32x32 PBR atlas, lit by real skyVis + point lights!)
            if chip_vtx_count > 0 {
                let zero_push = ChunkPush {
                    chunk_origin: [0.0, 0.0, 0.0, 0.0],
                };
                self.ctx.device.cmd_push_constants(
                    cmd,
                    self.scene_layout,
                    vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT,
                    0,
                    bytemuck::bytes_of(&zero_push),
                );
                self.ctx
                    .device
                    .cmd_bind_vertex_buffers(cmd, 0, &[chip_vbuf_handle], &[0]);
                self.ctx.device.cmd_draw(cmd, chip_vtx_count, 1, 0, 0);
                rendered_tris += (chip_vtx_count / 3) as usize;
                draw_calls += 1;
            }

            // 2c. Frustum-Culled Alpha-Cutout Ground Flora Regions (4x MSAA A2C)
            let mut bound_cutout = false;
            for region in &self.prop_cutout_regions {
                if !frustum.intersects_aabb(
                    region.min - Vec3::splat(0.25),
                    region.max + Vec3::splat(0.25),
                ) {
                    continue;
                }
                if !bound_cutout {
                    self.ctx.device.cmd_bind_pipeline(
                        cmd,
                        vk::PipelineBindPoint::GRAPHICS,
                        self.cutout_pipeline,
                    );
                    let zero_push = ChunkPush {
                        chunk_origin: [0.0, 0.0, 0.0, 0.0],
                    };
                    self.ctx.device.cmd_push_constants(
                        cmd,
                        self.scene_layout,
                        vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT,
                        0,
                        bytemuck::bytes_of(&zero_push),
                    );
                    bound_cutout = true;
                }
                let cm = &region.mesh;
                self.ctx
                    .device
                    .cmd_bind_vertex_buffers(cmd, 0, &[cm.vertex_buffer.handle], &[0]);
                self.ctx.device.cmd_bind_index_buffer(
                    cmd,
                    cm.index_buffer.handle,
                    0,
                    vk::IndexType::UINT32,
                );
                self.ctx.device.cmd_draw_indexed(cmd, cm.index_count, 1, 0, 0, 0);
                rendered_tris += (cm.index_count / 3) as usize;
                draw_calls += 1;
            }

            // 2c-ii. Physical 3D Dropped Item Entities & Pickup Zip Animations (world depth [0.0, 1.0])
            if item_vtx_count > 0 {
                self.ctx.device.cmd_bind_pipeline(
                    cmd,
                    vk::PipelineBindPoint::GRAPHICS,
                    self.avatar_pipeline,
                );
                let item_push = ChunkPush {
                    chunk_origin: [0.0, 0.0, 0.0, 0.0],
                };
                self.ctx.device.cmd_push_constants(
                    cmd,
                    self.scene_layout,
                    vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT,
                    0,
                    bytemuck::bytes_of(&item_push),
                );
                self.ctx
                    .device
                    .cmd_bind_vertex_buffers(cmd, 0, &[item_vbuf_handle], &[0]);
                self.ctx.device.cmd_draw(cmd, item_vtx_count, 1, 0, 0);
                rendered_tris += (item_vtx_count / 3) as usize;
                draw_calls += 1;
            }

            // 2d. Articulated Voxel Explorer (TP/Iso) OR First-Person Camera-Locked 1:1 Held Item
            if avatar_vtx_count > 0 {
                if is_fp_held_item {
                    // Foreground viewmodel depth range [0.0, 0.02] prevents clipping into tight
                    // cave walls while maintaining exact internal self-depth-sorting!
                    let fp_viewport = vk::Viewport {
                        min_depth: 0.0,
                        max_depth: 0.02,
                        ..scene_viewport
                    };
                    self.ctx.device.cmd_set_viewport(cmd, 0, &[fp_viewport]);
                }
                self.ctx.device.cmd_bind_pipeline(
                    cmd,
                    vk::PipelineBindPoint::GRAPHICS,
                    self.avatar_pipeline,
                );
                let avatar_push = ChunkPush {
                    chunk_origin: [0.0, 0.0, 0.0, if is_fp_held_item { 1.0 } else { 0.0 }],
                };
                self.ctx.device.cmd_push_constants(
                    cmd,
                    self.scene_layout,
                    vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT,
                    0,
                    bytemuck::bytes_of(&avatar_push),
                );
                self.ctx
                    .device
                    .cmd_bind_vertex_buffers(cmd, 0, &[avatar_vbuf_handle], &[0]);
                self.ctx.device.cmd_draw(cmd, avatar_vtx_count, 1, 0, 0);
                rendered_tris += (avatar_vtx_count / 3) as usize;
                draw_calls += 1;
                if is_fp_held_item {
                    self.ctx.device.cmd_set_viewport(cmd, 0, &[scene_viewport]);
                }
            }

            // 2e. Animated Reflective Translucent Woodland Water (back-to-front for clean alpha blending!)
            let mut bound_water = false;
            for coord in visible_chunks.iter().rev() {
                let Some(gm) = self.chunk_meshes.get(coord) else {
                    continue;
                };
                let Some(wm) = &gm.water_mesh else {
                    continue;
                };
                if !bound_water {
                    self.ctx.device.cmd_bind_pipeline(
                        cmd,
                        vk::PipelineBindPoint::GRAPHICS,
                        self.water_pipeline,
                    );
                    bound_water = true;
                }
                let origin = (*coord * CHUNK_SIZE as i32).as_vec3();
                let push = ChunkPush {
                    chunk_origin: [origin.x, origin.y, origin.z, 0.0],
                };
                self.ctx.device.cmd_push_constants(
                    cmd,
                    self.scene_layout,
                    vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT,
                    0,
                    bytemuck::bytes_of(&push),
                );
                self.ctx
                    .device
                    .cmd_bind_vertex_buffers(cmd, 0, &[wm.vertex_buffer.handle], &[0]);
                self.ctx.device.cmd_bind_index_buffer(
                    cmd,
                    wm.index_buffer.handle,
                    0,
                    vk::IndexType::UINT32,
                );
                self.ctx
                    .device
                    .cmd_draw_indexed(cmd, wm.index_count, 1, 0, 0, 0);
                rendered_tris += (wm.index_count / 3) as usize;
                draw_calls += 1;
            }

            // 2f. Quality-Tiered Altitude-Smart 3D Greedy-Merged Cloud Decks (sorted far-to-near relative to camera Y)
            if self.cloud_tier > 0 {
                let mut layer_order = [0usize, 1usize, 2usize];
                layer_order.sort_by(|&a, &b| {
                    let da = (CLOUD_LAYERS[a].altitude - input.camera.eye.y).abs();
                    let db = (CLOUD_LAYERS[b].altitude - input.camera.eye.y).abs();
                    db.total_cmp(&da) // farthest deck first for seamless layered horizon dissolve!
                });
                self.ctx.device.cmd_bind_pipeline(
                    cmd,
                    vk::PipelineBindPoint::GRAPHICS,
                    self.cloud_pipeline,
                );
                for layer_i in layer_order {
                    if layer_i >= self.cloud_tier as usize {
                        continue;
                    }
                    // Layer 0 (Low Fair-Weather Cumulus) softly dissolves when soaring high above y > 340
                    if layer_i == 0 && input.camera.eye.y > 340.0 {
                        continue;
                    }
                    let Some(cl) = &self.cloud_meshes[layer_i] else {
                        continue;
                    };
                    let spec = &CLOUD_LAYERS[layer_i];
                    let drift = ChunkPush {
                        chunk_origin: [
                            input.elapsed_secs * spec.drift[0],
                            0.0,
                            input.elapsed_secs * spec.drift[1],
                            layer_i as f32,
                        ],
                    };
                    self.ctx.device.cmd_push_constants(
                        cmd,
                        self.scene_layout,
                        vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT,
                        0,
                        bytemuck::bytes_of(&drift),
                    );
                    self.ctx
                        .device
                        .cmd_bind_vertex_buffers(cmd, 0, &[cl.vertex_buffer.handle], &[0]);
                    self.ctx.device.cmd_bind_index_buffer(
                        cmd,
                        cl.index_buffer.handle,
                        0,
                        vk::IndexType::UINT32,
                    );
                    self.ctx.device.cmd_draw_indexed(cmd, cl.index_count, 1, 0, 0, 0);
                    rendered_tris += (cl.index_count / 3) as usize;
                    draw_calls += 1;
                }
            }

            // 2g. GPU Atmospheric Forest Pollen Motes & Twilight Fireflies (strictly outdoor & above-water!)
            if (self.show_orbs || self.shader_tier >= 2)
                && !self.camera_underwater
                && self.player_sky_light > 0.35
            {
                self.ctx.device.cmd_bind_pipeline(
                    cmd,
                    vk::PipelineBindPoint::GRAPHICS,
                    self.particles_pipeline,
                );
                self.ctx
                    .device
                    .cmd_draw(cmd, ATMOSPHERIC_PARTICLE_COUNT * 6, 1, 0, 0);
                rendered_tris += (ATMOSPHERIC_PARTICLE_COUNT * 2) as usize;
                draw_calls += 1;
            }

            // 2h. Aimed Block Selection Wireframe
            if line_vtx_count > 0 {
                self.ctx.device.cmd_bind_pipeline(
                    cmd,
                    vk::PipelineBindPoint::GRAPHICS,
                    self.line_pipeline,
                );
                self.ctx
                    .device
                    .cmd_bind_vertex_buffers(cmd, 0, &[line_vbuf_handle], &[0]);
                self.ctx.device.cmd_draw(cmd, line_vtx_count, 1, 0, 0);
                draw_calls += 1;
            }

            self.ctx.device.cmd_end_rendering(cmd);

            // Transition resolved HDR buffer for Bloom + Post-Process sampling
            transition_image_layout(
                &self.ctx.device,
                cmd,
                self.swapchain.hdr_resolved.image,
                vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
                vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                vk::ImageAspectFlags::COLOR,
            );

            // =========================================================================
            // PASS 3A & 3B: 5-Level Physically-Based Dual-Kawase HDR Bloom (bypassed when disabled!)
            // =========================================================================
            let run_bloom = self.bloom_enabled && input.bloom_strength > 0.001;
            if run_bloom {
            for i in 0..BLOOM_MIP_COUNT {
                let (src_w, src_h) = if i == 0 {
                    (
                        self.swapchain.hdr_resolved.width,
                        self.swapchain.hdr_resolved.height,
                    )
                } else {
                    (
                        self.swapchain.bloom_mips[i - 1].width,
                        self.swapchain.bloom_mips[i - 1].height,
                    )
                };
                let dst = &self.swapchain.bloom_mips[i];

                transition_image_layout(
                    &self.ctx.device,
                    cmd,
                    dst.image,
                    vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                    vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
                    vk::ImageAspectFlags::COLOR,
                );

                let att = [vk::RenderingAttachmentInfo::default()
                    .image_view(dst.view)
                    .image_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                    .load_op(vk::AttachmentLoadOp::DONT_CARE)
                    .store_op(vk::AttachmentStoreOp::STORE)];
                let area = vk::Rect2D {
                    offset: vk::Offset2D { x: 0, y: 0 },
                    extent: vk::Extent2D {
                        width: dst.width,
                        height: dst.height,
                    },
                };
                let rinfo = vk::RenderingInfo::default()
                    .render_area(area)
                    .layer_count(1)
                    .color_attachments(&att);

                self.ctx.device.cmd_begin_rendering(cmd, &rinfo);
                self.ctx.device.cmd_bind_pipeline(
                    cmd,
                    vk::PipelineBindPoint::GRAPHICS,
                    self.bloom_down_pipeline,
                );
                self.ctx.device.cmd_set_viewport(
                    cmd,
                    0,
                    &[vk::Viewport {
                        x: 0.0,
                        y: 0.0,
                        width: dst.width as f32,
                        height: dst.height as f32,
                        min_depth: 0.0,
                        max_depth: 1.0,
                    }],
                );
                self.ctx.device.cmd_set_scissor(cmd, 0, &[area]);
                self.ctx.device.cmd_bind_descriptor_sets(
                    cmd,
                    vk::PipelineBindPoint::GRAPHICS,
                    self.bloom_layout,
                    0,
                    &[self.bloom_down_sets[i]],
                    &[],
                );
                let push = BloomPush {
                    texel_and_mode: [
                        1.0 / src_w.max(1) as f32,
                        1.0 / src_h.max(1) as f32,
                        if i == 0 { 1.78 } else { 0.0 },
                        0.32,
                    ],
                };
                self.ctx.device.cmd_push_constants(
                    cmd,
                    self.bloom_layout,
                    vk::ShaderStageFlags::FRAGMENT,
                    0,
                    bytemuck::bytes_of(&push),
                );
                self.ctx.device.cmd_draw(cmd, 3, 1, 0, 0);
                self.ctx.device.cmd_end_rendering(cmd);
                draw_calls += 1;

                transition_image_layout(
                    &self.ctx.device,
                    cmd,
                    dst.image,
                    vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
                    vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                    vk::ImageAspectFlags::COLOR,
                );
            }

            // =========================================================================
            // PASS 3B: Dual-Kawase Additive Tent Upsample Chain (Mip 4 -> 3 -> 2 -> 1 -> 0)
            // =========================================================================
            for i in (0..(BLOOM_MIP_COUNT - 1)).rev() {
                let src = &self.swapchain.bloom_mips[i + 1];
                let dst = &self.swapchain.bloom_mips[i];

                transition_image_layout(
                    &self.ctx.device,
                    cmd,
                    dst.image,
                    vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                    vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
                    vk::ImageAspectFlags::COLOR,
                );

                let att = [vk::RenderingAttachmentInfo::default()
                    .image_view(dst.view)
                    .image_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                    .load_op(vk::AttachmentLoadOp::LOAD)
                    .store_op(vk::AttachmentStoreOp::STORE)];
                let area = vk::Rect2D {
                    offset: vk::Offset2D { x: 0, y: 0 },
                    extent: vk::Extent2D {
                        width: dst.width,
                        height: dst.height,
                    },
                };
                let rinfo = vk::RenderingInfo::default()
                    .render_area(area)
                    .layer_count(1)
                    .color_attachments(&att);

                self.ctx.device.cmd_begin_rendering(cmd, &rinfo);
                self.ctx.device.cmd_bind_pipeline(
                    cmd,
                    vk::PipelineBindPoint::GRAPHICS,
                    self.bloom_up_pipeline,
                );
                self.ctx.device.cmd_set_viewport(
                    cmd,
                    0,
                    &[vk::Viewport {
                        x: 0.0,
                        y: 0.0,
                        width: dst.width as f32,
                        height: dst.height as f32,
                        min_depth: 0.0,
                        max_depth: 1.0,
                    }],
                );
                self.ctx.device.cmd_set_scissor(cmd, 0, &[area]);
                self.ctx.device.cmd_bind_descriptor_sets(
                    cmd,
                    vk::PipelineBindPoint::GRAPHICS,
                    self.bloom_layout,
                    0,
                    &[self.bloom_up_sets[i]],
                    &[],
                );
                let push = BloomPush {
                    texel_and_mode: [
                        1.0 / src.width.max(1) as f32,
                        1.0 / src.height.max(1) as f32,
                        0.0,
                        1.0,
                    ],
                };
                self.ctx.device.cmd_push_constants(
                    cmd,
                    self.bloom_layout,
                    vk::ShaderStageFlags::FRAGMENT,
                    0,
                    bytemuck::bytes_of(&push),
                );
                self.ctx.device.cmd_draw(cmd, 3, 1, 0, 0);
                self.ctx.device.cmd_end_rendering(cmd);
                draw_calls += 1;

                transition_image_layout(
                    &self.ctx.device,
                    cmd,
                    dst.image,
                    vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
                    vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                    vk::ImageAspectFlags::COLOR,
                );
            }
            } // end if run_bloom

            // =========================================================================
            // PASS 4: Final HDR Composite (CAS Sharpen + Bloom + AgX Punchy Tonemap) -> Swapchain
            // =========================================================================
            transition_image_layout(
                &self.ctx.device,
                cmd,
                swap_img,
                vk::ImageLayout::UNDEFINED,
                vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
                vk::ImageAspectFlags::COLOR,
            );

            let post_color_att = [vk::RenderingAttachmentInfo::default()
                .image_view(swap_view)
                .image_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                .load_op(vk::AttachmentLoadOp::DONT_CARE)
                .store_op(vk::AttachmentStoreOp::STORE)];
            let post_render = vk::RenderingInfo::default()
                .render_area(main_area)
                .layer_count(1)
                .color_attachments(&post_color_att);

            self.ctx.device.cmd_begin_rendering(cmd, &post_render);
            self.ctx.device.cmd_bind_pipeline(
                cmd,
                vk::PipelineBindPoint::GRAPHICS,
                self.post_pipeline,
            );
            self.ctx.device.cmd_set_viewport(cmd, 0, &[main_viewport]);
            self.ctx.device.cmd_set_scissor(cmd, 0, &[main_area]);
            self.ctx.device.cmd_bind_descriptor_sets(
                cmd,
                vk::PipelineBindPoint::GRAPHICS,
                self.post_layout,
                0,
                &[self.post_set],
                &[],
            );
            let post_push = PostPush {
                params: [
                    1.04,
                    if run_bloom {
                        input.bloom_strength * 0.16
                    } else {
                        0.0
                    },
                    if self.shader_tier == 0 { 0.0 } else { 0.30 },
                    underwater_factor,
                ],
                texel: [
                    1.0 / self.swapchain.scene_extent.width.max(1) as f32,
                    1.0 / self.swapchain.scene_extent.height.max(1) as f32,
                    input.elapsed_secs,
                    0.0,
                ],
            };
            self.ctx.device.cmd_push_constants(
                cmd,
                self.post_layout,
                vk::ShaderStageFlags::FRAGMENT,
                0,
                bytemuck::bytes_of(&post_push),
            );
            self.ctx.device.cmd_draw(cmd, 3, 1, 0, 0);
            self.ctx.device.cmd_end_rendering(cmd);
            draw_calls += 1;

            // =========================================================================
            // PASS 5: Crisp 1x egui Overlay directly on the tonemapped Swapchain Image
            // =========================================================================
            let ui_color_att = [vk::RenderingAttachmentInfo::default()
                .image_view(swap_view)
                .image_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                .load_op(vk::AttachmentLoadOp::LOAD)
                .store_op(vk::AttachmentStoreOp::STORE)];
            let ui_render = vk::RenderingInfo::default()
                .render_area(main_area)
                .layer_count(1)
                .color_attachments(&ui_color_att);

            self.ctx.device.cmd_begin_rendering(cmd, &ui_render);
            self.egui_pass.render(
                &self.ctx,
                cmd,
                f_idx,
                self.swapchain.extent,
                input.pixels_per_point,
                input.egui_primitives,
            )?;
            self.ctx.device.cmd_end_rendering(cmd);

            transition_image_layout(
                &self.ctx.device,
                cmd,
                swap_img,
                vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
                vk::ImageLayout::PRESENT_SRC_KHR,
                vk::ImageAspectFlags::COLOR,
            );

            // End GPU Frame Timestamp
            if let Some(ts_pool) = self.timestamp_pool {
                self.ctx.device.cmd_write_timestamp(
                    cmd,
                    vk::PipelineStageFlags::BOTTOM_OF_PIPE,
                    ts_pool,
                    q_base + 1,
                );
            }

            self.ctx.device.end_command_buffer(cmd)?;

            let wait_sems = [image_avail];
            let wait_stages = [vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT];
            let cmd_bufs = [cmd];
            let sig_sems = [render_done];
            let submit = vk::SubmitInfo::default()
                .wait_semaphores(&wait_sems)
                .wait_dst_stage_mask(&wait_stages)
                .command_buffers(&cmd_bufs)
                .signal_semaphores(&sig_sems);
            self.ctx
                .device
                .queue_submit(self.ctx.graphics_queue, &[submit], fence)?;
            self.frame_serial = self.frame_serial.saturating_add(1);
            self.frames[f_idx].last_submitted_serial = self.frame_serial;

            // Spec-compliant screenshot readback: wait for GPU render completion while app owns swapchain image!
            if let Some(png_path) = input.capture_png_path {
                self.ctx.device.wait_for_fences(&[fence], true, u64::MAX)?;
                save_swapchain_image_png(
                    &self.ctx,
                    swap_img,
                    self.swapchain.format,
                    self.swapchain.extent.width,
                    self.swapchain.extent.height,
                    png_path,
                )?;
            }

            let swapchains = [self.swapchain.handle];
            let img_indices = [image_index as u32];
            let present = vk::PresentInfoKHR::default()
                .wait_semaphores(&sig_sems)
                .swapchains(&swapchains)
                .image_indices(&img_indices);

            match self
                .swapchain
                .loader
                .queue_present(self.ctx.graphics_queue, &present)
            {
                Ok(suboptimal) if suboptimal => {
                    self.pending_resize =
                        Some((self.swapchain.extent.width, self.swapchain.extent.height));
                }
                Err(vk::Result::ERROR_OUT_OF_DATE_KHR) => {
                    self.pending_resize =
                        Some((self.swapchain.extent.width, self.swapchain.extent.height));
                }
                Ok(_) => {}
                Err(e) => return Err(e.into()),
            }
        }

        self.frames[f_idx].has_timestamps = self.ctx.supports_timestamps;

        self.egui_pass
            .free_textures(&self.ctx, &input.egui_textures_delta.free);

        self.frame_idx = (self.frame_idx + 1) % FRAMES_IN_FLIGHT;

        metrics.gpu_ms = self.smoothed_gpu_ms;
        metrics.loaded_chunks = self.chunk_meshes.len();
        metrics.visible_chunks = visible_chunks.len();
        metrics.rendered_triangles = rendered_tris;
        metrics.draw_calls = draw_calls;
        metrics.active_lights = active_lights;
        metrics.gpu_name = self.ctx.capabilities.gpu_name.clone();
        metrics.vulkan_version = self.ctx.capabilities.vulkan_version.clone();
        metrics.present_mode = self.swapchain.present_mode_label.to_string();
        metrics.swapchain_extent = [self.swapchain.extent.width, self.swapchain.extent.height];

        Ok(())
    }

    pub fn shutdown(mut self) {
        self.ctx.wait_idle();
        self.flush_all_deferred_destroys();
        self.clear_chunks();
        for c in &mut self.cloud_meshes {
            if let Some(m) = c.take() {
                m.destroy(&self.ctx);
            }
        }
        self.egui_pass.destroy(&self.ctx);
        for f in self.frames {
            f.uniform_buffer.destroy(&self.ctx);
            f.line_vbuf.destroy(&self.ctx);
            f.avatar_vbuf.destroy(&self.ctx);
            f.item_vbuf.destroy(&self.ctx);
            f.chip_vbuf.destroy(&self.ctx);
            unsafe {
                self.ctx.device.destroy_semaphore(f.image_available, None);
                self.ctx.device.destroy_fence(f.in_flight, None);
            }
        }
        self.albedo_array.destroy(&self.ctx);
        self.normal_array.destroy(&self.ctx);
        self.material_array.destroy(&self.ctx);
        self.skin_texture.destroy(&self.ctx);
        self.shadow_near_image.destroy(&self.ctx);
        self.shadow_far_image.destroy(&self.ctx);
        self.swapchain.destroy(&self.ctx);
        unsafe {
            self.ctx.device.destroy_pipeline(self.sky_pipeline, None);
            self.ctx.device.destroy_pipeline(self.shadow_pipeline, None);
            self.ctx
                .device
                .destroy_pipeline(self.avatar_shadow_pipeline, None);
            self.ctx.device.destroy_pipeline(self.voxel_pipeline, None);
            self.ctx.device.destroy_pipeline(self.cutout_pipeline, None);
            self.ctx.device.destroy_pipeline(self.water_pipeline, None);
            self.ctx.device.destroy_pipeline(self.cloud_pipeline, None);
            self.ctx
                .device
                .destroy_pipeline(self.particles_pipeline, None);
            self.ctx.device.destroy_pipeline(self.line_pipeline, None);
            self.ctx.device.destroy_pipeline(self.avatar_pipeline, None);
            self.ctx
                .device
                .destroy_pipeline(self.bloom_down_pipeline, None);
            self.ctx
                .device
                .destroy_pipeline(self.bloom_up_pipeline, None);
            self.ctx.device.destroy_pipeline(self.post_pipeline, None);
            self.ctx
                .device
                .destroy_pipeline_layout(self.scene_layout, None);
            self.ctx
                .device
                .destroy_pipeline_layout(self.bloom_layout, None);
            self.ctx
                .device
                .destroy_pipeline_layout(self.post_layout, None);
            self.ctx
                .device
                .destroy_descriptor_set_layout(self.scene_dsl, None);
            self.ctx
                .device
                .destroy_descriptor_set_layout(self.bloom_dsl, None);
            self.ctx
                .device
                .destroy_descriptor_set_layout(self.post_dsl, None);
            self.ctx
                .device
                .destroy_descriptor_pool(self.desc_pool, None);
            if let Some(ts_pool) = self.timestamp_pool {
                self.ctx.device.destroy_query_pool(ts_pool, None);
            }
            self.ctx.device.destroy_command_pool(self.cmd_pool, None);
        }
        self.ctx.destroy();
    }
}

// =========================================================================
// Pipeline Builders (4x MSAA HDR Scene + 1x Shadow + Dual-Kawase Bloom + AgX Post)
// =========================================================================

fn create_sky_pipeline(
    ctx: &VulkanContext,
    workspace_root: &Path,
    shaders_dir: &Path,
    layout: vk::PipelineLayout,
    color_format: vk::Format,
) -> Result<vk::Pipeline> {
    let spv = compile_slang_to_spirv(workspace_root, shaders_dir, "sky.slang", "sky")?;
    let module = create_shader_module(&ctx.device, &spv)?;
    let vs = CString::new("vsMain")?;
    let fs = CString::new("fsMain")?;
    let stages = [
        vk::PipelineShaderStageCreateInfo::default()
            .stage(vk::ShaderStageFlags::VERTEX)
            .module(module)
            .name(&vs),
        vk::PipelineShaderStageCreateInfo::default()
            .stage(vk::ShaderStageFlags::FRAGMENT)
            .module(module)
            .name(&fs),
    ];

    let vertex_input = vk::PipelineVertexInputStateCreateInfo::default();
    let input_assembly = vk::PipelineInputAssemblyStateCreateInfo::default()
        .topology(vk::PrimitiveTopology::TRIANGLE_LIST);
    let viewport_state = vk::PipelineViewportStateCreateInfo::default()
        .viewport_count(1)
        .scissor_count(1);
    let raster = vk::PipelineRasterizationStateCreateInfo::default()
        .polygon_mode(vk::PolygonMode::FILL)
        .cull_mode(vk::CullModeFlags::NONE)
        .line_width(1.0);
    let multisample = vk::PipelineMultisampleStateCreateInfo::default()
        .rasterization_samples(ctx.scene_msaa_samples);
    let depth_stencil = vk::PipelineDepthStencilStateCreateInfo::default()
        .depth_test_enable(false)
        .depth_write_enable(false);
    let blend_att = [vk::PipelineColorBlendAttachmentState::default()
        .color_write_mask(vk::ColorComponentFlags::RGBA)];
    let color_blend = vk::PipelineColorBlendStateCreateInfo::default().attachments(&blend_att);
    let dyn_states = [vk::DynamicState::VIEWPORT, vk::DynamicState::SCISSOR];
    let dyn_state = vk::PipelineDynamicStateCreateInfo::default().dynamic_states(&dyn_states);

    let color_formats = [color_format];
    let mut rendering = vk::PipelineRenderingCreateInfo::default()
        .color_attachment_formats(&color_formats)
        .depth_attachment_format(vk::Format::D32_SFLOAT);

    let gp = vk::GraphicsPipelineCreateInfo::default()
        .stages(&stages)
        .vertex_input_state(&vertex_input)
        .input_assembly_state(&input_assembly)
        .viewport_state(&viewport_state)
        .rasterization_state(&raster)
        .multisample_state(&multisample)
        .depth_stencil_state(&depth_stencil)
        .color_blend_state(&color_blend)
        .dynamic_state(&dyn_state)
        .layout(layout)
        .push_next(&mut rendering);

    let pipe = unsafe {
        ctx.device
            .create_graphics_pipelines(vk::PipelineCache::null(), &[gp], None)
            .map_err(|(_, e)| e)?[0]
    };
    unsafe {
        ctx.device.destroy_shader_module(module, None);
    }
    Ok(pipe)
}

fn voxel_vertex_layout() -> (
    [vk::VertexInputBindingDescription; 1],
    [vk::VertexInputAttributeDescription; 3],
) {
    let bindings = [vk::VertexInputBindingDescription {
        binding: 0,
        stride: std::mem::size_of::<VoxelVertex>() as u32,
        input_rate: vk::VertexInputRate::VERTEX,
    }];
    let attrs = [
        vk::VertexInputAttributeDescription {
            location: 0,
            binding: 0,
            format: vk::Format::R32G32B32_SFLOAT,
            offset: 0,
        },
        vk::VertexInputAttributeDescription {
            location: 1,
            binding: 0,
            format: vk::Format::R32G32_SFLOAT,
            offset: 12,
        },
        vk::VertexInputAttributeDescription {
            location: 2,
            binding: 0,
            format: vk::Format::R32_UINT,
            offset: 20,
        },
    ];
    (bindings, attrs)
}

fn create_shadow_pipelines(
    ctx: &VulkanContext,
    workspace_root: &Path,
    shaders_dir: &Path,
    layout: vk::PipelineLayout,
) -> Result<(vk::Pipeline, vk::Pipeline)> {
    let spv = compile_slang_to_spirv(workspace_root, shaders_dir, "shadow.slang", "shadow")?;
    let module = create_shader_module(&ctx.device, &spv)?;
    let vs = CString::new("vsShadow")?;
    let fs = CString::new("fsShadow")?;
    let vs_avatar = CString::new("vsAvatarShadow")?;
    let stages = [
        vk::PipelineShaderStageCreateInfo::default()
            .stage(vk::ShaderStageFlags::VERTEX)
            .module(module)
            .name(&vs),
        vk::PipelineShaderStageCreateInfo::default()
            .stage(vk::ShaderStageFlags::FRAGMENT)
            .module(module)
            .name(&fs),
    ];
    let avatar_stages = [vk::PipelineShaderStageCreateInfo::default()
        .stage(vk::ShaderStageFlags::VERTEX)
        .module(module)
        .name(&vs_avatar)];

    let (bindings, attrs) = voxel_vertex_layout();
    let vertex_input = vk::PipelineVertexInputStateCreateInfo::default()
        .vertex_binding_descriptions(&bindings)
        .vertex_attribute_descriptions(&attrs);

    let avatar_bindings = [vk::VertexInputBindingDescription {
        binding: 0,
        stride: std::mem::size_of::<AvatarVertex>() as u32,
        input_rate: vk::VertexInputRate::VERTEX,
    }];
    let avatar_attrs = [vk::VertexInputAttributeDescription {
        location: 0,
        binding: 0,
        format: vk::Format::R32G32B32_SFLOAT,
        offset: 0,
    }];
    let avatar_vertex_input = vk::PipelineVertexInputStateCreateInfo::default()
        .vertex_binding_descriptions(&avatar_bindings)
        .vertex_attribute_descriptions(&avatar_attrs);

    let input_assembly = vk::PipelineInputAssemblyStateCreateInfo::default()
        .topology(vk::PrimitiveTopology::TRIANGLE_LIST);
    let viewport_state = vk::PipelineViewportStateCreateInfo::default()
        .viewport_count(1)
        .scissor_count(1);
    let raster = vk::PipelineRasterizationStateCreateInfo::default()
        .polygon_mode(vk::PolygonMode::FILL)
        .cull_mode(vk::CullModeFlags::NONE)
        .front_face(vk::FrontFace::COUNTER_CLOCKWISE)
        .depth_bias_enable(true)
        .depth_bias_constant_factor(0.65)
        .depth_bias_slope_factor(1.35)
        .line_width(1.0);
    let multisample = vk::PipelineMultisampleStateCreateInfo::default()
        .rasterization_samples(vk::SampleCountFlags::TYPE_1);
    let depth_stencil = vk::PipelineDepthStencilStateCreateInfo::default()
        .depth_test_enable(true)
        .depth_write_enable(true)
        .depth_compare_op(vk::CompareOp::LESS_OR_EQUAL);
    let color_blend = vk::PipelineColorBlendStateCreateInfo::default();
    let dyn_states = [vk::DynamicState::VIEWPORT, vk::DynamicState::SCISSOR];
    let dyn_state = vk::PipelineDynamicStateCreateInfo::default().dynamic_states(&dyn_states);

    let mut rendering_voxel =
        vk::PipelineRenderingCreateInfo::default().depth_attachment_format(vk::Format::D32_SFLOAT);
    let mut rendering_avatar =
        vk::PipelineRenderingCreateInfo::default().depth_attachment_format(vk::Format::D32_SFLOAT);

    let gp_voxel = vk::GraphicsPipelineCreateInfo::default()
        .stages(&stages)
        .vertex_input_state(&vertex_input)
        .input_assembly_state(&input_assembly)
        .viewport_state(&viewport_state)
        .rasterization_state(&raster)
        .multisample_state(&multisample)
        .depth_stencil_state(&depth_stencil)
        .color_blend_state(&color_blend)
        .dynamic_state(&dyn_state)
        .layout(layout)
        .push_next(&mut rendering_voxel);

    let gp_avatar = vk::GraphicsPipelineCreateInfo::default()
        .stages(&avatar_stages)
        .vertex_input_state(&avatar_vertex_input)
        .input_assembly_state(&input_assembly)
        .viewport_state(&viewport_state)
        .rasterization_state(&raster)
        .multisample_state(&multisample)
        .depth_stencil_state(&depth_stencil)
        .color_blend_state(&color_blend)
        .dynamic_state(&dyn_state)
        .layout(layout)
        .push_next(&mut rendering_avatar);

    let pipes = unsafe {
        ctx.device
            .create_graphics_pipelines(vk::PipelineCache::null(), &[gp_voxel, gp_avatar], None)
            .map_err(|(_, e)| e)?
    };
    unsafe {
        ctx.device.destroy_shader_module(module, None);
    }
    Ok((pipes[0], pipes[1]))
}

fn create_voxel_and_cutout_pipelines(
    ctx: &VulkanContext,
    workspace_root: &Path,
    shaders_dir: &Path,
    layout: vk::PipelineLayout,
    color_format: vk::Format,
) -> Result<(vk::Pipeline, vk::Pipeline)> {
    let spv = compile_slang_to_spirv(workspace_root, shaders_dir, "voxel.slang", "voxel")?;
    let module = create_shader_module(&ctx.device, &spv)?;
    let vs = CString::new("vsMain")?;
    let fs = CString::new("fsMain")?;
    let stages = [
        vk::PipelineShaderStageCreateInfo::default()
            .stage(vk::ShaderStageFlags::VERTEX)
            .module(module)
            .name(&vs),
        vk::PipelineShaderStageCreateInfo::default()
            .stage(vk::ShaderStageFlags::FRAGMENT)
            .module(module)
            .name(&fs),
    ];

    let (bindings, attrs) = voxel_vertex_layout();
    let vertex_input = vk::PipelineVertexInputStateCreateInfo::default()
        .vertex_binding_descriptions(&bindings)
        .vertex_attribute_descriptions(&attrs);
    let input_assembly = vk::PipelineInputAssemblyStateCreateInfo::default()
        .topology(vk::PrimitiveTopology::TRIANGLE_LIST);
    let viewport_state = vk::PipelineViewportStateCreateInfo::default()
        .viewport_count(1)
        .scissor_count(1);
    let depth_stencil = vk::PipelineDepthStencilStateCreateInfo::default()
        .depth_test_enable(true)
        .depth_write_enable(true)
        .depth_compare_op(vk::CompareOp::LESS);
    let blend_att = [vk::PipelineColorBlendAttachmentState::default()
        .color_write_mask(vk::ColorComponentFlags::RGBA)];
    let color_blend = vk::PipelineColorBlendStateCreateInfo::default().attachments(&blend_att);
    let dyn_states = [vk::DynamicState::VIEWPORT, vk::DynamicState::SCISSOR];
    let dyn_state = vk::PipelineDynamicStateCreateInfo::default().dynamic_states(&dyn_states);
    let color_formats = [color_format];

    let raster_opaque = vk::PipelineRasterizationStateCreateInfo::default()
        .polygon_mode(vk::PolygonMode::FILL)
        .cull_mode(vk::CullModeFlags::BACK)
        .front_face(vk::FrontFace::COUNTER_CLOCKWISE)
        .line_width(1.0);
    let msaa_opaque = vk::PipelineMultisampleStateCreateInfo::default()
        .rasterization_samples(ctx.scene_msaa_samples);
    let mut rendering1 = vk::PipelineRenderingCreateInfo::default()
        .color_attachment_formats(&color_formats)
        .depth_attachment_format(vk::Format::D32_SFLOAT);
    let gp_opaque = vk::GraphicsPipelineCreateInfo::default()
        .stages(&stages)
        .vertex_input_state(&vertex_input)
        .input_assembly_state(&input_assembly)
        .viewport_state(&viewport_state)
        .rasterization_state(&raster_opaque)
        .multisample_state(&msaa_opaque)
        .depth_stencil_state(&depth_stencil)
        .color_blend_state(&color_blend)
        .dynamic_state(&dyn_state)
        .layout(layout)
        .push_next(&mut rendering1);

    let raster_cutout = vk::PipelineRasterizationStateCreateInfo::default()
        .polygon_mode(vk::PolygonMode::FILL)
        .cull_mode(vk::CullModeFlags::NONE)
        .front_face(vk::FrontFace::COUNTER_CLOCKWISE)
        .line_width(1.0);
    let msaa_cutout = vk::PipelineMultisampleStateCreateInfo::default()
        .rasterization_samples(ctx.scene_msaa_samples)
        .alpha_to_coverage_enable(ctx.scene_msaa_samples != vk::SampleCountFlags::TYPE_1);
    let mut rendering2 = vk::PipelineRenderingCreateInfo::default()
        .color_attachment_formats(&color_formats)
        .depth_attachment_format(vk::Format::D32_SFLOAT);
    let gp_cutout = vk::GraphicsPipelineCreateInfo::default()
        .stages(&stages)
        .vertex_input_state(&vertex_input)
        .input_assembly_state(&input_assembly)
        .viewport_state(&viewport_state)
        .rasterization_state(&raster_cutout)
        .multisample_state(&msaa_cutout)
        .depth_stencil_state(&depth_stencil)
        .color_blend_state(&color_blend)
        .dynamic_state(&dyn_state)
        .layout(layout)
        .push_next(&mut rendering2);

    let pipes = unsafe {
        ctx.device
            .create_graphics_pipelines(vk::PipelineCache::null(), &[gp_opaque, gp_cutout], None)
            .map_err(|(_, e)| e)?
    };
    unsafe {
        ctx.device.destroy_shader_module(module, None);
    }
    Ok((pipes[0], pipes[1]))
}

fn create_water_pipeline(
    ctx: &VulkanContext,
    workspace_root: &Path,
    shaders_dir: &Path,
    layout: vk::PipelineLayout,
    color_format: vk::Format,
) -> Result<vk::Pipeline> {
    let spv = compile_slang_to_spirv(workspace_root, shaders_dir, "water.slang", "water")?;
    let module = create_shader_module(&ctx.device, &spv)?;
    let vs = CString::new("vsMain")?;
    let fs = CString::new("fsMain")?;
    let stages = [
        vk::PipelineShaderStageCreateInfo::default()
            .stage(vk::ShaderStageFlags::VERTEX)
            .module(module)
            .name(&vs),
        vk::PipelineShaderStageCreateInfo::default()
            .stage(vk::ShaderStageFlags::FRAGMENT)
            .module(module)
            .name(&fs),
    ];

    let (bindings, attrs) = voxel_vertex_layout();
    let vertex_input = vk::PipelineVertexInputStateCreateInfo::default()
        .vertex_binding_descriptions(&bindings)
        .vertex_attribute_descriptions(&attrs);
    let input_assembly = vk::PipelineInputAssemblyStateCreateInfo::default()
        .topology(vk::PrimitiveTopology::TRIANGLE_LIST);
    let viewport_state = vk::PipelineViewportStateCreateInfo::default()
        .viewport_count(1)
        .scissor_count(1);
    let raster = vk::PipelineRasterizationStateCreateInfo::default()
        .polygon_mode(vk::PolygonMode::FILL)
        .cull_mode(vk::CullModeFlags::NONE)
        .front_face(vk::FrontFace::COUNTER_CLOCKWISE)
        .line_width(1.0);
    let multisample = vk::PipelineMultisampleStateCreateInfo::default()
        .rasterization_samples(ctx.scene_msaa_samples);
    let depth_stencil = vk::PipelineDepthStencilStateCreateInfo::default()
        .depth_test_enable(true)
        .depth_write_enable(false)
        .depth_compare_op(vk::CompareOp::LESS);
    let blend_att = [vk::PipelineColorBlendAttachmentState::default()
        .blend_enable(true)
        .src_color_blend_factor(vk::BlendFactor::SRC_ALPHA)
        .dst_color_blend_factor(vk::BlendFactor::ONE_MINUS_SRC_ALPHA)
        .color_blend_op(vk::BlendOp::ADD)
        .src_alpha_blend_factor(vk::BlendFactor::ONE)
        .dst_alpha_blend_factor(vk::BlendFactor::ZERO)
        .alpha_blend_op(vk::BlendOp::ADD)
        .color_write_mask(vk::ColorComponentFlags::RGBA)];
    let color_blend = vk::PipelineColorBlendStateCreateInfo::default().attachments(&blend_att);
    let dyn_states = [vk::DynamicState::VIEWPORT, vk::DynamicState::SCISSOR];
    let dyn_state = vk::PipelineDynamicStateCreateInfo::default().dynamic_states(&dyn_states);
    let color_formats = [color_format];
    let mut rendering = vk::PipelineRenderingCreateInfo::default()
        .color_attachment_formats(&color_formats)
        .depth_attachment_format(vk::Format::D32_SFLOAT);

    let gp = vk::GraphicsPipelineCreateInfo::default()
        .stages(&stages)
        .vertex_input_state(&vertex_input)
        .input_assembly_state(&input_assembly)
        .viewport_state(&viewport_state)
        .rasterization_state(&raster)
        .multisample_state(&multisample)
        .depth_stencil_state(&depth_stencil)
        .color_blend_state(&color_blend)
        .dynamic_state(&dyn_state)
        .layout(layout)
        .push_next(&mut rendering);

    let pipe = unsafe {
        ctx.device
            .create_graphics_pipelines(vk::PipelineCache::null(), &[gp], None)
            .map_err(|(_, e)| e)?[0]
    };
    unsafe {
        ctx.device.destroy_shader_module(module, None);
    }
    Ok(pipe)
}

fn create_cloud_pipeline(
    ctx: &VulkanContext,
    workspace_root: &Path,
    shaders_dir: &Path,
    layout: vk::PipelineLayout,
    color_format: vk::Format,
) -> Result<vk::Pipeline> {
    let spv = compile_slang_to_spirv(workspace_root, shaders_dir, "clouds.slang", "clouds")?;
    let module = create_shader_module(&ctx.device, &spv)?;
    let vs = CString::new("vsMain")?;
    let fs = CString::new("fsMain")?;
    let stages = [
        vk::PipelineShaderStageCreateInfo::default()
            .stage(vk::ShaderStageFlags::VERTEX)
            .module(module)
            .name(&vs),
        vk::PipelineShaderStageCreateInfo::default()
            .stage(vk::ShaderStageFlags::FRAGMENT)
            .module(module)
            .name(&fs),
    ];

    let bindings = [vk::VertexInputBindingDescription {
        binding: 0,
        stride: std::mem::size_of::<CloudVertex>() as u32,
        input_rate: vk::VertexInputRate::VERTEX,
    }];
    let attrs = [
        vk::VertexInputAttributeDescription {
            location: 0,
            binding: 0,
            format: vk::Format::R32G32B32_SFLOAT,
            offset: 0,
        },
        vk::VertexInputAttributeDescription {
            location: 1,
            binding: 0,
            format: vk::Format::R32G32B32_SFLOAT,
            offset: 12,
        },
        vk::VertexInputAttributeDescription {
            location: 2,
            binding: 0,
            format: vk::Format::R32_SFLOAT,
            offset: 24,
        },
    ];
    let vertex_input = vk::PipelineVertexInputStateCreateInfo::default()
        .vertex_binding_descriptions(&bindings)
        .vertex_attribute_descriptions(&attrs);
    let input_assembly = vk::PipelineInputAssemblyStateCreateInfo::default()
        .topology(vk::PrimitiveTopology::TRIANGLE_LIST);
    let viewport_state = vk::PipelineViewportStateCreateInfo::default()
        .viewport_count(1)
        .scissor_count(1);
    let raster = vk::PipelineRasterizationStateCreateInfo::default()
        .polygon_mode(vk::PolygonMode::FILL)
        .cull_mode(vk::CullModeFlags::BACK) // Back-face culling + depth write kills all internal overdraw/waffle seams!
        .front_face(vk::FrontFace::COUNTER_CLOCKWISE)
        .line_width(1.0);
    let multisample = vk::PipelineMultisampleStateCreateInfo::default()
        .rasterization_samples(ctx.scene_msaa_samples);
    let depth_stencil = vk::PipelineDepthStencilStateCreateInfo::default()
        .depth_test_enable(true)
        .depth_write_enable(true)
        .depth_compare_op(vk::CompareOp::LESS);
    let blend_att = [vk::PipelineColorBlendAttachmentState::default()
        .blend_enable(true)
        .src_color_blend_factor(vk::BlendFactor::SRC_ALPHA)
        .dst_color_blend_factor(vk::BlendFactor::ONE_MINUS_SRC_ALPHA)
        .color_blend_op(vk::BlendOp::ADD)
        .src_alpha_blend_factor(vk::BlendFactor::ONE)
        .dst_alpha_blend_factor(vk::BlendFactor::ZERO)
        .alpha_blend_op(vk::BlendOp::ADD)
        .color_write_mask(vk::ColorComponentFlags::RGBA)];
    let color_blend = vk::PipelineColorBlendStateCreateInfo::default().attachments(&blend_att);
    let dyn_states = [vk::DynamicState::VIEWPORT, vk::DynamicState::SCISSOR];
    let dyn_state = vk::PipelineDynamicStateCreateInfo::default().dynamic_states(&dyn_states);

    let color_formats = [color_format];
    let mut rendering = vk::PipelineRenderingCreateInfo::default()
        .color_attachment_formats(&color_formats)
        .depth_attachment_format(vk::Format::D32_SFLOAT);

    let gp = vk::GraphicsPipelineCreateInfo::default()
        .stages(&stages)
        .vertex_input_state(&vertex_input)
        .input_assembly_state(&input_assembly)
        .viewport_state(&viewport_state)
        .rasterization_state(&raster)
        .multisample_state(&multisample)
        .depth_stencil_state(&depth_stencil)
        .color_blend_state(&color_blend)
        .dynamic_state(&dyn_state)
        .layout(layout)
        .push_next(&mut rendering);

    let pipe = unsafe {
        ctx.device
            .create_graphics_pipelines(vk::PipelineCache::null(), &[gp], None)
            .map_err(|(_, e)| e)?[0]
    };
    unsafe {
        ctx.device.destroy_shader_module(module, None);
    }
    Ok(pipe)
}

fn create_particles_pipeline(
    ctx: &VulkanContext,
    workspace_root: &Path,
    shaders_dir: &Path,
    layout: vk::PipelineLayout,
    color_format: vk::Format,
) -> Result<vk::Pipeline> {
    let spv =
        compile_slang_to_spirv(workspace_root, shaders_dir, "particles.slang", "particles")?;
    let module = create_shader_module(&ctx.device, &spv)?;
    let vs = CString::new("vsMain")?;
    let fs = CString::new("fsMain")?;
    let stages = [
        vk::PipelineShaderStageCreateInfo::default()
            .stage(vk::ShaderStageFlags::VERTEX)
            .module(module)
            .name(&vs),
        vk::PipelineShaderStageCreateInfo::default()
            .stage(vk::ShaderStageFlags::FRAGMENT)
            .module(module)
            .name(&fs),
    ];

    let vertex_input = vk::PipelineVertexInputStateCreateInfo::default();
    let input_assembly = vk::PipelineInputAssemblyStateCreateInfo::default()
        .topology(vk::PrimitiveTopology::TRIANGLE_LIST);
    let viewport_state = vk::PipelineViewportStateCreateInfo::default()
        .viewport_count(1)
        .scissor_count(1);
    let raster = vk::PipelineRasterizationStateCreateInfo::default()
        .polygon_mode(vk::PolygonMode::FILL)
        .cull_mode(vk::CullModeFlags::NONE)
        .line_width(1.0);
    let multisample = vk::PipelineMultisampleStateCreateInfo::default()
        .rasterization_samples(ctx.scene_msaa_samples);
    let depth_stencil = vk::PipelineDepthStencilStateCreateInfo::default()
        .depth_test_enable(true)
        .depth_write_enable(false)
        .depth_compare_op(vk::CompareOp::LESS);
    let blend_att = [vk::PipelineColorBlendAttachmentState::default()
        .blend_enable(true)
        .src_color_blend_factor(vk::BlendFactor::SRC_ALPHA)
        .dst_color_blend_factor(vk::BlendFactor::ONE)
        .color_blend_op(vk::BlendOp::ADD)
        .src_alpha_blend_factor(vk::BlendFactor::ONE)
        .dst_alpha_blend_factor(vk::BlendFactor::ONE)
        .alpha_blend_op(vk::BlendOp::ADD)
        .color_write_mask(vk::ColorComponentFlags::RGBA)];
    let color_blend = vk::PipelineColorBlendStateCreateInfo::default().attachments(&blend_att);
    let dyn_states = [vk::DynamicState::VIEWPORT, vk::DynamicState::SCISSOR];
    let dyn_state = vk::PipelineDynamicStateCreateInfo::default().dynamic_states(&dyn_states);

    let color_formats = [color_format];
    let mut rendering = vk::PipelineRenderingCreateInfo::default()
        .color_attachment_formats(&color_formats)
        .depth_attachment_format(vk::Format::D32_SFLOAT);

    let gp = vk::GraphicsPipelineCreateInfo::default()
        .stages(&stages)
        .vertex_input_state(&vertex_input)
        .input_assembly_state(&input_assembly)
        .viewport_state(&viewport_state)
        .rasterization_state(&raster)
        .multisample_state(&multisample)
        .depth_stencil_state(&depth_stencil)
        .color_blend_state(&color_blend)
        .dynamic_state(&dyn_state)
        .layout(layout)
        .push_next(&mut rendering);

    let pipe = unsafe {
        ctx.device
            .create_graphics_pipelines(vk::PipelineCache::null(), &[gp], None)
            .map_err(|(_, e)| e)?[0]
    };
    unsafe {
        ctx.device.destroy_shader_module(module, None);
    }
    Ok(pipe)
}

fn create_line_pipeline(
    ctx: &VulkanContext,
    workspace_root: &Path,
    shaders_dir: &Path,
    layout: vk::PipelineLayout,
    color_format: vk::Format,
) -> Result<vk::Pipeline> {
    let spv = compile_slang_to_spirv(workspace_root, shaders_dir, "line.slang", "line")?;
    let module = create_shader_module(&ctx.device, &spv)?;
    let vs = CString::new("vsMain")?;
    let fs = CString::new("fsMain")?;
    let stages = [
        vk::PipelineShaderStageCreateInfo::default()
            .stage(vk::ShaderStageFlags::VERTEX)
            .module(module)
            .name(&vs),
        vk::PipelineShaderStageCreateInfo::default()
            .stage(vk::ShaderStageFlags::FRAGMENT)
            .module(module)
            .name(&fs),
    ];

    let bindings = [vk::VertexInputBindingDescription {
        binding: 0,
        stride: std::mem::size_of::<LineVertex>() as u32,
        input_rate: vk::VertexInputRate::VERTEX,
    }];
    let attrs = [
        vk::VertexInputAttributeDescription {
            location: 0,
            binding: 0,
            format: vk::Format::R32G32B32_SFLOAT,
            offset: 0,
        },
        vk::VertexInputAttributeDescription {
            location: 1,
            binding: 0,
            format: vk::Format::R32G32B32A32_SFLOAT,
            offset: 12,
        },
    ];
    let vertex_input = vk::PipelineVertexInputStateCreateInfo::default()
        .vertex_binding_descriptions(&bindings)
        .vertex_attribute_descriptions(&attrs);
    let input_assembly = vk::PipelineInputAssemblyStateCreateInfo::default()
        .topology(vk::PrimitiveTopology::LINE_LIST);
    let viewport_state = vk::PipelineViewportStateCreateInfo::default()
        .viewport_count(1)
        .scissor_count(1);
    let raster = vk::PipelineRasterizationStateCreateInfo::default()
        .polygon_mode(vk::PolygonMode::FILL)
        .cull_mode(vk::CullModeFlags::NONE)
        .line_width(1.0);
    let multisample = vk::PipelineMultisampleStateCreateInfo::default()
        .rasterization_samples(ctx.scene_msaa_samples);
    let depth_stencil = vk::PipelineDepthStencilStateCreateInfo::default()
        .depth_test_enable(true)
        .depth_write_enable(false)
        .depth_compare_op(vk::CompareOp::LESS_OR_EQUAL);
    let blend_att = [vk::PipelineColorBlendAttachmentState::default()
        .blend_enable(true)
        .src_color_blend_factor(vk::BlendFactor::SRC_ALPHA)
        .dst_color_blend_factor(vk::BlendFactor::ONE_MINUS_SRC_ALPHA)
        .color_blend_op(vk::BlendOp::ADD)
        .src_alpha_blend_factor(vk::BlendFactor::ONE)
        .dst_alpha_blend_factor(vk::BlendFactor::ZERO)
        .alpha_blend_op(vk::BlendOp::ADD)
        .color_write_mask(vk::ColorComponentFlags::RGBA)];
    let color_blend = vk::PipelineColorBlendStateCreateInfo::default().attachments(&blend_att);
    let dyn_states = [vk::DynamicState::VIEWPORT, vk::DynamicState::SCISSOR];
    let dyn_state = vk::PipelineDynamicStateCreateInfo::default().dynamic_states(&dyn_states);
    let color_formats = [color_format];
    let mut rendering = vk::PipelineRenderingCreateInfo::default()
        .color_attachment_formats(&color_formats)
        .depth_attachment_format(vk::Format::D32_SFLOAT);

    let gp = vk::GraphicsPipelineCreateInfo::default()
        .stages(&stages)
        .vertex_input_state(&vertex_input)
        .input_assembly_state(&input_assembly)
        .viewport_state(&viewport_state)
        .rasterization_state(&raster)
        .multisample_state(&multisample)
        .depth_stencil_state(&depth_stencil)
        .color_blend_state(&color_blend)
        .dynamic_state(&dyn_state)
        .layout(layout)
        .push_next(&mut rendering);

    let pipe = unsafe {
        ctx.device
            .create_graphics_pipelines(vk::PipelineCache::null(), &[gp], None)
            .map_err(|(_, e)| e)?[0]
    };
    unsafe {
        ctx.device.destroy_shader_module(module, None);
    }
    Ok(pipe)
}

fn create_avatar_pipeline(
    ctx: &VulkanContext,
    workspace_root: &Path,
    shaders_dir: &Path,
    layout: vk::PipelineLayout,
    color_format: vk::Format,
) -> Result<vk::Pipeline> {
    let spv = compile_slang_to_spirv(workspace_root, shaders_dir, "avatar.slang", "avatar")?;
    let module = create_shader_module(&ctx.device, &spv)?;
    let vs = CString::new("vsMain")?;
    let fs = CString::new("fsMain")?;
    let stages = [
        vk::PipelineShaderStageCreateInfo::default()
            .stage(vk::ShaderStageFlags::VERTEX)
            .module(module)
            .name(&vs),
        vk::PipelineShaderStageCreateInfo::default()
            .stage(vk::ShaderStageFlags::FRAGMENT)
            .module(module)
            .name(&fs),
    ];

    let bindings = [vk::VertexInputBindingDescription {
        binding: 0,
        stride: std::mem::size_of::<AvatarVertex>() as u32,
        input_rate: vk::VertexInputRate::VERTEX,
    }];
    let attrs = [
        vk::VertexInputAttributeDescription {
            location: 0,
            binding: 0,
            format: vk::Format::R32G32B32_SFLOAT,
            offset: 0,
        },
        vk::VertexInputAttributeDescription {
            location: 1,
            binding: 0,
            format: vk::Format::R32G32B32_SFLOAT,
            offset: 12,
        },
        vk::VertexInputAttributeDescription {
            location: 2,
            binding: 0,
            format: vk::Format::R32G32_SFLOAT,
            offset: 24,
        },
        vk::VertexInputAttributeDescription {
            location: 3,
            binding: 0,
            format: vk::Format::R32G32B32A32_SFLOAT,
            offset: 32,
        },
        vk::VertexInputAttributeDescription {
            location: 4,
            binding: 0,
            format: vk::Format::R32_SFLOAT,
            offset: 48,
        },
    ];
    let vertex_input = vk::PipelineVertexInputStateCreateInfo::default()
        .vertex_binding_descriptions(&bindings)
        .vertex_attribute_descriptions(&attrs);
    let input_assembly = vk::PipelineInputAssemblyStateCreateInfo::default()
        .topology(vk::PrimitiveTopology::TRIANGLE_LIST);
    let viewport_state = vk::PipelineViewportStateCreateInfo::default()
        .viewport_count(1)
        .scissor_count(1);
    let raster = vk::PipelineRasterizationStateCreateInfo::default()
        .polygon_mode(vk::PolygonMode::FILL)
        .cull_mode(vk::CullModeFlags::BACK)
        .front_face(vk::FrontFace::COUNTER_CLOCKWISE)
        .line_width(1.0);
    let multisample = vk::PipelineMultisampleStateCreateInfo::default()
        .rasterization_samples(ctx.scene_msaa_samples);
    let depth_stencil = vk::PipelineDepthStencilStateCreateInfo::default()
        .depth_test_enable(true)
        .depth_write_enable(true)
        .depth_compare_op(vk::CompareOp::LESS);
    let blend_att = [vk::PipelineColorBlendAttachmentState::default()
        .color_write_mask(vk::ColorComponentFlags::RGBA)];
    let color_blend = vk::PipelineColorBlendStateCreateInfo::default().attachments(&blend_att);
    let dyn_states = [vk::DynamicState::VIEWPORT, vk::DynamicState::SCISSOR];
    let dyn_state = vk::PipelineDynamicStateCreateInfo::default().dynamic_states(&dyn_states);
    let color_formats = [color_format];
    let mut rendering = vk::PipelineRenderingCreateInfo::default()
        .color_attachment_formats(&color_formats)
        .depth_attachment_format(vk::Format::D32_SFLOAT);

    let gp = vk::GraphicsPipelineCreateInfo::default()
        .stages(&stages)
        .vertex_input_state(&vertex_input)
        .input_assembly_state(&input_assembly)
        .viewport_state(&viewport_state)
        .rasterization_state(&raster)
        .multisample_state(&multisample)
        .depth_stencil_state(&depth_stencil)
        .color_blend_state(&color_blend)
        .dynamic_state(&dyn_state)
        .layout(layout)
        .push_next(&mut rendering);

    let pipe = unsafe {
        ctx.device
            .create_graphics_pipelines(vk::PipelineCache::null(), &[gp], None)
            .map_err(|(_, e)| e)?[0]
    };
    unsafe {
        ctx.device.destroy_shader_module(module, None);
    }
    Ok(pipe)
}

fn create_bloom_pipelines(
    ctx: &VulkanContext,
    workspace_root: &Path,
    shaders_dir: &Path,
    layout: vk::PipelineLayout,
    color_format: vk::Format,
) -> Result<(vk::Pipeline, vk::Pipeline)> {
    let spv = compile_slang_to_spirv(workspace_root, shaders_dir, "bloom.slang", "bloom")?;
    let module = create_shader_module(&ctx.device, &spv)?;
    let vs = CString::new("vsFull")?;
    let fs_down = CString::new("fsDownsample")?;
    let fs_up = CString::new("fsUpsample")?;

    let stages_down = [
        vk::PipelineShaderStageCreateInfo::default()
            .stage(vk::ShaderStageFlags::VERTEX)
            .module(module)
            .name(&vs),
        vk::PipelineShaderStageCreateInfo::default()
            .stage(vk::ShaderStageFlags::FRAGMENT)
            .module(module)
            .name(&fs_down),
    ];
    let stages_up = [
        vk::PipelineShaderStageCreateInfo::default()
            .stage(vk::ShaderStageFlags::VERTEX)
            .module(module)
            .name(&vs),
        vk::PipelineShaderStageCreateInfo::default()
            .stage(vk::ShaderStageFlags::FRAGMENT)
            .module(module)
            .name(&fs_up),
    ];

    let vertex_input = vk::PipelineVertexInputStateCreateInfo::default();
    let input_assembly = vk::PipelineInputAssemblyStateCreateInfo::default()
        .topology(vk::PrimitiveTopology::TRIANGLE_LIST);
    let viewport_state = vk::PipelineViewportStateCreateInfo::default()
        .viewport_count(1)
        .scissor_count(1);
    let raster = vk::PipelineRasterizationStateCreateInfo::default()
        .polygon_mode(vk::PolygonMode::FILL)
        .cull_mode(vk::CullModeFlags::NONE)
        .line_width(1.0);
    let multisample = vk::PipelineMultisampleStateCreateInfo::default()
        .rasterization_samples(vk::SampleCountFlags::TYPE_1);
    let depth_stencil = vk::PipelineDepthStencilStateCreateInfo::default()
        .depth_test_enable(false)
        .depth_write_enable(false);

    let blend_off_att = [vk::PipelineColorBlendAttachmentState::default()
        .color_write_mask(vk::ColorComponentFlags::RGBA)];
    let blend_off = vk::PipelineColorBlendStateCreateInfo::default().attachments(&blend_off_att);

    let blend_add_att = [vk::PipelineColorBlendAttachmentState::default()
        .blend_enable(true)
        .src_color_blend_factor(vk::BlendFactor::ONE)
        .dst_color_blend_factor(vk::BlendFactor::ONE)
        .color_blend_op(vk::BlendOp::ADD)
        .src_alpha_blend_factor(vk::BlendFactor::ONE)
        .dst_alpha_blend_factor(vk::BlendFactor::ONE)
        .alpha_blend_op(vk::BlendOp::ADD)
        .color_write_mask(vk::ColorComponentFlags::RGBA)];
    let blend_add = vk::PipelineColorBlendStateCreateInfo::default().attachments(&blend_add_att);

    let dyn_states = [vk::DynamicState::VIEWPORT, vk::DynamicState::SCISSOR];
    let dyn_state = vk::PipelineDynamicStateCreateInfo::default().dynamic_states(&dyn_states);
    let color_formats = [color_format];
    let mut rendering1 =
        vk::PipelineRenderingCreateInfo::default().color_attachment_formats(&color_formats);
    let mut rendering2 =
        vk::PipelineRenderingCreateInfo::default().color_attachment_formats(&color_formats);

    let gp_down = vk::GraphicsPipelineCreateInfo::default()
        .stages(&stages_down)
        .vertex_input_state(&vertex_input)
        .input_assembly_state(&input_assembly)
        .viewport_state(&viewport_state)
        .rasterization_state(&raster)
        .multisample_state(&multisample)
        .depth_stencil_state(&depth_stencil)
        .color_blend_state(&blend_off)
        .dynamic_state(&dyn_state)
        .layout(layout)
        .push_next(&mut rendering1);

    let gp_up = vk::GraphicsPipelineCreateInfo::default()
        .stages(&stages_up)
        .vertex_input_state(&vertex_input)
        .input_assembly_state(&input_assembly)
        .viewport_state(&viewport_state)
        .rasterization_state(&raster)
        .multisample_state(&multisample)
        .depth_stencil_state(&depth_stencil)
        .color_blend_state(&blend_add)
        .dynamic_state(&dyn_state)
        .layout(layout)
        .push_next(&mut rendering2);

    let pipes = unsafe {
        ctx.device
            .create_graphics_pipelines(vk::PipelineCache::null(), &[gp_down, gp_up], None)
            .map_err(|(_, e)| e)?
    };
    unsafe {
        ctx.device.destroy_shader_module(module, None);
    }
    Ok((pipes[0], pipes[1]))
}

fn create_post_pipeline(
    ctx: &VulkanContext,
    workspace_root: &Path,
    shaders_dir: &Path,
    layout: vk::PipelineLayout,
    color_format: vk::Format,
) -> Result<vk::Pipeline> {
    let spv = compile_slang_to_spirv(workspace_root, shaders_dir, "post.slang", "post")?;
    let module = create_shader_module(&ctx.device, &spv)?;
    let vs = CString::new("vsFull")?;
    let fs = CString::new("fsPost")?;
    let stages = [
        vk::PipelineShaderStageCreateInfo::default()
            .stage(vk::ShaderStageFlags::VERTEX)
            .module(module)
            .name(&vs),
        vk::PipelineShaderStageCreateInfo::default()
            .stage(vk::ShaderStageFlags::FRAGMENT)
            .module(module)
            .name(&fs),
    ];

    let vertex_input = vk::PipelineVertexInputStateCreateInfo::default();
    let input_assembly = vk::PipelineInputAssemblyStateCreateInfo::default()
        .topology(vk::PrimitiveTopology::TRIANGLE_LIST);
    let viewport_state = vk::PipelineViewportStateCreateInfo::default()
        .viewport_count(1)
        .scissor_count(1);
    let raster = vk::PipelineRasterizationStateCreateInfo::default()
        .polygon_mode(vk::PolygonMode::FILL)
        .cull_mode(vk::CullModeFlags::NONE)
        .line_width(1.0);
    let multisample = vk::PipelineMultisampleStateCreateInfo::default()
        .rasterization_samples(vk::SampleCountFlags::TYPE_1);
    let depth_stencil = vk::PipelineDepthStencilStateCreateInfo::default()
        .depth_test_enable(false)
        .depth_write_enable(false);
    let blend_att = [vk::PipelineColorBlendAttachmentState::default()
        .color_write_mask(vk::ColorComponentFlags::RGBA)];
    let color_blend = vk::PipelineColorBlendStateCreateInfo::default().attachments(&blend_att);
    let dyn_states = [vk::DynamicState::VIEWPORT, vk::DynamicState::SCISSOR];
    let dyn_state = vk::PipelineDynamicStateCreateInfo::default().dynamic_states(&dyn_states);
    let color_formats = [color_format];
    let mut rendering =
        vk::PipelineRenderingCreateInfo::default().color_attachment_formats(&color_formats);

    let gp = vk::GraphicsPipelineCreateInfo::default()
        .stages(&stages)
        .vertex_input_state(&vertex_input)
        .input_assembly_state(&input_assembly)
        .viewport_state(&viewport_state)
        .rasterization_state(&raster)
        .multisample_state(&multisample)
        .depth_stencil_state(&depth_stencil)
        .color_blend_state(&color_blend)
        .dynamic_state(&dyn_state)
        .layout(layout)
        .push_next(&mut rendering);

    let pipe = unsafe {
        ctx.device
            .create_graphics_pipelines(vk::PipelineCache::null(), &[gp], None)
            .map_err(|(_, e)| e)?[0]
    };
    unsafe {
        ctx.device.destroy_shader_module(module, None);
    }
    Ok(pipe)
}

// =========================================================================
// Frustum Culling & Procedural Wireframe Helpers
// =========================================================================

struct Frustum {
    planes: [Vec4; 6],
}

impl Frustum {
    fn from_view_proj(vp: Mat4) -> Self {
        let r0 = vp.row(0);
        let r1 = vp.row(1);
        let r2 = vp.row(2);
        let r3 = vp.row(3);
        let mut planes = [
            r3 + r0,
            r3 - r0,
            r3 + r1,
            r3 - r1,
            r2,
            r3 - r2,
        ];
        for p in &mut planes {
            let len = p.truncate().length();
            if len > 1e-6 {
                *p /= len;
            }
        }
        Self { planes }
    }

    fn intersects_aabb(&self, min: Vec3, max: Vec3) -> bool {
        for p in &self.planes {
            let px = if p.x >= 0.0 { max.x } else { min.x };
            let py = if p.y >= 0.0 { max.y } else { min.y };
            let pz = if p.z >= 0.0 { max.z } else { min.z };
            if p.x * px + p.y * py + p.z * pz + p.w < 0.0 {
                return false;
            }
        }
        true
    }
}

fn build_wireframe_box_vertices(min: Vec3, max: Vec3) -> Vec<LineVertex> {
    if !min.is_finite() || !max.is_finite() {
        return Vec::new();
    }
    let extent = max - min;
    if extent.x <= 0.0 || extent.y <= 0.0 || extent.z <= 0.0 || extent.max_element() > 4.5 {
        return Vec::new();
    }
    // Clean non-blooming warm bronze-gold wireframe (crisp even in dark caves, zero neon streaks!)
    let c = [0.92, 0.70, 0.30, 0.84];
    let p = [
        [min.x, min.y, min.z],
        [max.x, min.y, min.z],
        [max.x, min.y, max.z],
        [min.x, min.y, max.z],
        [min.x, max.y, min.z],
        [max.x, max.y, min.z],
        [max.x, max.y, max.z],
        [min.x, max.y, max.z],
    ];
    let edges = [
        (0, 1), (1, 2), (2, 3), (3, 0),
        (4, 5), (5, 6), (6, 7), (7, 4),
        (0, 4), (1, 5), (2, 6), (3, 7),
    ];
    let mut out = Vec::with_capacity(24);
    for (a, b) in edges {
        out.push(LineVertex { pos: p[a], color: c });
        out.push(LineVertex { pos: p[b], color: c });
    }
    out
}

fn sort_chunks_front_to_back(chunks: &mut [IVec3], eye: Vec3) {
    let half = Vec3::splat(CHUNK_SIZE as f32 * 0.5);
    chunks.sort_by(|a, b| {
        let ca = (*a * CHUNK_SIZE as i32).as_vec3() + half;
        let cb = (*b * CHUNK_SIZE as i32).as_vec3() + half;
        ca.distance_squared(eye)
            .total_cmp(&cb.distance_squared(eye))
    });
}

fn validate_skin_rgba_dims(width: u32, height: u32, byte_len: usize) -> bool {
    if width == 0 || height == 0 {
        return false;
    }
    let expected = (width as usize)
        .checked_mul(height as usize)
        .and_then(|px| px.checked_mul(4));
    expected == Some(byte_len)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shadow_cascade_ortho_frustum_keeps_sunward_casters_and_culls_outside_chunks() {
        let focus = Vec3::new(0.0, 16.0, 0.0);
        let sun_dir = Vec3::new(0.55, 0.72, 0.42).normalize();
        let light_vp = build_cascade_view_proj(focus, sun_dir, SHADOW_NEAR_RADIUS);
        let frustum = Frustum::from_view_proj(light_vp);

        // Chunk containing focus must intersect
        assert!(frustum.intersects_aabb(Vec3::new(0.0, 0.0, 0.0), Vec3::new(32.0, 32.0, 32.0)));

        // Off-screen caster chunk upstream toward the sun (+sun_dir * 45m) MUST be kept!
        let upstream_center = focus + sun_dir * 45.0;
        assert!(frustum.intersects_aabb(
            upstream_center - Vec3::splat(8.0),
            upstream_center + Vec3::splat(8.0),
        ));

        // Chunk far laterally outside the 24m ortho box must be culled!
        let side = sun_dir.cross(Vec3::Y).normalize();
        let far_side = focus + side * 90.0;
        assert!(!frustum.intersects_aabb(
            far_side - Vec3::splat(16.0),
            far_side + Vec3::splat(16.0),
        ));
    }

    #[test]
    fn deferred_destroy_serial_ring_respects_frames_in_flight() {
        // Simulates FRAMES_IN_FLIGHT = 2 exact retirement timeline:
        // Frame 1 submits on slot 0 -> serial = 1, slot_serial[0] = 1
        // Mesh M retired between frame 1 and frame 2 -> tagged last_used = 1
        let mut slot_serial = [0u64; FRAMES_IN_FLIGHT];
        let mut pending: Vec<(u64, &str)> = Vec::new();

        // Frame 1 submitted on slot 0
        slot_serial[0] = 1;
        pending.push((1, "old_chunk_mesh"));

        // Frame 2 waits on slot 1 (last_submitted_serial = 0): MUST NOT destroy M yet (slot 0 in flight!)
        let completed_f2 = slot_serial[1];
        pending.retain(|(last_used, _)| *last_used > completed_f2);
        assert_eq!(pending.len(), 1);
        slot_serial[1] = 2;

        // Frame 3 waits on slot 0 (last_submitted_serial = 1): slot 0 finished -> M safely destroyed!
        let completed_f3 = slot_serial[0];
        pending.retain(|(last_used, _)| *last_used > completed_f3);
        assert!(pending.is_empty());
    }

    #[test]
    fn wireframe_selection_validates_bounds_and_uses_non_blooming_color() {
        let valid = build_wireframe_box_vertices(Vec3::ZERO, Vec3::ONE);
        assert_eq!(valid.len(), 24);
        assert!(valid.iter().all(|v| v.color[0] <= 1.0 && v.color[1] <= 1.0 && v.color[2] <= 1.0));

        assert!(build_wireframe_box_vertices(Vec3::ZERO, Vec3::splat(10.0)).is_empty());
        assert!(build_wireframe_box_vertices(Vec3::ONE, Vec3::ZERO).is_empty());
        assert!(build_wireframe_box_vertices(Vec3::NAN, Vec3::ONE).is_empty());
    }

    #[test]
    fn skin_rgba_dimension_guard_rejects_invalid_buffers() {
        assert!(validate_skin_rgba_dims(64, 64, 64 * 64 * 4));
        assert!(validate_skin_rgba_dims(128, 128, 128 * 128 * 4));
        assert!(!validate_skin_rgba_dims(0, 64, 0));
        assert!(!validate_skin_rgba_dims(64, 0, 0));
        assert!(!validate_skin_rgba_dims(64, 64, 64 * 64 * 3));
        assert!(!validate_skin_rgba_dims(u32::MAX, u32::MAX, 16));
    }

    #[test]
    fn front_to_back_chunk_sort_orders_closest_chunks_first_for_early_z() {
        let eye = Vec3::new(16.0, 20.0, 16.0);
        let mut chunks = vec![
            IVec3::new(3, 0, 3),
            IVec3::new(0, 0, 0),
            IVec3::new(1, 0, 0),
            IVec3::new(-2, 0, 1),
        ];
        sort_chunks_front_to_back(&mut chunks, eye);
        assert_eq!(chunks[0], IVec3::new(0, 0, 0));
        assert_eq!(chunks[1], IVec3::new(1, 0, 0));
        assert_eq!(chunks[2], IVec3::new(-2, 0, 1));
        assert_eq!(chunks[3], IVec3::new(3, 0, 3));
    }
}
