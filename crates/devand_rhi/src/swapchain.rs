use crate::context::VulkanContext;
use crate::resources::{transition_image_layout, GpuImage};
use anyhow::Result;
use ash::vk;

pub const SCENE_MSAA_SAMPLES: vk::SampleCountFlags = vk::SampleCountFlags::TYPE_4;
pub const BLOOM_MIP_COUNT: usize = 5;

/// Picks `OPAQUE` when supported, otherwise falls back to the first supported composite alpha
/// flag advertised by the surface (critical for macOS Metal / MoltenVK `CAMetalLayer` surfaces!).
pub fn choose_composite_alpha(
    supported: vk::CompositeAlphaFlagsKHR,
) -> vk::CompositeAlphaFlagsKHR {
    for candidate in [
        vk::CompositeAlphaFlagsKHR::OPAQUE,
        vk::CompositeAlphaFlagsKHR::PRE_MULTIPLIED,
        vk::CompositeAlphaFlagsKHR::POST_MULTIPLIED,
        vk::CompositeAlphaFlagsKHR::INHERIT,
    ] {
        if supported.contains(candidate) {
            return candidate;
        }
    }
    vk::CompositeAlphaFlagsKHR::OPAQUE
}

/// Picks the best supported Vulkan present mode (`FIFO` when VSync is on; `IMMEDIATE` -> `MAILBOX` -> `FIFO` when off).
pub fn choose_present_mode(
    present_modes: &[vk::PresentModeKHR],
    vsync: bool,
) -> (vk::PresentModeKHR, &'static str) {
    if vsync {
        (vk::PresentModeKHR::FIFO, "FIFO (VSync)")
    } else if present_modes.contains(&vk::PresentModeKHR::IMMEDIATE) {
        (vk::PresentModeKHR::IMMEDIATE, "IMMEDIATE (Unlocked)")
    } else if present_modes.contains(&vk::PresentModeKHR::MAILBOX) {
        (vk::PresentModeKHR::MAILBOX, "MAILBOX (Triple-Buf)")
    } else {
        (vk::PresentModeKHR::FIFO, "FIFO")
    }
}

pub struct Swapchain {
    pub loader: ash::khr::swapchain::Device,
    pub handle: vk::SwapchainKHR,
    pub format: vk::Format,
    pub extent: vk::Extent2D,
    /// Offscreen 3D HDR scene extent (`extent * render_scale`), decoupled from native UI extent.
    pub scene_extent: vk::Extent2D,
    pub render_scale: f32,
    pub images: Vec<vk::Image>,
    pub image_views: Vec<vk::ImageView>,
    /// Per-swapchain-image present-complete semaphores (`render_finished[image_index]`),
    /// preventing semaphore reuse across `FRAMES_IN_FLIGHT = 3` at unlocked FPS.
    pub render_finished: Vec<vk::Semaphore>,
    /// Active MSAA sample count for main scene targets (4x on desktop, 1x on macOS Retina TBDR).
    pub msaa_samples: vk::SampleCountFlags,
    /// Optional MSAA HDR (`R16G16B16A16_SFLOAT`) main scene color buffer (`None` when 1x).
    pub msaa_hdr_color: Option<GpuImage>,
    /// Scene depth buffer for main scene.
    pub msaa_depth: GpuImage,
    /// 1x Resolved HDR (`R16G16B16A16_SFLOAT`) scene color texture fed into Bloom & AgX Post-Process.
    pub hdr_resolved: GpuImage,
    /// 5-level half-resolution Dual-Kawase HDR Bloom mip chain.
    pub bloom_mips: Vec<GpuImage>,
    pub vsync: bool,
    pub present_mode_label: &'static str,
}

impl Swapchain {
    pub fn new(
        ctx: &VulkanContext,
        width: u32,
        height: u32,
        vsync: bool,
        render_scale: f32,
        old_swapchain: vk::SwapchainKHR,
    ) -> Result<Self> {
        let loader = ash::khr::swapchain::Device::new(&ctx.instance, &ctx.device);
        let caps = unsafe {
            ctx.surface_loader
                .get_physical_device_surface_capabilities(ctx.physical_device, ctx.surface)?
        };
        let formats = unsafe {
            ctx.surface_loader
                .get_physical_device_surface_formats(ctx.physical_device, ctx.surface)?
        };
        let present_modes = unsafe {
            ctx.surface_loader
                .get_physical_device_surface_present_modes(ctx.physical_device, ctx.surface)?
        };

        let surface_format = formats
            .iter()
            .copied()
            .find(|f| {
                f.format == vk::Format::B8G8R8A8_SRGB
                    && f.color_space == vk::ColorSpaceKHR::SRGB_NONLINEAR
            })
            .or_else(|| {
                formats.iter().copied().find(|f| {
                    f.format == vk::Format::R8G8B8A8_SRGB
                        && f.color_space == vk::ColorSpaceKHR::SRGB_NONLINEAR
                })
            })
            .unwrap_or(formats[0]);

        let (present_mode, present_mode_label) = choose_present_mode(&present_modes, vsync);
        let composite_alpha = choose_composite_alpha(caps.supported_composite_alpha);
        let msaa_samples = ctx.scene_msaa_samples;

        let extent = if caps.current_extent.width != u32::MAX {
            if caps.current_extent.width == 0 || caps.current_extent.height == 0 {
                anyhow::bail!("Swapchain surface is minimized (0x0 current_extent)");
            }
            caps.current_extent
        } else {
            if caps.max_image_extent.width == 0 || caps.max_image_extent.height == 0 {
                anyhow::bail!("Swapchain surface is minimized (0x0 max_image_extent)");
            }
            vk::Extent2D {
                width: width
                    .max(1)
                    .clamp(caps.min_image_extent.width.max(1), caps.max_image_extent.width),
                height: height
                    .max(1)
                    .clamp(caps.min_image_extent.height.max(1), caps.max_image_extent.height),
            }
        };

        let mut image_count = if vsync {
            caps.min_image_count.saturating_add(1)
        } else {
            caps.min_image_count.saturating_add(1).max(3)
        };
        if caps.max_image_count > 0 && image_count > caps.max_image_count {
            image_count = caps.max_image_count;
        }

        // Include TRANSFER_SRC when supported so F2 / --capture can save crisp screenshots directly
        let mut usage = vk::ImageUsageFlags::COLOR_ATTACHMENT;
        if caps
            .supported_usage_flags
            .contains(vk::ImageUsageFlags::TRANSFER_SRC)
        {
            usage |= vk::ImageUsageFlags::TRANSFER_SRC;
        }

        let create_info = vk::SwapchainCreateInfoKHR::default()
            .surface(ctx.surface)
            .min_image_count(image_count)
            .image_format(surface_format.format)
            .image_color_space(surface_format.color_space)
            .image_extent(extent)
            .image_array_layers(1)
            .image_usage(usage)
            .image_sharing_mode(vk::SharingMode::EXCLUSIVE)
            .pre_transform(caps.current_transform)
            .composite_alpha(composite_alpha)
            .present_mode(present_mode)
            .clipped(true)
            .old_swapchain(old_swapchain);

        let handle = unsafe { loader.create_swapchain(&create_info, None)? };
        let images = unsafe { loader.get_swapchain_images(handle)? };

        let mut image_views = Vec::with_capacity(images.len());
        for &image in &images {
            let view_info = vk::ImageViewCreateInfo::default()
                .image(image)
                .view_type(vk::ImageViewType::TYPE_2D)
                .format(surface_format.format)
                .subresource_range(vk::ImageSubresourceRange {
                    aspect_mask: vk::ImageAspectFlags::COLOR,
                    base_mip_level: 0,
                    level_count: 1,
                    base_array_layer: 0,
                    layer_count: 1,
                });
            image_views.push(unsafe { ctx.device.create_image_view(&view_info, None)? });
        }

        let mut render_finished = Vec::with_capacity(images.len());
        for _ in 0..images.len() {
            let sem = unsafe {
                ctx.device
                    .create_semaphore(&vk::SemaphoreCreateInfo::default(), None)?
            };
            render_finished.push(sem);
        }

        let render_scale = if render_scale.is_finite() {
            render_scale.clamp(0.45, 1.0)
        } else {
            1.0
        };
        let sw = ((extent.width as f32 * render_scale).round() as u32)
            .clamp(extent.width.min(320), extent.width);
        let sh = ((extent.height as f32 * render_scale).round() as u32)
            .clamp(extent.height.min(180), extent.height);
        let scene_extent = vk::Extent2D {
            width: (sw & !1).max(2).min(extent.width),
            height: (sh & !1).max(2).min(extent.height),
        };

        // True HDR offscreen pipeline targets (R16G16B16A16_SFLOAT) at `scene_extent`
        let msaa_hdr_color = if msaa_samples != vk::SampleCountFlags::TYPE_1 {
            Some(GpuImage::new_hdr_target(
                ctx,
                scene_extent.width,
                scene_extent.height,
                msaa_samples,
                false,
                "scene_msaa_hdr",
            )?)
        } else {
            None
        };
        let msaa_depth = GpuImage::new_depth_msaa(
            ctx,
            scene_extent.width,
            scene_extent.height,
            msaa_samples,
            false,
            "scene_msaa_depth",
        )?;
        let hdr_resolved = GpuImage::new_hdr_target(
            ctx,
            scene_extent.width,
            scene_extent.height,
            vk::SampleCountFlags::TYPE_1,
            true,
            "scene_hdr_resolved",
        )?;

        let mut bloom_mips = Vec::with_capacity(BLOOM_MIP_COUNT);
        let mut bw = (scene_extent.width / 2).max(2);
        let mut bh = (scene_extent.height / 2).max(2);
        for level in 0..BLOOM_MIP_COUNT {
            bloom_mips.push(GpuImage::new_hdr_target(
                ctx,
                bw,
                bh,
                vk::SampleCountFlags::TYPE_1,
                true,
                &format!("bloom_mip_{level}"),
            )?);
            bw = (bw / 2).max(2);
            bh = (bh / 2).max(2);
        }

        ctx.immediate_submit(|cmd| {
            if let Some(ref msaa_hdr) = msaa_hdr_color {
                transition_image_layout(
                    &ctx.device,
                    cmd,
                    msaa_hdr.image,
                    vk::ImageLayout::UNDEFINED,
                    vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
                    vk::ImageAspectFlags::COLOR,
                );
            }
            transition_image_layout(
                &ctx.device,
                cmd,
                msaa_depth.image,
                vk::ImageLayout::UNDEFINED,
                vk::ImageLayout::DEPTH_ATTACHMENT_OPTIMAL,
                vk::ImageAspectFlags::DEPTH,
            );
            transition_image_layout(
                &ctx.device,
                cmd,
                hdr_resolved.image,
                vk::ImageLayout::UNDEFINED,
                vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                vk::ImageAspectFlags::COLOR,
            );
            for mip in &bloom_mips {
                transition_image_layout(
                    &ctx.device,
                    cmd,
                    mip.image,
                    vk::ImageLayout::UNDEFINED,
                    vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                    vk::ImageAspectFlags::COLOR,
                );
            }
        })?;

        Ok(Self {
            loader,
            handle,
            format: surface_format.format,
            extent,
            scene_extent,
            render_scale,
            images,
            image_views,
            render_finished,
            msaa_samples,
            msaa_hdr_color,
            msaa_depth,
            hdr_resolved,
            bloom_mips,
            vsync,
            present_mode_label,
        })
    }

    pub fn destroy(self, ctx: &VulkanContext) {
        if let Some(msaa_hdr) = self.msaa_hdr_color {
            msaa_hdr.destroy(ctx);
        }
        self.msaa_depth.destroy(ctx);
        self.hdr_resolved.destroy(ctx);
        for mip in self.bloom_mips {
            mip.destroy(ctx);
        }
        unsafe {
            for sem in self.render_finished {
                ctx.device.destroy_semaphore(sem, None);
            }
            for view in self.image_views {
                ctx.device.destroy_image_view(view, None);
            }
            self.loader.destroy_swapchain(self.handle, None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn composite_alpha_and_present_mode_fallbacks_are_portable() {
        assert_eq!(
            choose_composite_alpha(
                vk::CompositeAlphaFlagsKHR::OPAQUE | vk::CompositeAlphaFlagsKHR::POST_MULTIPLIED
            ),
            vk::CompositeAlphaFlagsKHR::OPAQUE
        );
        assert_eq!(
            choose_composite_alpha(vk::CompositeAlphaFlagsKHR::POST_MULTIPLIED),
            vk::CompositeAlphaFlagsKHR::POST_MULTIPLIED
        );
        assert_eq!(
            choose_composite_alpha(vk::CompositeAlphaFlagsKHR::INHERIT),
            vk::CompositeAlphaFlagsKHR::INHERIT
        );

        assert_eq!(
            choose_present_mode(
                &[vk::PresentModeKHR::FIFO, vk::PresentModeKHR::IMMEDIATE],
                true
            )
            .0,
            vk::PresentModeKHR::FIFO
        );
        assert_eq!(
            choose_present_mode(
                &[vk::PresentModeKHR::FIFO, vk::PresentModeKHR::MAILBOX],
                false
            )
            .0,
            vk::PresentModeKHR::MAILBOX
        );
        assert_eq!(
            choose_present_mode(&[vk::PresentModeKHR::FIFO], false).0,
            vk::PresentModeKHR::FIFO
        );
    }
}
