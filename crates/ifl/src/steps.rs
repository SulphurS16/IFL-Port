//! For test runs: pretended frame rates, the hero followed, and what in the game goes on by the frame instead of by time.
//!
//! The game's clock goes by real time, but wherever its code adds a fixed amount each frame, that thing runs faster the more frames
//! there are. `search` finds it by measuring: standing at one place, every number in the game's memory that goes on steadily is
//! followed at a low and then at a high frame rate, and sorted by whether it keeps its pace by the second or by the frame. `find`
//! finds a number by how it changes.
//!
//! The rates are pretended: each frame lasts exactly so long for the game's clock however long it really took (`pretend`), so what is
//! measured doesn't depend on what the card manages while other programs use it.
//!
//! What it can't see: things that ease towards something (they stand still once there), and what isn't a number that grows.
//!
//! After another port of the author's (`crates/iss/src/steps.rs` there, itself after another port of theirs; the author's own work),
//! made to fit this game: its clock (`docs/ENGINE.md`, Time), its blocks of memory, its hero.

use crate::say;
use host::ours;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering::*};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

/// Work for the end of each frame, until it says it is done.
type Job = Box<dyn FnMut() -> bool + Send>;
static JOB: Mutex<Option<Job>> = Mutex::new(None);
static DONE: Condvar = Condvar::new();
static WAITING: AtomicBool = AtomicBool::new(false);
/// Frames that ended while a job was there.
static COUNT: AtomicUsize = AtomicUsize::new(0);

/// How long each frame lasts for the game's clock, as the bits of a float in seconds; 0: as long as it really took.
static PRETEND: AtomicU32 = AtomicU32::new(0);
/// Lengths of frames that take turns, for a rate that jumps (none: all as above), and whose turn it is.
static TURNS: Mutex<(Vec<f32>, usize)> = Mutex::new((Vec::new(), 0));
/// Every so many frames the hero's place into the log (0: not).
pub static FOLLOW: AtomicU32 = AtomicU32::new(0);

/// The clock's object (`docs/ENGINE.md`, Time): the frame's step at +8, the counter's last reading at +0x1c0.
const CLOCK: u32 = 0xf297a0;
/// The hero's object: 0x5af700, which moves characters, asks whether its object is this one.
const HERO: u32 = 0x1f2a238;

/// The hero's object (0 while there is none).
pub fn hero() -> u64 {
    // SAFETY: a word of the program's own data.
    unsafe { *(host::at(HERO) as *const u64) }
}

/// The end of a frame, on the game's main thread.
pub fn frame() {
    crate::fighter::frame();
    crate::cloth::frame();
    crate::physics::frame();
    crate::blasts::frame();
    let every = FOLLOW.load(Relaxed);
    if every != 0 && crate::display::frames().is_multiple_of(every as u64) {
        let h = hero();
        if h != 0 {
            // SAFETY: the game's hero, read between its frames: its place at +0x120, the speed it keeps for the next frame at +0x210.
            let f = |o: u64| unsafe { ((h + o) as *const f32).read() };
            // SAFETY: the clock's numbers, as above: the frame's step before its factors at 0, clock 0's step at 8 and its factors
            // together at 0x10; factor 19 (the pulses of slow motion the game's scripts ask for) at 0xa0, 24 (falling) at 0xb4.
            let c = |o: u32| unsafe { (host::at(CLOCK + o) as *const f32).read() };
            say!(
                "the hero is at {:.3} {:.3} {:.3}, keeps {:.3} {:.3} {:.3}; the frame {:.6} s (of {:.6}: slowed to {:.4}, by pulses {:.4}, falling {:.4})",
                f(0x120), f(0x124), f(0x128), f(0x210), f(0x214), f(0x218), c(8), c(0), c(0x10), c(0xa0), c(0xb4)
            );
        }
    }
    if !WAITING.load(Acquire) {
        return;
    }
    COUNT.fetch_add(1, Relaxed);
    let mut g = JOB.lock().unwrap();
    if g.as_mut().is_some_and(|j| j()) {
        *g = None;
        WAITING.store(false, Release);
        DONE.notify_all();
    }
}

fn at_frames(job: Job) -> Result<(), String> {
    let mut g = JOB.lock().unwrap();
    *g = Some(job);
    WAITING.store(true, Release);
    let mut seen = COUNT.load(Relaxed);
    while g.is_some() {
        let (next, t) = DONE.wait_timeout(g, Duration::from_secs(60)).unwrap();
        g = next;
        if t.timed_out() && std::mem::replace(&mut seen, COUNT.load(Relaxed)) == COUNT.load(Relaxed) {
            *g = None;
            WAITING.store(false, Release);
            return Err("the game makes no frames".into());
        }
    }
    Ok(())
}

fn frames_pass(n: u32) -> Result<(), String> {
    let mut left = n;
    at_frames(Box::new(move || {
        left = left.saturating_sub(1);
        left == 0
    }))
}

/// The clock's 28 factors and its pulse of slow motion (strength, then its start, full, end of full and end in 1/1440 s of clock 3), as
/// they stand: into the log.
pub fn clock() {
    let c = host::at(CLOCK);
    // SAFETY: the game's clock, read between its frames (`frame` runs on its main thread, `clock` from a list's thread: a frame's
    // worth of change at most, for a look).
    let f = |o: usize| unsafe { ((c + o) as *const f32).read() };
    let i = |o: usize| unsafe { ((c + o) as *const i32).read() };
    let factors: Vec<String> = (0..28).filter(|k| f(0x54 + 4 * k) != 1.0).map(|k| format!("{k}: {}", f(0x54 + 4 * k))).collect();
    say!(
        "clock: factors not 1: {}; the pulse {} from {} to {}, {} and {} (clock 3 at {}); clock 0's factors {}",
        if factors.is_empty() { "none".into() } else { factors.join(", ") },
        f(0x1a8), i(0x1ac), i(0x1b0), i(0x1b4), i(0x1b8), i(0x34), f(0x10)
    );
}

/// The rate pretended now, if any.
pub fn pretended() -> Option<f64> {
    let p = PRETEND.load(Acquire);
    (p != 0).then(|| 1.0 / f32::from_bits(p) as f64)
}
/// Each frame lasts `1/rate` s for the game from now on; 0: as long as it takes. Several: they take turns, a rate that jumps (`pretended` then gives their mean).
pub fn pretend(rates: &[u32]) {
    let long: Vec<f32> = rates.iter().filter(|&&r| r != 0).map(|&r| 1.0 / r.clamp(10, 100_000) as f32).collect();
    let mean = long.iter().sum::<f32>() / long.len().max(1) as f32;
    *TURNS.lock().unwrap() = (if long.len() > 1 { long } else { Vec::new() }, 0);
    PRETEND.store(if mean == 0.0 { 0 } else { mean.to_bits() }, Release);
}

ours! {
    clock_update(also): 0x14bd60, fn(*mut u8), clock_update_;
}
host::for_game! {
    fn clock_update_(clock: *mut u8) {
        clock_update(clock)
    }
}
/// The clock's step is the counter's distance from its last reading (+0x1c0); pretending puts that reading so far back.
fn clock_update(clock: *mut u8) {
    let p = PRETEND.load(Acquire);
    if p != 0 {
        let mut turns = TURNS.lock().unwrap();
        let (n, turn) = (turns.0.len(), turns.1);
        let long = if n > 0 { turns.0[turn % n] } else { f32::from_bits(p) };
        turns.1 = turn + 1;
        let back = (long as f64 * sys::counter_frequency() as f64) as u64;
        // SAFETY: the clock's own object, which this function is handed each frame.
        unsafe { (clock.add(0x1c0) as *mut u64).write(sys::counter().wrapping_sub(back)) };
    } else {
        // SAFETY: as above.
        let last = unsafe { &mut *(clock.add(0x1c0) as *mut u64) };
        let (now, frequency) = (sys::counter(), sys::counter_frequency() as f64);
        if *last != 0 && let Some(step) = crate::evenly::step(now.wrapping_sub(*last) as f64 / frequency) {
            *last = now.wrapping_sub((step * frequency) as u64);
        }
    }
    let before = crate::ticks::now(clock);
    own::clock_update()(clock);
    crate::ticks::clock_moved(before, clock);
}

/// The clocks that wind, water and all else swaying in the pictures go by (seconds since these stamps, 0x1c7380) stand at so many seconds now: two films can be held against each other.
pub fn pictures_clock(seconds: f32) -> Result<(), String> {
    at_frames(Box::new(move || {
        for (stamp, clock) in [(0xfa4d40u32, 0xf297a4u32), (0xfa4d44, 0xf297d4)] {
            // SAFETY: two words of the program's own data, between two of its frames.
            unsafe { *(host::at(stamp) as *mut i32) = *(host::at(clock) as *const i32) - (seconds * 1440.0) as i32 };
        }
        true
    }))
}

/// The ways to read eight bytes as numbers.
const KINDS: [&str; 6] = ["f32", "f32", "f64", "i32", "i32", "i64"];
const KIND_AT: [u64; 6] = [0, 4, 0, 0, 4, 0];

fn value(kind: usize, v: u64) -> f64 {
    let half = (v >> (KIND_AT[kind] * 8)) as u32;
    match kind {
        0 | 1 => f32::from_bits(half) as f64,
        2 => f64::from_bits(v),
        3 | 4 => half as i32 as f64,
        _ => v as i64 as f64,
    }
}

/// From `a` to `b` in one reading; none when these don't look like such numbers, or it stood still.
fn step(kind: usize, a: u64, b: u64) -> Option<f64> {
    let (x, y) = (value(kind, a), value(kind, b));
    let d = y - x;
    let fits = |v: f64, lo: f64, hi: f64| v == 0.0 || (lo..hi).contains(&v.abs());
    let ok = match kind {
        0 | 1 => fits(x, 1e-7, 1e9) && fits(y, 1e-7, 1e9),
        2 => fits(x, 1e-9, 1e13) && fits(y, 1e-9, 1e13),
        _ => d.abs() <= 1e9,
    };
    (ok && d != 0.0).then_some(d)
}

/// The memory to look through: all that may be written but the game's blocks for the card and the frames' memory, in pieces.
fn spans() -> Vec<(u64, usize)> {
    let blocks = crate::memory::blocks();
    let mut out = Vec::new();
    for (a, n) in sys::memory::writable() {
        if blocks.iter().any(|&(b, m)| a < b + m && b < a + n) {
            continue;
        }
        let (mut p, to) = (a, a + n);
        while p < to {
            let k = (to - p).min(4 << 20);
            out.push((p as u64, k));
            p += k;
        }
    }
    out
}

/// `f` for each of `n` pieces of work on several threads; what each gives, in no order.
fn spread<R: Send>(n: usize, f: impl Fn(usize) -> Vec<R> + Sync) -> Vec<R> {
    let next = AtomicUsize::new(0);
    let threads = std::thread::available_parallelism().map_or(4, |x| x.get()).min(16);
    std::thread::scope(|s| {
        let l: Vec<_> = (0..threads)
            .map(|_| {
                s.spawn(|| {
                    let mut out = Vec::new();
                    loop {
                        let i = next.fetch_add(1, Relaxed);
                        if i >= n {
                            return out;
                        }
                        out.extend(f(i));
                    }
                })
            })
            .collect();
        l.into_iter().flat_map(|h| h.join().unwrap()).collect()
    })
}

/// A piece of memory as eight-byte words, as it is now; none if it was given back meanwhile (other threads, ours and the driver's,
/// take and give back memory while the game's main thread stands here; others writing only blurs a number).
fn words(at: u64, bytes: usize) -> Option<Vec<u64>> {
    let mut b = vec![0u8; bytes & !7];
    sys::memory::peek(at as usize, &mut b).then(|| b.chunks_exact(8).map(|w| u64::from_le_bytes(w.try_into().unwrap())).collect())
}
/// Eight bytes at each place (in rising order), read a page at a time; none where the page is gone.
fn now_all(at: &[u64]) -> Vec<Option<u64>> {
    let mut out = Vec::with_capacity(at.len());
    let mut page: Option<(u64, Option<Vec<u64>>)> = None;
    for &a in at {
        let p = a & !0xfff;
        if page.as_ref().is_none_or(|x| x.0 != p) {
            page = Some((p, words(p, 0x1000)));
        }
        out.push(page.as_ref().and_then(|x| x.1.as_ref()).map(|w| w[((a - p) / 8) as usize]));
    }
    out
}

/// Eight bytes that change, and the readings in which they go on steadily so far.
#[derive(Clone, Copy)]
struct Unit {
    at: u64,
    last: u64,
    step: [f32; 6],
    alive: u8,
}

/// Everything that goes on in one direction by about the same amount, frame after frame.
/// A fingerprint of each page (4 KB) of the memory looked through, as it is now.
fn prints() -> HashMap<u64, u64> {
    let l = spans();
    spread(l.len(), |i| {
        let Some(w) = words(l[i].0, l[i].1) else { return vec![] };
        w.chunks(512).enumerate().map(|(k, page)| (l[i].0 + k as u64 * 4096, page.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, x| (h ^ x).wrapping_mul(0x100_0000_01b3).rotate_left(29)))).collect()
    })
    .into_iter()
    .collect()
}

/// Everything that goes on in one direction by about the same amount, frame after frame. (Only pages that changed over three frames
/// are copied to compare: what goes on steadily changes every frame, and a copy of all would take gigabytes beside other ports.)
fn going_on() -> Result<Vec<Unit>, String> {
    enum Stage {
        Prints(Option<HashMap<u64, u64>>, BTreeSet<u64>, u32),
        Copy(Vec<u64>),
        Compare(Vec<(u64, Vec<u64>)>),
        Narrow(Vec<Unit>, u32),
    }
    let found = Arc::new(Mutex::new(Vec::new()));
    let out = found.clone();
    let mut stage = Stage::Prints(None, BTreeSet::new(), 0);
    at_frames(Box::new(move || {
        let t = std::time::Instant::now();
        match &mut stage {
            Stage::Prints(last, changed, n) => {
                let now = prints();
                if let Some(last) = last {
                    changed.extend(now.iter().filter(|(p, h)| last.get(p).is_some_and(|x| x != *h)).map(|(p, _)| *p));
                }
                *n += 1;
                if *n == 4 {
                    say!("steps: {} MB in pages, {} MB of them changed over three frames ({:.0} ms the last look)", now.len() >> 8, changed.len() >> 8, t.elapsed().as_secs_f64() * 1e3);
                    stage = Stage::Copy(std::mem::take(changed).into_iter().collect());
                } else {
                    *last = Some(now);
                }
            }
            Stage::Copy(pages) => {
                // (Pages side by side go together, up to 4 MB.)
                let mut l: Vec<(u64, usize)> = Vec::new();
                for &p in pages.iter() {
                    match l.last_mut() {
                        Some((a, n)) if *a + *n as u64 == p && *n < 4 << 20 => *n += 4096,
                        _ => l.push((p, 4096)),
                    }
                }
                let c = spread(l.len(), |i| words(l[i].0, l[i].1).map(|w| (l[i].0, w)).into_iter().collect());
                say!("steps: {} MB copied in {:.0} ms", l.iter().map(|x| x.1).sum::<usize>() >> 20, t.elapsed().as_secs_f64() * 1e3);
                stage = Stage::Compare(c);
            }
            Stage::Compare(c) => {
                let c = std::mem::take(c);
                let mut l = spread(c.len(), |i| {
                    let (at, old) = &c[i];
                    let mut l = Vec::new();
                    let Some(new) = words(*at, old.len() * 8) else { return l };
                    for (k, (&a, &b)) in old.iter().zip(&new).enumerate() {
                        let at = at + k as u64 * 8;
                        if a != b {
                            let mut u = Unit { at, last: b, step: [0.0; 6], alive: 0 };
                            for k in 0..6 {
                                if let Some(d) = step(k, a, b) {
                                    u.step[k] = d as f32;
                                    u.alive |= 1 << k;
                                }
                            }
                            if u.alive != 0 {
                                l.push(u);
                            }
                        }
                    }
                    l
                });
                l.sort_unstable_by_key(|u| u.at);
                say!("steps: {} numbers changed in a frame", l.len());
                stage = Stage::Narrow(l, 0);
            }
            Stage::Narrow(l, n) => {
                let parts = l.len().div_ceil(1 << 16);
                let kept = spread(parts, |p| {
                    let mut kept = Vec::new();
                    let part = &l[p << 16..((p + 1) << 16).min(l.len())];
                    let values = now_all(&part.iter().map(|u| u.at).collect::<Vec<_>>());
                    for (u, b) in part.iter().zip(values) {
                        let mut u = *u;
                        let Some(b) = b else { continue };
                        for k in 0..6 {
                            if u.alive >> k & 1 != 0 {
                                match step(k, u.last, b) {
                                    Some(d) if (0.3..3.4).contains(&(d as f32 / u.step[k])) => u.step[k] = d as f32,
                                    _ => u.alive &= !(1 << k),
                                }
                            }
                        }
                        u.last = b;
                        if u.alive != 0 {
                            kept.push(u);
                        }
                    }
                    kept
                });
                *l = kept;
                l.sort_unstable_by_key(|u| u.at);
                *n += 1;
                if *n == 8 {
                    say!("steps: {} of them go on steadily", l.len());
                    *out.lock().unwrap() = std::mem::take(l);
                    return true;
                }
            }
        }
        false
    }))?;
    Ok(std::mem::take(&mut *found.lock().unwrap()))
}

/// The numbers' values at the end of each of `frames` frames.
fn follow(at: &[u64], frames: usize) -> Result<Vec<u64>, String> {
    let found = Arc::new(Mutex::new(Vec::with_capacity(at.len() * (frames + 1))));
    let (out, at, n) = (found.clone(), at.to_vec(), at.len());
    at_frames(Box::new(move || {
        let mut g = out.lock().unwrap();
        // (What is gone reads as zero: it stands still from there on, and has no usual step.)
        g.extend(now_all(&at).into_iter().map(|v| v.unwrap_or(0)));
        g.len() >= n * (frames + 1)
    }))?;
    Ok(std::mem::take(&mut *found.lock().unwrap()))
}

/// The usual step of one number in one reading; none when it has no usual one.
fn usual(values: &[u64], n: usize, i: usize, kind: usize) -> Option<f64> {
    let rows = values.len() / n;
    let mut d: Vec<f64> = (1..rows).map(|r| value(kind, values[r * n + i]) - value(kind, values[(r - 1) * n + i])).collect();
    d.sort_by(f64::total_cmp);
    let m = d[d.len() / 2];
    if m == 0.0 || !m.is_finite() {
        return None;
    }
    // (Not every float can be met exactly.)
    let last = value(kind, values[(rows - 1) * n + i]);
    let grain = if kind < 2 { last.abs() * 1.2e-7 } else { 0.0 };
    let near = d.iter().filter(|x| (**x - m).abs() <= m.abs() * 0.12 + grain).count();
    (near * 10 >= d.len() * 6).then_some(m)
}

/// How far a number went a frame on average, from its first reading to its last.
fn mean(values: &[u64], n: usize, i: usize, kind: usize) -> f64 {
    let rows = values.len() / n;
    (value(kind, values[(rows - 1) * n + i]) - value(kind, values[i])) / (rows - 1) as f64
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
enum Pace {
    Frame,
    /// Moves only on some frames, as far each frame on average at both rates.
    FrameInSteps,
    /// Moves at the low rate and not at all at the high one: what it adds may be lost to rounding there.
    Still,
    Neither,
    /// Moves only on some frames, but keeps pace with time on average (as what is looked after less often far away).
    TimeInSteps,
    Time,
}

/// A number followed at both rates: its steps a frame there.
struct Found {
    at: u64,
    kind: usize,
    value: f64,
    low: f64,
    high: f64,
}

/// Numbers found by how they change (`find start`, then `find fell|rose|same|changed|near <numbers>`): first a copy of the memory as
/// it was, then the places left with their last value.
enum Seen {
    Copy(Vec<(u64, Vec<u64>)>),
    /// Place (bit 0: read as a whole number), last value's bits.
    Left(Vec<(u64, u32)>),
}
static FIND: Mutex<Option<Seen>> = Mutex::new(None);

/// A place for the log: an offset in the program, else the address.
fn place(a: u64) -> String {
    let base = host::base() as u64;
    let size = host::program().size as u64;
    if (base..base + size).contains(&a) { format!("+{:x}", host::known(a as usize)) } else { format!("{a:x}") }
}

/// Finds a number by how it changes, between two of the game's frames. `start`: a copy of the game's memory (but the blocks for the
/// card); then each step keeps the floats that fell, rose, stayed or changed since the last (none that are zero). Tells how many are
/// left, and the first few with their values.
pub fn find(how: &str) -> Result<(), String> {
    // (`near <number>...`: floats within 2 % of one of them, either sign; `near %5 <number>...` within 5 %.)
    let (within, near): (f64, Vec<f64>) = match how.strip_prefix("near") {
        Some(l) => {
            let w: Vec<&str> = l.split_whitespace().collect();
            let within = w.first().and_then(|x| x.strip_prefix('%')).and_then(|x| x.parse::<f64>().ok()).map_or(0.02, |p| p / 100.0);
            (within, w.iter().filter_map(|x| x.parse::<f64>().ok()).map(f64::abs).collect())
        }
        None => (0.02, Vec::new()),
    };
    let how = if near.is_empty() { how.to_string() } else { "near".to_string() };
    let told = Arc::new(Mutex::new(String::new()));
    let out = told.clone();
    at_frames(Box::new(move || {
        // (As floats of a plausible size, and as whole numbers from 1 to a million.)
        let value = |bits: u32, whole: bool| if whole { Some(bits as i32 as f64).filter(|v| (1.0..1e6).contains(v)) } else { Some(f32::from_bits(bits)).filter(|v| v.is_finite() && (1e-3..1e6).contains(&v.abs())).map(|v| v as f64) };
        let kept = |old: u32, new: u32, whole: bool| {
            let (Some(a), Some(b)) = (value(old, whole), value(new, whole)) else { return false };
            match how.as_str() {
                "fell" => b < a,
                "rose" => b > a,
                "same" => b == a,
                "near" => !whole && near.iter().any(|n| (b.abs() - n).abs() <= n * within),
                _ => b != a,
            }
        };
        let mut g = FIND.lock().unwrap();
        if how == "start" {
            let l = spans();
            let c = spread(l.len(), |i| words(l[i].0, l[i].1).map(|w| (l[i].0, w)).into_iter().collect());
            *out.lock().unwrap() = format!("{} MB kept to compare with", c.iter().map(|x| x.1.len() * 8).sum::<usize>() >> 20);
            *g = Some(Seen::Copy(c));
            return true;
        }
        let left: Vec<(u64, u32)> = match g.take() {
            None => {
                *out.lock().unwrap() = "find start first".into();
                return true;
            }
            Some(Seen::Copy(c)) => spread(c.len(), |i| {
                let (at, old) = &c[i];
                let Some(new) = words(*at, old.len() * 8) else { return vec![] };
                let mut l = Vec::new();
                for (k, (o, n)) in old.iter().zip(&new).enumerate() {
                    for half in 0..2 {
                        let (a, b) = ((o >> (32 * half)) as u32, (n >> (32 * half)) as u32);
                        for whole in [false, true] {
                            if kept(a, b, whole) {
                                l.push((at + k as u64 * 8 + half * 4 + whole as u64, b));
                            }
                        }
                    }
                }
                l
            }),
            Some(Seen::Left(mut before)) => {
                before.sort_unstable_by_key(|x| x.0);
                let now = now_all(&before.iter().map(|x| x.0 & !7).collect::<Vec<_>>());
                before
                    .into_iter()
                    .zip(now)
                    .filter_map(|((a, old), w)| {
                        let v = (w? >> (8 * (a & 4))) as u32;
                        kept(old, v, a & 1 != 0).then_some((a, v))
                    })
                    .collect()
            }
        };
        let shown = |a: u64, v: u32| format!("{}={}", place(a & !1), if a & 1 != 0 { format!("{}", v as i32) } else { format!("{}", f32::from_bits(v)) });
        let some: Vec<String> = left.iter().take(24).map(|&(a, v)| shown(a, v)).collect();
        *out.lock().unwrap() = format!("{} numbers left: {}", left.len(), some.join(" "));
        // (When few are left, all of them into `<own folder>/find.txt`.)
        if left.len() <= 5000 {
            let all: Vec<String> = left.iter().map(|&(a, v)| shown(a, v)).collect();
            let _ = std::fs::write(crate::places::own().join("find.txt"), all.join("\n"));
        }
        *g = Some(Seen::Left(left));
        true
    }))?;
    say!("find: {}", told.lock().unwrap());
    Ok(())
}

/// Who writes four bytes at `at`, for so many frames: each place in the code once, into the log, with those it was called from. (The
/// processor itself watches the place, in the threads there are; for test runs only.)
pub fn writes(at: u64, frames: u32, reads: bool) -> Result<(), String> {
    static SEEN: Mutex<Vec<u64>> = Mutex::new(Vec::new());
    fn told(code: u64, word: usize, way: &[u64]) {
        let mut s = SEEN.lock().unwrap();
        if s.len() < 24 && !s.contains(&code) {
            s.push(code);
            say!("  {} is touched by the code before {}, called from {}", place(word as u64), crate::report::place(code), way.iter().take(8).map(|a| crate::report::place(*a)).collect::<Vec<_>>().join(" "));
        }
    }
    SEEN.lock().unwrap().clear();
    sys::fault::each_use(at as usize, reads, told);
    let r = frames_pass(frames);
    sys::fault::each_use(0, false, told);
    say!("writes: {} places in the code {} {} in {frames} frames", SEEN.lock().unwrap().len(), if reads { "touched" } else { "wrote" }, place(at));
    r
}

/// The float at `at` at the end of each of so many frames: how far it went a frame and a second of the game's (at the rate pretended),
/// and in how many frames it changed, into the log.
pub fn track(at: u64, frames: u32) -> Result<(), String> {
    let values = follow(&[at & !7], frames as usize)?;
    let f: Vec<f32> = values.iter().map(|w| f32::from_bits((w >> (8 * (at & 4))) as u32)).collect();
    let (first, last) = (f[0], f[f.len() - 1]);
    let changed = f.windows(2).filter(|w| w[0].to_bits() != w[1].to_bits()).count();
    let a_frame = (last as f64 - first as f64) / frames.max(1) as f64;
    let rate = pretended().map_or(String::new(), |r| format!(", {} a second of the game's", shown_step(a_frame * r)));
    say!("track: {}: {first} to {last} in {frames} frames: {} a frame{rate}; changed in {changed} frames", place(at), shown_step(a_frame));
    Ok(())
}

/// A step a frame for the answer: small ones as powers of ten.
fn shown_step(x: f64) -> String {
    if x != 0.0 && x.abs() < 1e-3 { format!("{x:+.3e}") } else { format!("{x:+.6}") }
}

/// The objects the last `objects` found, the nearest to the hero first.
pub static FOUND: Mutex<Vec<u64>> = Mutex::new(Vec::new());

/// Objects of one class (`objects <its table> [<place in the object>...]`): every place in the game's memory that begins with the
/// class's table of functions (its offset in the program, as the class's constructor writes it at +0), with where the object is in the
/// world (centimetres) and the eight bytes at each place asked for, the nearest to the hero first; into the log and
/// `<own folder>/objects-<table>.txt`. (After another port's.)
pub fn objects(how: &str) -> Result<(), String> {
    let w: Vec<u64> = how.split_whitespace().map(|x| u64::from_str_radix(x.trim_start_matches("0x"), 16)).collect::<Result<_, _>>().map_err(|e| e.to_string())?;
    let (&table, fields) = w.split_first().ok_or("which class's table?")?;
    let fields = fields.to_vec();
    let table = host::at(table as u32) as u64;
    let told = Arc::new(Mutex::new(Vec::<String>::new()));
    let out = told.clone();
    at_frames(Box::new(move || {
        let l = spans();
        let mut found: Vec<u64> = spread(l.len(), |i| {
            let (at, n) = l[i];
            words(at, n).map_or(vec![], |w| w.iter().enumerate().filter(|x| *x.1 == table).map(|(k, _)| at + k as u64 * 8).collect())
        });
        // (Where it is in the world: through the joint of its parent where it hangs on one; an object whose place says nothing where its
        // parent is.)
        let at = |o: u64| {
            let p = crate::probe::in_world(o as usize).ok()?;
            if p != [0.0; 3] {
                return Some(p);
            }
            let parent = words(o + 0x38, 8)?[0];
            if parent == 0 { Some(p) } else { crate::probe::in_world(parent as usize).ok() }
        };
        let h = hero();
        let me = if h != 0 { at(h) } else { None };
        let far = |o: u64| match (at(o), me) {
            (Some(p), Some(m)) if p.iter().all(|x| x.is_finite() && x.abs() < 1e7) => p.iter().zip(m).map(|(a, b)| (a - b) * (a - b)).sum::<f32>().sqrt(),
            _ => f32::INFINITY,
        };
        found.sort_by(|a, b| far(*a).total_cmp(&far(*b)).then(a.cmp(b)));
        *FOUND.lock().unwrap() = found.clone();
        let mut lines = Vec::new();
        for o in found {
            let Some(p) = at(o) else { continue };
            let mut line = format!("{o:x} at {:.1} {:.1} {:.1}, {:.1} m away", p[0], p[1], p[2], far(o) / 100.0);
            for &k in &fields {
                if let Some(v) = words(o + k, 8) {
                    line += &format!(" +{k:x}={:x}", v[0]);
                }
            }
            lines.push(line);
        }
        *out.lock().unwrap() = lines;
        true
    }))?;
    let lines = std::mem::take(&mut *told.lock().unwrap());
    say!("objects: {} with the table {how}", lines.len());
    for l in lines.iter().take(60) {
        say!("  {l}");
    }
    let _ = std::fs::write(crate::places::own().join(format!("objects-{:x}.txt", w[0])), lines.join("\n"));
    Ok(())
}

/// What stands within so many metres of a place: its class's table (from the program's start on), the object, how far off, and where. (`near` says how.)
fn around(me: [f32; 3], metres: f32) -> Vec<(u64, u64, f32, [f32; 3])> {
    let (base, r) = (host::base() as u64, metres * 100.0);
    let (lo, hi) = (base + 0xdb_c000, base + 0xe9_8268);
    let l = spans();
    spread(l.len(), |i| {
        let (at, n) = l[i];
        let Some(w) = words(at, n) else { return vec![] };
        let mut got = Vec::new();
        for (k, &t) in w.iter().enumerate() {
            // (A table's address is a multiple of 8; the object's place 0x120 further on, in the same piece read.)
            if t < lo || t >= hi || t & 7 != 0 || k + 0x25 >= w.len() {
                continue;
            }
            let f = |j: usize, half: u32| f32::from_bits((w[k + j] >> half) as u32);
            let p = [f(0x24, 0), f(0x24, 32), f(0x25, 0)];
            if p.iter().all(|x| x.is_finite()) {
                let d = p.iter().zip(me).map(|(a, b)| (a - b) * (a - b)).sum::<f32>().sqrt();
                if d <= r {
                    got.push((t - base, at + k as u64 * 8, d, p));
                }
            }
        }
        got
    })
}
/// What moves near the hero (`moving <metres> [<frames> [<table>]]`, of one class alone if its table is named): everything `near` would find, looked at twice, 15 frames apart if not said otherwise, that isn't where it
/// was. The one that went farthest first; `object<n>` then names them, for `log`.
pub fn moving(metres: f32, frames: u32, only: Option<u64>) -> Result<(), String> {
    let first: Arc<Mutex<Vec<(u64, u64, f32, [f32; 3])>>> = Arc::default();
    let keep = first.clone();
    at_frames(Box::new(move || {
        let h = hero() as usize;
        if h != 0 && let Ok(me) = crate::probe::in_world(h) {
            *keep.lock().unwrap() = around(me, metres);
        }
        true
    }))?;
    frames_pass(frames)?;
    let told = Arc::new(Mutex::new(Vec::<String>::new()));
    let out = told.clone();
    at_frames(Box::new(move || {
        let mut l: Vec<(f32, u64, u64, [f32; 3], [f32; 3])> = Vec::new();
        for &(table, o, _, was) in first.lock().unwrap().iter() {
            let Some(w) = words(o, 0x130) else { continue };
            let f = |j: usize, half: u32| f32::from_bits((w[j] >> half) as u32);
            let p = [f(0x24, 0), f(0x24, 32), f(0x25, 0)];
            let d = p.iter().zip(was).map(|(a, b)| (a - b) * (a - b)).sum::<f32>().sqrt();
            if w[0] == host::at(table as u32) as u64 && (2.0..5000.0).contains(&d) && only.is_none_or(|t| t == table) {
                l.push((d, table, o, was, p));
            }
        }
        l.sort_by(|a, b| b.0.total_cmp(&a.0));
        *FOUND.lock().unwrap() = l.iter().map(|x| x.2).collect();
        *out.lock().unwrap() = l.iter().map(|(d, t, o, a, b)| format!("+{t:x} {o:x}: {d:.0} cm, from {:.0} {:.0} {:.0} to {:.0} {:.0} {:.0}", a[0], a[1], a[2], b[0], b[1], b[2])).collect();
        true
    }))?;
    let lines = told.lock().unwrap();
    say!("moving: {} things within {metres} m went on in {frames} frames", lines.len());
    lines.iter().take(60).for_each(|l| say!("  {l}"));
    Ok(())
}
/// What the physics can throw about near the hero (`bodies [<metres>]`), by the engine's own lists of things by class: those in the world whose place is the
/// physics' to say (+0x270 is 2) and that have a body in it. The nearest first; `object<n>` then names them, for `throw` and `log`.
pub fn bodies(metres: f32) -> Result<(), String> {
    let told = Arc::new(Mutex::new(Vec::<String>::new()));
    let out = told.clone();
    at_frames(Box::new(move || {
        let Ok(me) = crate::probe::in_world(hero() as usize) else { return true };
        let mut l: Vec<(f32, u64, u32, [f32; 3])> = Vec::new();
        for class in 5..42u32 {
            let mut o = words(host::at(0x8187ec0) as u64 + 0x18178 + class as u64 * 16, 8).map_or(0, |w| w[0]);
            for _ in 0..20_000 {
                let Some(w) = (o != 0).then(|| words(o, 0x2a0)).flatten() else { break };
                let four = |at: usize| (w[at / 8] >> (at % 8 * 8)) as u32;
                let there = four(0xe4) >> 8 & 0xff != 0;
                if there && four(0x270) == 2 && four(0x294) != 0x7fff_ffff && o != hero()
                    && let Ok(p) = crate::probe::in_world(o as usize)
                {
                    let d = p.iter().zip(me).map(|(a, b)| (a - b) * (a - b)).sum::<f32>().sqrt();
                    if d < metres * 100.0 {
                        l.push((d, o, class, p));
                    }
                }
                o = w[0x88 / 8];
            }
        }
        l.sort_by(|a, b| a.0.total_cmp(&b.0));
        *FOUND.lock().unwrap() = l.iter().map(|x| x.1).collect();
        *out.lock().unwrap() = l.iter().map(|(d, o, c, p)| format!("{o:x}, class {c}: {:.1} m away at {:.1} {:.1} {:.1}", d / 100.0, p[0], p[1], p[2])).collect();
        true
    }))?;
    let lines = told.lock().unwrap();
    say!("bodies: {} within {metres} m", lines.len());
    lines.iter().take(40).for_each(|l| say!("  {l}"));
    Ok(())
}
/// Puts the hero where the nearest thing of a class stands (`stand <table> [<metres>]`), by the class's table as `near` tells it: at a race's sign, for one.
pub fn stand(table: &str, metres: f32) -> Result<(), String> {
    let table = u64::from_str_radix(table.trim_start_matches('+'), 16).map_err(|_| format!("{table} isn't a table"))?;
    let told = Arc::new(Mutex::new(String::new()));
    let out = told.clone();
    at_frames(Box::new(move || {
        let h = hero() as usize;
        let me = if h != 0 { crate::probe::in_world(h).ok() } else { None };
        *out.lock().unwrap() = match me {
            None => "the hero isn't in the world".into(),
            Some(me) => match around(me, metres).into_iter().filter(|x| x.0 == table).min_by(|a, b| a.2.total_cmp(&b.2)) {
                None => format!("nothing of +{table:x} within {metres} m"),
                Some((_, o, d, p)) => match crate::probe::put(h, [p[0], p[1], p[2] + 60.0]) {
                    Ok(()) => format!("at {o:x}, {:.1} m from before: {:.0} {:.0} {:.0}", d / 100.0, p[0], p[1], p[2]),
                    Err(e) => e,
                },
            },
        };
        true
    }))?;
    say!("stand: {}", told.lock().unwrap());
    Ok(())
}
/// The classes of what stands near the hero (`near <metres>`): every place in the game's memory whose eight bytes are a class's table of
/// functions (the program's tables lie from 0xdbc000 to 0xe98268) and whose object's place (+0x120) is within so many metres of the
/// hero's, counted by table, the most first, with the nearest of each; into the log and `<own folder>/near.txt`. To find the tables of
/// people, cars and enemies for `objects`.
pub fn near(metres: f32) -> Result<(), String> {
    let told = Arc::new(Mutex::new(Vec::<String>::new()));
    let out = told.clone();
    at_frames(Box::new(move || {
        let h = hero();
        let Some(me) = (h != 0).then(|| crate::probe::in_world(h as usize).ok()).flatten() else {
            *out.lock().unwrap() = vec!["the hero isn't in the world".into()];
            return true;
        };
        let found = around(me, metres);
        let mut by: HashMap<u64, (usize, u64, f32)> = HashMap::new();
        for (t, o, d, _) in found {
            let e = by.entry(t).or_insert((0, o, f32::INFINITY));
            e.0 += 1;
            if d < e.2 {
                (e.1, e.2) = (o, d);
            }
        }
        let mut l: Vec<_> = by.into_iter().collect();
        l.sort_by(|a, b| b.1.0.cmp(&a.1.0).then(a.0.cmp(&b.0)));
        *out.lock().unwrap() = l.iter().map(|(t, (n, o, d))| format!("table +{t:x}: {n}, the nearest {o:x} {:.1} m away", d / 100.0)).collect();
        true
    }))?;
    let lines = std::mem::take(&mut *told.lock().unwrap());
    say!("near: {} classes within {metres} m", lines.len());
    for l in lines.iter().take(50) {
        say!("  {l}");
    }
    let _ = std::fs::write(crate::places::own().join("near.txt"), lines.join("\n"));
    Ok(())
}

/// The search at two pretended rates; the answer goes to `<own folder>/<name>.txt`.
pub fn search(name: &str, low: u32, high: u32) -> Result<(), String> {
    use std::fmt::Write;
    pretend(&[low]);
    frames_pass(low * 2)?;
    let units = going_on()?;
    let at: Vec<u64> = units.iter().map(|u| u.at).collect();
    if at.is_empty() {
        pretend(&[]);
        return Err("nothing goes on".into());
    }
    let a = follow(&at, 40)?;
    pretend(&[high]);
    frames_pass(high)?;
    let b = follow(&at, 160)?;
    // (Once more at the low rate: what stopped or started meanwhile on its own, a car at a light, isn't taken for the rate's doing.)
    pretend(&[low]);
    frames_pass(low)?;
    let c = follow(&at, 40)?;
    pretend(&[]);
    let more = high as f64 / low as f64;
    let mut l: Vec<(Pace, Found)> = Vec::new();
    for (i, u) in units.iter().enumerate() {
        // (One line for a place: the first reading that holds.)
        let Some((kind, low)) = (0..6).filter(|k| u.alive >> k & 1 != 0).find_map(|k| usual(&a, at.len(), i, k).map(|m| (k, m))) else { continue };
        let high = usual(&b, at.len(), i, kind).unwrap_or(0.0);
        let (ma, mb, mc) = (mean(&a, at.len(), i, kind), mean(&b, at.len(), i, kind), mean(&c, at.len(), i, kind));
        // (The same at the low rate before and after, or nothing can be said.)
        let again = usual(&c, at.len(), i, kind).is_some_and(|x| (x / low - 1.0).abs() < 0.12) || (ma != 0.0 && (mc / ma - 1.0).abs() < 0.15);
        let pace = match high / low {
            _ if !again => Pace::Neither,
            x if (x - 1.0).abs() < 0.12 => Pace::Frame,
            x if (x * more - 1.0).abs() < 0.2 => Pace::Time,
            _ if ma != 0.0 && mb == 0.0 && b[i] == b[b.len() - at.len() + i] => Pace::Still,
            _ if ma != 0.0 && (mb / ma * more - 1.0).abs() < 0.25 => Pace::TimeInSteps,
            _ if ma != 0.0 && (mb / ma - 1.0).abs() < 0.15 => Pace::FrameInSteps,
            _ => Pace::Neither,
        };
        l.push((pace, Found { at: u.at + KIND_AT[kind], kind, value: value(kind, b[b.len() - at.len() + i]), low, high }));
    }
    let counts: BTreeMap<Pace, usize> = l.iter().fold(BTreeMap::new(), |mut m, x| {
        *m.entry(x.0).or_default() += 1;
        m
    });
    let count = |p: Pace| counts.get(&p).copied().unwrap_or(0);
    let (f, t, n) = (count(Pace::Frame) + count(Pace::FrameInSteps), count(Pace::Time) + count(Pace::TimeInSteps), count(Pace::Neither) + count(Pace::Still));
    // The same step in the same reading is most likely the same code's doing.
    let mut groups: BTreeMap<(Pace, usize, String), Vec<Found>> = BTreeMap::new();
    for (p, f) in l {
        groups.entry((p, f.kind, format!("{:.2e}", f.low))).or_default().push(f);
    }
    let mut groups: Vec<_> = groups.into_iter().collect();
    groups.sort_by_key(|((p, ..), l)| (*p, std::cmp::Reverse(l.len())));
    let mut s = format!("At {low}, at {high} and again at {low} frames a second (pretended); only what does the same at {low} both times is sorted. Each line: reading, step a frame at both, how many, a value, where (+offset: in the program).\n");
    let mut last = None;
    for ((p, kind, _), l) in &groups {
        if last != Some(*p) {
            last = Some(*p);
            let name = match p {
                Pace::Frame => "by the frame",
                Pace::FrameInSteps => "by the frame, on some frames only",
                Pace::Still => "standing still at the high rate (lost to rounding?)",
                Pace::Neither => "neither",
                Pace::TimeInSteps => "by time, on some frames only",
                Pace::Time => "by time",
            };
            let _ = writeln!(s, "\n== {name}: {}", count(*p));
        }
        let some = if matches!(p, Pace::Frame | Pace::FrameInSteps | Pace::Still) { usize::MAX } else { 6 };
        let places: Vec<String> = l.iter().take(some).map(|f| place(f.at)).collect();
        let _ = writeln!(s, "{} {} {} x{} value {} at {}", KINDS[*kind], shown_step(l[0].low), shown_step(l[0].high), l.len(), shown_step(l[0].value).trim_start_matches('+'), places.join(" "));
    }
    let file = crate::places::own().join(format!("{name}.txt"));
    std::fs::write(&file, s).map_err(|e| e.to_string())?;
    say!("steps: done: by the frame {f}, by time {t}, neither {n}: {name}.txt");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn readings() {
        let two = |a: f32, b: f32| (b.to_bits() as u64) << 32 | a.to_bits() as u64;
        // (The high half goes on, the low one stands still.)
        assert_eq!(step(1, two(1.0, 2.0), two(1.0, 2.5)), Some(0.5));
        assert_eq!(step(0, two(1.0, 2.0), two(1.0, 2.5)), None);
        assert_eq!(step(3, 5, 6), Some(1.0));
        // A counter isn't taken for a float.
        assert_eq!(step(0, 5, 6), None);
        assert_eq!(step(2, 1.5f64.to_bits(), 1.75f64.to_bits()), Some(0.25));
    }

    #[test]
    fn the_usual_step() {
        // One number over eleven frames, starting over once.
        let v: Vec<u64> = (0..11).map(|i| ((i % 7) as f32 * 0.25).to_bits() as u64).collect();
        assert_eq!(usual(&v, 1, 0, 0), Some(0.25));
        // No usual step: it jumps about.
        let v: Vec<u64> = [1.0f32, 3.0, 2.0, 7.0, 6.5, 9.0, 1.0].iter().map(|x| x.to_bits() as u64).collect();
        assert_eq!(usual(&v, 1, 0, 0), None);
    }
}
