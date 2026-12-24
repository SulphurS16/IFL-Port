//! How far the device has come, told by the device itself into the PC's own memory: what can still be read when it stops, and its driver with it.
//!
//! A recording leaves a number before each of its steps (a pass, runs of a program), which the device writes down once all before it is done. Each number stands for the
//! work behind it, so the last one written names what the device didn't get through. It costs next to nothing and is there wherever a driver has the means
//! (`VK_AMD_buffer_marker`: AMD's, Mesa's, NVIDIA's). `GPU_WITHOUT=miles` leaves it out.

use super::{Buffer, Commands, Gpu, Lane};
use ash::vk;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};

/// So many numbers are remembered: some fifty frames' worth.
const KEPT: usize = 1 << 14;

#[derive(Default)]
struct Mile {
    what: AtomicU64,
    /// The number behind it in the same recording.
    next: AtomicU32,
}
pub(crate) struct Miles {
    write: ash::amd::buffer_marker::Device,
    /// A word for each queue, which the device writes.
    words: OnceLock<Buffer>,
    last: AtomicU32,
    miles: Box<[Mile]>,
}
impl Miles {
    pub fn new(instance: &ash::Instance, dev: &ash::Device) -> Miles {
        Miles { write: ash::amd::buffer_marker::Device::new(instance, dev), words: OnceLock::new(), last: AtomicU32::new(0), miles: (0..KEPT).map(|_| Mile::default()).collect() }
    }
    fn at(&self, n: u32) -> &Mile {
        &self.miles[n as usize % KEPT]
    }
}

impl Gpu {
    /// Once the device is there: where it writes.
    pub(crate) fn begin_miles(&'static self) {
        if let Some(m) = &self.miles
            && let Ok(b) = self.readback_buffer(64)
        {
            // SAFETY: mapped, new, as long.
            unsafe { std::ptr::write_bytes(b.ptr(), 0, 64) };
            let _ = m.words.set(b);
        }
    }
    /// What the device was at last on a queue, and what came behind that in the same recording, by what `Commands::mile` said of it. Asks no driver. None: it isn't known.
    pub fn came(&self, lane: Lane) -> Option<Vec<u64>> {
        let m = self.miles.as_ref()?;
        // SAFETY: mapped as long as the device is there; the device writes whole words.
        let mut n = unsafe { (m.words.get()?.ptr() as *const u32).add(lane as usize).read_volatile() };
        let mut l = Vec::new();
        while n != 0 && l.len() < 8 {
            l.push(m.at(n).what.load(Relaxed));
            n = m.at(n).next.load(Relaxed);
        }
        (!l.is_empty()).then_some(l)
    }
}

impl Commands {
    /// Says what the recording does next: `what` for whoever asks later (a program's hash). Before a pass, not within it.
    pub fn mile(&mut self, what: u64) {
        let gpu = self.gpu();
        let Some((m, words)) = gpu.miles.as_ref().and_then(|m| Some((m, m.words.get()?))) else { return };
        let mut n = 0;
        while n == 0 {
            n = m.last.fetch_add(1, Relaxed).wrapping_add(1);
        }
        m.at(n).what.store(what, Relaxed);
        m.at(n).next.store(0, Relaxed);
        if self.mile != 0 {
            m.at(self.mile).next.store(n, Relaxed);
        }
        self.mile = n;
        // SAFETY: recording; words of the device's own, which nothing else touches.
        unsafe { m.write.cmd_write_buffer_marker(self.raw(), vk::PipelineStageFlags::BOTTOM_OF_PIPE, words.raw, 4 * self.lane as u64, n) };
    }
    /// What was said last is this: a pass's first program is known only within it.
    pub fn mile_is(&mut self, what: u64) {
        if let Some(m) = self.gpu().miles.as_ref().filter(|_| self.mile != 0) {
            m.at(self.mile).what.store(what, Relaxed);
        }
    }
}
