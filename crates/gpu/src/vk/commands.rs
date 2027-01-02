//! Recording and submitting. One recording has one thread; different ones are made in parallel.

use super::pipeline::{compare_index, stencil_op};
use super::layout::compare;
use super::resources::{Buffer, Image, View};
use super::{Gpu, Lane, Pipeline, err};
use crate::{Access, Load, RasterState, Rect, Region, Topology, Viewport};
use ash::vk;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering::*};

pub(crate) struct Recorder {
    pub pool: vk::CommandPool,
    pub raw: vk::CommandBuffer,
    /// Begun so that it can be submitted more than once (`Gpu::for_more`).
    pub more: bool,
    /// When it was begun ahead (`Gpu::looks`).
    pub since: u64,
}

/// A recording's number among those begun, until it is sent for the last time or thrown away (`rest`).
struct Begun(&'static Gpu, u64);
impl Begun {
    fn new(g: &'static Gpu) -> Begun {
        Begun(g, g.garbage.begin())
    }
}
impl Drop for Begun {
    fn drop(&mut self) {
        self.0.garbage.end(self.1);
    }
}

pub struct Commands {
    gpu: &'static Gpu,
    begun: Begun,
    r: Option<Recorder>,
    cmd: vk::CommandBuffer,
    images: Vec<vk::ImageMemoryBarrier2<'static>>,
    /// Stages and accesses of memory barriers asked for since the last `barriers`.
    memory: vk::MemoryBarrier2<'static>,
    /// For a queue that can't draw.
    compute_only: bool,
    /// Images with a layout of their own that are out of it just now (`Image::apart`).
    out: Vec<vk::Image>,
    pub(crate) lane: Lane,
    /// What it said last of what it does (`miles`).
    pub(crate) mile: u32,
    /// For the pass begun next: what says how large the blocks are in each tile of it, and how wide a tile is (`rate`).
    rate: Option<(vk::ImageView, u32)>,
}

// SAFETY: a recording moves between threads only as a whole.
unsafe impl Send for Commands {}

/// A finished recording, to submit once; or one that is kept and submitted several times (`keep`, `again`).
pub struct Submission {
    r: Option<Recorder>,
    kept: Option<Arc<Kept>>,
    /// (Of a kept one: `Kept` has it.)
    begun: Option<Begun>,
    gpu: &'static Gpu,
    /// Recorded for a family for compute alone.
    compute_only: bool,
    /// The driver had no memory for it, or it couldn't even be begun: it must not be sent (`Commands::finish`).
    broken: bool,
    /// It needs nothing of what is sent with it (`apart`).
    apart: bool,
    /// Numbers it writes for the processor, by where they go in its memory: who waits for them waits for ever if it isn't sent (`owed`).
    owes: Arc<[(usize, u32)]>,
}
unsafe impl Send for Submission {}

static LEFT_OUT: AtomicU64 = AtomicU64::new(0);
/// How many recordings the driver had no memory for so far.
pub fn left_out() -> u64 {
    LEFT_OUT.load(Relaxed)
}
/// For tests: one in so many counts as one of those (`GPU_BREAK_END=<n>`).
fn breaks() -> bool {
    static EACH: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    static N: AtomicU64 = AtomicU64::new(1);
    let each = *EACH.get_or_init(|| std::env::var("GPU_BREAK_END").ok().and_then(|v| v.trim().parse().ok()).unwrap_or(0));
    each > 0 && N.fetch_add(1, Relaxed).is_multiple_of(each)
}
/// What of a list goes to the card: all of it, or, where a recording is missing, only what needs nothing of the others.
fn goes(l: &[Submission]) -> impl Iterator<Item = &Submission> {
    let broken = broken(l);
    l.iter().filter(move |s| !s.broken && (!broken || s.apart))
}
/// Whether something of what is sent together is missing, so that all of it is left out (but what is `apart`).
pub fn broken(l: &[Submission]) -> bool {
    l.iter().any(|s| s.broken)
}
/// The numbers for the processor that are missing where these don't go to the card: to be written once the card is done with the submission all the same.
pub fn owed(l: &[Submission]) -> Vec<(usize, u32)> {
    l.iter().filter(|s| s.broken || !s.apart).flat_map(|s| s.owes.iter().copied()).collect()
}

impl Drop for Submission {
    fn drop(&mut self) {
        if let Some(r) = self.r.take() {
            self.gpu.free_commands.lock().push((if self.compute_only { Lane::Apart } else { Lane::Main }, 0, r));
        }
    }
}

/// A recording of the main queue's that is submitted more than once: given back when nobody holds it any more.
struct Kept {
    r: Option<Recorder>,
    _begun: Option<Begun>,
    gpu: &'static Gpu,
    /// The last submission it was part of.
    last: AtomicU64,
}
// SAFETY: a finished recording is only handed to the device.
unsafe impl Send for Kept {}
unsafe impl Sync for Kept {}
impl Drop for Kept {
    fn drop(&mut self) {
        if let Some(r) = self.r.take() {
            self.gpu.free_commands.lock().push((Lane::Main, self.last.load(Acquire), r));
        }
    }
}
impl Submission {
    /// Kept, to be submitted several times (`again`); as it is if it wasn't begun for that.
    pub fn keep(mut self) -> Submission {
        match self.r.take() {
            Some(r) if r.more && !self.compute_only => Submission { r: None, kept: Some(Arc::new(Kept { r: Some(r), _begun: self.begun.take(), gpu: self.gpu, last: AtomicU64::new(0) })), begun: None, gpu: self.gpu, compute_only: false, broken: self.broken, apart: self.apart, owes: self.owes.clone() },
            r => {
                self.r = r;
                self
            }
        }
    }
    /// The same recording once more. None: it isn't kept.
    pub fn again(&self) -> Option<Submission> {
        Some(Submission { r: None, kept: Some(self.kept.clone()?), begun: None, gpu: self.gpu, compute_only: false, broken: self.broken, apart: self.apart, owes: self.owes.clone() })
    }
    /// One that couldn't even be begun: what is sent with it is left out as with one the driver had no memory for.
    pub fn missing(gpu: &'static Gpu) -> Submission {
        LEFT_OUT.fetch_add(1, Relaxed);
        Submission { r: None, kept: None, begun: None, gpu, compute_only: false, broken: true, apart: false, owes: Arc::new([]) }
    }
    /// It needs nothing of what is sent with it (new data for the card): it goes also where something of the rest is missing.
    pub fn apart(mut self) -> Submission {
        self.apart = true;
        self
    }
    pub fn owes(mut self, l: Vec<(usize, u32)>) -> Submission {
        self.owes = l.into();
        self
    }
    fn raw(&self) -> vk::CommandBuffer {
        self.r.as_ref().or(self.kept.as_ref().and_then(|k| k.r.as_ref())).expect("a recording").raw
    }
}

/// A set of targets to draw into.
pub struct Pass<'a> {
    pub colors: [Option<(&'a View, Load)>; 8],
    /// The view, what happens to its depth and to its stencil, whether it is only tested against.
    pub depth: Option<(&'a View, Load, Load, bool)>,
    pub width: u32,
    pub height: u32,
    pub layers: u32,
}

/// Stages, accesses and layout of an access. (Every image stays in the general layout but a window's: the programs find
/// textures by themselves, so nobody here knows which ones a draw reads.)
fn of(a: Access) -> (vk::PipelineStageFlags2, vk::AccessFlags2, vk::ImageLayout) {
    use vk::{AccessFlags2 as A, ImageLayout as L, PipelineStageFlags2 as S};
    let shaders = S::PRE_RASTERIZATION_SHADERS | S::FRAGMENT_SHADER | S::COMPUTE_SHADER;
    let tests = S::EARLY_FRAGMENT_TESTS | S::LATE_FRAGMENT_TESTS;
    match a {
        Access::Nothing => (S::NONE, A::NONE, L::UNDEFINED),
        Access::Read => (shaders, A::SHADER_SAMPLED_READ | A::SHADER_STORAGE_READ, L::GENERAL),
        Access::Storage => (shaders, A::SHADER_SAMPLED_READ | A::SHADER_STORAGE_READ | A::SHADER_STORAGE_WRITE, L::GENERAL),
        Access::Color => (S::COLOR_ATTACHMENT_OUTPUT, A::COLOR_ATTACHMENT_READ | A::COLOR_ATTACHMENT_WRITE, L::GENERAL),
        Access::Depth => (tests, A::DEPTH_STENCIL_ATTACHMENT_READ | A::DEPTH_STENCIL_ATTACHMENT_WRITE, L::GENERAL),
        Access::DepthRead => (tests | shaders, A::DEPTH_STENCIL_ATTACHMENT_READ | A::SHADER_SAMPLED_READ, L::GENERAL),
        Access::CopyFrom => (S::ALL_TRANSFER, A::TRANSFER_READ, L::GENERAL),
        Access::CopyTo => (S::ALL_TRANSFER, A::TRANSFER_WRITE, L::GENERAL),
        Access::Present => (S::NONE, A::NONE, L::PRESENT_SRC_KHR),
        Access::Input => (S::INDEX_INPUT | S::DRAW_INDIRECT | shaders, A::INDEX_READ | A::UNIFORM_READ | A::INDIRECT_COMMAND_READ | A::SHADER_STORAGE_READ, L::GENERAL),
        Access::Compute => (
            S::COMPUTE_SHADER | S::ALL_TRANSFER,
            A::SHADER_SAMPLED_READ | A::SHADER_STORAGE_READ | A::SHADER_STORAGE_WRITE | A::UNIFORM_READ | A::TRANSFER_READ | A::TRANSFER_WRITE,
            L::GENERAL,
        ),
        Access::Arguments => (S::DRAW_INDIRECT, A::INDIRECT_COMMAND_READ, L::GENERAL),
        Access::Work => (
            shaders | tests | S::COLOR_ATTACHMENT_OUTPUT | S::INDEX_INPUT | S::ALL_TRANSFER,
            A::SHADER_SAMPLED_READ | A::SHADER_STORAGE_READ | A::SHADER_STORAGE_WRITE | A::UNIFORM_READ | A::INDEX_READ | A::TRANSFER_READ | A::TRANSFER_WRITE
                | A::COLOR_ATTACHMENT_READ | A::COLOR_ATTACHMENT_WRITE | A::DEPTH_STENCIL_ATTACHMENT_READ | A::DEPTH_STENCIL_ATTACHMENT_WRITE,
            L::GENERAL,
        ),
        Access::Host => (S::HOST, A::HOST_READ, L::GENERAL),
        Access::Build => (S::ACCELERATION_STRUCTURE_BUILD_KHR, A::ACCELERATION_STRUCTURE_READ_KHR | A::ACCELERATION_STRUCTURE_WRITE_KHR | A::SHADER_READ, L::GENERAL),
        Access::Trace => (shaders, A::ACCELERATION_STRUCTURE_READ_KHR, L::GENERAL),
        Access::Rate => (S::FRAGMENT_SHADING_RATE_ATTACHMENT_KHR, A::FRAGMENT_SHADING_RATE_ATTACHMENT_READ_KHR, L::GENERAL),
        Access::All => (S::ALL_COMMANDS, A::MEMORY_READ | A::MEMORY_WRITE, L::GENERAL),
    }
}

const WRITES: vk::AccessFlags2 = vk::AccessFlags2::from_raw(
    vk::AccessFlags2::SHADER_STORAGE_WRITE.as_raw() | vk::AccessFlags2::COLOR_ATTACHMENT_WRITE.as_raw() | vk::AccessFlags2::DEPTH_STENCIL_ATTACHMENT_WRITE.as_raw() | vk::AccessFlags2::TRANSFER_WRITE.as_raw() | vk::AccessFlags2::MEMORY_WRITE.as_raw() | vk::AccessFlags2::ACCELERATION_STRUCTURE_WRITE_KHR.as_raw(),
);

fn layers(i: &Image, r: &Region, aspect: vk::ImageAspectFlags) -> vk::ImageSubresourceLayers {
    vk::ImageSubresourceLayers { aspect_mask: aspect & i.aspect, mip_level: r.mip, base_array_layer: r.layer, layer_count: r.layers }
}

impl Gpu {
    /// A new recording.
    pub fn commands(&'static self) -> Result<Commands, String> {
        self.commands_on(Lane::Main)
    }
    /// A new recording for a queue.
    pub fn commands_on(&'static self, lane: Lane) -> Result<Commands, String> {
        if let Some(a) = self.apart.as_ref().filter(|a| lane == Lane::Apart && a.family != self.family) {
            // (Of the second queue's family: its own pools.)
            let done = self.finished_on(Lane::Apart);
            let free = {
                let mut g = self.free_commands.lock();
                g.iter().position(|x| x.0 == Lane::Apart && x.1 <= done).map(|i| g.swap_remove(i).2)
            };
            let r = self.begin_in(free, a.family)?;
            return Ok(Commands { gpu: self, begun: Begun::new(self), cmd: r.raw, r: Some(r), images: Vec::new(), memory: Default::default(), compute_only: true, out: Vec::new(), lane, mile: 0, rate: None });
        }
        // (Those begun ahead before it was asked for recordings to submit more than once are of no use then.)
        let ready = self.ready_commands.lock().pop().and_then(|r| {
            if r.more == self.for_more.load(Relaxed) {
                return Some(r);
            }
            self.free_commands.lock().push((Lane::Main, 0, r));
            None
        });
        let r = match ready {
            Some(r) => r,
            None => {
                let done = [self.finished(), self.finished_on(Lane::Apart)];
                let other = self.families().is_some();
                let free = {
                    let mut g = self.free_commands.lock();
                    g.iter().position(|x| x.1 <= done[x.0 as usize] && !(other && x.0 == Lane::Apart)).map(|i| g.swap_remove(i).2)
                };
                self.begin(free)?
            }
        };
        Ok(Commands { gpu: self, begun: Begun::new(self), cmd: r.raw, r: Some(r), images: Vec::new(), memory: Default::default(), compute_only: false, out: Vec::new(), lane, mile: 0, rate: None })
    }

    /// Begins the recordings the device is done with again, ahead of who needs them.
    pub(crate) fn make_ready(&self) {
        let done = [self.finished(), self.finished_on(Lane::Apart)];
        let other = self.families().is_some();
        let mut free = Vec::new();
        self.free_commands.lock().retain_mut(|x| {
            // (Recordings of the other family are begun again by whoever wants one.)
            let over = x.1 <= done[x.0 as usize] && !(other && x.0 == Lane::Apart);
            if over {
                free.push(Recorder { pool: x.2.pool, raw: x.2.raw, more: false, since: 0 });
            }
            !over
        });
        // (Whoever wants one takes the last. So those nobody has wanted for long stand in front: they go, a few at a time. A driver keeps the memory of a pool's largest recording for good, found in the
        // other ports of the author's: 800 MB there.)
        const IDLE: u64 = 2000;
        let look = self.looks.fetch_add(1, Relaxed);
        let l = free.into_iter().filter_map(|r| self.begin(Some(r)).map_err(|e| crate::say(2, &e)).ok()).map(|r| Recorder { since: look, ..r }).collect::<Vec<_>>();
        let over: Vec<_> = {
            let mut g = self.ready_commands.lock();
            let n = g.iter().take(4).take_while(|r| r.since + IDLE < look).count();
            let over = g.drain(..n).collect();
            g.extend(l);
            over
        };
        for r in over {
            // (First its memory back, then the pool: it waits here begun already. NVIDIA's driver, 621.40, gives the memory of a pool that goes with a recording under way to others while it is still in
            // use: some run of a program elsewhere holds nothing but zeros then, and the device is lost with it. Vulkan allows it. Found and proven in another port of the author's, c1560a0c, which had
            // lost the card eight times in two days by it: `docs/HISTORY.md`, 2026-12-26.)
            // SAFETY: the device is done with it, and nobody else has it.
            unsafe {
                let _ = self.dev.reset_command_pool(r.pool, vk::CommandPoolResetFlags::RELEASE_RESOURCES);
                self.dev.destroy_command_pool(r.pool, None);
            }
        }
    }

    /// A recording begun: one the device is done with, or a new one.
    fn begin(&self, free: Option<Recorder>) -> Result<Recorder, String> {
        self.begin_in(free, self.family)
    }
    fn begin_in(&self, free: Option<Recorder>, family: u32) -> Result<Recorder, String> {
        let more = family == self.family && self.for_more.load(Relaxed);
        // SAFETY: a pool is reset and used only once the device has finished its commands.
        unsafe {
            let mut r = match free {
                Some(r) => {
                    err("reset commands", self.dev.reset_command_pool(r.pool, vk::CommandPoolResetFlags::empty()))?;
                    r
                }
                None => {
                    let pool = err("command pool", self.dev.create_command_pool(&vk::CommandPoolCreateInfo::default().queue_family_index(family).flags(vk::CommandPoolCreateFlags::TRANSIENT), None))?;
                    let raw = err("commands", self.dev.allocate_command_buffers(&vk::CommandBufferAllocateInfo::default().command_pool(pool).command_buffer_count(1)))?[0];
                    Recorder { pool, raw, more, since: 0 }
                }
            };
            r.more = more;
            let usage = if more { vk::CommandBufferUsageFlags::SIMULTANEOUS_USE } else { vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT };
            err("begin commands", self.dev.begin_command_buffer(r.raw, &vk::CommandBufferBeginInfo::default().flags(usage)))?;
            let cmd = r.raw;
            // (A family for compute alone has no drawing.)
            let points: &[vk::PipelineBindPoint] = if family == self.family { &[vk::PipelineBindPoint::GRAPHICS, vk::PipelineBindPoint::COMPUTE] } else { &[vk::PipelineBindPoint::COMPUTE] };
            for p in points {
                self.dev.cmd_bind_descriptor_sets(cmd, *p, self.layout, 0, &[self.table.set], &[]);
            }
            Ok(r)
        }
    }

    /// Submits recordings in order as one; waits for what `wait` names first (an image to draw on), signals what `signal`
    /// names after. Returns the submission's number.
    pub fn submit(&self, l: Vec<Submission>, wait: &[vk::Semaphore], signal: Option<vk::Semaphore>) -> Result<u64, String> {
        self.submit_on(Lane::Main, l, wait, signal, 0)
    }
    /// The same on a queue; first the other queue's submission `after` is waited for (0: none).
    pub fn submit_on(&self, lane: Lane, l: Vec<Submission>, wait: &[vk::Semaphore], signal: Option<vk::Semaphore>, after: u64) -> Result<u64, String> {
        self.submit_as(lane, l, wait, signal, after, None)
    }
    /// The same with a number of the caller's (higher than the last on that queue; numbers between are left out: who waits for one of
    /// those is done with this one).
    pub fn submit_numbered(&self, lane: Lane, l: Vec<Submission>, after: u64, number: u64) -> Result<u64, String> {
        self.submit_as(lane, l, &[], None, after, Some(number))
    }
    fn submit_as(&self, lane: Lane, l: Vec<Submission>, wait: &[vk::Semaphore], signal: Option<vk::Semaphore>, after: u64, number: Option<u64>) -> Result<u64, String> {
        let infos: Vec<_> = goes(&l).map(|s| vk::CommandBufferSubmitInfo::default().command_buffer(s.raw())).collect();
        let mut waits: Vec<_> = wait.iter().map(|&s| vk::SemaphoreSubmitInfo::default().semaphore(s).stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS)).collect();
        let apart = self.apart.as_ref().filter(|_| lane == Lane::Apart);
        let (other, timeline, count) = match (apart, &self.apart) {
            (Some(a), _) => (Some(self.timeline), a.timeline, &a.submitted),
            (None, a) => (a.as_ref().map(|a| a.timeline), self.timeline, &self.submitted),
        };
        if after != 0 && let Some(o) = other {
            waits.push(vk::SemaphoreSubmitInfo::default().semaphore(o).value(after).stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS));
        }
        let q = match apart {
            Some(a) => a.queue.lock(),
            None => self.queue.lock(),
        };
        let n = number.unwrap_or(0).max(count.load(Acquire) + 1);
        // (Memory put behind buffers has to be there.)
        let bound = self.bound.load(Acquire);
        if bound != 0 {
            waits.push(vk::SemaphoreSubmitInfo::default().semaphore(self.binds).value(bound).stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS));
        }
        // (And what was copied for it beside: only drawing's queue reads that.)
        if apart.is_none() {
            waits.extend(self.after_copies());
        }
        let mut signals = vec![vk::SemaphoreSubmitInfo::default().semaphore(timeline).value(n).stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS)];
        if let Some(s) = signal {
            signals.push(vk::SemaphoreSubmitInfo::default().semaphore(s).stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS));
        }
        let info = [vk::SubmitInfo2::default().command_buffer_infos(&infos).wait_semaphore_infos(&waits).signal_semaphore_infos(&signals)];
        // SAFETY: the queue is held; the recordings are finished, and submitted once unless they were begun for more.
        let r = unsafe { self.dev.queue_submit2(*q, &info, vk::Fence::null()) };
        if r == Err(vk::Result::ERROR_DEVICE_LOST) {
            self.lost();
        }
        err("submit", r)?;
        count.store(n, Release);
        drop(q);
        {
            let mut w = self.waits.lock();
            if w.len() >= 64 {
                w.pop_front();
            }
            w.push_back((if apart.is_some() { Lane::Apart } else { Lane::Main }, n, if other.is_some() { after } else { 0 }, bound));
        }
        let lane = if apart.is_some() { Lane::Apart } else { Lane::Main };
        let mut g = self.free_commands.lock();
        let mut kept = Vec::new();
        for mut s in l {
            match s.r.take() {
                Some(r) => g.push((lane, n, r)),
                None => {
                    if let Some(k) = &s.kept {
                        k.last.fetch_max(n, AcqRel);
                    }
                    kept.push(s);
                }
            }
        }
        // (Whoever holds a kept one last gives it back, which takes the same lock.)
        drop(g);
        drop(kept);
        Ok(n)
    }

    /// Whether pictures are handed to the display on a queue of its own, beside the one that draws them.
    pub fn shows_beside(&self) -> bool {
        self.shows.is_some()
    }
    /// The queue pictures are handed to the display on.
    pub(crate) fn with_shows<T>(&self, f: impl FnOnce(vk::Queue) -> T) -> T {
        match &self.shows {
            Some(q) => {
                let q = q.lock();
                f(*q)
            }
            None => self.with_queue(f),
        }
    }
    /// For a library that uses a queue of the device by itself: `f` runs while nobody else uses `q` (one that isn't known here: any of them).
    pub fn alone<T>(&self, q: vk::Queue, f: impl FnOnce() -> T) -> T {
        for l in [Some(&self.queue), self.apart.as_ref().map(|a| &a.queue), self.copier.as_ref().map(|c| &c.queue), self.shows.as_ref(), self.binds_queue.as_ref()].into_iter().flatten() {
            let g = l.lock();
            if *g == q {
                return f();
            }
        }
        let _all = (self.binds_queue.as_ref().map(|q| q.lock()), self.apart.as_ref().map(|a| a.queue.lock()), self.copier.as_ref().map(|c| c.queue.lock()), self.shows.as_ref().map(|q| q.lock()), self.queue.lock());
        f()
    }
    /// The queue memory is put behind buffers by: one of its own where the device has it, so that neither side waits for the other.
    pub(crate) fn with_binds<T>(&self, f: impl FnOnce(vk::Queue) -> T) -> T {
        match &self.binds_queue {
            Some(q) => f(*q.lock()),
            None => self.with_queue(f),
        }
    }
    pub(crate) fn with_queue<T>(&self, f: impl FnOnce(vk::Queue) -> T) -> T {
        let q = self.queue.lock();
        f(*q)
    }
}

impl Commands {
    pub fn finish(mut self) -> Submission {
        self.barriers();
        // SAFETY: the recording was begun by `commands`.
        // (**One the driver had no memory for must not be sent**: it may hold work without what that needs, and the card is lost with it (another port of the author's, 2026-12-25). Nor may the
        // others of its list without it: they go by what it was to make, and the card was lost just as well (another port). So all of it is left out, and the picture before it stays a moment longer.)
        let mut r = unsafe { self.gpu.dev.end_command_buffer(self.cmd) };
        if breaks() {
            r = Err(vk::Result::ERROR_OUT_OF_DEVICE_MEMORY);
        }
        if let Err(e) = r {
            let n = LEFT_OUT.fetch_add(1, Relaxed) + 1;
            if n <= 8 || n.is_power_of_two() {
                crate::say(2, &format!("the driver couldn't finish a recording ({e}): what it belongs to is left out ({n} so far)"));
            }
        }
        Submission { r: self.r.take(), kept: None, begun: Some(self.begun), gpu: self.gpu, compute_only: self.compute_only, broken: r.is_err(), apart: false, owes: Arc::new([]) }
    }

    pub fn gpu(&self) -> &'static Gpu {
        self.gpu
    }
    /// For libraries that record for themselves (`upscale`): they leave other pipelines and tables bound.
    pub fn raw(&self) -> vk::CommandBuffer {
        self.cmd
    }
    /// Runs a compute program of the port's own, with `words` as its constants.
    pub fn compute(&mut self, p: &Pipeline, words: &[u32], x: u32, y: u32, z: u32) {
        self.pipeline(p);
        self.words(0, words);
        self.dispatch(x, y, z);
    }

    /// Lets another maker's library record, outside any pass, after the barriers asked for. Nothing set before holds after it
    /// but the table.
    pub fn lend(&mut self, f: impl FnOnce(vk::CommandBuffer)) {
        self.barriers();
        f(self.cmd);
        let points: &[vk::PipelineBindPoint] = if self.compute_only { &[vk::PipelineBindPoint::COMPUTE] } else { &[vk::PipelineBindPoint::GRAPHICS, vk::PipelineBindPoint::COMPUTE] };
        for &p in points {
            // SAFETY: as when the recording was begun.
            unsafe { self.gpu.dev.cmd_bind_descriptor_sets(self.cmd, p, self.gpu.layout, 0, &[self.gpu.table.set], &[]) };
        }
    }

    // --- Ordering -----------------------------------------------------------------------------------------------------

    /// Asks for an image (all of it) to go from one access to another; `barriers` carries it out.
    pub fn image(&mut self, i: &Image, from: Access, to: Access) {
        // (Two changes of one image have an order only in two barriers. Levels of it, all changed at once, don't meet.)
        if self.images.iter().any(|b| b.image == i.raw && b.subresource_range.level_count == vk::REMAINING_MIP_LEVELS) {
            self.barriers();
        }
        let ((s0, a0, l0), (s1, a1, l1)) = (of(from), of(to));
        // (One with a layout of its own is in that but for writes by programs and copies.)
        let layout = |a: Access, l: vk::ImageLayout| if l == vk::ImageLayout::GENERAL && !matches!(a, Access::Storage | Access::CopyFrom | Access::CopyTo) { i.home } else { l };
        let (l0, l1) = (layout(from, l0), layout(to, l1));
        if i.apart() {
            self.out.retain(|x| *x != i.raw);
            if l1 != i.home {
                self.out.push(i.raw);
            }
        }
        self.images.push(
            vk::ImageMemoryBarrier2::default()
                .src_stage_mask(s0)
                .src_access_mask(a0 & WRITES)
                .dst_stage_mask(s1)
                .dst_access_mask(a1)
                .old_layout(l0)
                .new_layout(l1)
                .image(i.raw)
                .subresource_range(vk::ImageSubresourceRange { aspect_mask: i.aspect, base_mip_level: 0, level_count: vk::REMAINING_MIP_LEVELS, base_array_layer: 0, layer_count: vk::REMAINING_ARRAY_LAYERS }),
        );
    }

    /// An image of a window's, taken to be drawn to: whatever was on it before doesn't matter, but the card may wait for it (`Taken::wait`), so it changes behind that.
    pub fn taken(&mut self, i: &Image) {
        self.image(i, Access::Nothing, Access::Color);
        if let Some(b) = self.images.last_mut() {
            b.src_stage_mask = vk::PipelineStageFlags2::ALL_COMMANDS;
        }
    }

    /// An image goes out of the layout of its own for a copy, if it has one and isn't out already: whether it did, and so has to go back (`home`).
    fn leaves(&mut self, i: &Image, to: Access) -> bool {
        let goes = i.apart() && !self.out.contains(&i.raw);
        if goes {
            self.image(i, Access::All, to);
            self.barriers();
        }
        goes
    }
    fn home(&mut self, i: &Image, left: bool, from: Access) {
        if left {
            self.image(i, from, Access::All);
        }
    }

    /// The same for one mip level of an image.
    pub fn image_mip(&mut self, i: &Image, mip: u32, from: Access, to: Access) {
        if self.images.iter().any(|b| b.image == i.raw && b.subresource_range.base_mip_level == mip) {
            self.barriers();
        }
        self.image(i, from, to);
        let r = &mut self.images.last_mut().unwrap().subresource_range;
        (r.base_mip_level, r.level_count) = (mip, 1);
    }

    /// Asks for the results of one kind of access to buffers to be seen by another.
    pub fn buffers(&mut self, from: Access, to: Access) {
        let ((s0, a0, _), (s1, a1, _)) = (of(from), of(to));
        self.memory.src_stage_mask |= s0;
        self.memory.src_access_mask |= a0 & WRITES;
        self.memory.dst_stage_mask |= s1;
        self.memory.dst_access_mask |= a1;
    }

    pub fn has_barriers(&self) -> bool {
        !self.images.is_empty() || !self.memory.src_stage_mask.is_empty()
    }

    /// Carries out what was asked for. Not within a pass.
    pub fn barriers(&mut self) {
        if !self.has_barriers() {
            return;
        }
        let m = [self.memory];
        let mut d = vk::DependencyInfo::default().image_memory_barriers(&self.images);
        if !self.memory.src_stage_mask.is_empty() {
            d = d.memory_barriers(&m);
        }
        // SAFETY: recording.
        unsafe { self.gpu.dev.cmd_pipeline_barrier2(self.cmd, &d) };
        self.images.clear();
        self.memory = Default::default();
    }

    // --- Passes and state ---------------------------------------------------------------------------------------------

    /// The pass begun next has an image that says how large the blocks of pixels may be its pixel programs run for (`usage::RATE`), one number for each tile so many points wide. Every pipeline in it has to be made for that
    /// (`PipelineDesc::coarse`).
    pub fn rate(&mut self, v: &View, tile: u32) {
        self.rate = Some((v.raw, tile));
    }
    pub fn begin(&mut self, p: &Pass) {
        self.barriers();
        let load = |l: Load| match l {
            Load::Keep => vk::AttachmentLoadOp::LOAD,
            Load::Discard => vk::AttachmentLoadOp::DONT_CARE,
            Load::Clear(_) => vk::AttachmentLoadOp::CLEAR,
        };
        // (What draws of this pass may read while they draw to it.)
        let mut own = super::Switch::new(1000527001); // VkAttachmentFeedbackLoopInfoEXT
        own.on = 1;
        let own = &raw const own as *const std::ffi::c_void;
        let one_layout = self.gpu.caps.one_layout;
        let looped = |v: &View| if one_layout && v.desc.usage & crate::usage::OWN != 0 { own } else { std::ptr::null() };
        let n = p.colors.iter().rposition(|c| c.is_some()).map_or(0, |i| i + 1);
        let colors: Vec<_> = p.colors[..n]
            .iter()
            .map(|c| match c {
                None => vk::RenderingAttachmentInfo::default(),
                Some((v, l)) => {
                    let a = vk::RenderingAttachmentInfo { p_next: looped(v), ..Default::default() }.image_view(v.raw).image_layout(v.home).load_op(load(*l)).store_op(vk::AttachmentStoreOp::STORE);
                    if let Load::Clear(c) = l { a.clear_value(vk::ClearValue { color: vk::ClearColorValue { float32: *c } }) } else { a }
                }
            })
            .collect();
        let mut info = vk::RenderingInfo::default().render_area(vk::Rect2D { offset: vk::Offset2D::default(), extent: vk::Extent2D { width: p.width, height: p.height } }).layer_count(p.layers.max(1)).color_attachments(&colors);
        let ds = |v: &View, l: Load, ro: bool| {
            let a = vk::RenderingAttachmentInfo { p_next: looped(v), ..Default::default() }
                .image_view(v.raw)
                .image_layout(v.home)
                .load_op(load(l))
                .store_op(if ro { vk::AttachmentStoreOp::NONE } else { vk::AttachmentStoreOp::STORE });
            if let Load::Clear(c) = l { a.clear_value(vk::ClearValue { depth_stencil: vk::ClearDepthStencilValue { depth: c[0], stencil: c[1] as u32 } }) } else { a }
        };
        let (d, s);
        if let Some((v, dl, sl, ro)) = p.depth {
            d = ds(v, dl, ro);
            s = ds(v, sl, ro);
            info = info.depth_attachment(&d);
            if v.desc.format.depth().class() == crate::FormatClass::DepthStencil {
                info = info.stencil_attachment(&s);
            }
        }
        let mut rate = vk::RenderingFragmentShadingRateAttachmentInfoKHR::default();
        if let Some((v, tile)) = self.rate.take() {
            rate = rate.image_view(v).image_layout(vk::ImageLayout::GENERAL).shading_rate_attachment_texel_size(vk::Extent2D { width: tile, height: tile });
            info = info.push_next(&mut rate);
        }
        // SAFETY: recording.
        unsafe { self.gpu.dev.cmd_begin_rendering(self.cmd, &info) };
    }

    pub fn end(&mut self) {
        // SAFETY: recording.
        unsafe { self.gpu.dev.cmd_end_rendering(self.cmd) };
    }

    /// Clears targets of the pass under way.
    pub fn clear_targets(&mut self, colors: &[(u32, [f32; 4])], depth: Option<f32>, stencil: Option<u8>, area: Rect, layers: u32) {
        let mut l: Vec<_> = colors.iter().map(|&(i, c)| vk::ClearAttachment { aspect_mask: vk::ImageAspectFlags::COLOR, color_attachment: i, clear_value: vk::ClearValue { color: vk::ClearColorValue { float32: c } } }).collect();
        let mut aspect = vk::ImageAspectFlags::empty();
        if depth.is_some() {
            aspect |= vk::ImageAspectFlags::DEPTH;
        }
        if stencil.is_some() {
            aspect |= vk::ImageAspectFlags::STENCIL;
        }
        if !aspect.is_empty() {
            l.push(vk::ClearAttachment { aspect_mask: aspect, color_attachment: 0, clear_value: vk::ClearValue { depth_stencil: vk::ClearDepthStencilValue { depth: depth.unwrap_or(0.0), stencil: stencil.unwrap_or(0) as u32 } } });
        }
        let r = [vk::ClearRect { rect: rect(area), base_array_layer: 0, layer_count: layers.max(1) }];
        // SAFETY: recording.
        unsafe { self.gpu.dev.cmd_clear_attachments(self.cmd, &l, &r) };
    }

    pub fn pipeline(&mut self, p: &Pipeline) {
        // SAFETY: recording.
        unsafe { self.gpu.dev.cmd_bind_pipeline(self.cmd, if p.compute { vk::PipelineBindPoint::COMPUTE } else { vk::PipelineBindPoint::GRAPHICS }, p.raw) };
    }

    pub fn topology(&mut self, t: Topology) {
        let t = super::pipeline::topology(t);
        // SAFETY: recording.
        unsafe { self.gpu.dev.cmd_set_primitive_topology(self.cmd, t) };
    }

    /// Viewports and scissors, as many of each. y points up in clip space (Direct3D's way), whatever the interface's own is.
    pub fn viewports(&mut self, v: &[Viewport], s: &[Rect]) {
        let mut vs = [vk::Viewport::default(); 16];
        let mut ss = [vk::Rect2D::default(); 16];
        for (i, (v, r)) in v.iter().zip(s).enumerate().take(16) {
            vs[i] = vk::Viewport { x: v.x, y: v.y + v.height, width: v.width.max(1.0), height: -v.height, min_depth: v.min.clamp(0.0, 1.0), max_depth: v.max.clamp(0.0, 1.0) };
            if v.height == 0.0 {
                vs[i].height = -1.0;
            }
            ss[i] = rect(*r);
        }
        let n = v.len().clamp(1, 16);
        // SAFETY: recording.
        unsafe {
            self.gpu.dev.cmd_set_viewport_with_count(self.cmd, &vs[..n]);
            self.gpu.dev.cmd_set_scissor_with_count(self.cmd, &ss[..n]);
        }
    }

    /// Culling, depth, stencil and bias; what equals `last` isn't recorded again.
    pub fn raster(&mut self, s: &RasterState, last: Option<&RasterState>) {
        let d = &self.gpu.dev;
        let c = self.cmd;
        // SAFETY: recording.
        unsafe {
            let new = |f: fn(&RasterState, &RasterState) -> bool| last.is_none_or(|l| !f(s, l));
            if new(|a, b| (a.cull_front, a.cull_back) == (b.cull_front, b.cull_back)) {
                let mut m = vk::CullModeFlags::NONE;
                if s.cull_front {
                    m |= vk::CullModeFlags::FRONT;
                }
                if s.cull_back {
                    m |= vk::CullModeFlags::BACK;
                }
                d.cmd_set_cull_mode(c, m);
            }
            if new(|a, b| a.front_ccw == b.front_ccw) {
                d.cmd_set_front_face(c, if s.front_ccw { vk::FrontFace::COUNTER_CLOCKWISE } else { vk::FrontFace::CLOCKWISE });
            }
            if new(|a, b| a.bias == b.bias) {
                let on = s.bias[0] != 0.0 || s.bias[2] != 0.0;
                d.cmd_set_depth_bias_enable(c, on);
                if on {
                    d.cmd_set_depth_bias(c, s.bias[0], s.bias[1], s.bias[2]);
                }
            }
            if new(|a, b| (a.depth_test, a.depth_write, a.depth_compare) == (b.depth_test, b.depth_write, b.depth_compare)) {
                d.cmd_set_depth_test_enable(c, s.depth_test);
                d.cmd_set_depth_write_enable(c, s.depth_test && s.depth_write);
                d.cmd_set_depth_compare_op(c, compare(s.depth_compare));
            }
            if self.gpu.caps.depth_bounds && new(|a, b| a.depth_bounds == b.depth_bounds) {
                d.cmd_set_depth_bounds_test_enable(c, s.depth_bounds.is_some());
                if let Some([least, most]) = s.depth_bounds {
                    d.cmd_set_depth_bounds(c, least.clamp(0.0, 1.0), most.clamp(0.0, 1.0));
                }
            }
            if new(|a, b| (a.stencil, a.stencil_read, a.stencil_write, a.front, a.back, a.stencil_ref) == (b.stencil, b.stencil_read, b.stencil_write, b.front, b.back, b.stencil_ref)) {
                d.cmd_set_stencil_test_enable(c, s.stencil);
                if s.stencil {
                    for (face, f) in [(vk::StencilFaceFlags::FRONT, s.front), (vk::StencilFaceFlags::BACK, s.back)] {
                        d.cmd_set_stencil_op(c, face, stencil_op(f.ops[0]), stencil_op(f.ops[2]), stencil_op(f.ops[1]), compare_index(f.compare));
                    }
                }
                let both = vk::StencilFaceFlags::FRONT_AND_BACK;
                if !s.stencil && last.is_none() {
                    d.cmd_set_stencil_op(c, both, vk::StencilOp::KEEP, vk::StencilOp::KEEP, vk::StencilOp::KEEP, vk::CompareOp::ALWAYS);
                }
                d.cmd_set_stencil_compare_mask(c, both, s.stencil_read as u32);
                d.cmd_set_stencil_write_mask(c, both, s.stencil_write as u32);
                d.cmd_set_stencil_reference(c, both, s.stencil_ref as u32);
            }
        }
    }

    /// No culling, no depth, no stencil: a plain draw of one's own.
    pub fn plain_state(&mut self) {
        let face = crate::StencilFace { ops: [0; 3], compare: 7 };
        let s = RasterState {
            cull_front: false,
            cull_back: false,
            front_ccw: false,
            bias: [0.0; 3],
            depth_test: false,
            depth_write: false,
            depth_compare: crate::Compare::Always,
            stencil: false,
            stencil_read: 255,
            stencil_write: 255,
            front: face,
            back: face,
            stencil_ref: 0,
            depth_bounds: None,
        };
        self.raster(&s, None);
        self.blend_constants([0.0; 4]);
        if self.gpu.caps.dynamic_clamp {
            self.clamp_depth(false);
        }
        self.reads_own(false, false);
    }

    /// Whether the draws from here on read colours, or depth and stencil, of the pass they are in (`Caps::loops`).
    pub fn reads_own(&mut self, colors: bool, depth: bool) {
        if self.gpu.caps.loops_told {
            let aspects = [(colors, vk::ImageAspectFlags::COLOR), (depth, vk::ImageAspectFlags::DEPTH | vk::ImageAspectFlags::STENCIL)];
            let mask = aspects.into_iter().filter(|a| a.0).fold(vk::ImageAspectFlags::empty(), |m, a| m | a.1);
            // SAFETY: recording.
            unsafe { (self.gpu.loops.fp().cmd_set_attachment_feedback_loop_enable_ext)(self.cmd, mask) };
        }
    }

    /// Depth beyond the viewport's range clamped instead of cut off (`Caps::dynamic_clamp`).
    pub fn clamp_depth(&mut self, on: bool) {
        // SAFETY: recording.
        unsafe { self.gpu.dynamic.cmd_set_depth_clamp_enable(self.cmd, on) };
    }

    pub fn blend_constants(&mut self, c: [f32; 4]) {
        // SAFETY: recording.
        unsafe { self.gpu.dev.cmd_set_blend_constants(self.cmd, &c) };
    }

    // --- Resources of draws and dispatches ----------------------------------------------------------------------------

    /// Words of push constants from word `at` on.
    pub fn words(&mut self, at: u32, w: &[u32]) {
        // SAFETY: recording; the words are plain data.
        unsafe { self.gpu.dev.cmd_push_constants(self.cmd, self.gpu.layout, vk::ShaderStageFlags::ALL, at * 4, std::slice::from_raw_parts(w.as_ptr() as *const u8, w.len() * 4)) };
    }

    /// Uniform buffers for the next draws (or, with `compute`, runs), from binding `first` on: the buffer, the place in it, bytes.
    pub fn uniforms(&mut self, compute: bool, first: u32, l: &[(&Buffer, u64, u64)]) {
        let mut infos = [vk::DescriptorBufferInfo::default(); crate::UNIFORMS as usize];
        for (i, (b, at, n)) in infos.iter_mut().zip(l) {
            *i = vk::DescriptorBufferInfo { buffer: b.raw, offset: *at, range: *n };
        }
        if l.is_empty() {
            return;
        }
        // (One write goes on over the bindings behind the first: they are all of one kind.)
        let w = [vk::WriteDescriptorSet::default().dst_binding(first).descriptor_type(vk::DescriptorType::UNIFORM_BUFFER).buffer_info(&infos[..l.len().min(infos.len())])];
        let p = if compute { vk::PipelineBindPoint::COMPUTE } else { vk::PipelineBindPoint::GRAPHICS };
        // SAFETY: recording.
        unsafe { self.gpu.push.cmd_push_descriptor_set(self.cmd, p, self.gpu.layout, 1, &w) };
    }

    pub fn index_buffer(&mut self, b: &Buffer, offset: u64, wide: bool) {
        // SAFETY: recording.
        unsafe { self.gpu.dev.cmd_bind_index_buffer(self.cmd, b.raw, offset, if wide { vk::IndexType::UINT32 } else { vk::IndexType::UINT16 }) };
    }

    // --- Work ---------------------------------------------------------------------------------------------------------

    pub fn draw(&mut self, count: u32, instances: u32, first: u32, first_instance: u32) {
        // SAFETY: recording.
        unsafe { self.gpu.dev.cmd_draw(self.cmd, count, instances, first, first_instance) };
    }
    pub fn draw_indexed(&mut self, count: u32, instances: u32, first: u32, base: i32, first_instance: u32) {
        // SAFETY: recording.
        unsafe { self.gpu.dev.cmd_draw_indexed(self.cmd, count, instances, first, base, first_instance) };
    }
    /// `count` draws whose arguments lie `stride` bytes apart.
    pub fn draw_indirect(&mut self, b: &Buffer, offset: u64, indexed: bool, count: u32, stride: u32) {
        // SAFETY: recording.
        unsafe { if indexed { self.gpu.dev.cmd_draw_indexed_indirect(self.cmd, b.raw, offset, count, stride) } else { self.gpu.dev.cmd_draw_indirect(self.cmd, b.raw, offset, count, stride) } };
    }
    /// As many indexed draws as the word at `at` in `counts` says, no more than `most`.
    pub fn draw_counted(&mut self, b: &Buffer, offset: u64, counts: &Buffer, at: u64, most: u32, stride: u32) {
        // SAFETY: recording.
        unsafe { self.gpu.dev.cmd_draw_indexed_indirect_count(self.cmd, b.raw, offset, counts.raw, at, most, stride) };
    }
    pub fn dispatch(&mut self, x: u32, y: u32, z: u32) {
        // SAFETY: recording.
        unsafe { self.gpu.dev.cmd_dispatch(self.cmd, x, y, z) };
    }
    pub fn dispatch_indirect(&mut self, b: &Buffer, offset: u64) {
        // SAFETY: recording.
        unsafe { self.gpu.dev.cmd_dispatch_indirect(self.cmd, b.raw, offset) };
    }

    // --- Copies (images in CopyFrom and CopyTo) -----------------------------------------------------------------------

    /// Many places at once: from where in `from`, to which buffer and where in it, how many bytes.
    pub fn copy_places<'b>(&mut self, from: &Buffer, places: impl Iterator<Item = (&'b Buffer, u64, u64, u64)>) {
        let mut by: Vec<(vk::Buffer, Vec<vk::BufferCopy>)> = Vec::new();
        for (to, at, offset, size) in places {
            let c = vk::BufferCopy { src_offset: at, dst_offset: offset, size };
            match by.iter_mut().find(|b| b.0 == to.raw) {
                Some(b) => b.1.push(c),
                None => by.push((to.raw, vec![c])),
            }
        }
        for (to, l) in &by {
            // SAFETY: recording; the places lie in their buffers and don't meet.
            unsafe { self.gpu.dev.cmd_copy_buffer(self.cmd, from.raw, *to, l) };
        }
    }
    pub fn copy_buffer(&mut self, from: &Buffer, at: u64, to: &Buffer, offset: u64, size: u64) {
        let r = [vk::BufferCopy { src_offset: at, dst_offset: offset, size }];
        // SAFETY: recording.
        unsafe { self.gpu.dev.cmd_copy_buffer(self.cmd, from.raw, to.raw, &r) };
    }

    /// From a buffer whose rows are `row` texels (0: tight) to an image.
    pub fn copy_to_image(&mut self, from: &Buffer, at: u64, row: u32, rows: u32, to: &Image, r: &Region, stencil: bool) {
        let c = [self.buffer_image(at, row, rows, to, r, stencil)];
        let to_left = self.leaves(to, Access::CopyTo);
        // SAFETY: recording.
        unsafe { self.gpu.dev.cmd_copy_buffer_to_image(self.cmd, from.raw, to.raw, vk::ImageLayout::GENERAL, &c) };
        self.home(to, to_left, Access::CopyTo);
    }
    pub fn copy_from_image(&mut self, from: &Image, r: &Region, to: &Buffer, at: u64, stencil: bool) {
        let c = [self.buffer_image(at, 0, 0, from, r, stencil)];
        let from_left = self.leaves(from, Access::CopyFrom);
        // SAFETY: recording.
        unsafe { self.gpu.dev.cmd_copy_image_to_buffer(self.cmd, from.raw, vk::ImageLayout::GENERAL, to.raw, &c) };
        self.home(from, from_left, Access::CopyFrom);
    }
    fn buffer_image(&self, at: u64, row: u32, rows: u32, i: &Image, r: &Region, stencil: bool) -> vk::BufferImageCopy {
        let aspect = if stencil { vk::ImageAspectFlags::STENCIL } else { vk::ImageAspectFlags::COLOR | vk::ImageAspectFlags::DEPTH };
        vk::BufferImageCopy {
            buffer_offset: at,
            buffer_row_length: row,
            buffer_image_height: rows,
            image_subresource: layers(i, r, aspect),
            image_offset: vk::Offset3D { x: r.offset[0], y: r.offset[1], z: r.offset[2] },
            image_extent: vk::Extent3D { width: r.size[0], height: r.size[1], depth: r.size[2] },
        }
    }

    pub fn copy_image(&mut self, from: &Image, a: &Region, to: &Image, b: &Region) {
        let all = vk::ImageAspectFlags::COLOR | vk::ImageAspectFlags::DEPTH | vk::ImageAspectFlags::STENCIL;
        let c = [vk::ImageCopy {
            src_subresource: layers(from, a, all),
            src_offset: vk::Offset3D { x: a.offset[0], y: a.offset[1], z: a.offset[2] },
            dst_subresource: layers(to, b, all),
            dst_offset: vk::Offset3D { x: b.offset[0], y: b.offset[1], z: b.offset[2] },
            extent: vk::Extent3D { width: a.size[0], height: a.size[1], depth: a.size[2] },
        }];
        let from_left = self.leaves(from, Access::CopyFrom);
        let to_left = self.leaves(to, Access::CopyTo);
        // SAFETY: recording.
        unsafe { self.gpu.dev.cmd_copy_image(self.cmd, from.raw, vk::ImageLayout::GENERAL, to.raw, vk::ImageLayout::GENERAL, &c) };
        self.home(from, from_left, Access::CopyFrom);
        self.home(to, to_left, Access::CopyTo);
    }

    pub fn resolve(&mut self, from: &Image, a: &Region, to: &Image, b: &Region) {
        let c = [vk::ImageResolve {
            src_subresource: layers(from, a, vk::ImageAspectFlags::COLOR),
            src_offset: vk::Offset3D::default(),
            dst_subresource: layers(to, b, vk::ImageAspectFlags::COLOR),
            dst_offset: vk::Offset3D::default(),
            extent: vk::Extent3D { width: a.size[0], height: a.size[1], depth: 1 },
        }];
        let from_left = self.leaves(from, Access::CopyFrom);
        let to_left = self.leaves(to, Access::CopyTo);
        // SAFETY: recording.
        unsafe { self.gpu.dev.cmd_resolve_image(self.cmd, from.raw, vk::ImageLayout::GENERAL, to.raw, vk::ImageLayout::GENERAL, &c) };
        self.home(from, from_left, Access::CopyFrom);
        self.home(to, to_left, Access::CopyTo);
    }

    /// Scales part of an image into part of another.
    pub fn blit(&mut self, from: &Image, a: &Region, to: &Image, b: &Region, linear: bool) {
        let o = |r: &Region| [vk::Offset3D { x: r.offset[0], y: r.offset[1], z: r.offset[2] }, vk::Offset3D { x: r.offset[0] + r.size[0] as i32, y: r.offset[1] + r.size[1] as i32, z: r.offset[2] + r.size[2] as i32 }];
        let c = [vk::ImageBlit { src_subresource: layers(from, a, from.aspect), src_offsets: o(a), dst_subresource: layers(to, b, to.aspect), dst_offsets: o(b) }];
        let from_left = self.leaves(from, Access::CopyFrom);
        let to_left = self.leaves(to, Access::CopyTo);
        // SAFETY: recording.
        unsafe { self.gpu.dev.cmd_blit_image(self.cmd, from.raw, vk::ImageLayout::GENERAL, to.raw, vk::ImageLayout::GENERAL, &c, if linear { vk::Filter::LINEAR } else { vk::Filter::NEAREST }) };
        self.home(from, from_left, Access::CopyFrom);
        self.home(to, to_left, Access::CopyTo);
    }

    /// Clears mip `mip` of `layers` layers of a colour image in CopyTo.
    pub fn clear_color(&mut self, i: &Image, mip: u32, layers: u32, c: [f32; 4]) {
        let r = [vk::ImageSubresourceRange { aspect_mask: vk::ImageAspectFlags::COLOR, base_mip_level: mip, level_count: 1, base_array_layer: 0, layer_count: layers }];
        let i_left = self.leaves(i, Access::CopyTo);
        // SAFETY: recording.
        unsafe { self.gpu.dev.cmd_clear_color_image(self.cmd, i.raw, vk::ImageLayout::GENERAL, &vk::ClearColorValue { float32: c }, &r) };
        self.home(i, i_left, Access::CopyTo);
    }

    pub fn fill_buffer(&mut self, b: &Buffer, offset: u64, size: u64, word: u32) {
        // SAFETY: recording.
        unsafe { self.gpu.dev.cmd_fill_buffer(self.cmd, b.raw, offset, size & !3, word) };
    }

    /// Writes a few words into a buffer, in order with the copies around it.
    pub fn write_buffer(&mut self, b: &Buffer, offset: u64, words: &[u32]) {
        // SAFETY: recording; the words are plain data.
        unsafe { self.gpu.dev.cmd_update_buffer(self.cmd, b.raw, offset, std::slice::from_raw_parts(words.as_ptr() as *const u8, words.len() * 4)) };
    }

    /// Clears layers of one level of a colour image; `whole`: the numbers are whole ones, by their bits.
    pub fn clear_image(&mut self, i: &Image, mip: u32, layer: u32, layers: u32, c: [f32; 4], whole: bool) {
        let r = [vk::ImageSubresourceRange { aspect_mask: vk::ImageAspectFlags::COLOR, base_mip_level: mip, level_count: 1, base_array_layer: layer, layer_count: layers }];
        let v = if whole { vk::ClearColorValue { uint32: c.map(|x| x as u32) } } else { vk::ClearColorValue { float32: c } };
        let i_left = self.leaves(i, Access::CopyTo);
        // SAFETY: recording.
        unsafe { self.gpu.dev.cmd_clear_color_image(self.cmd, i.raw, vk::ImageLayout::GENERAL, &v, &r) };
        self.home(i, i_left, Access::CopyTo);
    }

    /// The same for depth, stencil or both.
    pub fn clear_depth(&mut self, i: &Image, mip: u32, layer: u32, layers: u32, depth: Option<f32>, stencil: Option<u8>) {
        let mut aspect = vk::ImageAspectFlags::empty();
        if depth.is_some() {
            aspect |= vk::ImageAspectFlags::DEPTH;
        }
        if stencil.is_some() {
            aspect |= vk::ImageAspectFlags::STENCIL;
        }
        let r = [vk::ImageSubresourceRange { aspect_mask: aspect & i.aspect, base_mip_level: mip, level_count: 1, base_array_layer: layer, layer_count: layers }];
        let v = vk::ClearDepthStencilValue { depth: depth.unwrap_or(0.0), stencil: stencil.unwrap_or(0) as u32 };
        let i_left = self.leaves(i, Access::CopyTo);
        // SAFETY: recording.
        unsafe { self.gpu.dev.cmd_clear_depth_stencil_image(self.cmd, i.raw, vk::ImageLayout::GENERAL, &v, &r) };
        self.home(i, i_left, Access::CopyTo);
    }

    /// Whether `label` puts anything in the commands (with the checks or GPU_LABELS=1).
    pub fn labelled(&self) -> bool {
        self.gpu.debug_dev.is_some()
    }
    /// Names what follows until `label_end`, for frame debuggers.
    pub fn label(&mut self, name: &str) {
        if let Some(d) = &self.gpu.debug_dev {
            let n = std::ffi::CString::new(name).unwrap_or_default();
            // SAFETY: recording.
            unsafe { d.cmd_begin_debug_utils_label(self.cmd, &vk::DebugUtilsLabelEXT::default().label_name(&n)) };
        }
    }
    pub fn label_end(&mut self) {
        if let Some(d) = &self.gpu.debug_dev {
            // SAFETY: recording.
            unsafe { d.cmd_end_debug_utils_label(self.cmd) };
        }
    }
}

fn rect(r: Rect) -> vk::Rect2D {
    vk::Rect2D { offset: vk::Offset2D { x: r.x.max(0), y: r.y.max(0) }, extent: vk::Extent2D { width: r.width, height: r.height } }
}
