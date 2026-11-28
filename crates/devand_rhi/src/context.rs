use anyhow::{Context, Result, anyhow};
use ash::vk;
use gpu_allocator::vulkan::{Allocator, AllocatorCreateDesc};
use raw_window_handle::{RawDisplayHandle, RawWindowHandle};
use std::ffi::{CStr, CString};
use std::sync::{Arc, Mutex};
use tracing::{info, warn};

#[derive(Debug, Clone)]
pub struct DeviceCapabilities {
    pub gpu_name: String,
    pub vulkan_version: String,
    pub supports_mesh_shader: bool,
    pub supports_ray_query: bool,
    pub supports_bda: bool,
    pub supports_draw_indirect_count: bool,
}

/// Core Vulkan 1.3/1.4 device & allocator abstraction for Devand Engine.
pub struct VulkanContext {
    pub entry: ash::Entry,
    pub instance: ash::Instance,
    pub surface_loader: ash::khr::surface::Instance,
    pub surface: vk::SurfaceKHR,
    pub physical_device: vk::PhysicalDevice,
    pub device: ash::Device,
    pub graphics_queue_family: u32,
    pub graphics_queue: vk::Queue,
    pub upload_cmd_pool: vk::CommandPool,
    pub allocator: Arc<Mutex<Allocator>>,
    pub capabilities: DeviceCapabilities,
    pub timestamp_period_ns: f32,
    debug_utils: Option<(ash::ext::debug_utils::Instance, vk::DebugUtilsMessengerEXT)>,
}

impl VulkanContext {
    pub fn new(
        display_handle: RawDisplayHandle,
        window_handle: RawWindowHandle,
        enable_validation: bool,
    ) -> Result<Self> {
        let entry = unsafe { ash::Entry::load().context("Failed to load Vulkan loader (vulkan-1.dll)")? };

        let app_name = CString::new("Tessera")?;
        let engine_name = CString::new("Devand Engine")?;

        // Check max supported Vulkan instance version (target 1.3+ / 1.4)
        let instance_ver = unsafe { entry.try_enumerate_instance_version()? }.unwrap_or(vk::API_VERSION_1_3);
        let api_version = if vk::api_version_major(instance_ver) > 1
            || vk::api_version_minor(instance_ver) >= 3
        {
            vk::API_VERSION_1_3
        } else {
            return Err(anyhow!("Devand Engine requires Vulkan 1.3 or newer"));
        };

        let app_info = vk::ApplicationInfo::default()
            .application_name(&app_name)
            .application_version(vk::make_api_version(0, 0, 1, 0))
            .engine_name(&engine_name)
            .engine_version(vk::make_api_version(0, 0, 1, 0))
            .api_version(api_version);

        let mut ext_names: Vec<*const i8> =
            ash_window::enumerate_required_extensions(display_handle)?.to_vec();

        // Check if Khronos validation layer is installed on the host
        let validation_layer = CString::new("VK_LAYER_KHRONOS_validation")?;
        let mut enabled_layers: Vec<*const i8> = Vec::new();
        let mut use_debug_utils = false;

        if enable_validation {
            let available_layers = unsafe { entry.enumerate_instance_layer_properties()? };
            let has_validation = available_layers.iter().any(|l| {
                let name = unsafe { CStr::from_ptr(l.layer_name.as_ptr()) };
                name == validation_layer.as_c_str()
            });
            if has_validation {
                enabled_layers.push(validation_layer.as_ptr());
                ext_names.push(ash::ext::debug_utils::NAME.as_ptr());
                use_debug_utils = true;
                info!("Vulkan validation layer enabled");
            } else {
                warn!("VK_LAYER_KHRONOS_validation not found; continuing without validation layers");
            }
        }

        let create_info = vk::InstanceCreateInfo::default()
            .application_info(&app_info)
            .enabled_extension_names(&ext_names)
            .enabled_layer_names(&enabled_layers);

        let instance = unsafe { entry.create_instance(&create_info, None)? };

        let debug_utils = if use_debug_utils {
            let loader = ash::ext::debug_utils::Instance::new(&entry, &instance);
            let msg_info = vk::DebugUtilsMessengerCreateInfoEXT::default()
                .message_severity(
                    vk::DebugUtilsMessageSeverityFlagsEXT::ERROR
                        | vk::DebugUtilsMessageSeverityFlagsEXT::WARNING,
                )
                .message_type(
                    vk::DebugUtilsMessageTypeFlagsEXT::GENERAL
                        | vk::DebugUtilsMessageTypeFlagsEXT::VALIDATION
                        | vk::DebugUtilsMessageTypeFlagsEXT::PERFORMANCE,
                )
                .pfn_user_callback(Some(vk_debug_callback));
            match unsafe { loader.create_debug_utils_messenger(&msg_info, None) } {
                Ok(messenger) => Some((loader, messenger)),
                Err(_) => None,
            }
        } else {
            None
        };

        let surface_loader = ash::khr::surface::Instance::new(&entry, &instance);
        let surface = unsafe {
            ash_window::create_surface(&entry, &instance, display_handle, window_handle, None)?
        };

        // Pick the best Vulkan 1.3+ physical device (preferring discrete GPUs like RX 9060 XT)
        let phys_devices = unsafe { instance.enumerate_physical_devices()? };
        let mut best: Option<(i32, vk::PhysicalDevice, u32, DeviceCapabilities)> = None;

        for pdev in phys_devices {
            let props = unsafe { instance.get_physical_device_properties(pdev) };
            let major = vk::api_version_major(props.api_version);
            let minor = vk::api_version_minor(props.api_version);
            let patch = vk::api_version_patch(props.api_version);
            if major < 1 || (major == 1 && minor < 3) {
                continue;
            }

            let families = unsafe { instance.get_physical_device_queue_family_properties(pdev) };
            let Some(gfx_idx) = families.iter().enumerate().find_map(|(i, q)| {
                let supports_gfx = q.queue_flags.contains(vk::QueueFlags::GRAPHICS);
                let supports_present = unsafe {
                    surface_loader
                        .get_physical_device_surface_support(pdev, i as u32, surface)
                        .unwrap_or(false)
                };
                (supports_gfx && supports_present).then_some(i as u32)
            }) else {
                continue;
            };

            let exts = unsafe { instance.enumerate_device_extension_properties(pdev)? };
            let has_ext = |target: &CStr| {
                exts.iter()
                    .any(|e| unsafe { CStr::from_ptr(e.extension_name.as_ptr()) } == target)
            };
            if !has_ext(ash::khr::swapchain::NAME) {
                continue;
            }

            let gpu_name = unsafe { CStr::from_ptr(props.device_name.as_ptr()) }
                .to_string_lossy()
                .into_owned();
            let supports_mesh = has_ext(ash::ext::mesh_shader::NAME);
            let supports_rq = has_ext(ash::khr::ray_query::NAME);

            let mut score = match props.device_type {
                vk::PhysicalDeviceType::DISCRETE_GPU => 10_000,
                vk::PhysicalDeviceType::INTEGRATED_GPU => 1_000,
                _ => 100,
            };
            if supports_mesh {
                score += 500;
            }
            if supports_rq {
                score += 500;
            }

            let caps = DeviceCapabilities {
                gpu_name,
                vulkan_version: format!("{major}.{minor}.{patch}"),
                supports_mesh_shader: supports_mesh,
                supports_ray_query: supports_rq,
                supports_bda: true,
                supports_draw_indirect_count: true,
            };

            if best.as_ref().map_or(true, |(s, _, _, _)| score > *s) {
                best = Some((score, pdev, gfx_idx, caps));
            }
        }

        let (_, physical_device, graphics_queue_family, capabilities) =
            best.ok_or_else(|| anyhow!("No suitable Vulkan 1.3+ GPU found"))?;
        let pdev_props = unsafe { instance.get_physical_device_properties(physical_device) };
        let timestamp_period_ns = pdev_props.limits.timestamp_period;

        info!(
            gpu = %capabilities.gpu_name,
            vulkan = %capabilities.vulkan_version,
            mesh_shader = capabilities.supports_mesh_shader,
            ray_query = capabilities.supports_ray_query,
            "Selected Vulkan physical device"
        );

        let queue_priority = [1.0f32];
        let queue_infos = [vk::DeviceQueueCreateInfo::default()
            .queue_family_index(graphics_queue_family)
            .queue_priorities(&queue_priority)];

        let device_extensions = [ash::khr::swapchain::NAME.as_ptr()];

        // Enable modern Vulkan 1.2 + 1.3 core features (Dynamic Rendering, Sync2, BDA, DrawIndirectCount)
        let mut features12 = vk::PhysicalDeviceVulkan12Features::default()
            .buffer_device_address(true)
            .draw_indirect_count(true)
            .descriptor_indexing(true)
            .runtime_descriptor_array(true)
            .descriptor_binding_partially_bound(true);

        let mut features13 = vk::PhysicalDeviceVulkan13Features::default()
            .dynamic_rendering(true)
            .synchronization2(true);

        let features10 = vk::PhysicalDeviceFeatures::default()
            .fill_mode_non_solid(true)
            .sampler_anisotropy(true);

        let mut features2 = vk::PhysicalDeviceFeatures2::default()
            .features(features10)
            .push_next(&mut features12)
            .push_next(&mut features13);

        let device_create = vk::DeviceCreateInfo::default()
            .queue_create_infos(&queue_infos)
            .enabled_extension_names(&device_extensions)
            .push_next(&mut features2);

        let device = unsafe { instance.create_device(physical_device, &device_create, None)? };
        let graphics_queue = unsafe { device.get_device_queue(graphics_queue_family, 0) };

        let pool_info = vk::CommandPoolCreateInfo::default()
            .queue_family_index(graphics_queue_family)
            .flags(vk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER);
        let upload_cmd_pool = unsafe { device.create_command_pool(&pool_info, None)? };

        let allocator = Allocator::new(&AllocatorCreateDesc {
            instance: instance.clone(),
            device: device.clone(),
            physical_device,
            debug_settings: Default::default(),
            buffer_device_address: true,
            allocation_sizes: Default::default(),
        })?;

        Ok(Self {
            entry,
            instance,
            surface_loader,
            surface,
            physical_device,
            device,
            graphics_queue_family,
            graphics_queue,
            upload_cmd_pool,
            allocator: Arc::new(Mutex::new(allocator)),
            capabilities,
            timestamp_period_ns,
            debug_utils,
        })
    }

    /// Executes a synchronous one-shot command buffer (used for texture/mesh staging uploads).
    pub fn immediate_submit<F: FnOnce(vk::CommandBuffer)>(&self, record: F) -> Result<()> {
        let alloc_info = vk::CommandBufferAllocateInfo::default()
            .command_pool(self.upload_cmd_pool)
            .level(vk::CommandBufferLevel::PRIMARY)
            .command_buffer_count(1);
        let cmd = unsafe { self.device.allocate_command_buffers(&alloc_info)? }[0];

        let begin = vk::CommandBufferBeginInfo::default()
            .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT);
        unsafe {
            self.device.begin_command_buffer(cmd, &begin)?;
            record(cmd);
            self.device.end_command_buffer(cmd)?;
        }

        let fence = unsafe { self.device.create_fence(&vk::FenceCreateInfo::default(), None)? };
        let cmd_bufs = [cmd];
        let submit = vk::SubmitInfo::default().command_buffers(&cmd_bufs);
        unsafe {
            self.device.queue_submit(self.graphics_queue, &[submit], fence)?;
            self.device.wait_for_fences(&[fence], true, u64::MAX)?;
            self.device.destroy_fence(fence, None);
            self.device.free_command_buffers(self.upload_cmd_pool, &[cmd]);
        }
        Ok(())
    }

    pub fn wait_idle(&self) {
        unsafe {
            let _ = self.device.device_wait_idle();
        }
    }

    /// Explicit deterministic shutdown ensuring `gpu-allocator` drops strictly before `vkDestroyDevice`.
    pub fn destroy(self) {
        self.wait_idle();
        let Self {
            device,
            instance,
            surface_loader,
            surface,
            upload_cmd_pool,
            allocator,
            mut debug_utils,
            ..
        } = self;

        unsafe {
            device.destroy_command_pool(upload_cmd_pool, None);
        }
        drop(allocator);
        unsafe {
            device.destroy_device(None);
            surface_loader.destroy_surface(surface, None);
            if let Some((loader, messenger)) = debug_utils.take() {
                loader.destroy_debug_utils_messenger(messenger, None);
            }
            instance.destroy_instance(None);
        }
    }
}

unsafe extern "system" fn vk_debug_callback(
    severity: vk::DebugUtilsMessageSeverityFlagsEXT,
    _ty: vk::DebugUtilsMessageTypeFlagsEXT,
    data: *const vk::DebugUtilsMessengerCallbackDataEXT<'_>,
    _user: *mut std::ffi::c_void,
) -> vk::Bool32 {
    if data.is_null() {
        return vk::FALSE;
    }
    let msg = unsafe { CStr::from_ptr((*data).p_message) }.to_string_lossy();
    if severity.contains(vk::DebugUtilsMessageSeverityFlagsEXT::ERROR) {
        tracing::error!("[Vulkan Validation] {msg}");
    } else if severity.contains(vk::DebugUtilsMessageSeverityFlagsEXT::WARNING) {
        tracing::warn!("[Vulkan Validation] {msg}");
    }
    vk::FALSE
}
