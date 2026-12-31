//! Copies on a queue that does nothing else, on engines of the card that draw nothing: what the processor wrote for a frame goes to the card by it while the frame before is still being drawn.
//!
//! What a frame brings along (records of draws, constants, small buffers) is read by the card's programs again and again, so it has to lie in the card's own memory. The processor can write there directly, but only
//! through a window that is 256 MB wide on many PCs, and every program on the card shares it: beside another game there was none of it left, all of that was read across the bus, and the card was a quarter slower.
//! So it is written into the PC's memory and copied from there. Drawing's queue waits for the copies (`Gpu::submit_as`), which are through by then as a rule. (After another port of the author's, 1a80d94, 2026-12-30.)

use super::{Gpu, err};
use crate::Buffer;
use ash::vk;
use parking_lot::Mutex;
use std::sync::atomic::{AtomicU64, Ordering::*};

pub(crate) struct Copier {
    pub(crate) queue: Mutex<vk::Queue>,
    pub(crate) family: u32,
    /// Counts what it was given.
    pub(crate) timeline: vk::Semaphore,
    pub(crate) submitted: AtomicU64,
    /// The last of it drawing's queue waited for.
    pub(crate) waited: AtomicU64,
    /// Recordings, each with the submission it was last part of.
    free: Mutex<Vec<(vk::CommandPool, vk::CommandBuffer, u64)>>,
}
impl Copier {
    pub(crate) fn new(queue: vk::Queue, family: u32, timeline: vk::Semaphore) -> Copier {
        Copier { queue: Mutex::new(queue), family, timeline, submitted: AtomicU64::new(0), waited: AtomicU64::new(0), free: Mutex::new(Vec::new()) }
    }
}

/// Stretches side by side as one, and those with little between them: each is a job of its own for the engine that copies. `most`: so many bytes between two are copied along.
pub fn joined(l: &mut Vec<(u64, u64)>, most: u64) {
    l.sort_unstable();
    let mut n = 0;
    for i in 0..l.len() {
        let x = l[i];
        if n > 0 && x.0 <= l[n - 1].1 + most {
            l[n - 1].1 = l[n - 1].1.max(x.1);
        } else {
            l[n] = x;
            n += 1;
        }
    }
    l.truncate(n);
}

impl Gpu {
    /// Whether there is a queue for copies alone.
    pub fn copies_apart(&self) -> bool {
        self.copier.is_some()
    }
    /// Copies stretches (from, to) of one buffer to the same places of another, both made by `copied_buffers`, on the queue for that. Whatever drawing's queue is given from now on waits for it. Nothing the
    /// device is still at may read there.
    pub fn copy_beside(&self, from: &Buffer, to: &Buffer, l: &[(u64, u64)]) -> Result<u64, String> {
        let c = self.copier.as_ref().ok_or("no queue for copies")?;
        let regions: Vec<_> = l.iter().filter(|x| x.0 < x.1).map(|x| vk::BufferCopy { src_offset: x.0, dst_offset: x.0, size: x.1 - x.0 }).collect();
        if regions.is_empty() {
            return Ok(c.submitted.load(Acquire));
        }
        let done = self.count(c.timeline).unwrap_or(0);
        let free = {
            let mut f = c.free.lock();
            f.iter().position(|x| x.2 <= done).map(|i| f.swap_remove(i))
        };
        // SAFETY: a recording the device is done with, or a new one, of this queue's family; the buffers are shared by all of them.
        unsafe {
            let (pool, cmd) = match free {
                Some((pool, cmd, _)) => {
                    err("reset copies", self.dev.reset_command_pool(pool, vk::CommandPoolResetFlags::empty()))?;
                    (pool, cmd)
                }
                None => {
                    let pool = err("pool of copies", self.dev.create_command_pool(&vk::CommandPoolCreateInfo::default().queue_family_index(c.family).flags(vk::CommandPoolCreateFlags::TRANSIENT), None))?;
                    (pool, err("copies", self.dev.allocate_command_buffers(&vk::CommandBufferAllocateInfo::default().command_pool(pool).command_buffer_count(1)))?[0])
                }
            };
            err("begin copies", self.dev.begin_command_buffer(cmd, &vk::CommandBufferBeginInfo::default().flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT)))?;
            // (A little of what lies between two stretches is copied along, and may come once more with what is copied next: in their order, then.)
            let before = [vk::MemoryBarrier2::default().src_stage_mask(vk::PipelineStageFlags2::ALL_TRANSFER).src_access_mask(vk::AccessFlags2::TRANSFER_WRITE).dst_stage_mask(vk::PipelineStageFlags2::ALL_TRANSFER).dst_access_mask(vk::AccessFlags2::TRANSFER_WRITE)];
            self.dev.cmd_pipeline_barrier2(cmd, &vk::DependencyInfo::default().memory_barriers(&before));
            self.dev.cmd_copy_buffer(cmd, from.raw, to.raw, &regions);
            err("copies", self.dev.end_command_buffer(cmd))?;
            let infos = [vk::CommandBufferSubmitInfo::default().command_buffer(cmd)];
            let q = c.queue.lock();
            let n = c.submitted.load(Acquire) + 1;
            let signals = [vk::SemaphoreSubmitInfo::default().semaphore(c.timeline).value(n).stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS)];
            let r = self.dev.queue_submit2(*q, &[vk::SubmitInfo2::default().command_buffer_infos(&infos).signal_semaphore_infos(&signals)], vk::Fence::null());
            if r == Err(vk::Result::ERROR_DEVICE_LOST) {
                self.lost();
            }
            err("submit copies", r)?;
            c.submitted.store(n, Release);
            drop(q);
            c.free.lock().push((pool, cmd, n));
            Ok(n)
        }
    }
    /// What drawing's queue has to wait for besides: copies it hasn't waited for yet.
    pub(crate) fn after_copies(&self) -> Option<vk::SemaphoreSubmitInfo<'static>> {
        let c = self.copier.as_ref()?;
        let last = c.submitted.load(Acquire);
        (last > c.waited.swap(last, AcqRel)).then(|| vk::SemaphoreSubmitInfo::default().semaphore(c.timeline).value(last).stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS))
    }
}

#[cfg(test)]
mod tests {
    use super::joined;
    #[test]
    fn stretches_side_by_side_are_one() {
        let mut l = vec![(100, 200), (0, 50), (200, 260), (300, 400), (60, 70), (320, 330), (1000, 1001)];
        joined(&mut l, 0);
        assert_eq!(l, [(0, 50), (60, 70), (100, 260), (300, 400), (1000, 1001)]);
        joined(&mut l, 40);
        assert_eq!(l, [(0, 400), (1000, 1001)]);
        let mut none = vec![];
        joined(&mut none, 10);
        assert!(none.is_empty());
    }
}
