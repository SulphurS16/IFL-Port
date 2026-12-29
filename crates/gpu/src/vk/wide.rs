//! A buffer over a whole map of memory of which only the pages in use have memory behind them. Programs may reach for any byte of it:
//! where nothing lies they read zeros, and what they write there is lost.

use super::memory::{Kind, Memory};
use super::{Buffer, Garbage, Gpu, err};
use ash::vk;
use parking_lot::Mutex;
use std::sync::atomic::Ordering::*;

/// What is needed to put memory behind such a buffer.
pub struct Wide {
    /// Pages are this large.
    pub page: u64,
    bits: u32,
    /// What lies behind it: where, the memory.
    behind: Mutex<Vec<(u64, Memory)>>,
}

impl Gpu {
    /// One without any memory behind it yet (`Caps::sparse`).
    pub fn wide(&'static self, size: u64) -> Result<(Buffer, Wide), String> {
        if !self.caps.sparse {
            return Err("the device can't leave parts of a buffer empty".into());
        }
        use vk::BufferUsageFlags as U;
        let usage = U::TRANSFER_DST | U::TRANSFER_SRC | U::SHADER_DEVICE_ADDRESS | U::STORAGE_BUFFER | U::INDEX_BUFFER | U::UNIFORM_BUFFER | U::INDIRECT_BUFFER;
        let both = self.families();
        let mut info = vk::BufferCreateInfo::default().size(size).usage(usage).flags(vk::BufferCreateFlags::SPARSE_BINDING | vk::BufferCreateFlags::SPARSE_RESIDENCY);
        if let Some(f) = &both {
            info = info.sharing_mode(vk::SharingMode::CONCURRENT).queue_family_indices(f);
        }
        // SAFETY: plain object creation.
        let (raw, req) = unsafe {
            let raw = err("a buffer with empty parts", self.dev.create_buffer(&info, None))?;
            (raw, self.dev.get_buffer_memory_requirements(raw))
        };
        Ok((self.made(raw, Memory::NONE, size, "the map"), Wide { page: req.alignment, bits: req.memory_type_bits, behind: Mutex::default() }))
    }

    /// Puts memory behind some pages that have none. What is submitted from now on finds it there; what lies in it is anything.
    pub fn back(&'static self, w: &Wide, b: &Buffer, at: u64, size: u64) -> Result<(), String> {
        if !at.is_multiple_of(w.page) || !size.is_multiple_of(w.page) {
            return Err(format!("pages are {} KiB", w.page >> 10));
        }
        let m = self.memory.alloc(&self.dev, vk::MemoryRequirements { size, alignment: w.page, memory_type_bits: w.bits }, Kind::Device, true, false)?;
        let binds = [vk::SparseMemoryBind::default().resource_offset(at).size(size).memory(m.raw).memory_offset(m.offset)];
        let buffers = [vk::SparseBufferMemoryBindInfo::default().buffer(b.raw).binds(&binds)];
        self.with_binds(|q| {
            let n = [self.bound.load(Acquire) + 1];
            let s = [self.binds];
            let mut t = vk::TimelineSemaphoreSubmitInfo::default().signal_semaphore_values(&n);
            let info = [vk::BindSparseInfo::default().buffer_binds(&buffers).signal_semaphores(&s).push_next(&mut t)];
            // SAFETY: that queue is held; the memory is new and nobody uses these pages yet.
            err("memory behind a buffer", unsafe { self.dev.queue_bind_sparse(q, &info, vk::Fence::null()) })?;
            self.bound.store(n[0], Release);
            Ok::<_, String>(())
        })?;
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
        let binds: Vec<vk::SparseMemoryBind> = gone.iter().map(|(at, m)| vk::SparseMemoryBind::default().resource_offset(*at).size(m.size)).collect();
        let buffers = [vk::SparseBufferMemoryBindInfo::default().buffer(b.raw).binds(&binds)];
        let r = self.with_binds(|q| {
            let n = [self.bound.load(Acquire) + 1];
            let s = [self.binds];
            let mut t = vk::TimelineSemaphoreSubmitInfo::default().signal_semaphore_values(&n);
            let info = [vk::BindSparseInfo::default().buffer_binds(&buffers).signal_semaphores(&s).push_next(&mut t)];
            // SAFETY: that queue is held; the caller's word.
            err("memory taken from behind a buffer", unsafe { self.dev.queue_bind_sparse(q, &info, vk::Fence::null()) })?;
            self.bound.store(n[0], Release);
            Ok::<_, String>(())
        });
        if let Err(e) = r {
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
