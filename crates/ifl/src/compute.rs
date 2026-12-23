//! The engine's queue for compute work (its particles): a class of its own, taken over whole. Programs, slots and runs go into a list
//! like those of the drawing contexts; handed over, it is done apart from the frame.

use crate::display;
use crate::graphics::of;
use gnm::Stage;
use gnm::record::Slots;
use host::{for_game, ours, theirs};

/// Where the class keeps what others of the engine look at.
mod at {
    /// The library's command buffer: ours hangs on it, frame memory is asked of it.
    pub const COMMANDS: usize = 0x10;
    /// How many lists were handed over, and the mark that says how many are done.
    pub const COUNT: usize = 0x1b88;
    pub const MARK: usize = 0x1b8c;
    pub const PROGRAM: usize = 0x1b90;
}
theirs! {
    mark_take: 0x18d220, fn(usize, u64) -> u32;
    mark_give: 0x18d240, fn(usize, i32);
}
const MARKS: u32 = 0xf2e0b0;

/// Where one of the engine's marks lies: numbers of 64 bits the card writes and the processor waits for.
pub fn mark(n: u32) -> usize {
    // SAFETY: the list the engine made at its start.
    unsafe { *(host::at(MARKS) as *const usize) + n as usize * 8 }
}
pub fn new_mark() -> u32 {
    theirs::mark_take()(host::at(MARKS), 0)
}
fn slots(q: usize) -> &'static mut Slots {
    of(q + at::COMMANDS).stage(Stage::Compute)
}
fn word(q: usize, at: usize) -> *mut u32 {
    (q + at) as *mut u32
}
/// The library's record of one of the engine's programs.
fn program_of(program: usize) -> *const u32 {
    // SAFETY: the engine's object for a program.
    unsafe { *((*((program + 8) as *const usize) + 0x30) as *const *const u32) }
}
fn put<T: Copy>(into: Option<&mut T>, from: *const T) {
    match into {
        // SAFETY: the game's description.
        Some(s) => *s = unsafe { from.read_unaligned() },
        None => crate::say!("a slot of the compute queue that isn't there"),
    }
}

// SAFETY, for all of these: `q` is the engine's one queue.
for_game! {
    fn create(q: usize, _size: u32, _pipe: u32) {
        unsafe {
            *word(q, at::COUNT) = 0;
            *word(q, at::MARK) = new_mark();
        }
        of(q + at::COMMANDS).reset();
    }
    fn gone(q: usize) {
        unsafe {
            theirs::mark_give()(host::at(MARKS), *word(q, at::MARK) as i32);
            *word(q, at::MARK) = !0;
        }
    }
    fn program(q: usize, p: usize) {
        unsafe { *((q + at::PROGRAM) as *mut usize) = p };
        slots(q).program = program_of(p) as usize;
    }
    fn constants(q: usize, slot: u32, d: *const gnm::Buffer) {
        put(slots(q).constants.get_mut(slot as usize), d)
    }
    fn buffer_to_read(q: usize, slot: u32, d: *const [u32; 4]) {
        put(slots(q).read.get_mut(slot as usize).and_then(|s| s.first_chunk_mut()), d)
    }
    fn buffer_to_write(q: usize, slot: u32, d: *const [u32; 4]) {
        put(slots(q).written.get_mut(slot as usize).and_then(|s| s.first_chunk_mut()), d)
    }
    fn texture_to_read(q: usize, slot: u32, d: *const [u32; 8]) {
        put(slots(q).read.get_mut(slot as usize), d)
    }
    fn texture_to_write(q: usize, slot: u32, d: *const [u32; 8]) {
        put(slots(q).written.get_mut(slot as usize), d)
    }
    /// The same, from the engine's object for a texture.
    fn texture_object_to_write(t: usize, slot: u32, q: usize) {
        texture_to_write(q, slot, (t + 12) as *const _)
    }
    fn sampler(q: usize, slot: u32, d: *const [u32; 4]) {
        put(slots(q).samplers.get_mut(slot as usize), d)
    }
    fn counters(q: usize, first: u32, size: u32) {
        slots(q).counters = first << 16 | size
    }
    fn run(q: usize, groups: u32) {
        crate::weather::run(of(q + at::COMMANDS), |c| c.run([groups, 1, 1]))
    }
    /// So many things, each a lane of the program's groups.
    fn run_for(p: usize, n: i32, q: usize) {
        let r = program_of(p);
        let lanes = unsafe { *r.add(6) * *r.add(7) * *r.add(8) }.max(1);
        crate::weather::run(of(q + at::COMMANDS), |c| c.run([(n as u32).wrapping_add(lanes - 1) / lanes, 1, 1]))
    }
    /// What comes after needs what came before.
    fn barrier(q: usize) {
        of(q + at::COMMANDS).ops.push(gnm::record::Op::Barrier)
    }
    /// Begins its memory for the console's commands anew: ours keeps none.
    fn rewind(_q: usize) {}
    fn has_work(q: usize) -> bool {
        !of(q + at::COMMANDS).ops.is_empty()
    }
    /// Hands over what was written down; what comes back is the number the mark will have when it is done.
    fn hand_over(q: usize) -> u32 {
        let c = of(q + at::COMMANDS);
        let n = unsafe {
            *word(q, at::COUNT) += 1;
            *word(q, at::COUNT)
        };
        c.mark(mark(unsafe { *word(q, at::MARK) }), 1, n as u64);
        display::play(c);
        n
    }
}
ours! {
    create: 0x18d3e0, fn(usize, u32, u32), create;
    gone: 0x18d5e0, fn(usize), gone;
    program: 0x18d6c0, fn(usize, usize), program;
    constants: 0x18d7d0, fn(usize, u32, *const gnm::Buffer), constants;
    flush: 0x18d810, fn(usize), barrier;
    hand_over: 0x18da50, fn(usize) -> u32, hand_over;
    barrier: 0x18dd50, fn(usize), barrier;
    has_work: 0x18deb0, fn(usize) -> bool, has_work;
    rewind: 0x18ded0, fn(usize), rewind;
    buffer_to_read: 0x18df20, fn(usize, u32, *const [u32; 4]), buffer_to_read;
    buffer_to_write: 0x18df60, fn(usize, u32, *const [u32; 4]), buffer_to_write;
    texture_to_read: 0x18dfa0, fn(usize, u32, *const [u32; 8]), texture_to_read;
    texture_to_write: 0x18dfe0, fn(usize, u32, *const [u32; 8]), texture_to_write;
    sampler: 0x18e020, fn(usize, u32, *const [u32; 4]), sampler;
    counters: 0x18e060, fn(usize, u32, u32), counters;
    run: 0x18e0c0, fn(usize, u32), run;
    texture_object_to_write: 0x18e270, fn(usize, u32, usize), texture_object_to_write;
    run_for: 0x18e7d0, fn(usize, i32, usize), run_for;
}
