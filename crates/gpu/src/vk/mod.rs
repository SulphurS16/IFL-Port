//! The layer on Vulkan 1.3.

mod anti_lag;
mod commands;
mod copier;
mod fault;
mod layout;
mod memory;
mod miles;
mod pieces;
mod pipeline;
mod query;
mod rays;
mod reflex;
mod resources;
mod rest;
mod swapchain;
mod wide;

pub use anti_lag::Step as LagStep;
pub use copier::joined as joined_stretches;
pub use commands::{Commands, Pass, Submission, broken, left_out, owed};
pub use memory::{MappedRange, Memory, SPARING, blocks_asked};
pub use pipeline::{Module, Part, Pipeline};
pub use pieces::Keeper;
pub use query::Query;
pub use rays::{Tree, TreeSize, Triangles, place};
/// What one piece of work on the device signals and another waits for.
pub type Semaphore = vk::Semaphore;
pub use reflex::Mark;
pub use resources::{Buffer, Image, Slots, View};
pub use swapchain::{Present, Refusal, Surface, Swapchain};
pub use wide::Wide;

use crate::{Caps, gpu_log};
use ash::{khr, vk};
use parking_lot::{Condvar, Mutex};
use std::collections::VecDeque;
use std::ffi::{CStr, CString, c_char};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::*};

/// The device. Made once and kept for the program's life, so everything holds a plain reference to it.
pub struct Gpu {
    _entry: ash::Entry,
    same: String,
    /// The driver can be told whether it may take the screen for a window's pictures alone.
    pub(crate) exclusive: bool,
    pub(crate) instance: ash::Instance,
    pub(crate) pdev: vk::PhysicalDevice,
    pub(crate) dev: ash::Device,
    pub(crate) swap: khr::swapchain::Device,
    /// Only with `Caps::present_wait`.
    pub(crate) on_screen: Option<khr::present_wait::Device>,
    /// What tells NVIDIA's driver to keep the card's clocks up while a window of ours shows pictures (`swapchain`), where it has that.
    /// NVIDIA's and AMD's own ways of beginning a frame late (`Caps::reflex`, `Caps::anti_lag`).
    pub(crate) reflex: Option<reflex::Reflex>,
    pub(crate) anti_lag: Option<anti_lag::Update>,
    /// To see memory of the process (`Caps::import`).
    pub(crate) host_memory: Option<HostMemory>,
    pub(crate) dynamic: ash::ext::extended_dynamic_state3::Device,
    loops: ash::ext::attachment_feedback_loop_dynamic_state::Device,
    /// Only to be called with `Caps::rays`.
    pub(crate) trees: khr::acceleration_structure::Device,
    pub(crate) surface: khr::surface::Instance,
    debug: Option<(ash::ext::debug_utils::Instance, vk::DebugUtilsMessengerEXT)>,
    pub(crate) debug_dev: Option<ash::ext::debug_utils::Device>,
    queue: Mutex<vk::Queue>,
    /// A queue of the same family that only hands pictures to the display, where there is one to spare.
    shows: Option<Mutex<vk::Queue>>,
    pub(crate) family: u32,
    pub caps: Caps,
    pub(crate) memory: memory::Allocator,
    pub(crate) table: resources::Table,
    pub(crate) layout: vk::PipelineLayout,
    pub(crate) cache: vk::PipelineCache,
    pub(crate) queries: query::Queries,
    /// Counts submissions: its value is the last one the device finished.
    timeline: vk::Semaphore,
    submitted: AtomicU64,
    finished: AtomicU64,
    /// A second queue of the same family, where it is (`Lane::Apart`): work that mustn't wait behind the frames.
    pub(crate) apart: Option<Apart>,
    /// A queue that only copies (`copy_beside`), where the device has a family for that alone.
    pub(crate) copier: Option<copier::Copier>,
    /// A queue of that family that only puts memory behind buffers (`wide`), where it has one to spare.
    pub(crate) binds_queue: Option<Mutex<vk::Queue>>,
    /// What to free once nothing names it.
    pub(crate) garbage: rest::Rest<Garbage>,
    /// Recordings submitted: on which queue, as which submission.
    free_commands: Mutex<Vec<(Lane, u64, commands::Recorder)>>,
    /// The last submissions' waits, to be named when the device stops answering: the queue, the number, the other queue's submission
    /// and the binds it waits for.
    pub(crate) waits: Mutex<VecDeque<(Lane, u64, u64, u64)>>,
    /// Recordings begun ahead by the cleaner.
    ready_commands: Mutex<Vec<commands::Recorder>>,
    /// How often `make_ready` looked.
    looks: AtomicU64,
    /// Recordings of the main queue are begun so that they can be submitted more than once (`Submission::keep`).
    pub for_more: AtomicBool,
    /// Asks the cleaner to look what the device is done with.
    clean: (Mutex<bool>, Condvar),
    pub(crate) fault: fault::Fault,
    /// How far each queue has come (`Commands::mile`), where the driver has the means.
    pub(crate) miles: Option<miles::Miles>,
    /// Counts the times memory was put behind a buffer (`Wide`): what the device has done of it, what it was told.
    pub(crate) binds: vk::Semaphore,
    pub(crate) bound: AtomicU64,
    /// Memory full of zeros stands behind the empty parts of such a buffer (`wide`), which the device can show in several places.
    pub(crate) aliased: bool,
    pub(crate) zeros: std::sync::OnceLock<Option<wide::Zeros>>,
    /// Bytes in staging buffers.
    pub(crate) staging: AtomicU64,
    /// Pipelines in pieces that can be kept, and who keeps them.
    pub(crate) pieces: Option<pieces::Pieces>,
    pub(crate) keeper: std::sync::OnceLock<Box<dyn Keeper>>,
    /// Pipelines being compiled now, and what the driver crashed on (`guard_in`).
    pub(crate) compiling: pieces::Compiling,
    pub(crate) guard: std::sync::OnceLock<crate::guard::Guard>,
    /// To give a draw its uniform buffers.
    pub(crate) push: khr::push_descriptor::Device,
    /// For development (GPU_STATISTICS=1): what the driver says it made of each program.
    pub(crate) executables: Option<khr::pipeline_executable_properties::Device>,
    /// To relate the device's times to the system's steady clock, where the driver can (and which clocks it can relate).
    pub(crate) calibrated: Option<(khr::calibrated_timestamps::Device, Vec<vk::TimeDomainKHR>)>,
}

/// One of the device's queues.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lane {
    /// The frames, and all there is where there is one queue.
    Main,
    /// Work submitted apart from the frames (the engine's compute queue), on a second queue.
    Apart,
}
pub(crate) struct Apart {
    pub(crate) queue: Mutex<vk::Queue>,
    /// Its family: one for compute alone where there is one (only such a queue runs beside the frames on some cards), else the
    /// main queue's.
    pub(crate) family: u32,
    /// Counts its submissions, as `timeline` does the main queue's.
    pub(crate) timeline: vk::Semaphore,
    pub(crate) submitted: AtomicU64,
    pub(crate) finished: AtomicU64,
}

// SAFETY: Vulkan's objects may be used from any thread; those that need one user at a time are behind locks.
unsafe impl Send for Gpu {}
unsafe impl Sync for Gpu {}

/// What libraries of other makers want of a device before it is opened (`Gpu::new`): given where it has it.
pub trait Extras {
    fn instance(&self) -> Vec<CString>;
    fn device(&self, i: vk::Instance, p: vk::PhysicalDevice) -> Vec<CString>;
    /// Structures of features by their type, alive as long as the library.
    fn features(&self, i: vk::Instance, p: vk::PhysicalDevice) -> Vec<(vk::StructureType, *const std::ffi::c_void)>;
    /// Around the one call that makes the device; `with`: the extensions it is made with, everybody's.
    fn making(&self, _with: &[&CStr], make: &mut dyn FnMut()) {
        make();
    }
    /// The device couldn't be made with what they ask for. Whether it is to be tried once more on the same card, as they ask now: with less, or with the same after a while.
    fn less(&self, _why: &str) -> bool {
        false
    }
}
pub struct Raw<'a> {
    pub instance: &'a ash::Instance,
    pub physical: vk::PhysicalDevice,
    pub device: &'a ash::Device,
}

/// The one function of `VK_EXT_external_memory_host`.
pub(crate) struct HostMemory {
    device: vk::Device,
    get: vk::PFN_vkGetMemoryHostPointerPropertiesEXT,
}
impl HostMemory {
    /// # Safety
    /// As the interface says.
    pub unsafe fn get_memory_host_pointer_properties(&self, kind: vk::ExternalMemoryHandleTypeFlags, p: *const std::ffi::c_void, out: &mut vk::MemoryHostPointerPropertiesEXT) -> Result<(), vk::Result> {
        unsafe { (self.get)(self.device, kind, p, out) }.result()
    }
}

pub(crate) enum Garbage {
    Image(vk::Image, Memory),
    View(vk::ImageView),
    /// Entries of the table.
    Slots(u32, u32),
    /// With its address, and what it counted as on its way.
    Buffer(vk::Buffer, Memory, u64, u64),
    Pipeline(vk::Pipeline, Vec<std::sync::Arc<Part>>),
    Tree(vk::AccelerationStructureKHR),
    Memory(Memory),
    /// Something to be done then.
    Call(Box<dyn FnOnce() + Send>),
}

/// A structure with one switch (or a second one, left off), for extensions newer than the bindings.
#[repr(C)]
struct Switch {
    ty: i32,
    next: *mut std::ffi::c_void,
    on: u32,
    second: u32,
}
impl Switch {
    fn new(ty: i32) -> Switch {
        Switch { ty, next: std::ptr::null_mut(), on: 0, second: 0 }
    }
}

/// `VkPhysicalDevicePipelineBinaryPropertiesKHR`.
#[repr(C)]
struct PieceFacts {
    ty: i32,
    next: *mut std::ffi::c_void,
    own_cache: u32,
    controlled: u32,
    better: u32,
    ready_made: u32,
    packed: u32,
}

pub(crate) fn err<T>(what: &str, r: Result<T, vk::Result>) -> Result<T, String> {
    r.map_err(|e| format!("{what}: {e}"))
}

unsafe extern "system" fn on_message(sev: vk::DebugUtilsMessageSeverityFlagsEXT, _ty: vk::DebugUtilsMessageTypeFlagsEXT, d: *const vk::DebugUtilsMessengerCallbackDataEXT, _u: *mut std::ffi::c_void) -> vk::Bool32 {
    static SEEN: Mutex<Vec<(i32, u32)>> = Mutex::new(Vec::new());
    // SAFETY: the layer's message, valid during the call.
    let (id, text) = unsafe { ((*d).message_id_number, if (*d).p_message.is_null() { "".into() } else { CStr::from_ptr((*d).p_message).to_string_lossy() }) };
    let mut seen = SEEN.lock();
    let n = match seen.iter_mut().find(|x| x.0 == id) {
        Some(x) => {
            x.1 += 1;
            x.1
        }
        None => {
            seen.push((id, 1));
            1
        }
    };
    drop(seen);
    if n <= 3 {
        gpu_log!(if sev.contains(vk::DebugUtilsMessageSeverityFlagsEXT::ERROR) { 2 } else { 1 }, "validation ({n}): {text}");
    }
    vk::FALSE
}

/// A driver loaded itself, without Vulkan's loader in between, for tests (`GPU_DRIVER=<its library>`): AMD's, told to pretend one of its cards
/// (`AMDVLK_NULL_GPU=NAVI21:gfx1030`), makes programs that way on a PC without such a card.
///
/// # Safety
/// The library of a Vulkan driver.
unsafe fn without_loader(file: &std::ffi::OsStr) -> Result<ash::Entry, String> {
    // SAFETY: the caller's promise; it stays loaded.
    unsafe {
        let l: &'static libloading::Library = Box::leak(Box::new(libloading::Library::new(file).map_err(|e| format!("{file:?}: {e}"))?));
        let get: libloading::Symbol<vk::PFN_vkGetInstanceProcAddr> = l.get(b"vk_icdGetInstanceProcAddr\0").map_err(|e| format!("{file:?}: {e}"))?;
        Ok(ash::Entry::from_static_fn(ash::StaticFn { get_instance_proc_addr: *get }))
    }
}
/// Extras this run does without (`GPU_WITHOUT=robust,parts,...`), to try the fallbacks on a device that has them. `all`: whatever a device may lack, at once, as on the barest card the port takes
/// (`all,-parts`: all but that one). What nothing goes without is off only when it is named (`import`: the port says then that the card won't do).
fn without(what: &str) -> bool {
    std::env::var("GPU_WITHOUT").is_ok_and(|v| goes_without(&v, what))
}
/// (Between the names stands a comma, a plus or a space.)
fn goes_without(list: &str, what: &str) -> bool {
    let names = || list.split([',', '+', ' ']);
    let has = |w: &str| names().any(|x| x == w);
    has(what) || has("all") && what != "import" && !names().any(|x| x.strip_prefix('-') == Some(what))
}

impl Gpu {
    /// Opens the best device. `cache`: the pipeline cache kept from earlier runs. One that can't be made with what `extras` ask for is made with less, on the same card (`Extras::less`): until 2026-12-31 the
    /// game didn't start at all where a driver refused what NVIDIA's DLSS wants. (After two other ports of the author's.)
    pub fn new(cache: &[u8], validate: bool, extras: Option<&dyn Extras>) -> Result<&'static Gpu, String> {
        // (The vendors' libraries go by Vulkan's loader.)
        let extras = extras.filter(|_| std::env::var_os("GPU_DRIVER").is_none());
        loop {
            // (Only where it was the device itself that couldn't be made: no other fault is theirs.)
            let asked = std::cell::Cell::new(false);
            match Gpu::open(cache, validate, extras, &asked) {
                Err(e) if asked.get() && extras.is_some_and(|x| x.less(&e)) => {}
                r => return r,
            }
        }
    }
    /// `asked`: the driver was asked for the device, and didn't make it.
    fn open(cache: &[u8], validate: bool, extras: Option<&dyn Extras>, asked: &std::cell::Cell<bool>) -> Result<&'static Gpu, String> {
        // SAFETY: Vulkan's own rules, followed throughout this function.
        unsafe {
            let entry = match std::env::var_os("GPU_DRIVER") {
                None => ash::Entry::load().map_err(|e| format!("no Vulkan: {e}"))?,
                Some(f) => without_loader(&f)?,
            };
            let app = vk::ApplicationInfo::default().api_version(vk::API_VERSION_1_3).application_name(c"native").engine_name(c"native");
            let have: Vec<vk::ExtensionProperties> = entry.enumerate_instance_extension_properties(None).unwrap_or_default();
            let has = |n: &CStr| have.iter().any(|e| e.extension_name_as_c_str() == Ok(n));
            let mut exts: Vec<*const c_char> = Vec::new();
            for n in [khr::surface::NAME, khr::win32_surface::NAME, khr::xlib_surface::NAME, khr::wayland_surface::NAME, ash::ext::metal_surface::NAME, ash::ext::swapchain_colorspace::NAME, khr::get_surface_capabilities2::NAME] {
                if has(n) {
                    exts.push(n.as_ptr());
                }
            }
            let watch = has(ash::ext::debug_utils::NAME) && fault::watching();
            let debug = has(ash::ext::debug_utils::NAME) && validate;
            // (For development: labels in the commands, which profilers show, with GPU_LABELS=1.)
            let labels = has(ash::ext::debug_utils::NAME) && std::env::var_os("GPU_LABELS").is_some();
            if debug || watch || labels {
                exts.push(ash::ext::debug_utils::NAME.as_ptr());
            }
            let more: Vec<CString> = extras.map(|e| e.instance()).unwrap_or_default();
            for e in &more {
                if has(e) && !exts.iter().any(|&p| CStr::from_ptr(p) == e.as_c_str()) {
                    exts.push(e.as_ptr());
                }
            }
            let mut flags = vk::InstanceCreateFlags::empty();
            if has(khr::portability_enumeration::NAME) {
                exts.push(khr::portability_enumeration::NAME.as_ptr());
                flags |= vk::InstanceCreateFlags::ENUMERATE_PORTABILITY_KHR;
            }
            let layer = c"VK_LAYER_KHRONOS_validation".as_ptr();
            let layers: Vec<*const c_char> = if validate && entry.enumerate_instance_layer_properties().unwrap_or_default().iter().any(|l| l.layer_name_as_c_str() == Ok(c"VK_LAYER_KHRONOS_validation")) { vec![layer] } else { vec![] };
            if validate && layers.is_empty() {
                gpu_log!(1, "no validation layer found");
            }
            let instance = entry.create_instance(&vk::InstanceCreateInfo::default().application_info(&app).enabled_extension_names(&exts).enabled_layer_names(&layers).flags(flags), None).map_err(|e| format!("Vulkan instance: {e}"))?;
            let debug = if debug {
                let d = ash::ext::debug_utils::Instance::new(&entry, &instance);
                let info = vk::DebugUtilsMessengerCreateInfoEXT::default()
                    .message_severity(vk::DebugUtilsMessageSeverityFlagsEXT::WARNING | vk::DebugUtilsMessageSeverityFlagsEXT::ERROR)
                    .message_type(vk::DebugUtilsMessageTypeFlagsEXT::VALIDATION | vk::DebugUtilsMessageTypeFlagsEXT::GENERAL | vk::DebugUtilsMessageTypeFlagsEXT::PERFORMANCE)
                    .pfn_user_callback(Some(on_message));
                d.create_debug_utils_messenger(&info, None).ok().map(|m| (d, m))
            } else {
                None
            };
            if watch {
                fault::watch();
                let info = vk::DebugUtilsMessengerCreateInfoEXT::default().message_severity(vk::DebugUtilsMessageSeverityFlagsEXT::INFO).message_type(vk::DebugUtilsMessageTypeFlagsEXT::DEVICE_ADDRESS_BINDING).pfn_user_callback(Some(fault::on_place));
                let _ = ash::ext::debug_utils::Instance::new(&entry, &instance).create_debug_utils_messenger(&info, None);
            }
            // The device: one that does Vulkan 1.3 with what the base path needs, a discrete one before an integrated one.
            let mut best: Option<(u32, vk::PhysicalDevice, u32)> = None;
            // (A pretended card has none: taken for one that does everything, where such a card is asked for.)
            let families_of = |p: vk::PhysicalDevice| {
                let all = vk::QueueFlags::GRAPHICS | vk::QueueFlags::COMPUTE | vk::QueueFlags::TRANSFER;
                let l = instance.get_physical_device_queue_family_properties(p);
                if l.is_empty() && std::env::var_os("GPU_DEVICE").is_some() { vec![vk::QueueFamilyProperties { queue_flags: all, queue_count: 1, ..Default::default() }] } else { l }
            };
            for p in err("devices", instance.enumerate_physical_devices())? {
                let props = instance.get_physical_device_properties(p);
                let name = props.device_name_as_c_str().unwrap_or(c"?").to_string_lossy().into_owned();
                let wanted = std::env::var("GPU_DEVICE").is_ok_and(|v| name.to_lowercase().contains(&v.to_lowercase()));
                if props.api_version < vk::API_VERSION_1_3 {
                    gpu_log!(0, "{name}: Vulkan {}.{} only", vk::api_version_major(props.api_version), vk::api_version_minor(props.api_version));
                    continue;
                }
                let fam = families_of(p).iter().position(|q| q.queue_flags.contains(vk::QueueFlags::GRAPHICS | vk::QueueFlags::COMPUTE));
                let Some(fam) = fam else { continue };
                let score = match props.device_type {
                    vk::PhysicalDeviceType::DISCRETE_GPU => 3,
                    vk::PhysicalDeviceType::INTEGRATED_GPU => 2,
                    vk::PhysicalDeviceType::VIRTUAL_GPU => 1,
                    _ => 0,
                } + if wanted { 100 } else { 0 };
                if best.is_none_or(|b| score > b.0) {
                    best = Some((score, p, fam as u32));
                }
            }
            let (_, pdev, family) = best.ok_or("no graphics device with Vulkan 1.3")?;
            let dev_exts: Vec<vk::ExtensionProperties> = instance.enumerate_device_extension_properties(pdev).unwrap_or_default();
            // (A card its driver only pretends, for its compiler to be tried without one: it tells everything of itself, but has nothing to send work to.)
            let pretended = instance.get_physical_device_queue_family_properties(pdev).is_empty();
            let dhas = |n: &CStr| dev_exts.iter().any(|e| e.extension_name_as_c_str() == Ok(n));
            let mut f_border = vk::PhysicalDeviceCustomBorderColorFeaturesEXT::default();
            let mut f_robust = vk::PhysicalDeviceRobustness2FeaturesEXT::default();
            let mut f_parts = vk::PhysicalDeviceGraphicsPipelineLibraryFeaturesEXT::default();
            let mut f_dynamic = vk::PhysicalDeviceExtendedDynamicState3FeaturesEXT::default();
            let mut f_slopes = vk::PhysicalDeviceComputeShaderDerivativesFeaturesNV::default();
            let mut f_corners = vk::PhysicalDeviceFragmentShaderBarycentricFeaturesKHR::default();
            let mut f_meet = Switch::new(1000434000); // VkPhysicalDeviceShaderMaximalReconvergenceFeaturesKHR
            let mut f_layout = Switch::new(1000527000); // VkPhysicalDeviceUnifiedImageLayoutsFeaturesKHR
            let mut f_pieces = Switch::new(1000483000); // VkPhysicalDevicePipelineBinaryFeaturesKHR
            let mut f_fifth = Switch::new(1000470000); // VkPhysicalDeviceMaintenance5Features
            let mut f_numbers = vk::PhysicalDevicePresentIdFeaturesKHR::default();
            let mut f_waits = vk::PhysicalDevicePresentWaitFeaturesKHR::default();
            let mut f13 = vk::PhysicalDeviceVulkan13Features::default();
            let mut f12 = vk::PhysicalDeviceVulkan12Features::default();
            let mut f11 = vk::PhysicalDeviceVulkan11Features::default();
            let mut f2 = vk::PhysicalDeviceFeatures2::default().push_next(&mut f11).push_next(&mut f12).push_next(&mut f13);
            if dhas(ash::ext::robustness2::NAME) {
                f2 = f2.push_next(&mut f_robust);
            }
            if dhas(ash::ext::custom_border_color::NAME) {
                f2 = f2.push_next(&mut f_border);
            }
            let parts = dhas(ash::ext::graphics_pipeline_library::NAME) && dhas(khr::pipeline_library::NAME) && !without("parts");
            if parts {
                f2 = f2.push_next(&mut f_parts);
            }
            let dynamic = dhas(ash::ext::extended_dynamic_state3::NAME) && !without("dynamic");
            if dynamic {
                f2 = f2.push_next(&mut f_dynamic);
            }
            // (Taken by the upscalers' programs where it is there; the same structure under its first name.)
            const SLOPES: &CStr = c"VK_KHR_compute_shader_derivatives";
            let slopes = dhas(SLOPES);
            if slopes {
                f2 = f2.push_next(&mut f_slopes);
            }
            const RAYS: [&CStr; 3] = [khr::acceleration_structure::NAME, khr::ray_query::NAME, khr::deferred_host_operations::NAME];
            let (mut f_trees, mut f_rays) = (vk::PhysicalDeviceAccelerationStructureFeaturesKHR::default(), vk::PhysicalDeviceRayQueryFeaturesKHR::default());
            let rays = RAYS.iter().all(|n| dhas(n)) && !without("rays");
            if rays {
                f2 = f2.push_next(&mut f_trees).push_next(&mut f_rays);
            }
            let corners = dhas(khr::fragment_shader_barycentric::NAME) && !without("corners");
            if corners {
                f2 = f2.push_next(&mut f_corners);
            }
            let mut f_coarse = vk::PhysicalDeviceFragmentShadingRateFeaturesKHR::default();
            let coarse = dhas(khr::fragment_shading_rate::NAME) && !without("coarse");
            if coarse {
                f2 = f2.push_next(&mut f_coarse);
            }
            let exclusive = has(khr::get_surface_capabilities2::NAME) && dhas(ash::ext::full_screen_exclusive::NAME) && !without("exclusive");
            let present_wait = dhas(khr::present_id::NAME) && dhas(khr::present_wait::NAME) && !without("present_wait");
            let reflexes = present_wait && dhas(ash::nv::low_latency2::NAME) && !without("reflex");
            let mut f_lag = anti_lag::Features::new(false);
            let lag = dhas(anti_lag::NAME) && !without("anti_lag");
            if lag {
                f2 = f2.push_next(&mut f_lag);
            }
            if present_wait {
                f2 = f2.push_next(&mut f_numbers).push_next(&mut f_waits);
            }
            const LOOPS: &CStr = ash::ext::attachment_feedback_loop_layout::NAME;
            const LOOPS_TOLD: &CStr = ash::ext::attachment_feedback_loop_dynamic_state::NAME;
            let (mut f_loops, mut f_told) = (vk::PhysicalDeviceAttachmentFeedbackLoopLayoutFeaturesEXT::default(), vk::PhysicalDeviceAttachmentFeedbackLoopDynamicStateFeaturesEXT::default());
            let loops = dhas(LOOPS) && !without("loops");
            let loops_told = loops && dhas(LOOPS_TOLD) && !without("loops_told");
            if loops {
                f2 = f2.push_next(&mut f_loops);
            }
            if loops_told {
                f2 = f2.push_next(&mut f_told);
            }
            const MEET: &CStr = c"VK_KHR_shader_maximal_reconvergence";
            const LAYOUT: &CStr = c"VK_KHR_unified_image_layouts";
            let (meet, layout) = (dhas(MEET) && !without("reconverge"), dhas(LAYOUT) && !without("layout"));
            // (Structures this version of the bindings doesn't know: put in front of the chain by hand.)
            let mut chain = f2.p_next;
            if meet {
                f_meet.next = chain;
                chain = &raw mut f_meet as *mut _;
            }
            if layout {
                f_layout.next = chain;
                chain = &raw mut f_layout as *mut _;
            }
            const PIECES: &CStr = c"VK_KHR_pipeline_binary";
            const FIFTH: &CStr = c"VK_KHR_maintenance5";
            let pieces = dhas(PIECES) && dhas(FIFTH) && !without("pieces");
            if pieces {
                f_pieces.next = chain;
                f_fifth.next = &raw mut f_pieces as *mut _;
                chain = &raw mut f_fifth as *mut _;
            }
            f2.p_next = chain;
            instance.get_physical_device_features2(pdev, &mut f2);
            let f = f2.features;
            let mut p_float = vk::PhysicalDeviceFloatControlsProperties::default();
            let mut p_driver = vk::PhysicalDeviceDriverProperties::default();
            let mut p_number = vk::PhysicalDeviceIDProperties::default();
            let mut p_coarse = vk::PhysicalDeviceFragmentShadingRatePropertiesKHR::default();
            let mut p_parts = vk::PhysicalDeviceGraphicsPipelineLibraryPropertiesEXT::default();
            let mut p_host = vk::PhysicalDeviceExternalMemoryHostPropertiesEXT::default();
            let mut p_lanes = vk::PhysicalDeviceSubgroupProperties::default();
            let mut p_sizes = vk::PhysicalDeviceSubgroupSizeControlProperties::default();
            let mut p_index = vk::PhysicalDeviceDescriptorIndexingProperties::default();
            let (mut p_piece, mut p_buffer) = (vk::PhysicalDeviceMaintenance3Properties::default(), vk::PhysicalDeviceMaintenance4Properties::default());
            let mut p2 = vk::PhysicalDeviceProperties2::default().push_next(&mut p_float).push_next(&mut p_driver).push_next(&mut p_number).push_next(&mut p_lanes).push_next(&mut p_sizes).push_next(&mut p_index).push_next(&mut p_piece).push_next(&mut p_buffer);
            let host = dhas(ash::ext::external_memory_host::NAME) && !without("import");
            if host {
                p2 = p2.push_next(&mut p_host);
            }
            if parts {
                p2 = p2.push_next(&mut p_parts);
            }
            if coarse {
                p2 = p2.push_next(&mut p_coarse);
            }
            let mut p_trees = vk::PhysicalDeviceAccelerationStructurePropertiesKHR::default();
            if rays {
                p2 = p2.push_next(&mut p_trees);
            }
            let mut p_pieces = PieceFacts { ty: 1000483004, next: p2.p_next, own_cache: 0, controlled: 0, better: 0, ready_made: 0, packed: 0 };
            if pieces {
                p2.p_next = &raw mut p_pieces as *mut _;
            }
            instance.get_physical_device_properties2(pdev, &mut p2);
            // (Which card and driver kept pieces hold for.)
            let p = &p2.properties;
            let holds_for = [&p.vendor_id.to_le_bytes()[..], &p.device_id.to_le_bytes(), &p.driver_version.to_le_bytes(), &p.pipeline_cache_uuid].concat();
            let holds_for = format!("{:016x}", holds_for.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ *b as u64).wrapping_mul(0x100_0000_01b3)));
            // (A driver that would rather keep them itself does.)
            let pieces = pieces && f_pieces.on != 0 && f_fifth.on != 0 && p_pieces.better == 0;
            let (limits, vendor) = (p2.properties.limits, p2.properties.vendor_id);
            let empty_reads = p2.properties.sparse_properties.residency_non_resident_strict != 0;
            let name = p2.properties.device_name_as_c_str().unwrap_or(c"?").to_string_lossy().into_owned();
            let missing: Vec<&str> = [
                ("dynamic rendering", f13.dynamic_rendering),
                ("synchronization2", f13.synchronization2),
                ("descriptor indexing", f12.descriptor_indexing),
                ("partially bound descriptors", f12.descriptor_binding_partially_bound),
                ("runtime descriptor arrays", f12.runtime_descriptor_array),
                ("updates after binding", f12.descriptor_binding_sampled_image_update_after_bind & f12.descriptor_binding_storage_image_update_after_bind & f12.descriptor_binding_update_unused_while_pending),
                ("addresses of buffers", f12.buffer_device_address),
                ("timeline semaphores", f12.timeline_semaphore),
                ("queries reset by the processor", f12.host_query_reset),
                ("independent blending", f.independent_blend),
                ("indirect draws that begin at any instance", f.draw_indirect_first_instance),
                ("the base instance in programs", f11.shader_draw_parameters),
                ("block-compressed textures", f.texture_compression_bc),
                ("writes to images of any format", f.shader_storage_image_write_without_format),
                ("reads of written images of any format", f.shader_storage_image_read_without_format),
                ("64-bit integers in shaders", f.shader_int64),
                ("clip distances", f.shader_clip_distance),
                ("uniform buffers given with each draw", dhas(khr::push_descriptor::NAME) as u32),
            ]
            .iter()
            .filter(|x| x.1 == vk::FALSE)
            .map(|x| x.0)
            .collect();
            if !missing.is_empty() {
                return Err(format!("{name} lacks: {}", missing.join(", ")));
            }
            let mem_props = instance.get_physical_device_memory_properties(pdev);
            let direct = mem_props.memory_types_as_slice().iter().filter(|t| t.property_flags.contains(vk::MemoryPropertyFlags::DEVICE_LOCAL | vk::MemoryPropertyFlags::HOST_VISIBLE)).map(|t| mem_props.memory_heaps[t.heap_index as usize].size).max().unwrap_or(0);
            let robust = f_robust.robust_buffer_access2 != 0 && f_robust.null_descriptor != 0 && !without("robust");
            let caps = Caps {
                driver: format!("{} {}", p_driver.driver_name_as_c_str().unwrap_or(c"?").to_string_lossy(), p_driver.driver_info_as_c_str().unwrap_or(c"?").to_string_lossy()),
                name,
                dual_source: f.dual_src_blend != 0 && !without("dual_source"),
                wide_fill: f.fill_mode_non_solid != 0,
                anisotropy: if f.sampler_anisotropy != 0 { limits.max_sampler_anisotropy } else { 1.0 },
                storage_read_any: f.shader_storage_image_read_without_format != 0,
                flush_denormals: p_float.shader_denorm_flush_to_zero_float32 != 0,
                keeps_nan: p_float.shader_signed_zero_inf_nan_preserve_float32 != 0 && !without("nan"),
                custom_border: f_border.custom_border_color_without_format != 0 && f_border.custom_border_colors != 0 && !without("border"),
                robust,
                max_image: limits.max_image_dimension2_d,
                uniform_align: limits.min_uniform_buffer_offset_alignment.max(16),
                storage_align: limits.min_storage_buffer_offset_alignment.max(16),
                direct_memory: if without("direct") { 0 } else { direct },
                largest: p_piece.max_memory_allocation_size.min(p_buffer.max_buffer_size),
                video_memory: mem_props.memory_heaps_as_slice().iter().filter(|h| h.flags.contains(vk::MemoryHeapFlags::DEVICE_LOCAL)).map(|h| h.size).max().unwrap_or(0),
                discrete: instance.get_physical_device_properties(pdev).device_type == vk::PhysicalDeviceType::DISCRETE_GPU,
                timestamps_ns: limits.timestamp_period as f64,
                exact_samples: f.occlusion_query_precise != 0,
                parts: parts && f_parts.graphics_pipeline_library != 0 && p_parts.graphics_pipeline_library_fast_linking != 0 && p_parts.graphics_pipeline_library_independent_interpolation_decoration != 0,
                dynamic_clamp: dynamic && f_dynamic.extended_dynamic_state3_depth_clamp_enable != 0 && f.depth_clamp != 0,
                depth_bounds: f.depth_bounds != 0 && !without("depth_bounds"),
                barycentric: f_corners.fragment_shader_barycentric != 0,
                blends: std::env::var("GPU_BLENDS").map_or(vendor == 0x1002, |v| v != "0"),
                coarse: {
                    let can = f_coarse.pipeline_fragment_shading_rate != 0 && f_coarse.primitive_fragment_shading_rate != 0 && f_coarse.attachment_fragment_shading_rate != 0 && p_coarse.fragment_shading_rate_non_trivial_combiner_ops != 0;
                    let (least, most) = (p_coarse.min_fragment_shading_rate_attachment_texel_size, p_coarse.max_fragment_size);
                    let tile = least.width.max(least.height).max(8);
                    if can && tile <= 16 && most.width.min(most.height) >= 2 { tile } else { 0 }
                },
                number: (p_number.device_luid_valid != 0).then_some(p_number.device_luid),
                lanes: if f13.subgroup_size_control != 0 && p_sizes.required_subgroup_size_stages.contains(vk::ShaderStageFlags::COMPUTE) { (p_sizes.min_subgroup_size, p_sizes.max_subgroup_size) } else { (p_lanes.subgroup_size, p_lanes.subgroup_size) },
                usual_lanes: p_lanes.subgroup_size,
                quads: p_lanes.supported_stages.contains(vk::ShaderStageFlags::FRAGMENT) && p_lanes.supported_operations.contains(vk::SubgroupFeatureFlags::QUAD) && !without("quads"),
                reconverge: f_meet.on != 0,
                group_memory: limits.max_compute_shared_memory_size,
                import: if host { p_host.min_imported_host_pointer_alignment } else { 0 },
                one_layout: f_layout.on != 0,
                loops: loops && f_loops.attachment_feedback_loop_layout != 0,
                loops_told: loops_told && f_loops.attachment_feedback_loop_layout != 0 && f_told.attachment_feedback_loop_dynamic_state != 0,
                sparse: f.sparse_binding != 0
                    && f.sparse_residency_buffer != 0
                    && empty_reads
                    && families_of(pdev)[family as usize].queue_flags.contains(vk::QueueFlags::SPARSE_BINDING)
                    && !without("sparse"),
                // (Intel's: `swapchain`.)
                window_by_card: vendor == 0x8086,
                present_wait: f_numbers.present_id != 0 && f_waits.present_wait != 0,
                reflex: reflexes && f_numbers.present_id != 0 && f_waits.present_wait != 0,
                anti_lag: lag && f_lag.anti_lag != 0 || anti_lag::pretended(),
                rays: rays && f_trees.acceleration_structure != 0 && f_rays.ray_query != 0,
                scratch_align: (p_trees.min_acceleration_structure_scratch_offset_alignment as u64).max(16),
            };
            if std::env::var_os("GPU_DEVICE").is_some() {
                gpu_log!(0, "{caps:?}");
            }
            // (`GPU_ZEROS=1` or `0`: with them or without, to try it.)
            let aliased = caps.sparse && f.sparse_residency_aliased != 0 && !pretended && std::env::var("GPU_ZEROS").map_or(vendor != 0x10DE, |v| v == "1");
            let mut want = vk::PhysicalDeviceFeatures {
                sparse_binding: caps.sparse as u32,
                sparse_residency_buffer: caps.sparse as u32,
                sparse_residency_aliased: aliased as u32,
                draw_indirect_first_instance: f.draw_indirect_first_instance,
                robust_buffer_access: f.robust_buffer_access,
                image_cube_array: f.image_cube_array,
                independent_blend: 1,
                dual_src_blend: f.dual_src_blend,
                multi_draw_indirect: f.multi_draw_indirect,
                depth_clamp: f.depth_clamp,
                depth_bias_clamp: f.depth_bias_clamp,
                fill_mode_non_solid: f.fill_mode_non_solid,
                depth_bounds: f.depth_bounds,
                sampler_anisotropy: f.sampler_anisotropy,
                texture_compression_bc: 1,
                occlusion_query_precise: f.occlusion_query_precise,
                vertex_pipeline_stores_and_atomics: f.vertex_pipeline_stores_and_atomics,
                fragment_stores_and_atomics: f.fragment_stores_and_atomics,
                shader_image_gather_extended: f.shader_image_gather_extended,
                shader_storage_image_read_without_format: f.shader_storage_image_read_without_format,
                shader_storage_image_write_without_format: 1,
                shader_clip_distance: 1,
                shader_int64: 1,
                shader_int16: f.shader_int16,
                ..Default::default()
            };
            let mut w13 = vk::PhysicalDeviceVulkan13Features::default().dynamic_rendering(true).synchronization2(true).maintenance4(f13.maintenance4 != 0).subgroup_size_control(f13.subgroup_size_control != 0).compute_full_subgroups(f13.compute_full_subgroups != 0).shader_demote_to_helper_invocation(f13.shader_demote_to_helper_invocation != 0);
            let mut w12 = vk::PhysicalDeviceVulkan12Features::default()
                .descriptor_indexing(true)
                .descriptor_binding_partially_bound(true)
                .descriptor_binding_update_unused_while_pending(true)
                .buffer_device_address(true)
                .descriptor_binding_sampled_image_update_after_bind(true)
                .descriptor_binding_storage_image_update_after_bind(true)
                .runtime_descriptor_array(true)
                .shader_sampled_image_array_non_uniform_indexing(f12.shader_sampled_image_array_non_uniform_indexing != 0)
                .shader_storage_image_array_non_uniform_indexing(f12.shader_storage_image_array_non_uniform_indexing != 0)
                .timeline_semaphore(true)
                .host_query_reset(true)
                .shader_output_layer(f12.shader_output_layer != 0)
                .draw_indirect_count(f12.draw_indirect_count != 0)
                .sampler_filter_minmax(false);
            let mut w11 = vk::PhysicalDeviceVulkan11Features::default().shader_draw_parameters(f11.shader_draw_parameters != 0);
            let mut w_robust = vk::PhysicalDeviceRobustness2FeaturesEXT::default().robust_buffer_access2(robust).null_descriptor(robust).robust_image_access2(robust && f_robust.robust_image_access2 != 0);
            let mut w_border = vk::PhysicalDeviceCustomBorderColorFeaturesEXT::default().custom_border_colors(caps.custom_border).custom_border_color_without_format(caps.custom_border);
            let mut w_dynamic = vk::PhysicalDeviceExtendedDynamicState3FeaturesEXT::default().extended_dynamic_state3_depth_clamp_enable(true);
            let mut w_parts = vk::PhysicalDeviceGraphicsPipelineLibraryFeaturesEXT::default().graphics_pipeline_library(true);
            let mut names: Vec<*const c_char> = vec![khr::push_descriptor::NAME.as_ptr()];
            // (How much of the card's memory the system leaves this program.)
            let budget = dhas(ash::ext::memory_budget::NAME) && !without("budget");
            if budget {
                names.push(ash::ext::memory_budget::NAME.as_ptr());
            }
            for n in [khr::swapchain::NAME, c"VK_KHR_portability_subset"] {
                if dhas(n) {
                    names.push(n.as_ptr());
                }
            }
            let mut w_mutable = vk::PhysicalDeviceMutableDescriptorTypeFeaturesEXT::default().mutable_descriptor_type(true);
            // (Structures of yes and no: where asked for and offered, taken. `at` and `n`: the first one's offset and how many.)
            let join = |to: *mut u8, from: *const u8, have: *const u8, at: usize, n: usize| {
                for o in (0..n).map(|i| at + 4 * i) {
                    if std::ptr::read_unaligned(from.add(o) as *const u32) != 0 && std::ptr::read_unaligned(have.add(o) as *const u32) != 0 {
                        std::ptr::write_unaligned(to.add(o) as *mut u32, 1);
                    }
                }
            };
            for (ty, p) in extras.map(|e| e.features(instance.handle(), pdev)).unwrap_or_default() {
                let n = |size: usize| (size - 16) / 4;
                match ty {
                    vk::StructureType::PHYSICAL_DEVICE_FEATURES_2 => join(&raw mut want as *mut u8, (p as *const u8).add(16), &raw const f as *const u8, 0, std::mem::size_of::<vk::PhysicalDeviceFeatures>() / 4),
                    vk::StructureType::PHYSICAL_DEVICE_VULKAN_1_1_FEATURES => join(&raw mut w11 as *mut u8, p as *const u8, &raw const f11 as *const u8, 16, n(std::mem::size_of::<vk::PhysicalDeviceVulkan11Features>())),
                    vk::StructureType::PHYSICAL_DEVICE_VULKAN_1_2_FEATURES => join(&raw mut w12 as *mut u8, p as *const u8, &raw const f12 as *const u8, 16, n(std::mem::size_of::<vk::PhysicalDeviceVulkan12Features>())),
                    vk::StructureType::PHYSICAL_DEVICE_VULKAN_1_3_FEATURES => join(&raw mut w13 as *mut u8, p as *const u8, &raw const f13 as *const u8, 16, n(std::mem::size_of::<vk::PhysicalDeviceVulkan13Features>())),
                    _ => {}
                }
            }
            // (A second queue, so that work apart from the frames doesn't wait behind them: of a family for compute alone where
            // there is one, which on some cards is the only kind that runs beside drawing; else of the same family.)
            let families = families_of(pdev);
            let alone = families.iter().position(|q| q.queue_flags.contains(vk::QueueFlags::COMPUTE) && !q.queue_flags.contains(vk::QueueFlags::GRAPHICS) && q.queue_count > 0).map(|i| i as u32);
            let apart_family = if without("apart") { None } else { alone.filter(|_| !without("compute_family")).or((families[family as usize].queue_count >= 2).then_some(family)) };
            let two = apart_family == Some(family);
            // (The game waits for the work apart within its frame, as soon as the next frame begins: that queue comes first.)
            let main_prio = if apart_family.is_some() && !without("priority") { 0.5f32 } else { 1.0 };
            let prio = [main_prio, 1.0f32, 1.0];
            // (One more only to hand pictures to the display, where the family has one to spare: that may wait for the display.)
            let shows = 1 + two as u32;
            let shows = (families[family as usize].queue_count > shows && !without("show_queue")).then_some(shows);
            let mut queues = vec![vk::DeviceQueueCreateInfo::default().queue_family_index(family).queue_priorities(&prio[..1 + two as usize + shows.is_some() as usize])];
            // (A global priority above other programs' was tried, VK_KHR_global_priority: with RivaTuner's layer, which many players
            // have, the loader then fails while the device is made. The priority among this device's queues is enough.)
            // (And one more there, by which memory is put behind buffers: on drawing's queue that stood behind what was being drawn, and what was drawn behind it. From another port of the author's.)
            let binds_too = apart_family.is_some_and(|f| f != family && families[f as usize].queue_count >= 2 && families[f as usize].queue_flags.contains(vk::QueueFlags::SPARSE_BINDING) && !without("bind_queue"));
            if let Some(f) = apart_family.filter(|f| *f != family) {
                queues.push(vk::DeviceQueueCreateInfo::default().queue_family_index(f).queue_priorities(&prio[1..2 + binds_too as usize]));
            }
            // (And a queue that only copies, `copier`.) **On NVIDIA's cards alone**: what it brings was measured there, and nobody here has another maker's card to see that it brings anything on it. The others keep
            // the ways they have had. (`GPU_WITHOUT=copy_queue`: as they have it.)
            let moving = vk::QueueFlags::VIDEO_DECODE_KHR | vk::QueueFlags::VIDEO_ENCODE_KHR | vk::QueueFlags::OPTICAL_FLOW_NV;
            let copier_family = families
                .iter()
                .position(|q| q.queue_flags.contains(vk::QueueFlags::TRANSFER) && !q.queue_flags.intersects(vk::QueueFlags::GRAPHICS | vk::QueueFlags::COMPUTE | moving) && q.queue_count > 0)
                .map(|i| i as u32)
                .filter(|f| p.vendor_id == 0x10de && !pretended && *f != family && Some(*f) != apart_family && !without("copy_queue"));
            if let Some(f) = copier_family {
                queues.push(vk::DeviceQueueCreateInfo::default().queue_family_index(f).queue_priorities(&prio[1..2]));
            }
            let mut info = vk::DeviceCreateInfo::default().queue_create_infos(&queues).enabled_features(&want).push_next(&mut w11).push_next(&mut w12).push_next(&mut w13);
            if robust {
                names.push(ash::ext::robustness2::NAME.as_ptr());
                info = info.push_next(&mut w_robust);
            }
            if caps.parts {
                names.extend([khr::pipeline_library::NAME.as_ptr(), ash::ext::graphics_pipeline_library::NAME.as_ptr()]);
                info = info.push_next(&mut w_parts);
            }
            if caps.dynamic_clamp {
                names.push(ash::ext::extended_dynamic_state3::NAME.as_ptr());
                info = info.push_next(&mut w_dynamic);
            }
            let mut w_slopes = vk::PhysicalDeviceComputeShaderDerivativesFeaturesNV::default().compute_derivative_group_quads(f_slopes.compute_derivative_group_quads != 0).compute_derivative_group_linear(f_slopes.compute_derivative_group_linear != 0);
            if slopes {
                names.push(SLOPES.as_ptr());
                info = info.push_next(&mut w_slopes);
            }
            let mut w_corners = vk::PhysicalDeviceFragmentShaderBarycentricFeaturesKHR::default().fragment_shader_barycentric(true);
            if caps.barycentric {
                names.push(khr::fragment_shader_barycentric::NAME.as_ptr());
                info = info.push_next(&mut w_corners);
            }
            let mut w_coarse = vk::PhysicalDeviceFragmentShadingRateFeaturesKHR::default().pipeline_fragment_shading_rate(true).primitive_fragment_shading_rate(true).attachment_fragment_shading_rate(true);
            if caps.coarse > 0 {
                names.push(khr::fragment_shading_rate::NAME.as_ptr());
                info = info.push_next(&mut w_coarse);
            }
            let mut w_trees = vk::PhysicalDeviceAccelerationStructureFeaturesKHR::default().acceleration_structure(true);
            let mut w_rays = vk::PhysicalDeviceRayQueryFeaturesKHR::default().ray_query(true);
            if caps.rays {
                names.extend(RAYS.map(|n| n.as_ptr()));
                info = info.push_next(&mut w_trees).push_next(&mut w_rays);
            }
            let mut w_loops = vk::PhysicalDeviceAttachmentFeedbackLoopLayoutFeaturesEXT::default().attachment_feedback_loop_layout(true);
            let mut w_told = vk::PhysicalDeviceAttachmentFeedbackLoopDynamicStateFeaturesEXT::default().attachment_feedback_loop_dynamic_state(true);
            if caps.loops {
                names.push(LOOPS.as_ptr());
                info = info.push_next(&mut w_loops);
            }
            if caps.loops_told {
                names.push(LOOPS_TOLD.as_ptr());
                info = info.push_next(&mut w_told);
            }
            if host {
                names.push(ash::ext::external_memory_host::NAME.as_ptr());
            }
            let (mut w_meet, mut w_layout) = (Switch::new(1000434000), Switch::new(1000527000));
            for (on, name, w) in [(caps.reconverge, MEET, &mut w_meet), (caps.one_layout, LAYOUT, &mut w_layout)] {
                if on {
                    names.push(name.as_ptr());
                    w.on = 1;
                    w.next = info.p_next as *mut _;
                    info.p_next = w as *const Switch as *const _;
                }
            }
            // (What the port keeps itself the driver needn't keep a second time, on the disk and in memory.)
            let (mut w_pieces, mut w_fifth, mut w_once) = (Switch::new(1000483000), Switch::new(1000470000), Switch::new(1000483008));
            if pieces {
                names.extend([PIECES.as_ptr(), FIFTH.as_ptr()]);
                for w in [Some(&mut w_pieces), Some(&mut w_fifth), (p_pieces.controlled != 0).then_some(&mut w_once)].into_iter().flatten() {
                    w.on = 1;
                    w.next = info.p_next as *mut _;
                    info.p_next = w as *const Switch as *const _;
                }
            }
            if caps.custom_border {
                names.push(ash::ext::custom_border_color::NAME.as_ptr());
                info = info.push_next(&mut w_border);
            }
            let mut w_numbers = vk::PhysicalDevicePresentIdFeaturesKHR::default().present_id(true);
            let mut w_waits = vk::PhysicalDevicePresentWaitFeaturesKHR::default().present_wait(true);
            if caps.present_wait {
                names.extend([khr::present_id::NAME.as_ptr(), khr::present_wait::NAME.as_ptr()]);
                if caps.reflex {
                    names.push(ash::nv::low_latency2::NAME.as_ptr());
                }
                info = info.push_next(&mut w_numbers).push_next(&mut w_waits);
            }
            if exclusive {
                names.push(ash::ext::full_screen_exclusive::NAME.as_ptr());
            }
            let mut w_lag = anti_lag::Features::new(true);
            if caps.anti_lag && !anti_lag::pretended() {
                names.push(anti_lag::NAME.as_ptr());
                info = info.push_next(&mut w_lag);
            }
            // (Why it was lost, should it be.)
            let miles = dhas(ash::amd::buffer_marker::NAME) && !without("miles") && !pretended;
            if miles {
                names.push(ash::amd::buffer_marker::NAME.as_ptr());
            }
            let faults = dhas(ash::ext::device_fault::NAME);
            let mut w_fault = vk::PhysicalDeviceFaultFeaturesEXT::default().device_fault(true);
            if faults {
                names.push(ash::ext::device_fault::NAME.as_ptr());
                info = info.push_next(&mut w_fault);
            }
            // (The device's times on the system's clock: for measuring how long work waits.)
            let calibrated = dhas(khr::calibrated_timestamps::NAME);
            if calibrated {
                names.push(khr::calibrated_timestamps::NAME.as_ptr());
            }
            // (For development: what the driver made of each program, registers and instructions.)
            let statistics = std::env::var_os("GPU_STATISTICS").is_some() && dhas(khr::pipeline_executable_properties::NAME);
            let mut w_statistics = vk::PhysicalDevicePipelineExecutablePropertiesFeaturesKHR::default().pipeline_executable_info(true);
            if statistics {
                names.push(khr::pipeline_executable_properties::NAME.as_ptr());
                info = info.push_next(&mut w_statistics);
            }
            let points = watch && dhas(ash::nv::device_diagnostic_checkpoints::NAME);
            if points {
                names.push(ash::nv::device_diagnostic_checkpoints::NAME.as_ptr());
            }
            let mut w_places = vk::PhysicalDeviceAddressBindingReportFeaturesEXT::default().report_address_binding(true);
            if watch && dhas(ash::ext::device_address_binding_report::NAME) {
                names.push(ash::ext::device_address_binding_report::NAME.as_ptr());
                info = info.push_next(&mut w_places);
            }
            // (What the vendors' libraries ask for beyond that, where the device has it.)
            let more: Vec<CString> = extras.map(|e| e.device(instance.handle(), pdev)).unwrap_or_default();
            for e in &more {
                if dhas(e) && !names.iter().any(|&p| CStr::from_ptr(p) == e.as_c_str()) {
                    names.push(e.as_ptr());
                }
            }
            if names.iter().any(|&p| CStr::from_ptr(p) == ash::ext::mutable_descriptor_type::NAME) {
                info = info.push_next(&mut w_mutable);
            }
            let mut info = info.enabled_extension_names(&names);
            if pretended {
                info = info.queue_create_infos(&[]);
            }
            asked.set(true);
            let mut made = None;
            let mut make = || made = Some(instance.create_device(pdev, &info, None));
            match extras {
                Some(x) => x.making(&names.iter().map(|&p| CStr::from_ptr(p)).collect::<Vec<_>>(), &mut make),
                None => make(),
            }
            let dev = match made {
                Some(Ok(d)) => d,
                r => {
                    // (What a driver that said no left behind may still be looked at, by it or by another program's layer: Vulkan stays loaded.)
                    std::mem::forget(entry.clone());
                    return Err(r.and_then(Result::err).map_or("device: it wasn't asked for".into(), |e| format!("device: {e}")));
                }
            };
            asked.set(false);
            let queue = if pretended { vk::Queue::null() } else { dev.get_device_queue(family, 0) };
            let shows = shows.filter(|_| !pretended).map(|i| Mutex::new(dev.get_device_queue(family, i)));
            let apart = match apart_family.filter(|_| !pretended) {
                Some(f) => {
                    let mut ty = vk::SemaphoreTypeCreateInfo::default().semaphore_type(vk::SemaphoreType::TIMELINE);
                    let timeline = err("timeline", dev.create_semaphore(&vk::SemaphoreCreateInfo::default().push_next(&mut ty), None))?;
                    let q = dev.get_device_queue(f, if two { 1 } else { 0 });
                    gpu_log!(0, "work apart from the frames on a queue of family {f}{}", if two { " (the same)" } else { ", for compute alone" });
                    Some(Apart { queue: Mutex::new(q), family: f, timeline, submitted: AtomicU64::new(0), finished: AtomicU64::new(0) })
                }
                None => None,
            };
            let copier = match copier_family {
                Some(f) => {
                    let mut ty = vk::SemaphoreTypeCreateInfo::default().semaphore_type(vk::SemaphoreType::TIMELINE);
                    let s = err("timeline", dev.create_semaphore(&vk::SemaphoreCreateInfo::default().push_next(&mut ty), None))?;
                    gpu_log!(0, "copies on a queue of family {f}, for copies alone");
                    Some(copier::Copier::new(dev.get_device_queue(f, 0), f, s))
                }
                None => None,
            };
            let binds_queue = apart_family.filter(|_| binds_too && !pretended).map(|f| Mutex::new(dev.get_device_queue(f, 1)));
            let fault = fault::Fault::new(&instance, &dev, faults, points);
            let miles = miles.then(|| miles::Miles::new(&instance, &dev));
            let mut ty = vk::SemaphoreTypeCreateInfo::default().semaphore_type(vk::SemaphoreType::TIMELINE);
            let timeline = err("timeline", dev.create_semaphore(&vk::SemaphoreCreateInfo::default().push_next(&mut ty), None))?;
            let mut ty = vk::SemaphoreTypeCreateInfo::default().semaphore_type(vk::SemaphoreType::TIMELINE);
            let behind = err("timeline", dev.create_semaphore(&vk::SemaphoreCreateInfo::default().push_next(&mut ty), None))?;
            let table = resources::Table::new(&dev, p_index.max_descriptor_set_update_after_bind_sampled_images.min(p_index.max_descriptor_set_update_after_bind_storage_images).min(p_index.max_per_stage_descriptor_update_after_bind_storage_images).min(p_index.max_per_stage_descriptor_update_after_bind_sampled_images))?;
            let queries = query::Queries::new(&dev)?;
            let draws = layout::draws(&dev)?;
            let calibrated = calibrated.then(|| {
                let domains = khr::calibrated_timestamps::Instance::new(&entry, &instance).get_physical_device_calibrateable_time_domains(pdev).unwrap_or_default();
                (khr::calibrated_timestamps::Device::new(&instance, &dev), domains)
            });
            let executables = statistics.then(|| khr::pipeline_executable_properties::Device::new(&instance, &dev));
            let push = khr::push_descriptor::Device::new(&instance, &dev);
            let layout = layout::all(&dev, table.layout, draws)?;
            let cache = match dev.create_pipeline_cache(&vk::PipelineCacheCreateInfo::default().initial_data(cache), None) {
                Ok(c) => c,
                Err(_) => err("pipeline cache", dev.create_pipeline_cache(&vk::PipelineCacheCreateInfo::default(), None))?,
            };
            gpu_log!(0, "{} ({}), {} MiB, {} MiB written directly, at most {} MiB in one", caps.name, caps.driver, caps.video_memory >> 20, caps.direct_memory >> 20, caps.largest >> 20);
            // (By the names `GPU_WITHOUT` takes: with this line of somebody's log their card's way through the port can be gone on another one.)
            let has = [
                ("parts", caps.parts),
                ("pieces", pieces),
                ("dynamic", caps.dynamic_clamp),
                ("layout", caps.one_layout),
                ("loops", caps.loops),
                ("loops_told", caps.loops_told),
                ("robust", caps.robust),
                ("nan", caps.keeps_nan),
                ("border", caps.custom_border),
                ("dual_source", caps.dual_source),
                ("depth_bounds", caps.depth_bounds),
                ("corners", caps.barycentric),
                ("coarse", caps.coarse > 0),
                ("quads", caps.quads),
                ("reconverge", caps.reconverge),
                ("sparse", caps.sparse),
                ("direct", caps.direct_memory > 0),
                ("apart", apart.is_some()),
                ("show_queue", shows.is_some()),
                ("present_wait", caps.present_wait),
                ("exclusive", exclusive),
                ("budget", budget),
                ("rays", caps.rays),
            ];
            let lacks: Vec<&str> = has.iter().filter(|x| !x.1).map(|x| x.0).collect();
            gpu_log!(0, "the card's lanes {} to {}, usually {}{}; it does without {}", caps.lanes.0, caps.lanes.1, caps.usual_lanes, if caps.blends { ", blends as the console's" } else { "" }, if lacks.is_empty() { "nothing".to_string() } else { lacks.join(",") });
            let (instance_again, device_again) = (instance.clone(), dev.handle());
            let g: &'static Gpu = Box::leak(Box::new(Gpu {
                swap: khr::swapchain::Device::new(&instance, &dev),
                on_screen: caps.present_wait.then(|| khr::present_wait::Device::new(&instance, &dev)),
                reflex: caps.reflex.then(|| reflex::Reflex::new(ash::nv::low_latency2::Device::new(&instance, &dev))),
                anti_lag: if anti_lag::pretended() {
                    Some(anti_lag::stand_in as anti_lag::Update)
                } else {
                    // (SAFETY: the extension's function by its name, with the type the registry gives it.)
                    instance.get_device_proc_addr(dev.handle(), c"vkAntiLagUpdateAMD".as_ptr()).filter(|_| caps.anti_lag).map(|f| std::mem::transmute::<unsafe extern "system" fn(), anti_lag::Update>(f))
                },
                host_memory: if host { instance.get_device_proc_addr(dev.handle(), c"vkGetMemoryHostPointerPropertiesEXT".as_ptr()).map(|f| HostMemory { device: dev.handle(), get: std::mem::transmute::<unsafe extern "system" fn(), vk::PFN_vkGetMemoryHostPointerPropertiesEXT>(f) }) } else { None },
                dynamic: ash::ext::extended_dynamic_state3::Device::new(&instance, &dev),
                loops: ash::ext::attachment_feedback_loop_dynamic_state::Device::new(&instance, &dev),
                trees: khr::acceleration_structure::Device::new(&instance, &dev),
                surface: khr::surface::Instance::new(&entry, &instance),
                debug_dev: (debug.is_some() || labels).then(|| ash::ext::debug_utils::Device::new(&instance, &dev)),
                debug,
                memory: memory::Allocator::new(mem_props, true, caps.direct_memory, budget.then(|| (instance.clone(), pdev))),
                _entry: entry,
                instance,
                pdev,
                dev,
                queue: Mutex::new(queue),
                shows,
                family,
                caps,
                table,
                layout,
                cache,
                queries,
                pieces: if pieces { pieces::Pieces::new(&instance_again, device_again, holds_for.clone()) } else { None },
                same: holds_for,
                exclusive,
                keeper: Default::default(),
                compiling: Default::default(),
                guard: Default::default(),
                timeline,
                submitted: AtomicU64::new(0),
                finished: AtomicU64::new(0),
                apart,
                copier,
                binds_queue,
                garbage: rest::Rest::new(),
                free_commands: Mutex::new(Vec::new()),
                waits: Mutex::new(VecDeque::new()),
                ready_commands: Mutex::new(Vec::new()),
                looks: AtomicU64::new(0),
                for_more: AtomicBool::new(false),
                clean: (Mutex::new(false), Condvar::new()),
                fault,
                miles,
                binds: behind,
                bound: AtomicU64::new(0),
                aliased,
                zeros: std::sync::OnceLock::new(),
                staging: AtomicU64::new(0),
                push,
                executables,
                calibrated,
            }));
            g.begin_miles();
            std::thread::Builder::new().name("cleaner".into()).spawn(move || g.cleaner()).map_err(|e| e.to_string())?;
            Ok(g)
        }
    }

    /// The device as the vendors' libraries want it; for nothing else.
    pub fn raw(&self) -> Raw<'_> {
        Raw { instance: &self.instance, physical: self.pdev, device: &self.dev }
    }

    /// Names this card with this driver, whatever it can keep.
    pub fn same(&self) -> &str {
        &self.same
    }
    /// The pipeline cache, to keep for the next run where the driver gives no pieces (`pieces_hold_for`).
    pub fn cache_data(&self) -> Vec<u8> {
        // SAFETY: the device's own cache. (Intel's driver faulted here on a player's PC as programs were still being compiled into it, in another port of the author's: then it isn't kept.)
        crate::guard::call(|| unsafe { self.dev.get_pipeline_cache_data(self.cache) }).and_then(|r| r.ok()).unwrap_or_default()
    }

    /// How much of the card's memory the system leaves this program, and how much it uses, where the driver tells.
    pub fn memory_budget(&self) -> Option<(u64, u64)> {
        self.memory.card_budget()
    }
    /// How much memory the card has.
    pub fn memory_of_the_card(&self) -> u64 {
        self.memory.card()
    }
    /// What the device's memory in use is made of, for the log.
    pub fn memory_told(&self) -> String {
        self.memory.told()
    }
    /// The number the next submission gets.
    pub fn next_submission(&self) -> u64 {
        self.submitted.load(Acquire) + 1
    }

    /// How far a queue is, by its own count. None: the device is lost. (NVIDIA's driver says then that everything is done, by the highest number there is: whoever waited went on as if nothing had
    /// happened. another port.)
    fn count(&self, timeline: vk::Semaphore) -> Option<u64> {
        // SAFETY: the device's own semaphore.
        match unsafe { self.dev.get_semaphore_counter_value(timeline) } {
            Ok(v) if v != u64::MAX => Some(v),
            Err(e) if e != vk::Result::ERROR_DEVICE_LOST => Some(0),
            _ => {
                self.lost();
                None
            }
        }
    }
    pub fn finished(&self) -> u64 {
        let v = self.count(self.timeline).unwrap_or(0);
        self.finished.fetch_max(v, AcqRel).max(v)
    }

    /// Waits until the device has finished submission `n`. False: it stopped answering.
    pub fn wait(&self, n: u64) -> bool {
        if self.finished.load(Acquire) >= n {
            return true;
        }
        let (s, v) = ([self.timeline], [n]);
        // SAFETY: the device's own semaphore.
        let more = |seconds: u64| unsafe { self.dev.wait_semaphores(&vk::SemaphoreWaitInfo::default().semaphores(&s).values(&v), seconds * 1_000_000_000) };
        let mut r = more(5);
        if r == Err(vk::Result::TIMEOUT) {
            // (After a fault drivers take some seconds to say that the device is lost; only then they say why.)
            gpu_log!(2, "submission {n} takes more than 5 seconds (finished {})", self.finished());
            r = more(10);
        }
        if let Err(e) = r {
            gpu_log!(2, "waiting for submission {n} (finished {}): {e}", self.finished());
            if e == vk::Result::ERROR_DEVICE_LOST {
                self.lost();
            }
            return false;
        }
        // (A lost one has done everything, by its own word.)
        if self.count(self.timeline).is_none() {
            return false;
        }
        self.finished.fetch_max(n, AcqRel);
        true
    }

    /// Waits until the device has nothing to do. Before the program ends.
    ///
    /// Not for good, though: one that stopped answering never comes to rest, and whoever waits for it then never ends. (False: it didn't.)
    pub fn idle(&self) -> bool {
        const MOST: u64 = 4_000_000_000;
        let through = |s: vk::Semaphore, n: u64| {
            let (s, v) = ([s], [n]);
            // SAFETY: the device's own semaphore.
            unsafe { self.dev.wait_semaphores(&vk::SemaphoreWaitInfo::default().semaphores(&s).values(&v), MOST) }.is_ok()
        };
        if !through(self.timeline, self.submitted.load(Acquire)) || self.apart.as_ref().is_some_and(|a| !through(a.timeline, a.submitted.load(Acquire))) || self.copier.as_ref().is_some_and(|c| !through(c.timeline, c.submitted.load(Acquire))) {
            gpu_log!(1, "the device doesn't come to rest: it is left as it is");
            return false;
        }
        // SAFETY: all queues are held (in the order `alone` has them).
        let _binds = self.binds_queue.as_ref().map(|q| q.lock());
        let _apart = self.apart.as_ref().map(|a| a.queue.lock());
        let _copies = self.copier.as_ref().map(|c| c.queue.lock());
        let _shows = self.shows.as_ref().map(|q| q.lock());
        let _ = self.with_queue(|_| unsafe { self.dev.device_wait_idle() });
        true
    }

    /// Whether there is a second queue for work apart from the frames.
    pub fn has_apart(&self) -> bool {
        self.apart.is_some()
    }
    /// Both families, where the second queue is of another: what both use is shared by them.
    pub(crate) fn families(&self) -> Option<[u32; 2]> {
        self.apart.as_ref().filter(|a| a.family != self.family).map(|a| [self.family, a.family])
    }
    /// The families of all queues, each once: for buffers that all of them use (`copied_buffers`).
    pub(crate) fn all_families(&self) -> Vec<u32> {
        let mut l = vec![self.family];
        for f in self.apart.iter().map(|a| a.family).chain(self.copier.iter().map(|c| c.family)) {
            if !l.contains(&f) {
                l.push(f);
            }
        }
        l
    }
    /// Whether the second queue can't do what only drawing queues can (depth and stencil written by copies and clears).
    pub fn apart_compute_only(&self) -> bool {
        self.families().is_some()
    }
    /// The last submission on a queue the device has finished.
    pub fn finished_on(&self, lane: Lane) -> u64 {
        match (lane, &self.apart) {
            (Lane::Apart, Some(a)) => {
                let v = self.count(a.timeline).unwrap_or(0);
                a.finished.fetch_max(v, AcqRel).max(v)
            }
            (Lane::Apart, None) => u64::MAX,
            (Lane::Main, _) => self.finished(),
        }
    }
    /// Waits until the device has finished submission `n` on a queue. False: it stopped answering.
    pub fn wait_on(&self, lane: Lane, n: u64) -> bool {
        let Some(a) = self.apart.as_ref().filter(|_| lane == Lane::Apart) else { return self.wait(n) };
        if a.finished.load(Acquire) >= n {
            return true;
        }
        let (s, v) = ([a.timeline], [n]);
        // SAFETY: the device's own semaphore.
        let r = unsafe { self.dev.wait_semaphores(&vk::SemaphoreWaitInfo::default().semaphores(&s).values(&v), 15_000_000_000) };
        if let Err(e) = r {
            gpu_log!(2, "waiting for submission {n} apart (finished {}): {e}", self.finished_on(Lane::Apart));
            if e == vk::Result::ERROR_DEVICE_LOST {
                self.lost();
            }
            return false;
        }
        if self.count(a.timeline).is_none() {
            return false;
        }
        a.finished.fetch_max(n, AcqRel);
        true
    }
    /// Whether the device finishes submission `n` within so many seconds.
    pub fn done_within(&self, lane: Lane, n: u64, seconds: u64) -> bool {
        if self.finished_on(lane) >= n {
            return true;
        }
        let timeline = self.apart.as_ref().filter(|_| lane == Lane::Apart).map_or(self.timeline, |a| a.timeline);
        let (s, v) = ([timeline], [n]);
        // SAFETY: the device's own semaphore.
        let r = unsafe { self.dev.wait_semaphores(&vk::SemaphoreWaitInfo::default().semaphores(&s).values(&v), seconds * 1_000_000_000) };
        r != Err(vk::Result::TIMEOUT)
    }
    /// The number the next submission on a queue gets.
    pub fn next_on(&self, lane: Lane) -> u64 {
        match (lane, &self.apart) {
            (Lane::Apart, Some(a)) => a.submitted.load(Acquire) + 1,
            _ => self.next_submission(),
        }
    }

    /// What was submitted so far, on both queues.
    fn sent(&self) -> [u64; 2] {
        [self.submitted.load(Acquire), self.apart.as_ref().map_or(0, |a| a.submitted.load(Acquire))]
    }
    pub(crate) fn retire(&self, g: Garbage) {
        // (Whoever is about to record something may have found it a moment ago: kept for a few submissions in any case.)
        let [main, apart] = self.sent();
        self.garbage.put(g, [main + 8, if self.apart.is_some() { apart + 8 } else { 0 }]);
    }

    /// Has `f` done (by the cleaner's thread) once nothing recorded until now is still to be sent, and the device is done with all of it.
    pub fn later(&self, f: Box<dyn FnOnce() + Send>) {
        self.retire(Garbage::Call(f));
    }
    /// Has what the device no longer uses freed. Called once a frame.
    pub fn collect(&self) {
        *self.clean.0.lock() = true;
        self.clean.1.notify_one();
    }

    /// The cleaner, a thread of its own: both freeing things and making a recording ready to be used again can take longer than
    /// the threads that draw have.
    fn cleaner(&'static self) {
        loop {
            {
                let mut g = self.clean.0.lock();
                while !std::mem::take(&mut *g) {
                    self.clean.1.wait(&mut g);
                }
            }
            self.make_ready();
            self.free_garbage();
            self.memory.tidy(&self.dev);
            self.memory.ahead(&self.dev);
        }
    }
    /// From now on memory lies ready before it is needed (`memory`), so many blocks of 32 MiB for what is on its way to the card among it. The first of it is taken by a thread of its own, at once.
    pub fn keep_ready(&'static self, blocks: usize) {
        self.memory.keep_ready(blocks);
        let _ = std::thread::Builder::new().name("memory ahead".into()).spawn(move || while self.memory.ahead(&self.dev) {});
    }

    fn free_garbage(&self) {
        let done = [self.finished(), if self.apart.is_some() { self.finished_on(Lane::Apart) } else { 0 }];
        let (over, lost) = self.garbage.due(|| self.sent(), done, std::time::Instant::now());
        if let Some(n) = lost {
            gpu_log!(1, "recording {n} wasn't sent for half a minute: what was let go since doesn't wait for it any longer");
        }
        for g in over {
            // SAFETY: no submission names these any more.
            unsafe {
                match g {
                    Garbage::Image(i, m) => {
                        self.dev.destroy_image(i, None);
                        self.memory.free(&self.dev, m);
                    }
                    Garbage::View(v) => self.dev.destroy_image_view(v, None),
                    Garbage::Slots(first, count) => self.table.free(first, count),
                    Garbage::Buffer(b, m, address, staging) => {
                        self.staging.fetch_sub(staging, Relaxed);
                        self.fault.freed(address);
                        self.dev.destroy_buffer(b, None);
                        self.memory.free(&self.dev, m);
                    }
                    Garbage::Pipeline(p, parts) => {
                        self.dev.destroy_pipeline(p, None);
                        drop(parts);
                    }
                    Garbage::Tree(t) => self.trees.destroy_acceleration_structure(t, None),
                    Garbage::Memory(m) => self.memory.free(&self.dev, m),
                    Garbage::Call(f) => f(),
                }
            }
        }
    }

    /// Bytes in buffers that are copied from and not free again yet.
    pub fn on_the_way(&self) -> u64 {
        self.staging.load(Relaxed)
    }

    /// Video memory in use by this layer and reserved from the device, in bytes.
    pub fn memory_used(&self) -> (u64, u64) {
        self.memory.used()
    }

    pub fn validating(&self) -> bool {
        self.debug.is_some()
    }
}
