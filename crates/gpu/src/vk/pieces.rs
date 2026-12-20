//! What the driver made of a program, handed out in pieces and taken back in another run (`VK_KHR_pipeline_binary`). Each piece stands for
//! itself, so whoever keeps them can keep each program apart.
//!
//! NVIDIA's driver (621.40) has a trap: after some 870 programs a process begins to pack its pieces with a dictionary it makes for itself,
//! gives that along as one more piece of 2 MB, the same name in every process, and then doesn't take it back in another one: whatever was
//! packed with it is lost to all other processes. (Its older way, `VkPipelineCache`, has the same trouble.) What comes before that can be
//! taken back by anyone. So when a large piece turns up, nothing more is kept in this process; whoever wants to make many programs ahead
//! does it with several processes, one after the other, of `AT_ONCE` each.

use super::{Gpu, err};
use ash::vk;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};

/// Whoever keeps pieces between runs. All keys are the driver's.
pub trait Keeper: Send + Sync {
    /// Which pieces a pipeline is made of; `pipeline` stands for everything that makes it what it is.
    fn of(&self, pipeline: &[u8]) -> Option<Vec<Vec<u8>>>;
    fn piece(&self, key: &[u8]) -> Option<Vec<u8>>;
    fn keep_piece(&self, key: &[u8], data: &[u8]);
    /// After all its pieces.
    fn keep(&self, pipeline: &[u8], pieces: &[Vec<u8>]);
}
/// A piece as large as this is such a dictionary.
const LARGE: usize = 1 << 20;
/// So many programs one process can make and have all of them kept.
pub const AT_ONCE: usize = 600;

// The interface's structures, which the bindings don't know yet, each with its kind in front.
#[repr(C)]
struct Key {
    ty: i32,
    next: *mut c_void,
    size: u32,
    key: [u8; 32],
}
impl Key {
    fn new(of: &[u8]) -> Key {
        let mut key = [0; 32];
        let n = of.len().min(32);
        key[..n].copy_from_slice(&of[..n]);
        Key { ty: 1000483003, next: std::ptr::null_mut(), size: n as u32, key }
    }
    fn bytes(&self) -> Vec<u8> {
        self.key[..self.size.min(32) as usize].to_vec()
    }
}
#[repr(C)]
struct Data {
    size: usize,
    at: *const c_void,
}
#[repr(C)]
struct KeysAndData {
    count: u32,
    keys: *const Key,
    data: *const Data,
}
#[repr(C)]
struct Create {
    ty: i32,
    next: *const c_void,
    from: *const KeysAndData,
    pipeline: vk::Pipeline,
    info: *const c_void,
}
/// `count` handles of pieces: those made, or those a pipeline is made of.
#[repr(C)]
struct Handles {
    ty: i32,
    next: *mut c_void,
    count: u32,
    at: *mut u64,
}
/// A structure that names one thing.
#[repr(C)]
struct One {
    ty: i32,
    next: *mut c_void,
    of: u64,
}
const CREATE: i32 = 1000483001;
const MADE_OF: i32 = 1000483002;
const RELEASE: i32 = 1000483005;
const ASK: i32 = 1000483006;
const FOR_KEY: i32 = 1000483007;
const HANDLES: i32 = 1000483009;
const FLAGS: i32 = 1000470005;
/// The pipeline's pieces will be asked for.
const CAPTURE: u64 = 0x8000_0000;

type Nothing = *const c_void;
pub(crate) struct Pieces {
    device: vk::Device,
    create: unsafe extern "system" fn(vk::Device, *const Create, Nothing, *mut Handles) -> vk::Result,
    destroy: unsafe extern "system" fn(vk::Device, u64, Nothing),
    key: unsafe extern "system" fn(vk::Device, *const One, *mut Key) -> vk::Result,
    data: unsafe extern "system" fn(vk::Device, *const One, *mut Key, *mut usize, *mut c_void) -> vk::Result,
    release: unsafe extern "system" fn(vk::Device, *const One, Nothing) -> vk::Result,
    /// What the driver gives now is of no use to another process.
    over: AtomicBool,
    /// Pipelines made of kept pieces; made anew and kept; kept ones the driver didn't take; made anew and not kept.
    pub counts: [AtomicUsize; 4],
    told: AtomicUsize,
}

impl Pieces {
    /// None: the device wasn't opened with the extension.
    pub fn new(instance: &ash::Instance, device: vk::Device) -> Option<Pieces> {
        // SAFETY: the functions by their names, as the interface's header declares them.
        unsafe {
            let f = |name: &std::ffi::CStr| instance.get_device_proc_addr(device, name.as_ptr());
            Some(Pieces {
                device,
                create: std::mem::transmute::<unsafe extern "system" fn(), _>(f(c"vkCreatePipelineBinariesKHR")?),
                destroy: std::mem::transmute::<unsafe extern "system" fn(), _>(f(c"vkDestroyPipelineBinaryKHR")?),
                key: std::mem::transmute::<unsafe extern "system" fn(), _>(f(c"vkGetPipelineKeyKHR")?),
                data: std::mem::transmute::<unsafe extern "system" fn(), _>(f(c"vkGetPipelineBinaryDataKHR")?),
                release: std::mem::transmute::<unsafe extern "system" fn(), _>(f(c"vkReleaseCapturedPipelineDataKHR")?),
                over: AtomicBool::new(false),
                counts: Default::default(),
                told: AtomicUsize::new(0),
            })
        }
    }
    /// The key of a pipeline by what it is to be made from; null: of the device with its driver as a whole.
    fn key_of(&self, info: *const c_void) -> Option<Vec<u8>> {
        let (one, mut k) = (One { ty: FOR_KEY, next: info as *mut c_void, of: 0 }, Key::new(&[]));
        // SAFETY: the caller's structure of the interface's. (`One`'s last word lies behind what is looked at.)
        let r = unsafe { (self.key)(self.device, if info.is_null() { std::ptr::null() } else { &one }, &mut k) };
        (r == vk::Result::SUCCESS && k.size > 0).then(|| k.bytes())
    }
    /// The handles `create` makes; `known`: how many there will be.
    fn handles(&self, c: &Create, known: Option<usize>) -> Result<Vec<u64>, String> {
        let mut h = Handles { ty: HANDLES, next: std::ptr::null_mut(), count: 0, at: std::ptr::null_mut() };
        // SAFETY: structures of this function's and its caller's.
        unsafe {
            if known.is_none() {
                err("count of pieces", (self.create)(self.device, c, std::ptr::null(), &mut h).result())?;
            }
            let mut l = vec![0u64; known.unwrap_or(h.count as usize)];
            (h.count, h.at) = (l.len() as u32, l.as_mut_ptr());
            let r = (self.create)(self.device, c, std::ptr::null(), &mut h);
            if r != vk::Result::SUCCESS {
                self.drop_all(&l);
                return Err(format!("pieces: {r}"));
            }
            Ok(l)
        }
    }
    fn drop_all(&self, l: &[u64]) {
        // SAFETY: made by `create`, or nothing (which is allowed).
        l.iter().for_each(|h| unsafe { (self.destroy)(self.device, *h, std::ptr::null()) });
    }
    /// The first few times the driver doesn't take what was kept, the log says what it said.
    fn refused(&self, what: &str) {
        if self.told.fetch_add(1, Relaxed) < 6 {
            crate::say(1, &format!("what was kept of a program isn't taken: {what}"));
        }
    }
    /// The driver's handle of a kept piece.
    fn handle(&self, key: &[u8], k: &dyn Keeper) -> Option<u64> {
        let b = k.piece(key)?;
        let (keys, data) = (Key::new(key), Data { size: b.len(), at: b.as_ptr() as *const c_void });
        let one = KeysAndData { count: 1, keys: &keys, data: &data };
        let c = Create { ty: CREATE, next: std::ptr::null(), from: &one, pipeline: vk::Pipeline::null(), info: std::ptr::null() };
        self.handles(&c, Some(1)).inspect_err(|e| self.refused(&format!("a piece of {} bytes: {e}", b.len()))).ok()?.first().copied()
    }
    /// Has a pipeline made of kept pieces. None: they aren't all there, or the driver doesn't take them.
    fn from(&self, keys: &[Vec<u8>], k: &dyn Keeper, make: &dyn Fn(*mut c_void, bool) -> Result<vk::Pipeline, String>) -> Option<vk::Pipeline> {
        let mut h: Vec<u64> = keys.iter().map_while(|key| self.handle(key, k)).collect();
        let mut of = Handles { ty: MADE_OF, next: std::ptr::null_mut(), count: h.len() as u32, at: h.as_mut_ptr() };
        let r = if h.len() == keys.len() { make(&raw mut of as *mut c_void, false).inspect_err(|e| self.refused(e)).ok() } else { None };
        self.drop_all(&h);
        r
    }
    /// Keeps the pieces of a pipeline that was made to give them. False: they are of no use to another process.
    fn give(&self, p: vk::Pipeline, pipeline: &[u8], k: &dyn Keeper) -> Result<bool, String> {
        let h = self.handles(&Create { ty: CREATE, next: std::ptr::null(), from: std::ptr::null(), pipeline: p, info: std::ptr::null() }, None)?;
        // (The sizes of all first.)
        let one = |h: u64, large: &mut bool| -> Result<Vec<u8>, String> {
            let (ask, mut key, mut n) = (One { ty: ASK, next: std::ptr::null_mut(), of: h }, Key::new(&[]), 0usize);
            // SAFETY: the size is asked first.
            unsafe {
                err("size of a piece", (self.data)(self.device, &ask, &mut key, &mut n, std::ptr::null_mut()).result())?;
                *large |= n >= LARGE;
                if !*large {
                    let mut data = vec![0u8; n];
                    err("a piece", (self.data)(self.device, &ask, &mut key, &mut n, data.as_mut_ptr() as *mut c_void).result())?;
                    k.keep_piece(&key.bytes(), &data[..n]);
                }
            }
            Ok(key.bytes())
        };
        let mut large = false;
        let l: Result<Vec<_>, _> = h.iter().map(|h| one(*h, &mut large)).collect();
        self.drop_all(&h);
        // SAFETY: the caller's pipeline.
        let _ = unsafe { (self.release)(self.device, &One { ty: RELEASE, next: std::ptr::null_mut(), of: ash::vk::Handle::as_raw(p) }, std::ptr::null()) };
        let l = l?;
        if !large {
            k.keep(pipeline, &l);
        }
        Ok(!large)
    }
}

impl Gpu {
    /// Names what kept pieces hold for: this device with this driver. None: it doesn't give any, or keeps them better itself.
    pub fn pieces_hold_for(&self) -> Option<String> {
        let k = self.pieces.as_ref()?.key_of(std::ptr::null())?;
        Some(k.iter().map(|b| format!("{b:02x}")).collect())
    }
    /// From now on the pieces of all programs' pipelines go to `k`, and come from there.
    pub fn keep_with(&self, k: Box<dyn Keeper>) {
        let _ = self.keeper.set(k);
    }
    /// Pipelines made of kept pieces; made anew and kept; kept ones the driver didn't take; made anew and not kept.
    pub fn kept_counts(&self) -> [usize; 4] {
        self.pieces.as_ref().map_or([0; 4], |p| [0, 1, 2, 3].map(|i| p.counts[i].load(Relaxed)))
    }
    /// Has a pipeline made, of kept pieces where there are some. `info`: what it is made from; `flags`: its flags; `make` makes it, with
    /// one more structure in front of those that hang on `info` (null: none), and with a cache of the driver's own or not.
    pub(crate) fn kept(&self, info: *const c_void, flags: vk::PipelineCreateFlags, make: &dyn Fn(*mut c_void, bool) -> Result<vk::Pipeline, String>) -> Result<vk::Pipeline, String> {
        let (Some(p), Some(k)) = (&self.pieces, self.keeper.get()) else { return make(std::ptr::null_mut(), true) };
        let Some(key) = p.key_of(info) else { return make(std::ptr::null_mut(), true) };
        if let Some(l) = k.of(&key) {
            if let Some(x) = p.from(&l, &**k, make) {
                p.counts[0].fetch_add(1, Relaxed);
                return Ok(x);
            }
            p.counts[2].fetch_add(1, Relaxed);
        }
        if p.over.load(Relaxed) {
            p.counts[3].fetch_add(1, Relaxed);
            return make(std::ptr::null_mut(), true);
        }
        let mut f = One { ty: FLAGS, next: std::ptr::null_mut(), of: flags.as_raw() as u64 | CAPTURE };
        let x = make(&raw mut f as *mut c_void, false)?;
        let kept = p.give(x, &key, &**k).unwrap_or_else(|e| {
            crate::say(1, &e);
            true
        });
        p.counts[if kept { 1 } else { 3 }].fetch_add(1, Relaxed);
        if !kept && !p.over.swap(true, Relaxed) {
            crate::say(0, "the driver packs programs with a dictionary of this process from now on: no more are kept");
        }
        Ok(x)
    }
}

/// Puts a structure in front of those a structure of the interface's leads to.
///
/// # Safety
/// `extra` is null or a structure of the interface's; `next` is what the other one leads to.
pub(crate) unsafe fn in_front(extra: *mut c_void, next: *const c_void) -> *const c_void {
    if extra.is_null() {
        return next;
    }
    // SAFETY: each such structure begins with its kind and where the next one lies.
    unsafe { (*(extra as *mut vk::BaseInStructure)).p_next = next as *const vk::BaseInStructure };
    extra
}
