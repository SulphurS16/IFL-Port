//! The engine's job queue, the port's own in its place.
//!
//! The engine's (at 0x1f40f00; `docs/ENGINE.md`, "Jobs") is a row of lists of jobs. Its main thread puts them in, calls out for its five workers, and waits for a list; they and it take one job
//! after the other from the front, all under one lock. On the console that is cheap. Here all five woke at each call, met the main thread at the lock and mostly found nothing left; and the
//! main thread, waiting for a list whose last job was being done, took whatever stood in front, sometimes a job far longer than what it waited for.
//!
//! Here the row has a lock of its own, held for a few instructions; who has nothing to do looks at one number, not at the lock; a call wakes one worker, who wakes the next while there is
//! work; and who waits for a list does that list's own jobs, then others' only where no worker comes for them. The lists stay the engine's, their states too (its other code reads them):
//! +0 state (2 in the row, 3 all taken, 4 done), +4 how many jobs, +8 and +0x10 its neighbours in a chain, then each job 0x18 bytes: state (1 taken, 2 done), +8 what it calls, +0x10 with what.
//!
//! **Not in use yet** (`IFL_JOBS=1` puts it in). In its third run, on 2026-12-25, the card stopped at an address made of two numbers (a test run), which no run of that night without
//! it did. Two things were wrong in it then: `drawn` read its two numbers in the wrong order, and workers with nothing to do took jobs the moment they were put in, where the engine's sleep
//! until they are called (it puts up to eight people's poses in before it calls, 0x88d10, and may still be at them until then). Both are mended here, but whether either was the cause isn't
//! proven, nor what the queue gains.

use std::collections::VecDeque;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, AtomicI32, Ordering::*};
use std::time::{Duration, Instant};

/// The queue's flag that the program ends.
const QUIT: u32 = 0x1f41160;
const NEXT: usize = 8;
const JOBS: usize = 0x18;
const JOB: usize = 0x18;

/// The lists with jobs left, and how many of each are taken.
static ROW: Mutex<VecDeque<(usize, u32)>> = Mutex::new(VecDeque::new());
/// All jobs left.
static LEFT: AtomicU32 = AtomicU32::new(0);
/// How often the workers were called. Who has nothing to do waits for the next call, not for a job: as with the engine's own.
static CALLS: AtomicU32 = AtomicU32::new(0);
static IDLE: sync::Idle = sync::Idle::new();
/// Others' jobs are the workers' to do for so long, for one who waits for something else.
const THEIRS: Duration = Duration::from_micros(20);

// SAFETY, for all of these: the engine's own lists, which stay where they are until all their jobs are done; it hands each to the queue once.
fn state(at: usize) -> &'static AtomicI32 {
    unsafe { &*(at as *const AtomicI32) }
}
fn count(list: usize) -> u32 {
    unsafe { *((list + 4) as *const i32) }.max(0) as u32
}
fn quits() -> bool {
    unsafe { *(host::at(QUIT) as *const u8) != 0 }
}
fn put(list: usize) {
    let n = count(list);
    if n == 0 {
        return state(list).store(4, Release);
    }
    state(list).store(2, Release);
    let mut r = ROW.lock().unwrap();
    r.push_back((list, 0));
    LEFT.fetch_add(n, SeqCst);
}
fn call() {
    CALLS.fetch_add(1, SeqCst);
    more();
}
fn more() {
    if LEFT.load(SeqCst) != 0 {
        IDLE.wake(1);
    }
}
/// The next job: of this list, or of whichever stands in front.
fn take(of: Option<usize>) -> Option<usize> {
    if LEFT.load(Acquire) == 0 {
        return None;
    }
    let mut r = ROW.lock().unwrap();
    let i = of.map_or(Some(0), |l| r.iter().position(|x| x.0 == l))?;
    let (list, taken) = r.get_mut(i)?;
    let job = *list + JOBS + *taken as usize * JOB;
    state(job).store(1, Relaxed);
    *taken += 1;
    if *taken >= count(*list) {
        state(*list).store(3, Release);
        r.remove(i);
    }
    LEFT.fetch_sub(1, SeqCst);
    Some(job)
}
fn run(job: usize) {
    unsafe {
        let (f, with) = (*((job + 8) as *const usize), *((job + 0x10) as *const usize));
        std::mem::transmute::<usize, host::game_fn!(fn(usize))>(f)(with);
    }
    state(job).store(2, Release);
}
/// Until `done`: the jobs of `of` first; others' where nobody comes for them within a moment, or at once if whatever is left may be what is waited for (`of`: None).
fn until(done: impl Fn() -> bool, of: Option<usize>) {
    let (mut looks, mut since) = (0u32, None::<Instant>);
    while !done() {
        if let Some(j) = of.filter(|l| state(*l).load(Relaxed) == 2).and_then(|l| take(Some(l))) {
            run(j);
            continue;
        }
        if LEFT.load(Relaxed) != 0 {
            let t = *since.get_or_insert_with(Instant::now);
            if (of.is_none() || IDLE.many() == 0 || t.elapsed() > THEIRS) && let Some(j) = take(None) {
                run(j);
                since = None;
                continue;
            }
            IDLE.wake(1);
        } else {
            since = None;
        }
        looks += 1;
        // (A worker that is at it may have been put aside by the system, for one of another program: it gets this processor.)
        if looks.is_multiple_of(2048) { std::thread::yield_now() } else { (0..8).for_each(|_| std::hint::spin_loop()) }
    }
}

host::for_game! {
    fn add(_q: usize, list: usize) {
        put(list);
    }
    fn go(_q: usize) {
        call();
    }
    fn add_and_go(_q: usize, list: usize) {
        put(list);
        call();
    }
    /// A chain of lists that waited for something: its first and its last.
    fn add_chain(_q: usize, chain: *mut [usize; 2]) {
        let mut at = unsafe { (*chain)[0] };
        unsafe { *chain = [0; 2] };
        while at != 0 {
            let next = unsafe { *((at + NEXT) as *const usize) };
            unsafe { *((at + NEXT) as *mut [usize; 2]) = [0; 2] };
            put(at);
            at = next;
        }
        // (Its caller calls out on the engine's own condition.)
        call();
    }
    /// For a worker: its next job. 0: the program ends.
    fn next() -> usize {
        loop {
            let calls = CALLS.load(SeqCst);
            if quits() {
                return 0;
            }
            if let Some(j) = take(None) {
                // (While there is more, one more comes.)
                more();
                return j;
            }
            // (Woken by another worker it looks too: that one was called.)
            IDLE.wait(Duration::from_millis(50), || CALLS.load(SeqCst) != calls);
        }
    }
    /// For one who waits: a job, or 0.
    fn any() -> usize {
        take(None).unwrap_or(0)
    }
    fn wait(_q: usize, list: usize) {
        if state(list).load(Acquire) | 4 == 4 {
            return;
        }
        for i in 0..count(list) as usize {
            until(|| state(list + JOBS + i * JOB).load(Acquire) == 2 || quits(), Some(list));
        }
        state(list).store(4, Release);
    }
    /// Until as many contexts are done as were begun: what the passes' jobs draw into. **Done is read first, as the engine does**: a job that is at work may begin another context, so
    /// with the two read the other way round both can be alike while two are still drawn into. (So it was here for an hour on 2026-12-25: a frame went to the card half written, a
    /// program read an address made of two numbers, and the card stopped, a test run.)
    fn drawn(o: usize) {
        let (begun, done) = (state(o + 0xdf0ef0), state(o + 0xdf0ef4));
        let all = || {
            let d = done.load(SeqCst);
            d == begun.load(SeqCst)
        };
        until(
            || {
                let there = all();
                if !there && crate::window::TEST.load(Relaxed) {
                    // (For tests: how often the other order would have been wrong.)
                    let b = begun.load(SeqCst);
                    if b == done.load(SeqCst) && !all() {
                        WRONG.fetch_add(1, Relaxed);
                    }
                }
                there || quits()
            },
            None,
        );
    }
}
/// How often the other order in `drawn` would have let a frame go too soon.
pub static WRONG: AtomicU32 = AtomicU32::new(0);
host::ours! {
    add: 0x29f8a0, fn(usize, usize), add;
    go: 0x29f6e0, fn(usize), go;
    add_and_go: 0x2a06f0, fn(usize, usize), add_and_go;
    add_chain: 0x29f7e0, fn(usize, *mut [usize; 2]), add_chain;
    next: 0x29fcd0, fn() -> usize, next;
    any: 0x29fb10, fn() -> usize, any;
    wait: 0x29f9f0, fn(usize, usize), wait;
    drawn: 0x2398d0, fn(usize), drawn;
}
