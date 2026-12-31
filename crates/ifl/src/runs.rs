//! The particles' runs, found by helpers.
//!
//! Once a frame the engine goes through its particle systems (0x481280) and writes down some 900 runs of small programs, one after the other, on its main thread: a fifth of that thread's time in a
//! busy district. Most of it isn't the engine's own work but the port's: finding for each run its program, buffers and constants, and nearly every one has others than the run before, so
//! that the processor waits for memory again and again. Meanwhile nine helpers have little to do.
//!
//! So what the engine tells its queue is written down here as it comes (`Tape`), and for each run its list gets a place kept (`Op::Later`). Every so many runs the tape goes to a helper as one of the
//! engine's jobs: it tells all that to a list of its own, begun with what the queue's slots held before, and finds what each run needs (`draw::list`). When the queue is handed over they
//! go along. Nothing changes for the engine, nor the order of anything for the card.
//!
//! (What a run reads lies still until the card has read it, on the console too: that a helper looks a moment later makes no difference.)

use crate::graphics::of;
use draw::list::List;
use gnm::Stage;
use gnm::record::{Op, Slots};
use host::{for_game, theirs};
use std::cell::Cell;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

theirs! {
    jobs_add: 0x29f8a0, fn(usize, usize);
    jobs_go: 0x29f6e0, fn(usize);
    jobs_wait: 0x29f9f0, fn(usize, usize);
}
/// The engine's jobs.
const JOBS: u32 = 0x1f40f00;
/// `switch runs_later off` in a list of steps: all on the main thread, as the engine has it.
pub static ON: AtomicBool = AtomicBool::new(true);

/// So many runs are one helper's: a job of some 30 microseconds.
const AT_ONCE: u32 = 24;
/// More lists than a frame needs: beyond them the main thread finds the rest itself.
const MOST: usize = 64;

/// What was told, in words: which of these, with the slot's number above it, then its numbers.
mod told {
    pub const PROGRAM: u32 = 0;
    pub const CONSTANTS: u32 = 1;
    pub const READ: u32 = 2;
    pub const READ_WHOLE: u32 = 3;
    pub const WRITTEN: u32 = 4;
    pub const WRITTEN_WHOLE: u32 = 5;
    pub const SAMPLER: u32 = 6;
    pub const COUNTERS: u32 = 7;
    pub const RUN: u32 = 8;
}

/// Some runs in a row for a helper, and one of the engine's lists of jobs with that one job in it.
#[repr(C)]
struct Tape {
    /// How far it is and how many, two links; the job: how far it is, what it calls, for what.
    job: [usize; 6],
    slots: Slots,
    words: Vec<u32>,
    runs: u32,
    list: List,
}
impl Tape {
    /// (By itself, as `graphics::first`: 34 KB of stack for something `run` does a few times, and it is called for each of 900 runs a frame.)
    #[cold]
    #[inline(never)]
    fn new() -> *mut Tape {
        Box::into_raw(Box::new(Tape { job: [0; 6], slots: Slots::NONE, words: Vec::new(), runs: 0, list: List::new(&crate::graphics::FRAMES) }))
    }
    fn begin(&mut self, slots: &Slots) {
        self.slots.clone_from(slots);
        self.words.clear();
        self.runs = 0;
    }
    /// Tells it all to its own list. Each run leaves one step there, also one that can't be had.
    fn find(&mut self) {
        let l = &mut self.list;
        l.stage(Stage::Compute).clone_from(&self.slots);
        let mut w = &self.words[..];
        while let [what, rest @ ..] = w {
            let (what, slot) = (what & 0xFF, (what >> 8) as usize);
            fn put<const N: usize>(into: Option<&mut [u32]>, from: &[u32]) -> usize {
                if let Some(to) = into {
                    to[..N].copy_from_slice(&from[..N]);
                }
                N
            }
            w = &rest[match what {
                told::RUN => {
                    let n = l.ops.len();
                    crate::weather::run(l, |c| c.run([rest[0], rest[1], rest[2]]));
                    if l.ops.len() == n {
                        l.ops.push(Op::Run { made: draw::list::NONE });
                    }
                    3
                }
                told::PROGRAM => {
                    l.stage(Stage::Compute).program = rest[0] as usize | (rest[1] as usize) << 32;
                    2
                }
                told::COUNTERS => {
                    l.stage(Stage::Compute).counters = rest[0];
                    1
                }
                told::CONSTANTS => put::<4>(l.stage(Stage::Compute).constants.get_mut(slot).map(|b| &mut b.0[..]), rest),
                told::SAMPLER => put::<4>(l.stage(Stage::Compute).samplers.get_mut(slot).map(|b| &mut b[..]), rest),
                told::READ => put::<4>(l.stage(Stage::Compute).read.get_mut(slot).map(|b| &mut b[..]), rest),
                told::WRITTEN => put::<4>(l.stage(Stage::Compute).written.get_mut(slot).map(|b| &mut b[..]), rest),
                told::READ_WHOLE => put::<8>(l.stage(Stage::Compute).read.get_mut(slot).map(|b| &mut b[..]), rest),
                _ => put::<8>(l.stage(Stage::Compute).written.get_mut(slot).map(|b| &mut b[..]), rest),
            }..];
        }
    }
}
for_game! {
    /// The job of one tape.
    fn found(tape: usize) {
        // SAFETY: a tape of ours; the main thread leaves it alone until the job is done.
        unsafe { (*(tape as *mut Tape)).find() }
    }
}
/// Whether a job is one of these: for any helper (`jobs`).
pub fn is_one(calls: usize) -> bool {
    calls == found as *const () as usize
}

/// The tapes of the engine's queue, while it is at its particles.
struct Open {
    /// Which list they are for; how many of them are in use, whether the last takes more.
    q: usize,
    /// (They stay for good. Those that were sent are the helpers' until their jobs are done.)
    tapes: Vec<*mut Tape>,
    used: usize,
    goes_on: bool,
}
thread_local! {
    /// The calling thread's (the main thread's alone), while something is written down.
    static OPEN: Cell<*mut Open> = const { Cell::new(std::ptr::null_mut()) };
    static KEPT: Cell<*mut Open> = const { Cell::new(std::ptr::null_mut()) };
}
/// `f` with the queue's tapes, if it is `q` that is at it here.
#[inline]
fn open<R>(q: usize, f: impl FnOnce(&mut Open) -> R) -> Option<R> {
    let o = OPEN.get();
    // SAFETY: this thread's own, and nothing in `f` comes back here.
    (!o.is_null()).then(|| unsafe { &mut *o }).filter(|o| o.q == q).map(f)
}
/// The engine told its queue something: `words` go to the tape under way.
#[inline]
pub fn tell(q: usize, what: Told, slot: u32, words: &[u32]) {
    open(q, |o| {
        if o.goes_on {
            let w = &mut o.last().words;
            w.push(what as u32 | slot << 8);
            w.extend_from_slice(words);
        }
    });
}
/// What was told (`told`).
#[repr(u32)]
#[derive(Clone, Copy)]
pub enum Told {
    Program = told::PROGRAM,
    Constants = told::CONSTANTS,
    Read = told::READ,
    ReadWhole = told::READ_WHOLE,
    Written = told::WRITTEN,
    WrittenWhole = told::WRITTEN_WHOLE,
    Sampler = told::SAMPLER,
    Counters = told::COUNTERS,
}
impl Open {
    /// The tape under way.
    fn last(&mut self) -> &mut Tape {
        // SAFETY: no helper has it yet.
        unsafe { &mut *self.tapes[self.used - 1] }
    }
    /// The last tape goes to the helpers.
    fn send(&mut self) {
        self.goes_on = false;
        let at = self.tapes[self.used - 1] as usize;
        self.last().job = [1 << 32, 0, 0, 0, found as *const () as usize, at];
        let jobs = host::at(JOBS);
        // (The list of jobs is the tape's beginning.)
        theirs::jobs_add()(jobs, at);
        theirs::jobs_go()(jobs);
    }
}
/// A run: its place in the queue's list is kept, a helper finds what it needs. `false`: nothing is written down just now, or there is no room for more.
pub fn run(q: usize, groups: [u32; 3]) -> bool {
    if groups.contains(&0) {
        return false;
    }
    open(q, |o| {
        let list = of(q + crate::compute::COMMANDS);
        if !o.goes_on {
            if o.used == MOST {
                return false;
            }
            if o.tapes.len() == o.used {
                o.tapes.push(Tape::new());
            }
            (o.used, o.goes_on) = (o.used + 1, true);
            o.last().begin(list.slots(Stage::Compute));
        }
        let which = o.used as u32 - 1;
        let t = o.last();
        t.words.extend_from_slice(&[told::RUN, groups[0], groups[1], groups[2]]);
        list.ops.push(Op::Later { list: which, run: t.runs });
        t.runs += 1;
        if t.runs == AT_ONCE {
            o.send();
        }
        true
    })
    .unwrap_or(false)
}
/// The queue is about to be handed over: what the helpers found goes with its list.
pub fn gather(q: usize) {
    open(q, |o| {
        if std::mem::take(&mut o.goes_on) {
            // (The last few: here at once.)
            o.last().find();
            o.last().job[0] = 4 | 1 << 32;
        }
        let jobs = host::at(JOBS);
        for &t in &o.tapes[..o.used] {
            theirs::jobs_wait()(jobs, t as usize);
        }
        if let Some(k) = draw::card() {
            // SAFETY: their jobs are done.
            let found = o.tapes[..o.used].iter().map(|&t| unsafe { (*t).list.hand_over(k.empty()) });
            of(q + crate::compute::COMMANDS).beside(found);
        }
        o.used = 0;
    });
}
/// While `work` goes on, runs of this queue are found by helpers. (All that is written down is handed over in it: the engine does so at its end.)
pub fn while_at(q: usize, work: impl FnOnce()) {
    if !ON.load(Relaxed) || draw::card().is_none() {
        return work();
    }
    let kept = KEPT.get();
    let o = if kept.is_null() { Box::into_raw(Box::new(Open { q, tapes: Vec::new(), used: 0, goes_on: false })) } else { kept };
    KEPT.set(o);
    OPEN.set(o);
    work();
    // SAFETY: this thread's own.
    if unsafe { (*o).used } != 0 {
        // (Never seen: something was written down behind the last time the queue was handed over. It goes now.)
        crate::compute::hands_over(q);
    }
    OPEN.set(std::ptr::null_mut());
}
