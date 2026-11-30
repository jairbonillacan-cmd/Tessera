use crate::context::VulkanContext;
use anyhow::Result;
use ash::vk;
use gpu_allocator::vulkan::{Allocation, AllocationCreateDesc, AllocationScheme};
use gpu_allocator::MemoryLocation;

/// GPU buffer managed via `gpu-allocator`.
pub struct GpuBuffer {
    pub handle: vk::Buffer,
    pub size: vk::DeviceSize,
    allocation: Option<Allocation>,
}

impl GpuBuffer {
    pub fn new(
        ctx: &VulkanContext,
        size: vk::DeviceSize,
        usage: vk::BufferUsageFlags,
        location: MemoryLocation,
        name: &str,
    ) -> Result<Self> {
        let size = size.max(16);
        let info = vk::BufferCreateInfo::default()
            .size(size)
            .usage(usage)
            .sharing_mode(vk::SharingMode::EXCLUSIVE);
        let handle = unsafe { ctx.device.create_buffer(&info, None)? };
        let reqs = unsafe { ctx.device.get_buffer_memory_requirements(handle) };

        let allocation = ctx.allocator.lock().unwrap().allocate(&AllocationCreateDesc {
            name,
            requirements: reqs,
            location,
            linear: true,
            allocation_scheme: AllocationScheme::GpuAllocatorManaged,
        })?;

        unsafe {
            ctx.device
                .bind_buffer_memory(handle, allocation.memory(), allocation.offset())?;
        }

        Ok(Self {
            handle,
            size,
            allocation: Some(allocation),
        })
    }

    pub fn new_device_local_with_data(
        ctx: &VulkanContext,
        bytes: &[u8],
        usage: vk::BufferUsageFlags,
        name: &str,
    ) -> Result<Self> {
        let mut buffers = Self::new_device_local_batch(ctx, &[(bytes, usage, name)])?;
        Ok(buffers.pop().expect("single batch upload yields one buffer"))
    }

    /// Uploads multiple vertex/index buffers in ONE combined staging allocation and ONE
    /// `immediate_submit()` fence wait, avoiding N*2 CPU/GPU pipeline stalls during chunk streaming.
    pub fn new_device_local_batch(
        ctx: &VulkanContext,
        items: &[(&[u8], vk::BufferUsageFlags, &str)],
    ) -> Result<Vec<Self>> {
        if items.is_empty() {
            return Ok(Vec::new());
        }

        let mut offsets: Vec<(vk::DeviceSize, vk::DeviceSize)> = Vec::with_capacity(items.len());
        let mut total_staging: vk::DeviceSize = 0;
        for (bytes, _, _) in items {
            let aligned_off = (total_staging + 15) & !15;
            let len = bytes.len() as vk::DeviceSize;
            offsets.push((aligned_off, len));
            total_staging = aligned_off + len.max(16);
        }

        let mut staging = Self::new(
            ctx,
            total_staging.max(16),
            vk::BufferUsageFlags::TRANSFER_SRC,
            MemoryLocation::CpuToGpu,
            "staging_upload_batch",
        )?;
        if let Some(alloc) = &mut staging.allocation {
            if let Some(slice) = alloc.mapped_slice_mut() {
                for ((bytes, _, _), &(off, len)) in items.iter().zip(&offsets) {
                    if len > 0 {
                        let o = off as usize;
                        slice[o..o + bytes.len()].copy_from_slice(bytes);
                    }
                }
            }
        }

        let mut dsts: Vec<Self> = Vec::with_capacity(items.len());
        for (bytes, usage, name) in items {
            let size = bytes.len().max(16) as vk::DeviceSize;
            match Self::new(
                ctx,
                size,
                *usage | vk::BufferUsageFlags::TRANSFER_DST,
                MemoryLocation::GpuOnly,
                name,
            ) {
                Ok(d) => dsts.push(d),
                Err(e) => {
                    staging.destroy(ctx);
                    for d in dsts {
                        d.destroy(ctx);
                    }
                    return Err(e);
                }
            }
        }

        let submit_res = ctx.immediate_submit(|cmd| {
            for ((dst, _), &(off, len)) in dsts.iter().zip(items).zip(&offsets) {
                if len > 0 {
                    let region = vk::BufferCopy::default().src_offset(off).size(len);
                    unsafe {
                        ctx.device
                            .cmd_copy_buffer(cmd, staging.handle, dst.handle, &[region]);
                    }
                }
            }
        });

        staging.destroy(ctx);
        if let Err(e) = submit_res {
            for d in dsts {
                d.destroy(ctx);
            }
            return Err(e);
        }
        Ok(dsts)
    }

    pub fn write_bytes(&mut self, bytes: &[u8]) {
        if let Some(alloc) = &mut self.allocation {
            if let Some(slice) = alloc.mapped_slice_mut() {
                let len = bytes.len().min(slice.len());
                slice[..len].copy_from_slice(&bytes[..len]);
            }
        }
    }

    pub fn destroy(mut self, ctx: &VulkanContext) {
        unsafe {
            ctx.device.destroy_buffer(self.handle, None);
        }
        if let Some(alloc) = self.allocation.take() {
            let _ = ctx.allocator.lock().unwrap().free(alloc);
        }
    }
}

/// GPU 2D or 2D-Array image + view + optional sampler managed via `gpu-allocator`.
pub struct GpuImage {
    pub image: vk::Image,
    pub view: vk::ImageView,
    pub sampler: Option<vk::Sampler>,
    pub format: vk::Format,
    pub width: u32,
    pub height: u32,
    pub mip_levels: u32,
    pub layer_count: u32,
    allocation: Option<Allocation>,
}

impl GpuImage {
    pub fn new_depth(ctx: &VulkanContext, width: u32, height: u32, name: &str) -> Result<Self> {
        Self::new_depth_msaa(ctx, width, height, vk::SampleCountFlags::TYPE_1, true, name)
    }

    pub fn new_depth_msaa(
        ctx: &VulkanContext,
        width: u32,
        height: u32,
        samples: vk::SampleCountFlags,
        sampled: bool,
        name: &str,
    ) -> Result<Self> {
        let format = vk::Format::D32_SFLOAT;
        let mut usage = vk::ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT;
        if sampled {
            usage |= vk::ImageUsageFlags::SAMPLED;
        } else if cfg!(target_os = "macos") {
            usage |= vk::ImageUsageFlags::TRANSIENT_ATTACHMENT;
        }

        let info = vk::ImageCreateInfo::default()
            .image_type(vk::ImageType::TYPE_2D)
            .format(format)
            .extent(vk::Extent3D {
                width: width.max(1),
                height: height.max(1),
                depth: 1,
            })
            .mip_levels(1)
            .array_layers(1)
            .samples(samples)
            .tiling(vk::ImageTiling::OPTIMAL)
            .usage(usage)
            .sharing_mode(vk::SharingMode::EXCLUSIVE)
            .initial_layout(vk::ImageLayout::UNDEFINED);

        let image = unsafe { ctx.device.create_image(&info, None)? };
        let reqs = unsafe { ctx.device.get_image_memory_requirements(image) };
        let allocation = ctx.allocator.lock().unwrap().allocate(&AllocationCreateDesc {
            name,
            requirements: reqs,
            location: MemoryLocation::GpuOnly,
            linear: false,
            allocation_scheme: AllocationScheme::GpuAllocatorManaged,
        })?;
        unsafe {
            ctx.device
                .bind_image_memory(image, allocation.memory(), allocation.offset())?;
        }

        let view_info = vk::ImageViewCreateInfo::default()
            .image(image)
            .view_type(vk::ImageViewType::TYPE_2D)
            .format(format)
            .subresource_range(vk::ImageSubresourceRange {
                aspect_mask: vk::ImageAspectFlags::DEPTH,
                base_mip_level: 0,
                level_count: 1,
                base_array_layer: 0,
                layer_count: 1,
            });
        let view = unsafe { ctx.device.create_image_view(&view_info, None)? };

        let sampler = if sampled {
            let fmt_props = unsafe {
                ctx.instance
                    .get_physical_device_format_properties(ctx.physical_device, format)
            };
            let filter = if fmt_props
                .optimal_tiling_features
                .contains(vk::FormatFeatureFlags::SAMPLED_IMAGE_FILTER_LINEAR)
            {
                vk::Filter::LINEAR
            } else {
                vk::Filter::NEAREST
            };
            let sampler_info = vk::SamplerCreateInfo::default()
                .mag_filter(filter)
                .min_filter(filter)
                .compare_enable(false)
                .address_mode_u(vk::SamplerAddressMode::CLAMP_TO_BORDER)
                .address_mode_v(vk::SamplerAddressMode::CLAMP_TO_BORDER)
                .address_mode_w(vk::SamplerAddressMode::CLAMP_TO_BORDER)
                .border_color(vk::BorderColor::FLOAT_OPAQUE_WHITE);
            Some(unsafe { ctx.device.create_sampler(&sampler_info, None)? })
        } else {
            None
        };

        Ok(Self {
            image,
            view,
            sampler,
            format,
            width,
            height,
            mip_levels: 1,
            layer_count: 1,
            allocation: Some(allocation),
        })
    }

    pub fn new_msaa_color(
        ctx: &VulkanContext,
        width: u32,
        height: u32,
        format: vk::Format,
        samples: vk::SampleCountFlags,
        name: &str,
    ) -> Result<Self> {
        let info = vk::ImageCreateInfo::default()
            .image_type(vk::ImageType::TYPE_2D)
            .format(format)
            .extent(vk::Extent3D {
                width: width.max(1),
                height: height.max(1),
                depth: 1,
            })
            .mip_levels(1)
            .array_layers(1)
            .samples(samples)
            .tiling(vk::ImageTiling::OPTIMAL)
            .usage(vk::ImageUsageFlags::COLOR_ATTACHMENT)
            .sharing_mode(vk::SharingMode::EXCLUSIVE)
            .initial_layout(vk::ImageLayout::UNDEFINED);

        let image = unsafe { ctx.device.create_image(&info, None)? };
        let reqs = unsafe { ctx.device.get_image_memory_requirements(image) };
        let allocation = ctx.allocator.lock().unwrap().allocate(&AllocationCreateDesc {
            name,
            requirements: reqs,
            location: MemoryLocation::GpuOnly,
            linear: false,
            allocation_scheme: AllocationScheme::GpuAllocatorManaged,
        })?;
        unsafe {
            ctx.device
                .bind_image_memory(image, allocation.memory(), allocation.offset())?;
        }

        let view_info = vk::ImageViewCreateInfo::default()
            .image(image)
            .view_type(vk::ImageViewType::TYPE_2D)
            .format(format)
            .subresource_range(vk::ImageSubresourceRange {
                aspect_mask: vk::ImageAspectFlags::COLOR,
                base_mip_level: 0,
                level_count: 1,
                base_array_layer: 0,
                layer_count: 1,
            });
        let view = unsafe { ctx.device.create_image_view(&view_info, None)? };

        Ok(Self {
            image,
            view,
            sampler: None,
            format,
            width,
            height,
            mip_levels: 1,
            layer_count: 1,
            allocation: Some(allocation),
        })
    }

    /// Creates a sampled 2D HDR (`R16G16B16A16_SFLOAT`) color attachment with linear clamp sampler
    /// for offscreen HDR rendering and multi-level Dual-Kawase Bloom passes.
    pub fn new_hdr_target(
        ctx: &VulkanContext,
        width: u32,
        height: u32,
        samples: vk::SampleCountFlags,
        sampled: bool,
        name: &str,
    ) -> Result<Self> {
        let format = vk::Format::R16G16B16A16_SFLOAT;
        let mut usage = vk::ImageUsageFlags::COLOR_ATTACHMENT;
        if sampled {
            usage |= vk::ImageUsageFlags::SAMPLED;
        } else if cfg!(target_os = "macos") {
            usage |= vk::ImageUsageFlags::TRANSIENT_ATTACHMENT;
        }
        let info = vk::ImageCreateInfo::default()
            .image_type(vk::ImageType::TYPE_2D)
            .format(format)
            .extent(vk::Extent3D {
                width: width.max(1),
                height: height.max(1),
                depth: 1,
            })
            .mip_levels(1)
            .array_layers(1)
            .samples(samples)
            .tiling(vk::ImageTiling::OPTIMAL)
            .usage(usage)
            .sharing_mode(vk::SharingMode::EXCLUSIVE)
            .initial_layout(vk::ImageLayout::UNDEFINED);

        let image = unsafe { ctx.device.create_image(&info, None)? };
        let reqs = unsafe { ctx.device.get_image_memory_requirements(image) };
        let allocation = ctx.allocator.lock().unwrap().allocate(&AllocationCreateDesc {
            name,
            requirements: reqs,
            location: MemoryLocation::GpuOnly,
            linear: false,
            allocation_scheme: AllocationScheme::GpuAllocatorManaged,
        })?;
        unsafe {
            ctx.device
                .bind_image_memory(image, allocation.memory(), allocation.offset())?;
        }

        let view_info = vk::ImageViewCreateInfo::default()
            .image(image)
            .view_type(vk::ImageViewType::TYPE_2D)
            .format(format)
            .subresource_range(vk::ImageSubresourceRange {
                aspect_mask: vk::ImageAspectFlags::COLOR,
                base_mip_level: 0,
                level_count: 1,
                base_array_layer: 0,
                layer_count: 1,
            });
        let view = unsafe { ctx.device.create_image_view(&view_info, None)? };

        let sampler = if sampled {
            let sampler_info = vk::SamplerCreateInfo::default()
                .mag_filter(vk::Filter::LINEAR)
                .min_filter(vk::Filter::LINEAR)
                .mipmap_mode(vk::SamplerMipmapMode::LINEAR)
                .address_mode_u(vk::SamplerAddressMode::CLAMP_TO_EDGE)
                .address_mode_v(vk::SamplerAddressMode::CLAMP_TO_EDGE)
                .address_mode_w(vk::SamplerAddressMode::CLAMP_TO_EDGE);
            Some(unsafe { ctx.device.create_sampler(&sampler_info, None)? })
        } else {
            None
        };

        Ok(Self {
            image,
            view,
            sampler,
            format,
            width: width.max(1),
            height: height.max(1),
            mip_levels: 1,
            layer_count: 1,
            allocation: Some(allocation),
        })
    }

    /// Creates a hardware-mipmapped 2D Texture Array (`Sampler2DArray`) with `mag = NEAREST`,
    /// `min = LINEAR`, `mipmap = LINEAR`, `REPEAT` tiling, and `16x` Anisotropic Filtering!
    /// Eliminates all distance shimmering/moiré on grazing voxel ground while keeping crisp pixel-art up close.
    pub fn new_rgba8_array_mipmapped(
        ctx: &VulkanContext,
        tile_dim: u32,
        layers_rgba: &[Vec<u8>],
        srgb: bool,
        name: &str,
    ) -> Result<Self> {
        let layer_count = layers_rgba.len().max(1) as u32;
        let mip_levels = (tile_dim as f32).log2().floor() as u32 + 1;
        let format = if srgb {
            vk::Format::R8G8B8A8_SRGB
        } else {
            vk::Format::R8G8B8A8_UNORM
        };

        let info = vk::ImageCreateInfo::default()
            .image_type(vk::ImageType::TYPE_2D)
            .format(format)
            .extent(vk::Extent3D {
                width: tile_dim,
                height: tile_dim,
                depth: 1,
            })
            .mip_levels(mip_levels)
            .array_layers(layer_count)
            .samples(vk::SampleCountFlags::TYPE_1)
            .tiling(vk::ImageTiling::OPTIMAL)
            .usage(vk::ImageUsageFlags::TRANSFER_DST | vk::ImageUsageFlags::SAMPLED)
            .sharing_mode(vk::SharingMode::EXCLUSIVE)
            .initial_layout(vk::ImageLayout::UNDEFINED);

        let image = unsafe { ctx.device.create_image(&info, None)? };
        let reqs = unsafe { ctx.device.get_image_memory_requirements(image) };
        let allocation = ctx.allocator.lock().unwrap().allocate(&AllocationCreateDesc {
            name,
            requirements: reqs,
            location: MemoryLocation::GpuOnly,
            linear: false,
            allocation_scheme: AllocationScheme::GpuAllocatorManaged,
        })?;
        unsafe {
            ctx.device
                .bind_image_memory(image, allocation.memory(), allocation.offset())?;
        }

        // Generate crisp gamma-accurate mipmaps for every array layer on CPU
        let mut staging_bytes: Vec<u8> = Vec::new();
        let mut copy_regions: Vec<vk::BufferImageCopy> = Vec::new();

        for (layer_idx, base_rgba) in layers_rgba.iter().enumerate() {
            let mut cur_dim = tile_dim;
            let mut cur_data = base_rgba.clone();

            for mip in 0..mip_levels {
                let offset = staging_bytes.len() as vk::DeviceSize;
                staging_bytes.extend_from_slice(&cur_data);
                copy_regions.push(
                    vk::BufferImageCopy::default()
                        .buffer_offset(offset)
                        .image_subresource(vk::ImageSubresourceLayers {
                            aspect_mask: vk::ImageAspectFlags::COLOR,
                            mip_level: mip,
                            base_array_layer: layer_idx as u32,
                            layer_count: 1,
                        })
                        .image_extent(vk::Extent3D {
                            width: cur_dim,
                            height: cur_dim,
                            depth: 1,
                        }),
                );

                if cur_dim > 1 {
                    cur_data = downsample_rgba_mip(&cur_data, cur_dim as usize, srgb);
                    cur_dim /= 2;
                }
            }
        }

        let mut staging = GpuBuffer::new(
            ctx,
            staging_bytes.len() as vk::DeviceSize,
            vk::BufferUsageFlags::TRANSFER_SRC,
            MemoryLocation::CpuToGpu,
            "tex_array_staging",
        )?;
        staging.write_bytes(&staging_bytes);

        ctx.immediate_submit(|cmd| {
            transition_image_subresource(
                &ctx.device,
                cmd,
                image,
                vk::ImageLayout::UNDEFINED,
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                vk::ImageAspectFlags::COLOR,
                mip_levels,
                layer_count,
            );
            unsafe {
                ctx.device.cmd_copy_buffer_to_image(
                    cmd,
                    staging.handle,
                    image,
                    vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                    &copy_regions,
                );
            }
            transition_image_subresource(
                &ctx.device,
                cmd,
                image,
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                vk::ImageAspectFlags::COLOR,
                mip_levels,
                layer_count,
            );
        })?;
        staging.destroy(ctx);

        let view_info = vk::ImageViewCreateInfo::default()
            .image(image)
            .view_type(vk::ImageViewType::TYPE_2D_ARRAY)
            .format(format)
            .subresource_range(vk::ImageSubresourceRange {
                aspect_mask: vk::ImageAspectFlags::COLOR,
                base_mip_level: 0,
                level_count: mip_levels,
                base_array_layer: 0,
                layer_count,
            });
        let view = unsafe { ctx.device.create_image_view(&view_info, None)? };

        let sampler_info = vk::SamplerCreateInfo::default()
            .mag_filter(vk::Filter::NEAREST) // Crisp pixel-art up close
            .min_filter(vk::Filter::LINEAR) // Zero shimmer at grazing angles & distance
            .mipmap_mode(vk::SamplerMipmapMode::LINEAR)
            .anisotropy_enable(ctx.supports_anisotropy)
            .max_anisotropy(if ctx.supports_anisotropy {
                16.0f32.min(ctx.max_sampler_anisotropy)
            } else {
                1.0
            })
            .min_lod(0.0)
            .max_lod(mip_levels as f32)
            .mip_lod_bias(-0.25)
            .address_mode_u(vk::SamplerAddressMode::REPEAT)
            .address_mode_v(vk::SamplerAddressMode::REPEAT)
            .address_mode_w(vk::SamplerAddressMode::CLAMP_TO_EDGE);
        let sampler = unsafe { ctx.device.create_sampler(&sampler_info, None)? };

        Ok(Self {
            image,
            view,
            sampler: Some(sampler),
            format,
            width: tile_dim,
            height: tile_dim,
            mip_levels,
            layer_count,
            allocation: Some(allocation),
        })
    }

    pub fn new_rgba8(
        ctx: &VulkanContext,
        width: u32,
        height: u32,
        rgba: &[u8],
        srgb: bool,
        nearest: bool,
        name: &str,
    ) -> Result<Self> {
        let format = if srgb {
            vk::Format::R8G8B8A8_SRGB
        } else {
            vk::Format::R8G8B8A8_UNORM
        };

        let info = vk::ImageCreateInfo::default()
            .image_type(vk::ImageType::TYPE_2D)
            .format(format)
            .extent(vk::Extent3D {
                width: width.max(1),
                height: height.max(1),
                depth: 1,
            })
            .mip_levels(1)
            .array_layers(1)
            .samples(vk::SampleCountFlags::TYPE_1)
            .tiling(vk::ImageTiling::OPTIMAL)
            .usage(vk::ImageUsageFlags::TRANSFER_DST | vk::ImageUsageFlags::SAMPLED)
            .sharing_mode(vk::SharingMode::EXCLUSIVE)
            .initial_layout(vk::ImageLayout::UNDEFINED);

        let image = unsafe { ctx.device.create_image(&info, None)? };
        let reqs = unsafe { ctx.device.get_image_memory_requirements(image) };
        let allocation = ctx.allocator.lock().unwrap().allocate(&AllocationCreateDesc {
            name,
            requirements: reqs,
            location: MemoryLocation::GpuOnly,
            linear: false,
            allocation_scheme: AllocationScheme::GpuAllocatorManaged,
        })?;
        unsafe {
            ctx.device
                .bind_image_memory(image, allocation.memory(), allocation.offset())?;
        }

        let mut staging = GpuBuffer::new(
            ctx,
            rgba.len() as vk::DeviceSize,
            vk::BufferUsageFlags::TRANSFER_SRC,
            MemoryLocation::CpuToGpu,
            "tex_staging",
        )?;
        staging.write_bytes(rgba);

        ctx.immediate_submit(|cmd| {
            transition_image_layout(
                &ctx.device,
                cmd,
                image,
                vk::ImageLayout::UNDEFINED,
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                vk::ImageAspectFlags::COLOR,
            );
            let region = vk::BufferImageCopy::default()
                .image_subresource(vk::ImageSubresourceLayers {
                    aspect_mask: vk::ImageAspectFlags::COLOR,
                    mip_level: 0,
                    base_array_layer: 0,
                    layer_count: 1,
                })
                .image_extent(vk::Extent3D {
                    width,
                    height,
                    depth: 1,
                });
            unsafe {
                ctx.device.cmd_copy_buffer_to_image(
                    cmd,
                    staging.handle,
                    image,
                    vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                    &[region],
                );
            }
            transition_image_layout(
                &ctx.device,
                cmd,
                image,
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                vk::ImageAspectFlags::COLOR,
            );
        })?;
        staging.destroy(ctx);

        let view_info = vk::ImageViewCreateInfo::default()
            .image(image)
            .view_type(vk::ImageViewType::TYPE_2D)
            .format(format)
            .subresource_range(vk::ImageSubresourceRange {
                aspect_mask: vk::ImageAspectFlags::COLOR,
                base_mip_level: 0,
                level_count: 1,
                base_array_layer: 0,
                layer_count: 1,
            });
        let view = unsafe { ctx.device.create_image_view(&view_info, None)? };

        let filter = if nearest {
            vk::Filter::NEAREST
        } else {
            vk::Filter::LINEAR
        };
        let sampler_info = vk::SamplerCreateInfo::default()
            .mag_filter(filter)
            .min_filter(filter)
            .address_mode_u(vk::SamplerAddressMode::CLAMP_TO_EDGE)
            .address_mode_v(vk::SamplerAddressMode::CLAMP_TO_EDGE)
            .address_mode_w(vk::SamplerAddressMode::CLAMP_TO_EDGE);
        let sampler = unsafe { ctx.device.create_sampler(&sampler_info, None)? };

        Ok(Self {
            image,
            view,
            sampler: Some(sampler),
            format,
            width,
            height,
            mip_levels: 1,
            layer_count: 1,
            allocation: Some(allocation),
        })
    }

    pub fn update_subregion_rgba8(
        &self,
        ctx: &VulkanContext,
        x: i32,
        y: i32,
        w: u32,
        h: u32,
        rgba: &[u8],
    ) -> Result<()> {
        let mut staging = GpuBuffer::new(
            ctx,
            rgba.len() as vk::DeviceSize,
            vk::BufferUsageFlags::TRANSFER_SRC,
            MemoryLocation::CpuToGpu,
            "tex_sub_staging",
        )?;
        staging.write_bytes(rgba);

        let submit_res = ctx.immediate_submit(|cmd| {
            transition_image_layout(
                &ctx.device,
                cmd,
                self.image,
                vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                vk::ImageAspectFlags::COLOR,
            );
            let region = vk::BufferImageCopy::default()
                .image_subresource(vk::ImageSubresourceLayers {
                    aspect_mask: vk::ImageAspectFlags::COLOR,
                    mip_level: 0,
                    base_array_layer: 0,
                    layer_count: 1,
                })
                .image_offset(vk::Offset3D { x, y, z: 0 })
                .image_extent(vk::Extent3D {
                    width: w,
                    height: h,
                    depth: 1,
                });
            unsafe {
                ctx.device.cmd_copy_buffer_to_image(
                    cmd,
                    staging.handle,
                    self.image,
                    vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                    &[region],
                );
            }
            transition_image_layout(
                &ctx.device,
                cmd,
                self.image,
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                vk::ImageAspectFlags::COLOR,
            );
        });
        staging.destroy(ctx);
        submit_res?;
        Ok(())
    }

    pub fn destroy(mut self, ctx: &VulkanContext) {
        unsafe {
            if let Some(s) = self.sampler.take() {
                ctx.device.destroy_sampler(s, None);
            }
            ctx.device.destroy_image_view(self.view, None);
            ctx.device.destroy_image(self.image, None);
        }
        if let Some(alloc) = self.allocation.take() {
            let _ = ctx.allocator.lock().unwrap().free(alloc);
        }
    }
}

/// 2x2 mipmap downsampler:
/// - `srgb == true` (albedo): linear-space alpha-weighted filter with slight alpha preservation for cutout flora.
/// - `srgb == false` (normal / PBR material maps): pure linear 2x2 average with zero gamma distortion.
fn downsample_rgba_mip(src: &[u8], dim: usize, srgb: bool) -> Vec<u8> {
    let next = (dim / 2).max(1);
    let mut dst = vec![0u8; next * next * 4];

    if !srgb {
        for y in 0..next {
            for x in 0..next {
                let mut sum = [0.0f32; 4];
                for dy in 0..2 {
                    for dx in 0..2 {
                        let sx = (x * 2 + dx).min(dim - 1);
                        let sy = (y * 2 + dy).min(dim - 1);
                        let off = (sy * dim + sx) * 4;
                        for c in 0..4 {
                            sum[c] += src[off + c] as f32;
                        }
                    }
                }
                let out_off = (y * next + x) * 4;
                for c in 0..4 {
                    dst[out_off + c] = (sum[c] * 0.25).round().clamp(0.0, 255.0) as u8;
                }
            }
        }
        return dst;
    }

    let to_lin = |v: u8| -> f32 { (v as f32 / 255.0).powf(2.2) };
    let to_srgb = |v: f32| -> u8 { (v.clamp(0.0, 1.0).powf(1.0 / 2.2) * 255.0).round() as u8 };

    for y in 0..next {
        for x in 0..next {
            let mut r = 0.0f32;
            let mut g = 0.0f32;
            let mut b = 0.0f32;
            let mut a_sum = 0.0f32;
            let mut w_sum = 0.0f32;

            for dy in 0..2 {
                for dx in 0..2 {
                    let sx = (x * 2 + dx).min(dim - 1);
                    let sy = (y * 2 + dy).min(dim - 1);
                    let off = (sy * dim + sx) * 4;
                    let a = src[off + 3] as f32 / 255.0;
                    let w = a.max(0.001);
                    r += to_lin(src[off]) * w;
                    g += to_lin(src[off + 1]) * w;
                    b += to_lin(src[off + 2]) * w;
                    a_sum += a;
                    w_sum += w;
                }
            }
            let out_off = (y * next + x) * 4;
            dst[out_off] = to_srgb(r / w_sum);
            dst[out_off + 1] = to_srgb(g / w_sum);
            dst[out_off + 2] = to_srgb(b / w_sum);
            // Boost alpha slightly on mip levels so alpha-tested ferns stay rich in the distance
            let alpha = (a_sum * 0.25 * 1.15).clamp(0.0, 1.0);
            dst[out_off + 3] = (alpha * 255.0).round() as u8;
        }
    }
    dst
}

pub fn transition_image_layout(
    device: &ash::Device,
    cmd: vk::CommandBuffer,
    image: vk::Image,
    old_layout: vk::ImageLayout,
    new_layout: vk::ImageLayout,
    aspect_mask: vk::ImageAspectFlags,
) {
    transition_image_subresource(device, cmd, image, old_layout, new_layout, aspect_mask, 1, 1);
}

#[allow(clippy::too_many_arguments)]
pub fn transition_image_subresource(
    device: &ash::Device,
    cmd: vk::CommandBuffer,
    image: vk::Image,
    old_layout: vk::ImageLayout,
    new_layout: vk::ImageLayout,
    aspect_mask: vk::ImageAspectFlags,
    mip_levels: u32,
    layer_count: u32,
) {
    let (src_stage, src_access) = match old_layout {
        vk::ImageLayout::UNDEFINED => (vk::PipelineStageFlags2::TOP_OF_PIPE, vk::AccessFlags2::NONE),
        vk::ImageLayout::TRANSFER_SRC_OPTIMAL => (
            vk::PipelineStageFlags2::TRANSFER,
            vk::AccessFlags2::TRANSFER_READ,
        ),
        vk::ImageLayout::TRANSFER_DST_OPTIMAL => (
            vk::PipelineStageFlags2::TRANSFER,
            vk::AccessFlags2::TRANSFER_WRITE,
        ),
        vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL => (
            vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT,
            vk::AccessFlags2::COLOR_ATTACHMENT_WRITE,
        ),
        vk::ImageLayout::DEPTH_ATTACHMENT_OPTIMAL => (
            vk::PipelineStageFlags2::LATE_FRAGMENT_TESTS,
            vk::AccessFlags2::DEPTH_STENCIL_ATTACHMENT_WRITE,
        ),
        vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL => (
            vk::PipelineStageFlags2::FRAGMENT_SHADER,
            vk::AccessFlags2::SHADER_SAMPLED_READ,
        ),
        _ => (
            vk::PipelineStageFlags2::ALL_COMMANDS,
            vk::AccessFlags2::MEMORY_WRITE,
        ),
    };

    let (dst_stage, dst_access) = match new_layout {
        vk::ImageLayout::TRANSFER_SRC_OPTIMAL => (
            vk::PipelineStageFlags2::TRANSFER,
            vk::AccessFlags2::TRANSFER_READ,
        ),
        vk::ImageLayout::TRANSFER_DST_OPTIMAL => (
            vk::PipelineStageFlags2::TRANSFER,
            vk::AccessFlags2::TRANSFER_WRITE,
        ),
        vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL => (
            vk::PipelineStageFlags2::FRAGMENT_SHADER,
            vk::AccessFlags2::SHADER_SAMPLED_READ,
        ),
        vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL => (
            vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT,
            vk::AccessFlags2::COLOR_ATTACHMENT_WRITE,
        ),
        vk::ImageLayout::DEPTH_ATTACHMENT_OPTIMAL => (
            vk::PipelineStageFlags2::EARLY_FRAGMENT_TESTS
                | vk::PipelineStageFlags2::LATE_FRAGMENT_TESTS,
            vk::AccessFlags2::DEPTH_STENCIL_ATTACHMENT_READ
                | vk::AccessFlags2::DEPTH_STENCIL_ATTACHMENT_WRITE,
        ),
        vk::ImageLayout::PRESENT_SRC_KHR => (
            vk::PipelineStageFlags2::BOTTOM_OF_PIPE,
            vk::AccessFlags2::NONE,
        ),
        _ => (
            vk::PipelineStageFlags2::ALL_COMMANDS,
            vk::AccessFlags2::MEMORY_READ | vk::AccessFlags2::MEMORY_WRITE,
        ),
    };

    let barrier = vk::ImageMemoryBarrier2::default()
        .src_stage_mask(src_stage)
        .src_access_mask(src_access)
        .dst_stage_mask(dst_stage)
        .dst_access_mask(dst_access)
        .old_layout(old_layout)
        .new_layout(new_layout)
        .image(image)
        .subresource_range(vk::ImageSubresourceRange {
            aspect_mask,
            base_mip_level: 0,
            level_count: mip_levels,
            base_array_layer: 0,
            layer_count,
        });

    let barriers = [barrier];
    let dep = vk::DependencyInfo::default().image_memory_barriers(&barriers);
    unsafe {
        device.cmd_pipeline_barrier2(cmd, &dep);
    }
}

/// Copies a rendered swapchain image (in `PRESENT_SRC_KHR`) to CPU memory and encodes a crisp PNG.
pub fn save_swapchain_image_png(
    ctx: &VulkanContext,
    image: vk::Image,
    format: vk::Format,
    width: u32,
    height: u32,
    path: &std::path::Path,
) -> Result<()> {
    ctx.wait_idle();
    let byte_size = (width as usize * height as usize * 4) as vk::DeviceSize;
    let readback = GpuBuffer::new(
        ctx,
        byte_size,
        vk::BufferUsageFlags::TRANSFER_DST,
        MemoryLocation::GpuToCpu,
        "screenshot_readback",
    )?;

    ctx.immediate_submit(|cmd| {
        transition_image_layout(
            &ctx.device,
            cmd,
            image,
            vk::ImageLayout::PRESENT_SRC_KHR,
            vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
            vk::ImageAspectFlags::COLOR,
        );
        let region = vk::BufferImageCopy::default()
            .image_subresource(vk::ImageSubresourceLayers {
                aspect_mask: vk::ImageAspectFlags::COLOR,
                mip_level: 0,
                base_array_layer: 0,
                layer_count: 1,
            })
            .image_extent(vk::Extent3D {
                width,
                height,
                depth: 1,
            });
        unsafe {
            ctx.device.cmd_copy_image_to_buffer(
                cmd,
                image,
                vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                readback.handle,
                &[region],
            );
        }
        transition_image_layout(
            &ctx.device,
            cmd,
            image,
            vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
            vk::ImageLayout::PRESENT_SRC_KHR,
            vk::ImageAspectFlags::COLOR,
        );
    })?;

    let is_bgra = matches!(
        format,
        vk::Format::B8G8R8A8_SRGB | vk::Format::B8G8R8A8_UNORM
    );
    let mut rgba = vec![0u8; width as usize * height as usize * 4];
    if let Some(alloc) = &readback.allocation {
        if let Some(src) = alloc.mapped_slice() {
            let len = rgba.len().min(src.len());
            if is_bgra {
                for (dst_px, src_px) in rgba[..len].chunks_exact_mut(4).zip(src[..len].chunks_exact(4)) {
                    dst_px[0] = src_px[2];
                    dst_px[1] = src_px[1];
                    dst_px[2] = src_px[0];
                    dst_px[3] = 255;
                }
            } else {
                rgba[..len].copy_from_slice(&src[..len]);
                for px in rgba.chunks_exact_mut(4) {
                    px[3] = 255;
                }
            }
        }
    }
    readback.destroy(ctx);

    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let file = std::fs::File::create(path)?;
    let w = std::io::BufWriter::new(file);
    let mut encoder = png::Encoder::new(w, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header()?;
    writer.write_image_data(&rgba)?;
    Ok(())
}
