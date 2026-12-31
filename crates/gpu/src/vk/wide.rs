//! A buffer over a whole map of memory of which only the pages in use have memory behind them. Programs may reach for any byte of it:
//! where nothing lies they read zeros.
//!
//! **Zeros behind what is empty** (`Zeros`). Drivers promise that reads where no memory lies give zeros, and NVIDIA's keep it. another port of the author's lost AMD's RX 9070 with the first
//! program that read there (its first players' reports, 2026-12-30). So on other makers' cards one small piece of memory full of zeros stands behind every part that has nothing else, which asks nothing
//! of them but plain reads. (From that port, d873ed6.)

use super::memory::{Kind, Memory};
use super::{Buffer, Garbage, Gpu, err};
use crate::gpu_log;
use ash::vk;
use parking_lot::Mutex;
use std::sync::atomic::Ordering::*;

/// What is needed to put memory behind such a buffer.
pub struct Wide {
    /// Pages are this large.
    pub page: u64,
    bits: u32,
    /// What stands behind its empty parts, where something does.
    nothing: Option<&'static Zeros>,
    /// What lies behind it: where, the memory.
    behind: Mutex<Vec<(u64, Memory)>>,
}

/// How large the piece of zeros is.
const ZEROS: u64 = 16 << 20;
/// Memory full of zeros, and which kind it is.
pub(crate) struct Zeros {
    memory: vk::DeviceMemory,
    ty: u32,
}
/// It behind [from, to) of a buffer, in as many pieces as that takes.
fn zeros(z: &Zeros, from: u64, to: u64) -> impl Iterator<Item = vk::SparseMemoryBind> {
    let m = z.memory;
    (from..to).step_by(ZEROS as usize).map(move |at| vk::SparseMemoryBind::default().resource_offset(at).size((to - at).min(ZEROS)).memory(m))
}

impl Gpu {
    /// The piece of zeros, made when it is first asked for. None: nothing stands behind empty parts (NVIDIA's cards, or the device can't show the same memory in several places).
    fn zeros(&'static self) -> Option<&'static Zeros> {
        let make = || {
            let both = self.families();
            let mut info = vk::BufferCreateInfo::default().size(ZEROS).usage(vk::BufferUsageFlags::TRANSFER_DST | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS);
            if let Some(f) = &both {
                info = info.sharing_mode(vk::SharingMode::CONCURRENT).queue_family_indices(f);
            }
            // SAFETY: plain object creation; the memory is filled before anybody knows of it.
            unsafe {
                let raw = err("a buffer of zeros", self.dev.create_buffer(&info, None))?;
                let ty = self.memory.first_type(Kind::Device, self.dev.get_buffer_memory_requirements(raw).memory_type_bits).ok_or("no kind of memory fits")?;
                let mut flags = vk::MemoryAllocateFlagsInfo::default().flags(vk::MemoryAllocateFlags::DEVICE_ADDRESS);
                let memory = err("memory of zeros", self.dev.allocate_memory(&vk::MemoryAllocateInfo::default().allocation_size(ZEROS).memory_type_index(ty).push_next(&mut flags), None))?;
                err("memory of zeros", self.dev.bind_buffer_memory(raw, memory, 0))?;
                let b = self.made(raw, Memory::NONE, ZEROS, "zeros");
                let mut c = self.commands()?;
                c.fill_buffer(&b, 0, ZEROS, 0);
                let n = self.submit(vec![c.finish()], &[], None)?;
                if !self.wait(n) {
                    return Err("the device doesn't answer".to_string());
                }
                Ok(Zeros { memory, ty })
            }
        };
        self.zeros.get_or_init(|| self.aliased.then(make)?.map_err(|e: String| gpu_log!(1, "nothing stands behind empty parts: {e}")).ok()).as_ref()
    }
    /// Puts memory behind parts of such a buffer, or takes it away. What is submitted from now on waits until that is done.
    fn behind(&self, raw: vk::Buffer, binds: &[vk::SparseMemoryBind]) -> Result<(), String> {
        let buffers = [vk::SparseBufferMemoryBindInfo::default().buffer(raw).binds(binds)];
        self.with_binds(|q| {
            let n = [self.bound.load(Acquire) + 1];
            let s = [self.binds];
            let mut t = vk::TimelineSemaphoreSubmitInfo::default().signal_semaphore_values(&n);
            let info = [vk::BindSparseInfo::default().buffer_binds(&buffers).signal_semaphores(&s).push_next(&mut t)];
            // SAFETY: that queue is held, the buffer and the memory are ours; nobody uses these parts (the caller's word).
            err("memory behind a buffer", unsafe { self.dev.queue_bind_sparse(q, &info, vk::Fence::null()) })?;
            self.bound.store(n[0], Release);
            Ok(())
        })
    }

    /// One without any memory behind it yet (`Caps::sparse`).
    pub fn wide(&'static self, size: u64) -> Result<(Buffer, Wide), String> {
        if !self.caps.sparse {
            return Err("the device can't leave parts of a buffer empty".into());
        }
        use vk::BufferUsageFlags as U;
        let usage = U::TRANSFER_DST | U::TRANSFER_SRC | U::SHADER_DEVICE_ADDRESS | U::STORAGE_BUFFER | U::INDEX_BUFFER | U::UNIFORM_BUFFER | U::INDIRECT_BUFFER;
        let both = self.families();
        let mut flags = vk::BufferCreateFlags::SPARSE_BINDING | vk::BufferCreateFlags::SPARSE_RESIDENCY;
        let nothing = self.zeros();
        if nothing.is_some() {
            flags |= vk::BufferCreateFlags::SPARSE_ALIASED;
        }
        let mut info = vk::BufferCreateInfo::default().size(size).usage(usage).flags(flags);
        if let Some(f) = &both {
            info = info.sharing_mode(vk::SharingMode::CONCURRENT).queue_family_indices(f);
        }
        // SAFETY: plain object creation.
        let (raw, req) = unsafe {
            let raw = err("a buffer with empty parts", self.dev.create_buffer(&info, None))?;
            (raw, self.dev.get_buffer_memory_requirements(raw))
        };
        let fits = |z: &&Zeros| req.memory_type_bits >> z.ty & 1 != 0 && ZEROS.is_multiple_of(req.alignment.max(1));
        if let Some(z) = nothing.filter(fits) {
            let binds: Vec<_> = zeros(z, 0, req.size).collect();
            match self.behind(raw, &binds) {
                Ok(()) => gpu_log!(0, "zeros behind {} MiB with nothing else, in {} places", req.size >> 20, binds.len()),
                Err(e) => gpu_log!(1, "nothing stands behind empty parts: {e}"),
            }
        }
        let nothing = nothing.filter(fits);
        Ok((self.made(raw, Memory::NONE, size, "the map"), Wide { page: req.alignment, bits: req.memory_type_bits, nothing, behind: Mutex::default() }))
    }

    /// Puts memory behind some pages that have none. What is submitted from now on finds it there; what lies in it is anything.
    pub fn back(&'static self, w: &Wide, b: &Buffer, at: u64, size: u64) -> Result<(), String> {
        if !at.is_multiple_of(w.page) || !size.is_multiple_of(w.page) {
            return Err(format!("pages are {} KiB", w.page >> 10));
        }
        let m = self.memory.alloc(&self.dev, vk::MemoryRequirements { size, alignment: w.page, memory_type_bits: w.bits }, Kind::Device, true, false)?;
        // (The memory is new, and nobody uses these pages yet.)
        self.behind(b.raw, &[vk::SparseMemoryBind::default().resource_offset(at).size(size).memory(m.raw).memory_offset(m.offset)])?;
        w.behind.lock().push((at, m));
        Ok(())
    }
    /// Takes the memory from behind a stretch again, as far as it was put there within it: where it was. The caller's word: nothing that was sent or is still to be sent reaches for it before
    /// `back` puts some there again.
    pub fn unback(&'static self, w: &Wide, b: &Buffer, from: u64, to: u64) -> Result<Vec<(u64, u64)>, String> {
        let gone: Vec<(u64, Memory)> = {
            let mut l = w.behind.lock();
            let (gone, stays) = std::mem::take(&mut *l).into_iter().partition(|(at, m)| *at >= from && at + m.size <= to);
            *l = stays;
            gone
        };
        if gone.is_empty() {
            return Ok(Vec::new());
        }
        let mut binds = Vec::new();
        for (at, m) in &gone {
            match w.nothing {
                Some(z) => binds.extend(zeros(z, *at, *at + m.size)),
                None => binds.push(vk::SparseMemoryBind::default().resource_offset(*at).size(m.size)),
            }
        }
        if let Err(e) = self.behind(b.raw, &binds) {
            // (It stays where it was.)
            w.behind.lock().extend(gone);
            return Err(e);
        }
        // (Everything sent from now on waits until that is done; so once some of it is through, the memory is free for others.)
        let places = gone.iter().map(|(at, m)| (*at, m.size)).collect();
        gone.into_iter().for_each(|(_, m)| self.retire(Garbage::Memory(m)));
        Ok(places)
    }
}
