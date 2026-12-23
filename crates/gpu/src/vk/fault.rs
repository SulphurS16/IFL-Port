//! What is known when the device is lost: the address its programs reached for, and what lies there or lay there.

use super::{Commands, Gpu};
use crate::gpu_log;
use ash::vk;
use parking_lot::Mutex;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering::*};

/// For development (`GPU_WATCH=1`): the driver tells of everything it gives an address, images too, and of everything it takes it from.
#[derive(Default)]
struct Places {
    there: BTreeMap<u64, (u64, u64, vk::ObjectType)>,
    gone: VecDeque<(u64, u64, u64, vk::ObjectType)>,
    names: HashMap<u64, String>,
}
static PLACES: Mutex<Option<Places>> = Mutex::new(None);

pub(crate) fn watching() -> bool {
    std::env::var_os("GPU_WATCH").is_some()
}
/// What an object is, for the report.
pub(crate) fn name(handle: u64, what: impl FnOnce() -> String) {
    if let Some(p) = PLACES.lock().as_mut() {
        p.names.insert(handle, what());
    }
}
pub(crate) fn watch() {
    *PLACES.lock() = Some(Places::default());
}
pub(crate) unsafe extern "system" fn on_place(_s: vk::DebugUtilsMessageSeverityFlagsEXT, _ty: vk::DebugUtilsMessageTypeFlagsEXT, d: *const vk::DebugUtilsMessengerCallbackDataEXT, _u: *mut std::ffi::c_void) -> vk::Bool32 {
    // SAFETY: the driver's message, valid during the call; every structure of a chain begins with its type and the next one.
    unsafe {
        let mut p = (*d).p_next as *const vk::BaseInStructure;
        while !p.is_null() && (*p).s_type != vk::StructureType::DEVICE_ADDRESS_BINDING_CALLBACK_DATA_EXT {
            p = (*p).p_next;
        }
        if p.is_null() || (*d).object_count == 0 {
            return vk::FALSE;
        }
        let (b, o) = (&*(p as *const vk::DeviceAddressBindingCallbackDataEXT), &*(*d).p_objects);
        if let Some(l) = PLACES.lock().as_mut() {
            if b.binding_type == vk::DeviceAddressBindingTypeEXT::BIND {
                l.there.insert(b.base_address, (b.size, o.object_handle, o.object_type));
            } else if let Some((n, h, t)) = l.there.remove(&b.base_address) {
                l.gone.push_back((b.base_address, n, h, t));
                if l.gone.len() > 20000 {
                    l.gone.pop_front();
                }
            }
        }
    }
    vk::FALSE
}
fn place(a: u64) -> String {
    let l = PLACES.lock();
    let Some(l) = l.as_ref() else { return String::new() };
    let say = |from: u64, n: u64, h: u64, t: vk::ObjectType| format!("{t:?} {h:#x} {} at {from:#x}, {n} bytes", l.names.get(&h).map_or("", |x| x));
    let mut s = String::new();
    for (from, (n, h, t)) in l.there.range(..=a).rev().take(400).filter(|x| a < x.0 + x.1.0).take(3) {
        s += &format!("; there: {}", say(*from, *n, *h, *t));
    }
    for (from, n, h, t) in l.gone.iter().rev().filter(|x| (x.0..x.0 + x.1).contains(&a)).take(4) {
        s += &format!("; gone: {}", say(*from, *n, *h, *t));
    }
    if s.is_empty() {
        let before = l.there.range(..=a).next_back().map_or(String::new(), |(f, (n, h, t))| format!("; before it {}", say(*f, *n, *h, *t)));
        let after = l.there.range(a..).next().map_or(String::new(), |(f, (n, h, t))| format!("; after it {}", say(*f, *n, *h, *t)));
        s = format!("; nothing ever lay there ({} things known){before}{after}", l.there.len());
    }
    s
}

#[derive(Default)]
pub(crate) struct Fault {
    /// Marks the device remembers when it is lost (`GPU_WATCH=1`, and only where a driver has them).
    points: Option<ash::nv::device_diagnostic_checkpoints::Device>,
    get: Option<vk::PFN_vkGetDeviceFaultInfoEXT>,
    /// Buffers with addresses: where, how long, of which kind.
    there: Mutex<BTreeMap<u64, (u64, &'static str)>>,
    gone: Mutex<VecDeque<(u64, u64, &'static str)>>,
    said: AtomicBool,
    /// Whom to call then (`Gpu::when_lost`).
    then: std::sync::OnceLock<fn()>,
}

impl Fault {
    /// `known`: the device tells (`VK_EXT_device_fault`).
    pub fn new(instance: &ash::Instance, dev: &ash::Device, known: bool, points: bool) -> Fault {
        // SAFETY: the extension's own function by its name.
        let get = known.then(|| unsafe { instance.get_device_proc_addr(dev.handle(), c"vkGetDeviceFaultInfoEXT".as_ptr()) }).flatten();
        // SAFETY: the name's own type.
        Fault { get: get.map(|f| unsafe { std::mem::transmute::<unsafe extern "system" fn(), vk::PFN_vkGetDeviceFaultInfoEXT>(f) }), points: points.then(|| ash::nv::device_diagnostic_checkpoints::Device::new(instance, dev)), ..Default::default() }
    }
    pub fn made(&self, address: u64, size: u64, what: &'static str) {
        if address != 0 {
            self.there.lock().insert(address, (size, what));
        }
    }
    pub fn freed(&self, address: u64) {
        if address == 0 {
            return;
        }
        if let Some((size, what)) = self.there.lock().remove(&address) {
            let mut g = self.gone.lock();
            g.push_back((address, size, what));
            if g.len() > 2000 {
                g.pop_front();
            }
        }
    }
    fn what(&self, a: u64) -> String {
        let l = self.there.lock();
        let before = l.range(..=a).next_back().map(|(b, (n, w))| (*b, *n, *w));
        if let Some((b, n, w)) = before.filter(|x| a < x.0 + x.1) {
            return format!("byte {} of a buffer of {n} ({w})", a - b);
        }
        let after = l.range(a..).next().map_or(String::new(), |(b, (n, w))| format!(", {} bytes before one of {n} ({w})", b - a));
        let before = before.map_or("before all buffers".into(), |(b, n, w)| format!("{} bytes behind the end of a buffer of {n} ({w}) at {b:#x}", a - b - n));
        let gone: Vec<String> = self.gone.lock().iter().rev().filter(|x| (x.0..x.0 + x.1).contains(&a)).take(4).map(|x| format!("; was byte {} of one of {} ({})", a - x.0, x.1, x.2)).collect();
        format!("{before}{after}{}", gone.concat())
    }
}

impl Commands {
    /// Leaves a number (not 0) the device remembers if it is lost later on (`Gpu::came_to`).
    pub fn point(&mut self, n: u32) {
        if let Some(p) = &self.gpu().fault.points {
            // SAFETY: recording; the number is no address anybody reads.
            unsafe { p.cmd_set_checkpoint(self.raw(), n as usize as *const _) };
        }
    }
}

impl Gpu {
    /// The last numbers (`Commands::point`) a lost device had finished and had come to.
    pub fn came_to(&self) -> Option<(u32, u32)> {
        let p = self.fault.points.as_ref()?;
        self.with_queue(|q| {
            // SAFETY: asked of a lost device, as the extension wants it, with room for as many as it says.
            let l = unsafe {
                let mut l = vec![vk::CheckpointDataNV::default(); p.get_queue_checkpoint_data_len(q)];
                p.get_queue_checkpoint_data(q, &mut l);
                l
            };
            let of = |s: vk::PipelineStageFlags| l.iter().filter(|x| x.stage.contains(s)).map(|x| x.p_checkpoint_marker as usize as u32).max();
            gpu_log!(1, "marks: {:?}", l.iter().map(|x| (x.stage, x.p_checkpoint_marker as usize)).collect::<Vec<_>>());
            Some((of(vk::PipelineStageFlags::BOTTOM_OF_PIPE).unwrap_or(0), of(vk::PipelineStageFlags::TOP_OF_PIPE).unwrap_or(0)))
        })
    }
    /// The device is lost: says what it knows of it, once.
    /// What to do once the device is lost: whoever notices it says what is known, then `f` is called on a thread of its own (the one that
    /// notices it may hold a queue). Nothing that waits for the device's work would ever go on by itself.
    pub fn when_lost(&self, f: fn()) {
        let _ = self.fault.then.set(f);
    }
    /// For a test of that: as if it were lost now.
    pub fn as_if_lost(&self) {
        self.lost();
    }
    pub(crate) fn lost(&self) {
        if self.fault.said.swap(true, Relaxed) {
            return;
        }
        self.tell_lost();
        if let Some(f) = self.fault.then.get().copied() {
            let _ = std::thread::Builder::new().name("lost".into()).spawn(f);
        }
    }
    fn tell_lost(&self) {
        let Some(get) = self.fault.get else { return gpu_log!(2, "the device is lost; it doesn't say why") };
        let mut n = vk::DeviceFaultCountsEXT::default();
        // SAFETY: the extension's two-step question, with room for as much as it says.
        unsafe {
            let _ = get(self.dev.handle(), &mut n, std::ptr::null_mut());
            let mut at = vec![vk::DeviceFaultAddressInfoEXT::default(); n.address_info_count as usize];
            let mut own = vec![vk::DeviceFaultVendorInfoEXT::default(); n.vendor_info_count as usize];
            n.vendor_binary_size = 0;
            let mut info = vk::DeviceFaultInfoEXT { p_address_infos: at.as_mut_ptr(), p_vendor_infos: own.as_mut_ptr(), ..Default::default() };
            let _ = get(self.dev.handle(), &mut n, &mut info);
            gpu_log!(2, "the device is lost: {}", std::ffi::CStr::from_ptr(info.description.as_ptr()).to_string_lossy());
            for a in at.iter().take(n.address_info_count as usize) {
                gpu_log!(2, "  {:?} at {:#x} (to {:#x}): {}", a.address_type, a.reported_address, a.address_precision, self.fault.what(a.reported_address) + &place(a.reported_address));
            }
            for v in own.iter().take(n.vendor_info_count as usize) {
                gpu_log!(2, "  {} ({:#x}, {:#x})", std::ffi::CStr::from_ptr(v.description.as_ptr()).to_string_lossy(), v.vendor_fault_code, v.vendor_fault_data);
            }
        }
    }
}
