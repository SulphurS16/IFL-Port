//! Device memory in blocks, handed out in pieces: best fit in an ordered list of holes.

use super::err;
use crate::gpu_log;
use ash::vk;
use parking_lot::Mutex;

const BLOCK: u64 = 128 << 20;
/// The same in the PC's memory, where little is kept for long: what is on its way to the card, and what comes back from there.
const SMALL: u64 = 32 << 20;
/// The same on cards with little memory (`SPARING`), and from how many bytes on a piece lies alone, for images and for plain data.
const SPARED: [(u64, u64); 2] = [(16 << 20, 2 << 20), (32 << 20, 8 << 20)];
/// The card has little memory: small pieces lie in small blocks, large ones alone, so that what goes leaves no holes. (More calls into the driver, which larger cards needn't pay. After the
/// other ports of the author's, and another port: 46 MB empty there instead of 311 after seven places.)
pub static SPARING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// How long a block with nothing in it rests before the system gets it back: a call into the driver for one takes milliseconds, whoever needs memory waits meanwhile, and while it lasts the
/// driver holds up everything else that is asked of it, the display's signals too. (Until 2026-12-24 empty blocks went back at once, and in plain play some were made anew every few seconds.)
const REST: [std::time::Duration; 3] = [std::time::Duration::from_secs(20), std::time::Duration::from_secs(10), std::time::Duration::from_secs(3)];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    /// Fastest for the device.
    Device,
    /// Written by the processor in order, read by the device: in video memory where that can be written directly.
    Upload,
    /// The same, for the device to copy from: never in video memory's directly written part, which is small on many PCs.
    Staging,
    /// Written by the device, read by the processor.
    Readback,
}

#[derive(Clone, Copy, Debug)]
pub struct Memory {
    pub(crate) raw: vk::DeviceMemory,
    pub(crate) offset: u64,
    pub(crate) size: u64,
    pub(crate) ptr: *mut u8,
    block: u32,
}

impl Memory {
    pub(crate) const NONE: Memory = Memory { raw: vk::DeviceMemory::null(), offset: 0, size: 0, ptr: std::ptr::null_mut(), block: u32::MAX };
    /// An allocation of its own, outside the blocks.
    pub(crate) fn own(raw: vk::DeviceMemory, size: u64, ptr: *mut u8) -> Memory {
        Memory { raw, offset: 0, size, ptr, block: u32::MAX - 1 }
    }
}

unsafe impl Send for Memory {}
unsafe impl Sync for Memory {}

/// A piece of memory the processor can write.
#[derive(Clone, Copy, Debug)]
pub struct MappedRange {
    pub ptr: *mut u8,
    pub size: u64,
}

struct Block {
    raw: vk::DeviceMemory,
    size: u64,
    ptr: *mut u8,
    ty: u32,
    /// Images laid out for speed and plain data never share a block.
    linear: bool,
    /// (offset, size), by offset.
    holes: Vec<(u64, u64)>,
    whole: bool,
    /// Nothing has lain in it since then.
    empty: Option<std::time::Instant>,
}

pub(crate) struct Allocator {
    props: vk::PhysicalDeviceMemoryProperties,
    blocks: Mutex<Vec<Option<Block>>>,
    direct: u64,
    /// Buffers may be asked for their addresses.
    addresses: bool,
    used: std::sync::atomic::AtomicU64,
    direct_used: std::sync::atomic::AtomicU64,
    /// Where to ask how much of each heap the system leaves this program and how much it uses (`VK_EXT_memory_budget`). (This and what follows from it: another port of the author's.)
    budget: Option<(ash::Instance, vk::PhysicalDevice)>,
    /// The last answer: when, each heap's budget and use, and what has been taken since.
    #[allow(clippy::type_complexity)]
    seen: Mutex<Option<(std::time::Instant, [u64; vk::MAX_MEMORY_HEAPS], [u64; vk::MAX_MEMORY_HEAPS], u64)>>,
    /// For tests: the system said to leave so much of the card and no more, as to a smaller one (`GPU_BUDGET_MB`); 0: what it says.
    pretended: u64,
    /// Blocks of the card's memory not asked for because of that.
    spilled: std::sync::atomic::AtomicU64,
}

unsafe impl Send for Allocator {}
unsafe impl Sync for Allocator {}

impl Allocator {
    /// Whether this memory lies on the device and the processor writes it directly.
    pub fn direct(&self, m: &Memory) -> bool {
        let blocks = self.blocks.lock();
        let Some(Some(b)) = blocks.get(m.block as usize) else { return false };
        self.props.memory_types[b.ty as usize].property_flags.contains(vk::MemoryPropertyFlags::DEVICE_LOCAL | vk::MemoryPropertyFlags::HOST_VISIBLE)
    }
    pub fn new(props: vk::PhysicalDeviceMemoryProperties, addresses: bool, direct: u64, budget: Option<(ash::Instance, vk::PhysicalDevice)>) -> Allocator {
        let pretended = std::env::var("GPU_BUDGET_MB").ok().and_then(|v| v.trim().parse::<u64>().ok()).map_or(0, |mb| mb << 20);
        if pretended != 0 {
            gpu_log!(0, "what the system leaves of the card taken as {} MiB at most (GPU_BUDGET_MB){}", pretended >> 20, if budget.is_some() { "" } else { ", but the driver tells no budget" });
        }
        Allocator { props, blocks: Mutex::new(Vec::new()), direct, addresses, used: Default::default(), direct_used: Default::default(), budget, seen: Mutex::new(None), pretended, spilled: Default::default() }
    }
    /// How much of a heap the system leaves this program and how much it uses (asked at most four times a second, with what has been taken since): none without the extension, or where the
    /// answer makes no sense.
    fn heap_budget(&self, heap: u32) -> Option<(u64, u64)> {
        let (instance, pdev) = self.budget.as_ref()?;
        let mut seen = self.seen.lock();
        if seen.as_ref().is_none_or(|s| s.0.elapsed().as_millis() >= 250) {
            let mut b = vk::PhysicalDeviceMemoryBudgetPropertiesEXT::default();
            let mut p = vk::PhysicalDeviceMemoryProperties2::default().push_next(&mut b);
            // SAFETY: a plain question about the device the extension was asked for on.
            unsafe { instance.get_physical_device_memory_properties2(*pdev, &mut p) };
            *seen = Some((std::time::Instant::now(), b.heap_budget, b.heap_usage, 0));
        }
        let s = seen.as_ref()?;
        let (mut budget, use_) = (s.1[heap as usize], s.2[heap as usize] + s.3);
        if self.pretended != 0 && self.props.memory_heaps[heap as usize].flags.contains(vk::MemoryHeapFlags::DEVICE_LOCAL) {
            budget = budget.min(self.pretended);
        }
        (budget >= 256 << 20 && budget <= self.props.memory_heaps[heap as usize].size).then_some((budget, use_))
    }
    /// The card's largest heap: what the system leaves this program of it and how much it uses.
    pub fn card_budget(&self) -> Option<(u64, u64)> {
        let heaps = &self.props.memory_heaps[..self.props.memory_heap_count as usize];
        let i = (0..heaps.len()).filter(|&i| heaps[i].flags.contains(vk::MemoryHeapFlags::DEVICE_LOCAL)).max_by_key(|&i| heaps[i].size)?;
        self.heap_budget(i as u32)
    }
    /// How much memory the card has: its largest heap.
    pub fn card(&self) -> u64 {
        let l = self.props.memory_heaps[..self.props.memory_heap_count as usize].iter();
        l.filter(|h| h.flags.contains(vk::MemoryHeapFlags::DEVICE_LOCAL)).map(|h| h.size).max().unwrap_or(0)
    }
    fn on_card(&self, ty: u32) -> bool {
        let t = self.props.memory_types[ty as usize];
        self.props.memory_heaps[t.heap_index as usize].flags.contains(vk::MemoryHeapFlags::DEVICE_LOCAL)
    }
    /// What the blocks hold, for the log: by type, how many, how large, how much of them is given out.
    pub fn told(&self) -> String {
        let mut l: std::collections::BTreeMap<u32, (u32, u64, u64)> = Default::default();
        for b in self.blocks.lock().iter().flatten() {
            let free: u64 = b.holes.iter().map(|h| h.1).sum();
            let x = l.entry(b.ty).or_default();
            *x = (x.0 + 1, x.1 + b.size, x.2 + b.size - free);
        }
        let l: Vec<String> = l.iter().map(|(ty, (n, size, used))| format!("type {ty} ({}) {n} blocks of {} MB, {} given out", if self.on_card(*ty) { "the card's" } else { "the PC's" }, size >> 20, used >> 20)).collect();
        let budget = self.card_budget().map_or(String::new(), |(b, u)| format!("; the system leaves {} MB of the card, {} in use", b >> 20, u >> 20));
        let spilled = self.spilled.load(std::sync::atomic::Ordering::Relaxed);
        format!("{}{budget}{}", l.join("; "), if spilled > 0 { format!("; {spilled} blocks went to the PC's memory instead") } else { String::new() })
    }

    pub fn used(&self) -> (u64, u64) {
        let reserved = self.blocks.lock().iter().flatten().map(|b| b.size).sum();
        (self.used.load(std::sync::atomic::Ordering::Relaxed), reserved)
    }

    /// Memory types fit for a kind, best first.
    fn types(&self, kind: Kind, bits: u32) -> Vec<u32> {
        use vk::MemoryPropertyFlags as F;
        let direct_left = self.direct.saturating_sub(self.direct_used.load(std::sync::atomic::Ordering::Relaxed)) > self.direct / 4;
        let mut l: Vec<(i32, u32)> = self
            .props
            .memory_types_as_slice()
            .iter()
            .enumerate()
            .filter(|(i, _)| bits & 1 << i != 0)
            .filter_map(|(i, t)| {
                let f = t.property_flags;
                let has = |x: F| f.contains(x);
                let s = match kind {
                    Kind::Device => has(F::DEVICE_LOCAL) as i32 * 4 - has(F::HOST_VISIBLE) as i32,
                    Kind::Upload if has(F::HOST_VISIBLE | F::HOST_COHERENT) => (has(F::DEVICE_LOCAL) && direct_left) as i32 * 4 - has(F::HOST_CACHED) as i32 - (has(F::DEVICE_LOCAL) && !direct_left) as i32 * 2,
                    Kind::Staging if has(F::HOST_VISIBLE | F::HOST_COHERENT) => 4 - has(F::DEVICE_LOCAL) as i32 * 4 - has(F::HOST_CACHED) as i32,
                    Kind::Readback if has(F::HOST_VISIBLE | F::HOST_COHERENT) => has(F::HOST_CACHED) as i32 * 4 - has(F::DEVICE_LOCAL) as i32,
                    _ => return None,
                };
                // (Memory for special uses comes after everything else.)
                let odd = (f & !(F::DEVICE_LOCAL | F::HOST_VISIBLE | F::HOST_COHERENT | F::HOST_CACHED)).is_empty();
                Some((if odd { s } else { s - 100 }, i as u32))
            })
            .collect();
        l.sort_by_key(|x| std::cmp::Reverse(x.0));
        l.into_iter().map(|x| x.1).collect()
    }

    /// The kind of memory among `bits` that both sides see at once, cached by the processor if there is a choice.
    pub fn shared_type(&self, bits: u32) -> Option<u32> {
        use vk::MemoryPropertyFlags as F;
        let l = self.props.memory_types_as_slice();
        (0..l.len() as u32).filter(|i| bits >> i & 1 != 0 && l[*i as usize].property_flags.contains(F::HOST_VISIBLE | F::HOST_COHERENT)).max_by_key(|&i| l[i as usize].property_flags.contains(F::HOST_CACHED))
    }

    /// `spill`: it may lie in the PC's memory once what the system leaves of the card is used up (textures, which are only read). What is drawn into stays on the card all the same: at 4K
    /// targets in the PC's memory brought another port of the author's down to a few frames a second.
    pub fn alloc(&self, dev: &ash::Device, req: vk::MemoryRequirements, kind: Kind, linear: bool, spill: bool) -> Result<Memory, String> {
        let types = self.types(kind, req.memory_type_bits);
        for &ty in &types {
            if let Some(m) = self.alloc_from(dev, req, ty, linear, spill)? {
                self.used.fetch_add(m.size, std::sync::atomic::Ordering::Relaxed);
                return Ok(m);
            }
        }
        Err(format!("out of memory for {} bytes ({kind:?})", req.size))
    }

    fn alloc_from(&self, dev: &ash::Device, req: vk::MemoryRequirements, ty: u32, linear: bool, spill: bool) -> Result<Option<Memory>, String> {
        let align = req.alignment.max(1);
        let size = req.size.next_multiple_of(align.min(4096));
        let sparing = self.on_card(ty) && SPARING.load(std::sync::atomic::Ordering::Relaxed);
        let (block, alone) = if !self.on_card(ty) { (SMALL, SMALL / 4 + 1) } else if sparing { SPARED[linear as usize] } else { (BLOCK, BLOCK / 4 + 1) };
        let big = size >= alone;
        let mut blocks = self.blocks.lock();
        if big {
            // One of about that size that rests: the smallest.
            let fits = |x: &Block| x.whole && x.empty.is_some() && x.ty == ty && x.linear == linear && x.size >= size && x.size - size <= size / 4;
            let found = blocks.iter().enumerate().filter_map(|(i, x)| x.as_ref().filter(|x| fits(x)).map(|x| (x.size, i))).min();
            if let Some((_, i)) = found {
                let x = blocks[i].as_mut().unwrap();
                x.empty = None;
                x.holes = if x.size > size { vec![(size, x.size - size)] } else { vec![] };
                return Ok(Some(Memory { raw: x.raw, offset: 0, size, ptr: x.ptr, block: i as u32 }));
            }
        } else {
            // The smallest hole that fits; where holes count, one in the fullest block, so that the others empty.
            let mut best: Option<((u64, u64), usize, usize, u64)> = None;
            for (b, x) in blocks.iter().enumerate() {
                let Some(x) = x else { continue };
                if x.ty != ty || x.linear != linear || x.whole {
                    continue;
                }
                let free = if sparing { x.holes.iter().map(|h| h.1).sum() } else { 0 };
                for (h, &(o, n)) in x.holes.iter().enumerate() {
                    let at = o.next_multiple_of(align);
                    if at + size <= o + n && best.is_none_or(|y| (free, n) < y.0) {
                        best = Some(((free, n), b, h, at));
                    }
                }
            }
            if let Some((_, b, h, at)) = best {
                let x = blocks[b].as_mut().unwrap();
                x.empty = None;
                let (o, n) = x.holes.remove(h);
                let mut i = h;
                if at > o {
                    x.holes.insert(i, (o, at - o));
                    i += 1;
                }
                if at + size < o + n {
                    x.holes.insert(i, (at + size, o + n - at - size));
                }
                return Ok(Some(Memory { raw: x.raw, offset: at, size, ptr: if x.ptr.is_null() { x.ptr } else { x.ptr.wrapping_add(at as usize) }, block: b as u32 }));
            }
        }
        let t = self.props.memory_types[ty as usize];
        let mappable = t.property_flags.contains(vk::MemoryPropertyFlags::HOST_VISIBLE);
        let direct = mappable && t.property_flags.contains(vk::MemoryPropertyFlags::DEVICE_LOCAL);
        let heap = self.props.memory_heaps[t.heap_index as usize].size;
        let bytes = if big { size } else { block.min(heap / 16).max(size) };
        // (From here on without the others waiting: the driver takes its time.)
        drop(blocks);
        // (Beyond what the system leaves this program it would move pieces to and fro while drawing, a stall each time: rather the next type of memory that fits, as if the card were full.)
        let full = || self.heap_budget(t.heap_index).filter(|(budget, use_)| use_ + bytes > budget / 100 * 97);
        if spill && self.on_card(ty) && full().is_some() && (self.give_back(dev, Some(t.heap_index)) == 0 || full().is_some()) && let Some((budget, use_)) = full() {
            if self.spilled.fetch_add(1, std::sync::atomic::Ordering::Relaxed) < 4 {
                gpu_log!(0, "{} MiB of textures go to the PC's memory: {} of the {} MiB the system leaves of the card are in use", bytes >> 20, use_ >> 20, budget >> 20);
            }
            return Ok(None);
        }
        let t0 = std::time::Instant::now();
        // SAFETY: a plain allocation, mapped for its whole life where it can be.
        unsafe {
            let mut flags = vk::MemoryAllocateFlagsInfo::default().flags(vk::MemoryAllocateFlags::DEVICE_ADDRESS);
            let mut info = vk::MemoryAllocateInfo::default().allocation_size(bytes).memory_type_index(ty);
            if linear && self.addresses {
                info = info.push_next(&mut flags);
            }
            let mut r = dev.allocate_memory(&info, None);
            if r.is_err() && self.give_back(dev, Some(t.heap_index)) > 0 {
                r = dev.allocate_memory(&info, None);
            }
            let raw = match r {
                Ok(m) => m,
                Err(e) => {
                    gpu_log!(1, "memory type {ty}: {} MiB refused ({e})", bytes >> 20);
                    return Ok(None);
                }
            };
            let ptr = if mappable { err("map", dev.map_memory(raw, 0, vk::WHOLE_SIZE, vk::MemoryMapFlags::empty()))? as *mut u8 } else { std::ptr::null_mut() };
            if t0.elapsed().as_micros() > 2000 {
                gpu_log!(0, "a block of {} MiB (type {ty}) took {:.1} ms", bytes >> 20, t0.elapsed().as_secs_f64() * 1e3);
            }
            if direct {
                self.direct_used.fetch_add(bytes, std::sync::atomic::Ordering::Relaxed);
            }
            if self.on_card(ty) && let Some(s) = self.seen.lock().as_mut() {
                s.3 += bytes;
            }
            let holes = if bytes > size { vec![(size, bytes - size)] } else { vec![] };
            let block = Block { raw, size: bytes, ptr, ty, linear, holes, whole: big, empty: None };
            let mut blocks = self.blocks.lock();
            let i = match blocks.iter().position(|b| b.is_none()) {
                Some(i) => {
                    blocks[i] = Some(block);
                    i
                }
                None => {
                    blocks.push(Some(block));
                    blocks.len() - 1
                }
            };
            Ok(Some(Memory { raw, offset: 0, size, ptr, block: i as u32 }))
        }
    }

    pub fn free(&self, dev: &ash::Device, m: Memory) {
        if m.block == u32::MAX {
            return;
        }
        if m.block == u32::MAX - 1 {
            // SAFETY: its one buffer is gone.
            unsafe { dev.free_memory(m.raw, None) };
            return;
        }
        self.used.fetch_sub(m.size, std::sync::atomic::Ordering::Relaxed);
        let mut blocks = self.blocks.lock();
        let b = blocks[m.block as usize].as_mut().unwrap();
        let i = b.holes.partition_point(|h| h.0 < m.offset);
        b.holes.insert(i, (m.offset, m.size));
        if i + 1 < b.holes.len() && b.holes[i].0 + b.holes[i].1 == b.holes[i + 1].0 {
            b.holes[i].1 += b.holes[i + 1].1;
            b.holes.remove(i + 1);
        }
        if i > 0 && b.holes[i - 1].0 + b.holes[i - 1].1 == b.holes[i].0 {
            b.holes[i - 1].1 += b.holes[i].1;
            b.holes.remove(i);
        }
        if b.holes == [(0, b.size)] {
            b.empty = Some(std::time::Instant::now());
        }
    }

    /// Gives one block back that has rested long enough (called again and again by the cleaner's thread, which nobody waits for). One of each kind always stays; where the card is nearly
    /// full none of its own rests at all.
    pub fn tidy(&self, dev: &ash::Device) {
        let tight = self.card_budget().is_some_and(|(budget, use_)| use_ > budget / 100 * 70);
        let gone = {
            let mut blocks = self.blocks.lock();
            let long = |x: &Block| {
                let f = self.props.memory_types[x.ty as usize].property_flags;
                let card = self.on_card(x.ty);
                let rest = if card && tight { std::time::Duration::ZERO } else { REST[if !card { 0 } else if f.contains(vk::MemoryPropertyFlags::HOST_VISIBLE) { 2 } else { 1 }] };
                x.empty.is_some_and(|t| t.elapsed() >= rest)
            };
            let spare = |x: &Block| !x.whole && blocks.iter().flatten().filter(|y| y.ty == x.ty && y.linear == x.linear && !y.whole && y.empty.is_some()).count() < 2;
            let found = blocks.iter().position(|b| b.as_ref().is_some_and(|x| long(x) && !spare(x)));
            found.and_then(|i| blocks[i].take())
        };
        if let Some(b) = gone {
            self.drop_block(dev, b);
        }
    }
    /// Gives back every block that rests (on one heap): there is no room for more. How many.
    fn give_back(&self, dev: &ash::Device, heap: Option<u32>) -> usize {
        let l: Vec<Block> = {
            let mut blocks = self.blocks.lock();
            let here = |x: &Block| x.empty.is_some() && heap.is_none_or(|h| self.props.memory_types[x.ty as usize].heap_index == h);
            blocks.iter_mut().filter(|b| b.as_ref().is_some_and(here)).filter_map(|b| b.take()).collect()
        };
        let n = l.len();
        l.into_iter().for_each(|b| self.drop_block(dev, b));
        if n > 0 {
            // (What the system said before no longer holds.)
            *self.seen.lock() = None;
        }
        n
    }
    fn drop_block(&self, dev: &ash::Device, b: Block) {
        let t = self.props.memory_types[b.ty as usize].property_flags;
        if t.contains(vk::MemoryPropertyFlags::DEVICE_LOCAL | vk::MemoryPropertyFlags::HOST_VISIBLE) {
            self.direct_used.fetch_sub(b.size, std::sync::atomic::Ordering::Relaxed);
        }
        // SAFETY: nothing lies in it, and nobody finds it any more.
        unsafe { dev.free_memory(b.raw, None) };
    }
}
