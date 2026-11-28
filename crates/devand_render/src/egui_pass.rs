use anyhow::Result;
use bytemuck::{Pod, Zeroable};
use devand_rhi::{
    ash::vk, compile_slang_to_spirv, create_shader_module, GpuBuffer, GpuImage, VulkanContext,
};
use gpu_allocator::MemoryLocation;
use std::collections::HashMap;
use std::ffi::CString;
use std::path::Path;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct EguiVertex {
    pos: [f32; 2],
    uv: [f32; 2],
    color: [u8; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct EguiPush {
    screen_size: [f32; 2],
}

struct EguiTexture {
    image: GpuImage,
    desc_set: vk::DescriptorSet,
}

/// Self-contained Vulkan 1.3 Dynamic Rendering backend for `egui`.
pub struct EguiVulkanPass {
    pipeline: vk::Pipeline,
    pipeline_layout: vk::PipelineLayout,
    desc_set_layout: vk::DescriptorSetLayout,
    desc_pool: vk::DescriptorPool,
    textures: HashMap<egui::TextureId, EguiTexture>,
    vertex_buffers: Vec<Option<GpuBuffer>>,
    index_buffers: Vec<Option<GpuBuffer>>,
}

impl EguiVulkanPass {
    pub fn new(
        ctx: &VulkanContext,
        workspace_root: &Path,
        shaders_dir: &Path,
        color_format: vk::Format,
        frames_in_flight: usize,
    ) -> Result<Self> {
        let bindings = [vk::DescriptorSetLayoutBinding::default()
            .binding(0)
            .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
            .descriptor_count(1)
            .stage_flags(vk::ShaderStageFlags::FRAGMENT)];
        let dsl_info = vk::DescriptorSetLayoutCreateInfo::default().bindings(&bindings);
        let desc_set_layout = unsafe { ctx.device.create_descriptor_set_layout(&dsl_info, None)? };

        let pool_sizes = [vk::DescriptorPoolSize {
            ty: vk::DescriptorType::COMBINED_IMAGE_SAMPLER,
            descriptor_count: 64,
        }];
        let pool_info = vk::DescriptorPoolCreateInfo::default()
            .max_sets(64)
            .flags(vk::DescriptorPoolCreateFlags::FREE_DESCRIPTOR_SET)
            .pool_sizes(&pool_sizes);
        let desc_pool = unsafe { ctx.device.create_descriptor_pool(&pool_info, None)? };

        let push_ranges = [vk::PushConstantRange {
            stage_flags: vk::ShaderStageFlags::VERTEX,
            offset: 0,
            size: std::mem::size_of::<EguiPush>() as u32,
        }];
        let set_layouts = [desc_set_layout];
        let pl_info = vk::PipelineLayoutCreateInfo::default()
            .set_layouts(&set_layouts)
            .push_constant_ranges(&push_ranges);
        let pipeline_layout = unsafe { ctx.device.create_pipeline_layout(&pl_info, None)? };

        let spv = compile_slang_to_spirv(workspace_root, shaders_dir, "egui.slang", "egui")?;
        let module = create_shader_module(&ctx.device, &spv)?;

        let vs_entry = CString::new("vsMain")?;
        let fs_entry = CString::new("fsMain")?;
        let stages = [
            vk::PipelineShaderStageCreateInfo::default()
                .stage(vk::ShaderStageFlags::VERTEX)
                .module(module)
                .name(&vs_entry),
            vk::PipelineShaderStageCreateInfo::default()
                .stage(vk::ShaderStageFlags::FRAGMENT)
                .module(module)
                .name(&fs_entry),
        ];

        let binding_descs = [vk::VertexInputBindingDescription {
            binding: 0,
            stride: std::mem::size_of::<EguiVertex>() as u32,
            input_rate: vk::VertexInputRate::VERTEX,
        }];
        let attr_descs = [
            vk::VertexInputAttributeDescription {
                location: 0,
                binding: 0,
                format: vk::Format::R32G32_SFLOAT,
                offset: 0,
            },
            vk::VertexInputAttributeDescription {
                location: 1,
                binding: 0,
                format: vk::Format::R32G32_SFLOAT,
                offset: 8,
            },
            vk::VertexInputAttributeDescription {
                location: 2,
                binding: 0,
                format: vk::Format::R8G8B8A8_UNORM,
                offset: 16,
            },
        ];

        let vertex_input = vk::PipelineVertexInputStateCreateInfo::default()
            .vertex_binding_descriptions(&binding_descs)
            .vertex_attribute_descriptions(&attr_descs);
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

        // Premultiplied alpha blending for razor-sharp egui text & glass cards
        let blend_att = [vk::PipelineColorBlendAttachmentState::default()
            .blend_enable(true)
            .src_color_blend_factor(vk::BlendFactor::ONE)
            .dst_color_blend_factor(vk::BlendFactor::ONE_MINUS_SRC_ALPHA)
            .color_blend_op(vk::BlendOp::ADD)
            .src_alpha_blend_factor(vk::BlendFactor::ONE)
            .dst_alpha_blend_factor(vk::BlendFactor::ONE_MINUS_SRC_ALPHA)
            .alpha_blend_op(vk::BlendOp::ADD)
            .color_write_mask(vk::ColorComponentFlags::RGBA)];
        let color_blend = vk::PipelineColorBlendStateCreateInfo::default().attachments(&blend_att);

        let dynamic_states = [vk::DynamicState::VIEWPORT, vk::DynamicState::SCISSOR];
        let dynamic_state =
            vk::PipelineDynamicStateCreateInfo::default().dynamic_states(&dynamic_states);

        let color_formats = [color_format];
        let mut rendering_info =
            vk::PipelineRenderingCreateInfo::default().color_attachment_formats(&color_formats);

        let gp_info = vk::GraphicsPipelineCreateInfo::default()
            .stages(&stages)
            .vertex_input_state(&vertex_input)
            .input_assembly_state(&input_assembly)
            .viewport_state(&viewport_state)
            .rasterization_state(&raster)
            .multisample_state(&multisample)
            .depth_stencil_state(&depth_stencil)
            .color_blend_state(&color_blend)
            .dynamic_state(&dynamic_state)
            .layout(pipeline_layout)
            .push_next(&mut rendering_info);

        let pipeline = unsafe {
            ctx.device
                .create_graphics_pipelines(vk::PipelineCache::null(), &[gp_info], None)
                .map_err(|(_, e)| e)?[0]
        };

        unsafe {
            ctx.device.destroy_shader_module(module, None);
        }

        let mut vertex_buffers = Vec::with_capacity(frames_in_flight);
        let mut index_buffers = Vec::with_capacity(frames_in_flight);
        for _ in 0..frames_in_flight {
            vertex_buffers.push(None);
            index_buffers.push(None);
        }

        Ok(Self {
            pipeline,
            pipeline_layout,
            desc_set_layout,
            desc_pool,
            textures: HashMap::new(),
            vertex_buffers,
            index_buffers,
        })
    }

    pub fn apply_texture_deltas(
        &mut self,
        ctx: &VulkanContext,
        deltas: &egui::TexturesDelta,
    ) -> Result<()> {
        for (id, delta) in &deltas.set {
            let (width, height, rgba) = match &delta.image {
                egui::ImageData::Color(img) => {
                    let bytes: Vec<u8> = img.pixels.iter().flat_map(|c| c.to_array()).collect();
                    (img.width() as u32, img.height() as u32, bytes)
                }
                egui::ImageData::Font(font) => {
                    let bytes: Vec<u8> = font
                        .srgba_pixels(None)
                        .flat_map(|c| c.to_array())
                        .collect();
                    (font.width() as u32, font.height() as u32, bytes)
                }
            };

            if let Some(pos) = delta.pos {
                if let Some(existing) = self.textures.get(id) {
                    existing.image.update_subregion_rgba8(
                        ctx,
                        pos[0] as i32,
                        pos[1] as i32,
                        width,
                        height,
                        &rgba,
                    )?;
                    continue;
                }
            }

            // Full texture create or replace
            if let Some(old) = self.textures.remove(id) {
                ctx.wait_idle();
                old.image.destroy(ctx);
                unsafe {
                    let _ = ctx.device.free_descriptor_sets(self.desc_pool, &[old.desc_set]);
                }
            }

            let nearest = matches!(delta.options.magnification, egui::TextureFilter::Nearest);
            let image = GpuImage::new_rgba8(ctx, width, height, &rgba, true, nearest, "egui_tex")?;

            let layouts = [self.desc_set_layout];
            let alloc_info = vk::DescriptorSetAllocateInfo::default()
                .descriptor_pool(self.desc_pool)
                .set_layouts(&layouts);
            let desc_set = unsafe { ctx.device.allocate_descriptor_sets(&alloc_info)? }[0];

            let img_info = [vk::DescriptorImageInfo {
                sampler: image.sampler.unwrap(),
                image_view: image.view,
                image_layout: vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
            }];
            let write = vk::WriteDescriptorSet::default()
                .dst_set(desc_set)
                .dst_binding(0)
                .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                .image_info(&img_info);
            unsafe {
                ctx.device.update_descriptor_sets(&[write], &[]);
            }

            self.textures.insert(*id, EguiTexture { image, desc_set });
        }
        Ok(())
    }

    pub fn free_textures(&mut self, ctx: &VulkanContext, ids: &[egui::TextureId]) {
        if ids.is_empty() {
            return;
        }
        ctx.wait_idle();
        for id in ids {
            if let Some(tex) = self.textures.remove(id) {
                tex.image.destroy(ctx);
                unsafe {
                    let _ = ctx.device.free_descriptor_sets(self.desc_pool, &[tex.desc_set]);
                }
            }
        }
    }

    pub fn render(
        &mut self,
        ctx: &VulkanContext,
        cmd: vk::CommandBuffer,
        frame_idx: usize,
        extent: vk::Extent2D,
        pixels_per_point: f32,
        primitives: &[egui::ClippedPrimitive],
    ) -> Result<()> {
        if primitives.is_empty() || extent.width == 0 || extent.height == 0 {
            return Ok(());
        }

        // Gather all mesh vertices and indices into one per-frame dynamic buffer
        let mut vertices = Vec::with_capacity(4096);
        let mut indices = Vec::with_capacity(8192);
        let mut draw_cmds: Vec<(vk::Rect2D, egui::TextureId, u32, u32, i32)> = Vec::new();

        for prim in primitives {
            let egui::epaint::Primitive::Mesh(mesh) = &prim.primitive else {
                continue;
            };
            if mesh.vertices.is_empty() || mesh.indices.is_empty() {
                continue;
            }
            let min_x = (prim.clip_rect.min.x * pixels_per_point).round().max(0.0) as i32;
            let min_y = (prim.clip_rect.min.y * pixels_per_point).round().max(0.0) as i32;
            let max_x = (prim.clip_rect.max.x * pixels_per_point)
                .round()
                .min(extent.width as f32) as i32;
            let max_y = (prim.clip_rect.max.y * pixels_per_point)
                .round()
                .min(extent.height as f32) as i32;
            if max_x <= min_x || max_y <= min_y {
                continue;
            }
            let scissor = vk::Rect2D {
                offset: vk::Offset2D { x: min_x, y: min_y },
                extent: vk::Extent2D {
                    width: (max_x - min_x) as u32,
                    height: (max_y - min_y) as u32,
                },
            };

            let vtx_offset = vertices.len() as i32;
            let idx_offset = indices.len() as u32;
            for v in &mesh.vertices {
                vertices.push(EguiVertex {
                    pos: [v.pos.x, v.pos.y],
                    uv: [v.uv.x, v.uv.y],
                    color: v.color.to_array(),
                });
            }
            indices.extend_from_slice(&mesh.indices);
            draw_cmds.push((
                scissor,
                mesh.texture_id,
                idx_offset,
                mesh.indices.len() as u32,
                vtx_offset,
            ));
        }

        if draw_cmds.is_empty() {
            return Ok(());
        }

        let vtx_bytes: &[u8] = bytemuck::cast_slice(&vertices);
        let idx_bytes: &[u8] = bytemuck::cast_slice(&indices);

        // Grow per-frame dynamic buffers only if needed
        let need_new_vtx = self.vertex_buffers[frame_idx]
            .as_ref()
            .map_or(true, |b| (b.size as usize) < vtx_bytes.len());
        if need_new_vtx {
            if let Some(old) = self.vertex_buffers[frame_idx].take() {
                old.destroy(ctx);
            }
            let cap = (vtx_bytes.len().next_power_of_two()).max(64 * 1024) as vk::DeviceSize;
            self.vertex_buffers[frame_idx] = Some(GpuBuffer::new(
                ctx,
                cap,
                vk::BufferUsageFlags::VERTEX_BUFFER,
                MemoryLocation::CpuToGpu,
                "egui_vtx",
            )?);
        }
        let need_new_idx = self.index_buffers[frame_idx]
            .as_ref()
            .map_or(true, |b| (b.size as usize) < idx_bytes.len());
        if need_new_idx {
            if let Some(old) = self.index_buffers[frame_idx].take() {
                old.destroy(ctx);
            }
            let cap = (idx_bytes.len().next_power_of_two()).max(64 * 1024) as vk::DeviceSize;
            self.index_buffers[frame_idx] = Some(GpuBuffer::new(
                ctx,
                cap,
                vk::BufferUsageFlags::INDEX_BUFFER,
                MemoryLocation::CpuToGpu,
                "egui_idx",
            )?);
        }

        let vbuf = self.vertex_buffers[frame_idx].as_mut().unwrap();
        vbuf.write_bytes(vtx_bytes);
        let ibuf = self.index_buffers[frame_idx].as_mut().unwrap();
        ibuf.write_bytes(idx_bytes);

        let vbuf_handle = vbuf.handle;
        let ibuf_handle = ibuf.handle;

        let push = EguiPush {
            screen_size: [
                extent.width as f32 / pixels_per_point,
                extent.height as f32 / pixels_per_point,
            ],
        };

        let viewport = vk::Viewport {
            x: 0.0,
            y: 0.0,
            width: extent.width as f32,
            height: extent.height as f32,
            min_depth: 0.0,
            max_depth: 1.0,
        };

        unsafe {
            ctx.device
                .cmd_bind_pipeline(cmd, vk::PipelineBindPoint::GRAPHICS, self.pipeline);
            ctx.device.cmd_set_viewport(cmd, 0, &[viewport]);
            ctx.device
                .cmd_bind_vertex_buffers(cmd, 0, &[vbuf_handle], &[0]);
            ctx.device
                .cmd_bind_index_buffer(cmd, ibuf_handle, 0, vk::IndexType::UINT32);
            ctx.device.cmd_push_constants(
                cmd,
                self.pipeline_layout,
                vk::ShaderStageFlags::VERTEX,
                0,
                bytemuck::bytes_of(&push),
            );

            for (scissor, tex_id, idx_offset, idx_count, vtx_offset) in draw_cmds {
                let Some(tex) = self.textures.get(&tex_id) else {
                    continue;
                };
                ctx.device.cmd_set_scissor(cmd, 0, &[scissor]);
                ctx.device.cmd_bind_descriptor_sets(
                    cmd,
                    vk::PipelineBindPoint::GRAPHICS,
                    self.pipeline_layout,
                    0,
                    &[tex.desc_set],
                    &[],
                );
                ctx.device
                    .cmd_draw_indexed(cmd, idx_count, 1, idx_offset, vtx_offset, 0);
            }
        }

        Ok(())
    }

    pub fn destroy(mut self, ctx: &VulkanContext) {
        for (_, tex) in self.textures.drain() {
            tex.image.destroy(ctx);
        }
        for b in self.vertex_buffers.into_iter().flatten() {
            b.destroy(ctx);
        }
        for b in self.index_buffers.into_iter().flatten() {
            b.destroy(ctx);
        }
        unsafe {
            ctx.device.destroy_pipeline(self.pipeline, None);
            ctx.device.destroy_pipeline_layout(self.pipeline_layout, None);
            ctx.device
                .destroy_descriptor_set_layout(self.desc_set_layout, None);
            ctx.device.destroy_descriptor_pool(self.desc_pool, None);
        }
    }
}
