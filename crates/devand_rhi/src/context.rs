use anyhow::{anyhow, Result};
use ash::vk;
use gpu_allocator::vulkan::{Allocator, AllocatorCreateDesc};
use raw_window_handle::{RawDisplayHandle, RawWindowHandle};
use std::ffi::{c_char, CStr, CString};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use tracing::{info, warn};

const VK_KHR_PORTABILITY_SUBSET_NAME: &CStr = c"VK_KHR_portability_subset";

#[derive(Debug, Clone)]
pub struct DeviceCapabilities {
    pub gpu_name: String,
    pub vulkan_version: String,
    pub supports_mesh_shader: bool,
    pub supports_ray_query: bool,
    pub supports_bda: bool,
    pub supports_draw_indirect_count: bool,
}

/// Core Vulkan 1.3/1.4 device & allocator abstraction for Devand Engine
/// (Windows, Linux, and macOS Apple Silicon / MoltenVK portable).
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
    /// True only when both `timestamp_period > 0.0` AND the graphics queue family advertises
    /// `timestamp_valid_bits > 0` (gracefully disables timestamp queries on Metal/MoltenVK drivers
    /// that report 0 timestamp bits).
    pub supports_timestamps: bool,
    /// Best mutually-supported color + depth MSAA sample count (prefers 4x, falls back to 2x / 1x).
    pub scene_msaa_samples: vk::SampleCountFlags,
    /// True when the logical device enabled `sampler_anisotropy`.
    pub supports_anisotropy: bool,
    /// Hardware `limits.max_sampler_anisotropy` clamp.
    pub max_sampler_anisotropy: f32,
    debug_utils: Option<(ash::ext::debug_utils::Instance, vk::DebugUtilsMessengerEXT)>,
}

/// Selects the highest mutually-supported MSAA sample count up to 4x (`TYPE_4` -> `TYPE_2` -> `TYPE_1`).
pub fn choose_msaa_samples(supported_color_and_depth: vk::SampleCountFlags) -> vk::SampleCountFlags {
    if supported_color_and_depth.contains(vk::SampleCountFlags::TYPE_4) {
        vk::SampleCountFlags::TYPE_4
    } else if supported_color_and_depth.contains(vk::SampleCountFlags::TYPE_2) {
        vk::SampleCountFlags::TYPE_2
    } else {
        vk::SampleCountFlags::TYPE_1
    }
}

/// On macOS Apple Silicon (Retina HiDPI TBDR via MoltenVK), prefer 1x scene rendering
/// to avoid 4x HDR16F MSAA memory/resolve overhead; discrete desktop GPUs use up to 4x MSAA.
pub fn choose_platform_msaa_samples(
    supported_color_and_depth: vk::SampleCountFlags,
    is_macos: bool,
) -> vk::SampleCountFlags {
    if is_macos {
        vk::SampleCountFlags::TYPE_1
    } else {
        choose_msaa_samples(supported_color_and_depth)
    }
}

/// Returns ordered candidate paths for `libvulkan.1.dylib` on macOS (used when Finder launches
/// omit `DYLD_LIBRARY_PATH`).
pub fn macos_vulkan_loader_candidates(
    vulkan_sdk_env: Option<&str>,
    home_env: Option<&str>,
) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Some(sdk) = vulkan_sdk_env.filter(|s| !s.is_empty()) {
        out.push(PathBuf::from(sdk).join("lib").join("libvulkan.1.dylib"));
    }
    if let Some(home) = home_env.filter(|s| !s.is_empty()) {
        let sdk_root = PathBuf::from(home).join("VulkanSDK");
        if let Ok(entries) = std::fs::read_dir(&sdk_root) {
            let mut versions: Vec<PathBuf> = entries
                .flatten()
                .map(|e| e.path().join("macOS").join("lib").join("libvulkan.1.dylib"))
                .filter(|p| p.is_file())
                .collect();
            versions.sort();
            versions.reverse(); // newest SDK version first
            out.extend(versions);
        }
    }
    out.push(PathBuf::from("/usr/local/lib/libvulkan.1.dylib"));
    out.push(PathBuf::from("/opt/homebrew/lib/libvulkan.1.dylib"));
    out.push(PathBuf::from("/Library/Frameworks/vulkan.framework/vulkan"));
    out
}

/// Walks ancestors of `start_dir` looking for a workspace-local `tools/vulkan/lib/libvulkan.1.dylib`.
pub fn find_workspace_vulkan_loader(start_dir: &std::path::Path) -> Option<PathBuf> {
    for dir in start_dir.ancestors() {
        let candidate = dir
            .join("tools")
            .join("vulkan")
            .join("lib")
            .join("libvulkan.1.dylib");
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn load_macos_fallback_entry(default_err: ash::LoadingError) -> Result<ash::Entry> {
    let sdk_env = std::env::var("VULKAN_SDK").ok();
    let home_env = std::env::var("HOME").ok();
    let mut candidates = Vec::new();
    if let Some(local) = std::env::current_dir()
        .ok()
        .and_then(|d| find_workspace_vulkan_loader(&d))
    {
        candidates.push(local);
    }
    if let Some(local) = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().and_then(find_workspace_vulkan_loader))
    {
        if !candidates.contains(&local) {
            candidates.push(local);
        }
    }
    candidates.extend(macos_vulkan_loader_candidates(
        sdk_env.as_deref(),
        home_env.as_deref(),
    ));
    for candidate in candidates {
        if candidate.is_file() {
            match unsafe { ash::Entry::load_from(&candidate) } {
                Ok(entry) => {
                    info!(
                        loader = %candidate.display(),
                        "Loaded macOS Vulkan loader via fallback search"
                    );
                    return Ok(entry);
                }
                Err(err) => {
                    warn!(
                        loader = %candidate.display(),
                        error = %err,
                        "Candidate macOS Vulkan loader failed to load"
                    );
                }
            }
        }
    }
    Err(anyhow!(
        "Failed to load Vulkan loader (`libvulkan.1.dylib`): {default_err}. \
         On macOS Apple Silicon (M1–M4), install LunarG Vulkan SDK 1.3.280+ / 1.4+ \
         for macOS (with MoltenVK) from https://vulkan.lunarg.com/sdk/home#mac"
    ))
}

/// Returns ordered candidate paths for `vulkan-1.dll` on Windows (`$VULKAN_SDK`, newest
/// `C:\VulkanSDK\<ver>\Bin\vulkan-1.dll`, and `%SystemRoot%\System32\vulkan-1.dll`).
pub fn windows_vulkan_loader_candidates(
    vulkan_sdk_env: Option<&str>,
    system_root_env: Option<&str>,
) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Some(sdk) = vulkan_sdk_env.filter(|s| !s.trim().is_empty()) {
        let sdk_path = PathBuf::from(sdk);
        out.push(sdk_path.join("Bin").join("vulkan-1.dll"));
        out.push(sdk_path.join("Lib").join("vulkan-1.dll"));
    }
    if let Some(latest) = crate::shader::find_newest_in_sdk_root(
        std::path::Path::new(r"C:\VulkanSDK"),
        &["Bin", "vulkan-1.dll"],
    ) {
        if !out.contains(&latest) {
            out.push(latest);
        }
    }
    let sys_root = system_root_env
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(r"C:\Windows");
    let sys_dll = PathBuf::from(sys_root).join("System32").join("vulkan-1.dll");
    if !out.contains(&sys_dll) {
        out.push(sys_dll);
    }
    out
}

/// Walks ancestors of `start_dir` looking for a workspace-local `tools/vulkan/{Bin,bin}/vulkan-1.dll`.
pub fn find_workspace_windows_vulkan_loader(start_dir: &std::path::Path) -> Option<PathBuf> {
    for dir in start_dir.ancestors() {
        let vk_dir = dir.join("tools").join("vulkan");
        for sub in ["Bin", "bin"] {
            let candidate = vk_dir.join(sub).join("vulkan-1.dll");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn load_windows_fallback_entry(default_err: ash::LoadingError) -> Result<ash::Entry> {
    let sdk_env = std::env::var("VULKAN_SDK").ok();
    let sys_root_env = std::env::var("SystemRoot")
        .ok()
        .or_else(|| std::env::var("WINDIR").ok());
    let mut candidates = Vec::new();
    if let Some(local) = std::env::current_dir()
        .ok()
        .and_then(|d| find_workspace_windows_vulkan_loader(&d))
    {
        candidates.push(local);
    }
    if let Some(local) = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().and_then(find_workspace_windows_vulkan_loader))
    {
        if !candidates.contains(&local) {
            candidates.push(local);
        }
    }
    candidates.extend(windows_vulkan_loader_candidates(
        sdk_env.as_deref(),
        sys_root_env.as_deref(),
    ));
    for candidate in candidates {
        if candidate.is_file() {
            match unsafe { ash::Entry::load_from(&candidate) } {
                Ok(entry) => {
                    info!(
                        loader = %candidate.display(),
                        "Loaded Windows Vulkan loader via fallback search"
                    );
                    return Ok(entry);
                }
                Err(err) => {
                    warn!(
                        loader = %candidate.display(),
                        error = %err,
                        "Candidate Windows Vulkan loader failed to load"
                    );
                }
            }
        }
    }
    Err(anyhow!(
        "Failed to load Vulkan loader (`vulkan-1.dll`): {default_err}. \
         Update your GPU driver or install the LunarG Vulkan Runtime."
    ))
}

fn load_vulkan_entry() -> Result<ash::Entry> {
    match unsafe { ash::Entry::load() } {
        Ok(entry) => Ok(entry),
        Err(default_err) => {
            #[cfg(target_os = "macos")]
            {
                load_macos_fallback_entry(default_err)
            }
            #[cfg(target_os = "windows")]
            {
                load_windows_fallback_entry(default_err)
            }
            #[cfg(not(any(target_os = "macos", target_os = "windows")))]
            {
                Err(anyhow!(
                    "Failed to load Vulkan loader (`libvulkan.so.1`): {default_err}. \
                     Install your GPU Vulkan ICD and system Vulkan loader (`libvulkan1`)."
                ))
            }
        }
    }
}

fn push_unique_ext(ext_names: &mut Vec<*const c_char>, target: &'static CStr) {
    let already_present = ext_names
        .iter()
        .any(|&ptr| unsafe { CStr::from_ptr(ptr) } == target);
    if !already_present {
        ext_names.push(target.as_ptr());
    }
}

struct SelectedPhysicalDevice {
    score: i32,
    pdev: vk::PhysicalDevice,
    gfx_idx: u32,
    caps: DeviceCapabilities,
    has_portability_subset: bool,
    supports_descriptor_indexing: bool,
    supports_runtime_descriptor_array: bool,
    supports_partially_bound: bool,
    supports_fill_mode_non_solid: bool,
    supports_anisotropy: bool,
    max_sampler_anisotropy: f32,
    timestamp_period_ns: f32,
    supports_timestamps: bool,
    scene_msaa_samples: vk::SampleCountFlags,
}

impl VulkanContext {
    pub fn new(
        display_handle: RawDisplayHandle,
        window_handle: RawWindowHandle,
        enable_validation: bool,
    ) -> Result<Self> {
        let entry = load_vulkan_entry()?;

        let app_name = CString::new("Tessera")?;
        let engine_name = CString::new("Devand Engine")?;

        // Check max supported Vulkan instance version (target 1.3+ / 1.4)
        let instance_ver =
            unsafe { entry.try_enumerate_instance_version()? }.unwrap_or(vk::API_VERSION_1_3);
        let api_version = if vk::api_version_major(instance_ver) > 1
            || vk::api_version_minor(instance_ver) >= 3
        {
            vk::API_VERSION_1_3
        } else {
            return Err(anyhow!(
                "Devand Engine requires Vulkan 1.3 or newer (found {}.{}.{}). \
                 On macOS Apple Silicon, install LunarG Vulkan SDK 1.3.280+ / 1.4+ with MoltenVK.",
                vk::api_version_major(instance_ver),
                vk::api_version_minor(instance_ver),
                vk::api_version_patch(instance_ver),
            ));
        };

        let app_info = vk::ApplicationInfo::default()
            .application_name(&app_name)
            .application_version(vk::make_api_version(0, 0, 4, 1))
            .engine_name(&engine_name)
            .engine_version(vk::make_api_version(0, 0, 4, 1))
            .api_version(api_version);

        let avail_instance_exts = unsafe { entry.enumerate_instance_extension_properties(None)? };
        let has_inst_ext = |target: &CStr| {
            avail_instance_exts
                .iter()
                .any(|e| unsafe { CStr::from_ptr(e.extension_name.as_ptr()) } == target)
        };

        let mut ext_names: Vec<*const c_char> =
            ash_window::enumerate_required_extensions(display_handle)?.to_vec();

        let mut instance_flags = vk::InstanceCreateFlags::empty();
        if has_inst_ext(ash::khr::portability_enumeration::NAME) {
            push_unique_ext(&mut ext_names, ash::khr::portability_enumeration::NAME);
            instance_flags |= vk::InstanceCreateFlags::ENUMERATE_PORTABILITY_KHR;
        }
        if has_inst_ext(ash::khr::get_physical_device_properties2::NAME) {
            push_unique_ext(
                &mut ext_names,
                ash::khr::get_physical_device_properties2::NAME,
            );
        }

        // Check if Khronos validation layer is installed on the host
        let validation_layer = CString::new("VK_LAYER_KHRONOS_validation")?;
        let mut enabled_layers: Vec<*const c_char> = Vec::new();
        let mut use_debug_utils = false;

        if enable_validation {
            let available_layers = unsafe { entry.enumerate_instance_layer_properties()? };
            let has_validation = available_layers.iter().any(|l| {
                let name = unsafe { CStr::from_ptr(l.layer_name.as_ptr()) };
                name == validation_layer.as_c_str()
            });
            if has_validation {
                enabled_layers.push(validation_layer.as_ptr());
                if has_inst_ext(ash::ext::debug_utils::NAME) {
                    push_unique_ext(&mut ext_names, ash::ext::debug_utils::NAME);
                    use_debug_utils = true;
                }
                info!("Vulkan validation layer enabled");
            } else {
                warn!("VK_LAYER_KHRONOS_validation not found; continuing without validation layers");
            }
        }

        let create_info = vk::InstanceCreateInfo::default()
            .flags(instance_flags)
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

        // Pick the best Vulkan 1.3+ physical device (discrete GPUs on Windows/Linux, Apple Silicon via MoltenVK on macOS)
        let phys_devices = unsafe { instance.enumerate_physical_devices()? };
        let mut best: Option<SelectedPhysicalDevice> = None;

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

            // Query actual supported Vulkan 1.0 / 1.2 / 1.3 features — never request unsupported optional features!
            let mut supported_f12 = vk::PhysicalDeviceVulkan12Features::default();
            let mut supported_f13 = vk::PhysicalDeviceVulkan13Features::default();
            let supported_f10 = {
                let mut supported_f2 = vk::PhysicalDeviceFeatures2::default()
                    .push_next(&mut supported_f12)
                    .push_next(&mut supported_f13);
                unsafe {
                    instance.get_physical_device_features2(pdev, &mut supported_f2);
                }
                supported_f2.features
            };

            let has_dynamic_rendering = supported_f13.dynamic_rendering == vk::TRUE;
            let has_sync2 = supported_f13.synchronization2 == vk::TRUE;
            if !has_dynamic_rendering || !has_sync2 {
                warn!(
                    gpu = %gpu_name,
                    dynamic_rendering = has_dynamic_rendering,
                    synchronization2 = has_sync2,
                    "Skipping GPU missing required Vulkan 1.3 Dynamic Rendering or Synchronization2"
                );
                continue;
            }

            let supports_mesh = has_ext(ash::ext::mesh_shader::NAME);
            let supports_rq = has_ext(ash::khr::ray_query::NAME);
            let has_portability_subset = has_ext(VK_KHR_PORTABILITY_SUBSET_NAME);

            let supports_bda = supported_f12.buffer_device_address == vk::TRUE;
            let supports_draw_indirect_count = supported_f12.draw_indirect_count == vk::TRUE;
            let supports_descriptor_indexing = supported_f12.descriptor_indexing == vk::TRUE;
            let supports_runtime_descriptor_array =
                supported_f12.runtime_descriptor_array == vk::TRUE;
            let supports_partially_bound =
                supported_f12.descriptor_binding_partially_bound == vk::TRUE;
            let supports_fill_mode_non_solid = supported_f10.fill_mode_non_solid == vk::TRUE;
            let supports_anisotropy = supported_f10.sampler_anisotropy == vk::TRUE;
            let max_sampler_anisotropy = props.limits.max_sampler_anisotropy.max(1.0);
            let timestamp_period_ns = props.limits.timestamp_period;
            let supports_timestamps = timestamp_period_ns > 0.0
                && families[gfx_idx as usize].timestamp_valid_bits > 0;
            let scene_msaa_samples = choose_platform_msaa_samples(
                props.limits.framebuffer_color_sample_counts
                    & props.limits.framebuffer_depth_sample_counts,
                cfg!(target_os = "macos"),
            );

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
                supports_bda,
                supports_draw_indirect_count,
            };

            if best.as_ref().map_or(true, |b| score > b.score) {
                best = Some(SelectedPhysicalDevice {
                    score,
                    pdev,
                    gfx_idx,
                    caps,
                    has_portability_subset,
                    supports_descriptor_indexing,
                    supports_runtime_descriptor_array,
                    supports_partially_bound,
                    supports_fill_mode_non_solid,
                    supports_anisotropy,
                    max_sampler_anisotropy,
                    timestamp_period_ns,
                    supports_timestamps,
                    scene_msaa_samples,
                });
            }
        }

        let selected = best.ok_or_else(|| {
            if cfg!(target_os = "macos") {
                anyhow!(
                    "No suitable Vulkan 1.3+ GPU with Dynamic Rendering & Synchronization2 found. \
                     Install LunarG Vulkan SDK 1.3.280+ / 1.4+ for macOS (with MoltenVK) from \
                     https://vulkan.lunarg.com/sdk/home#mac"
                )
            } else {
                anyhow!(
                    "No suitable Vulkan 1.3+ GPU with Dynamic Rendering & Synchronization2 found. \
                     Please update your GPU driver."
                )
            }
        })?;

        let physical_device = selected.pdev;
        let graphics_queue_family = selected.gfx_idx;
        let capabilities = selected.caps;
        let timestamp_period_ns = selected.timestamp_period_ns;
        let supports_timestamps = selected.supports_timestamps;
        let scene_msaa_samples = selected.scene_msaa_samples;
        let supports_anisotropy = selected.supports_anisotropy;
        let max_sampler_anisotropy = selected.max_sampler_anisotropy;

        info!(
            gpu = %capabilities.gpu_name,
            vulkan = %capabilities.vulkan_version,
            portability_subset = selected.has_portability_subset,
            bda = capabilities.supports_bda,
            draw_indirect_count = capabilities.supports_draw_indirect_count,
            anisotropy = supports_anisotropy,
            timestamps = supports_timestamps,
            msaa = ?scene_msaa_samples,
            mesh_shader = capabilities.supports_mesh_shader,
            ray_query = capabilities.supports_ray_query,
            "Selected Vulkan physical device"
        );

        let queue_priority = [1.0f32];
        let queue_infos = [vk::DeviceQueueCreateInfo::default()
            .queue_family_index(graphics_queue_family)
            .queue_priorities(&queue_priority)];

        let mut device_extensions: Vec<*const c_char> = vec![ash::khr::swapchain::NAME.as_ptr()];
        if selected.has_portability_subset {
            device_extensions.push(VK_KHR_PORTABILITY_SUBSET_NAME.as_ptr());
        }

        // Enable Vulkan 1.2 + 1.3 core features strictly gated on queried hardware support!
        let mut features12 = vk::PhysicalDeviceVulkan12Features::default()
            .buffer_device_address(capabilities.supports_bda)
            .draw_indirect_count(capabilities.supports_draw_indirect_count)
            .descriptor_indexing(selected.supports_descriptor_indexing)
            .runtime_descriptor_array(selected.supports_runtime_descriptor_array)
            .descriptor_binding_partially_bound(selected.supports_partially_bound);

        let mut features13 = vk::PhysicalDeviceVulkan13Features::default()
            .dynamic_rendering(true)
            .synchronization2(true);

        let features10 = vk::PhysicalDeviceFeatures::default()
            .fill_mode_non_solid(selected.supports_fill_mode_non_solid)
            .sampler_anisotropy(supports_anisotropy);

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
            buffer_device_address: capabilities.supports_bda,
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
            supports_timestamps,
            scene_msaa_samples,
            supports_anisotropy,
            max_sampler_anisotropy,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn msaa_sample_selection_prefers_4x_and_falls_back_cleanly() {
        assert_eq!(
            choose_msaa_samples(
                vk::SampleCountFlags::TYPE_1
                    | vk::SampleCountFlags::TYPE_2
                    | vk::SampleCountFlags::TYPE_4
            ),
            vk::SampleCountFlags::TYPE_4
        );
        assert_eq!(
            choose_msaa_samples(vk::SampleCountFlags::TYPE_1 | vk::SampleCountFlags::TYPE_2),
            vk::SampleCountFlags::TYPE_2
        );
        assert_eq!(
            choose_msaa_samples(vk::SampleCountFlags::TYPE_1),
            vk::SampleCountFlags::TYPE_1
        );
        assert_eq!(
            choose_platform_msaa_samples(
                vk::SampleCountFlags::TYPE_1
                    | vk::SampleCountFlags::TYPE_2
                    | vk::SampleCountFlags::TYPE_4,
                true,
            ),
            vk::SampleCountFlags::TYPE_1
        );
        assert_eq!(
            choose_platform_msaa_samples(
                vk::SampleCountFlags::TYPE_1
                    | vk::SampleCountFlags::TYPE_2
                    | vk::SampleCountFlags::TYPE_4,
                false,
            ),
            vk::SampleCountFlags::TYPE_4
        );
    }

    #[test]
    fn macos_loader_candidates_include_vulkan_sdk_and_standard_paths() {
        let paths = macos_vulkan_loader_candidates(Some("/Users/dev/VulkanSDK/1.4.304.0/macOS"), None);
        assert_eq!(
            paths[0],
            PathBuf::from("/Users/dev/VulkanSDK/1.4.304.0/macOS/lib/libvulkan.1.dylib")
        );
        assert!(paths
            .iter()
            .any(|p| p == &PathBuf::from("/usr/local/lib/libvulkan.1.dylib")));
        assert!(paths
            .iter()
            .any(|p| p == &PathBuf::from("/opt/homebrew/lib/libvulkan.1.dylib")));
    }

    #[test]
    fn workspace_vulkan_loader_walks_ancestors_to_tools_vulkan() {
        let base = std::env::temp_dir().join(format!(
            "devand_rhi_workspace_vk_test_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&base);
        let loader = base.join("tools/vulkan/lib/libvulkan.1.dylib");
        let nested = base.join("target/release");
        std::fs::create_dir_all(loader.parent().unwrap()).unwrap();
        std::fs::create_dir_all(&nested).unwrap();
        std::fs::write(&loader, b"").unwrap();

        assert_eq!(find_workspace_vulkan_loader(&nested), Some(loader));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn windows_vulkan_loader_candidates_include_sdk_and_system32() {
        let paths = windows_vulkan_loader_candidates(
            Some(r"C:\CustomSDK\1.4.309.0"),
            Some(r"C:\WinCustom"),
        );
        assert_eq!(
            paths[0],
            PathBuf::from(r"C:\CustomSDK\1.4.309.0").join("Bin").join("vulkan-1.dll")
        );
        assert_eq!(
            paths[1],
            PathBuf::from(r"C:\CustomSDK\1.4.309.0").join("Lib").join("vulkan-1.dll")
        );
        assert!(paths.iter().any(|p| {
            p == &PathBuf::from(r"C:\WinCustom")
                .join("System32")
                .join("vulkan-1.dll")
        }));
    }

    #[test]
    fn workspace_windows_vulkan_loader_walks_ancestors_to_tools_vulkan() {
        let base = std::env::temp_dir().join(format!(
            "devand_rhi_workspace_win_vk_test_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&base);
        let loader = base.join("tools").join("vulkan").join("Bin").join("vulkan-1.dll");
        let nested = base.join("target").join("release");
        std::fs::create_dir_all(loader.parent().unwrap()).unwrap();
        std::fs::create_dir_all(&nested).unwrap();
        std::fs::write(&loader, b"").unwrap();

        assert_eq!(find_workspace_windows_vulkan_loader(&nested), Some(loader));
        let _ = std::fs::remove_dir_all(&base);
    }
}
