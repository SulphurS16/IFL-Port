//! What a package of the game's files brings for the card, seen when the engine has loaded it and puts its addresses right: the shader
//! programs in it are made then and its textures sent, long before something is drawn with them.

use crate::say;
use host::{for_game, ours, theirs};
use std::cell::Cell;
use std::collections::VecDeque;
use std::sync::{Condvar, Mutex, Once};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::*};
use std::time::{Duration, Instant};

theirs! {
    // Whether a load holds the game: the world comes in and the picture is covered.
    held: 0x5d1180, fn(usize) -> u8;
    // Takes in what the reading threads have done.
    news: 0x38bec0, fn(usize);
    // One step for a package that is under way.
    step: 0x386e90, fn(usize);
    // Goes through a list of places; less than 0 at its end.
    next_place: 0x6b5840, fn(*mut Places) -> i32;
    // Where a place of a package lies in memory.
    in_memory: 0x6d0e20, fn(usize, i32, *mut usize) -> usize;
    // Gives the memory of a package's segment back.
    give_back: 0x38b350, fn(usize, usize, usize);
    // Takes a thing out of the world, with what hangs on it.
    remove: 0x2ddbd0, fn(usize);
    // The loading screen's package goes.
    let_go: 0x494020, fn();
    // A name's number, and whether two names differ.
    number_of: 0x6c9320, fn(usize) -> u32;
    differ: 0x6c9370, fn(usize, usize) -> i32;
}
/// Where the engine is in such a list.
#[repr(C)]
struct Places {
    next: *const u8,
    end: *const u8,
    base: i32,
    last: i32,
    again: i32,
}

/// The loading screen: what it does, since when on the clock of what is shown, whether the place is ready, whether the screen is to be dropped.
mod screen {
    pub const SINCE: usize = 4;
    pub const READY: usize = 9;
    pub const DROPPED: usize = 10;
    /// Its package loads; it stands; its package goes.
    pub const COMES: i32 = 1;
    pub const STANDS: i32 = 3;
    pub const OVER: i32 = 5;
    /// How long it stands at least on the console, in the clock's ticks.
    pub const AT_LEAST: i32 = 2 * 1440;
    pub const CLOCK: u32 = 0xf297d4;
    /// The name of its package, and the packages by their names: how many rows, where they stand.
    pub const NAME: u32 = 0x7f9d8d0;
    pub const ROWS: u32 = 0x1f7b798;
    pub const TABLE: u32 = 0x1f7b7a0;
}
/// Whether the loading screen's package is there, or nobody knows of one.
/// # Safety
/// On the main thread, which alone changes the list of packages.
unsafe fn screens_package_is_there() -> bool {
    unsafe {
        let rows = *(host::at(screen::ROWS) as *const u32);
        if rows == 0 {
            return true;
        }
        let name = host::at(screen::NAME);
        let number = theirs::number_of()(name);
        let mut e = *(*(host::at(screen::TABLE) as *const usize) as *const usize).add((number % rows) as usize);
        while e != 0 {
            if *(e as *const u32) == number && theirs::differ()(name, e + 8) == 0 {
                let package = *((e + 0x10) as *const usize);
                return package == 0 || *((package + 0x88) as *const i32) == 4;
            }
            e = *((e + 0x18) as *const usize);
        }
        true
    }
}
/// Where the engine keeps the packages under way, and what it needs beside them.
mod at {
    pub const WORLD: usize = 0x8187ec0;
    pub const NEWS: usize = 0x1f7c190;
    pub const UNDER_WAY: usize = 0x1f7b790;
    /// The number of the frame.
    pub const FRAME: usize = 0x1f642a4;
    /// Whoever goes through the list below stands in a list of its own, so that a package taken out moves them on.
    pub const WALKERS: usize = 0x1f7b838;
    /// Of the packages under way: the first of them, until when their work goes on this frame (on the processor's counter; read by what a
    /// step does), when it began, whether some wait for something.
    pub const FIRST: usize = 0x48;
    pub const UNTIL: usize = 0x58;
    pub const BEGAN: usize = 0x68;
    pub const WAITS: usize = 0x70;
    /// Of a package: the next one; its head in memory, which says at +0xb8 where its directory lies (there at +0x30 the segments, their number at +0x38);
    /// something of its own that a chunk of kind 6 brings; the request it is loaded for (at +0x6c how much that matters: 0, given up).
    pub const NEXT: usize = 0x28;
    pub const HEAD: usize = 0x80;
    pub const OF_KIND_6: usize = 0x90;
    pub const REQUEST: usize = 0xe0;
    /// The first of its things in the world (their list: the next one, then the thing itself), and the frame its step began in.
    pub const THINGS: usize = 0x110;
    pub const STEP_SINCE: usize = 0xc8;
}
/// Things that left the world with a part of the city, and in how many frames, since this was last asked.
static LEFT: [AtomicU32; 2] = [const { AtomicU32::new(0) }; 2];
pub fn told() -> Option<String> {
    let [things, frames] = LEFT.each_ref().map(|n| n.swap(0, Relaxed));
    (things > 0).then(|| format!("  {things} things left the world with their parts of the city, in {frames} pieces"))
}
/// Microseconds a frame while a load holds the game (0: as the game has it, for comparing: `slice <milliseconds>` in a list of steps).
pub static SLICE: AtomicU32 = AtomicU32::new(4_000);
/// A load that holds the game: when it began, how long its steps took, how long the main thread waited for others in it, how many frames, how long
/// the last package was under way.
#[derive(Clone, Copy)]
struct Load {
    began: Instant,
    worked: Duration,
    waited: Duration,
    frames: u32,
    /// How many pictures had been shown as it began.
    shown: u64,
    busy_until: Instant,
}
thread_local! {
    static LOAD: Cell<Option<Load>> = const { Cell::new(None) };
    static LAST: Cell<Option<Instant>> = const { Cell::new(None) };
}

/// Programs and textures seen, microseconds spent on finding them, buffers.
pub static SEEN: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

/// A load holds the game: its picture is covered, and nothing is played.
pub static HOLDS: AtomicBool = AtomicBool::new(false);
/// Since when nothing has been under way in a load that holds the game (milliseconds of the program's time; 0: something is).
static RESTS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
fn milliseconds() -> u64 {
    clib::time::running().as_millis() as u64 + 1
}
/// A load holds the game and goes on. (Under a movie everything is there after a second or two and nothing is under way until the movie ends: until 2026-12-25 a thousand frames a second were
/// made then, with half of the card's time.)
pub fn hurries() -> bool {
    HOLDS.load(Relaxed) && matches!(RESTS.load(Relaxed), t if t == 0 || milliseconds() < t + 500)
}

/// Memory of loads given up in step 10 that was given back (`closing`): segments.
pub static GIVEN_BACK: AtomicU64 = AtomicU64::new(0);

// SAFETY: the engine's own lists, as its function has just read them.
for_game! {
    /// Step 10 of a package's load: everything is read, its file is being closed. If nobody wants the package any more by then, the engine sends it back to its
    /// first step and forgets that its segments have memory: that is never given back, and whoever waits for it (the clothes' places, whenever the game
    /// goes somewhere else) waits for ever. In the step before, it gives all of them back first (0x3936b0); so does this now.
    /// (A gap of the game's own, found by another port of the author's, which hung after a second jump between missions.)
    ///
    /// Before it comes to that, what the package names has to be ready (`names_go_through`): until then it stays where it is, and the next frame asks again.
    fn closing(package: usize) {
        if !is_ready(package) {
            return;
        }
        let get = |at: usize| -> usize { unsafe { (at as *const usize).read() } };
        let request = get(package + at::REQUEST);
        if request != 0 && unsafe { *((request + 0x6c) as *const i32) } == 0 {
            let directory = Some(get(package + at::HEAD)).filter(|h| *h != 0).map_or(0, |h| get(h + 0xb8));
            let (segments, count) = if directory == 0 { (0, 0) } else { (get(directory + 0x30), get(directory + 0x38) as i32) };
            let mut given = 0;
            // (0x28 bytes each: its kind at 2, its memory at +0x10, its chunks at +0x18, 12 bytes each with their kind at 10, their number at +0x20.)
            for s in (0..count.max(0) as usize).map(|i| segments + 0x28 * i).filter(|s| get(s + 0x10) != 0) {
                let kind = |at: usize| unsafe { *(at as *const u8) };
                let chunks = unsafe { *((s + 0x20) as *const i32) }.max(0) as usize;
                if matches!(kind(s + 2), 0 | 3) && (0..chunks).any(|i| kind(get(s + 0x18) + 12 * i + 10) == 6) {
                    unsafe { ((package + at::OF_KIND_6) as *mut usize).write(0) };
                }
                theirs::give_back()(host::at(at::NEWS as u32), package, s);
                given += 1;
            }
            if given > 0 {
                GIVEN_BACK.fetch_add(given, Relaxed);
                say!("a package's load was given up while its file was being closed: the memory of its {given} segments is given back");
            }
        }
        own::closing()(package)
    }
    /// The main thread's share of the loading, once a frame.
    ///
    /// The engine gives it a tenth of a thirtieth of a second (3.3 ms), and nine tenths while a load holds the game, which it waits out in any case,
    /// under a movie too that goes on long after everything is there: made for 30 frames a second. Here a frame may be 2 ms long. So in play it
    /// gets a fifth of the time that goes by, as on the PS4 at its 60, in small pieces; and while a load holds the game it works and waits as
    /// long as something is under way, but lets a frame come through in between.
    fn stream(under_way: usize) {
        let get = |at: usize| -> usize { unsafe { (at as *const usize).read() } };
        let put = |at: usize, v: usize| unsafe { (at as *mut usize).write(v) };
        let waits = (under_way + at::WAITS) as *mut u8;
        let held = theirs::held()(host::at(at::WORLD as u32)) != 0;
        HOLDS.store(held, Relaxed);
        let now = Instant::now();
        let gone = LAST.replace(Some(now)).map_or(Duration::ZERO, |t| now - t);
        let slice = match SLICE.load(Relaxed) {
            0 => Duration::from_micros(if held { 30_000 } else { 3_333 }),
            us if held => Duration::from_micros(us as u64),
            _ => (gone / 5).clamp(Duration::from_micros(500), Duration::from_micros(3_333)),
        };
        let (as_it_was, frequency) = (SLICE.load(Relaxed) == 0, sys::counter_frequency());
        let until = sys::counter() + (slice.as_secs_f64() * frequency as f64) as u64;
        put(under_way + at::UNTIL, until as usize);
        crate::gives::places(held, waiting, news);
        put(under_way + at::BEGAN, clib::time::running().as_nanos() as usize);
        let (mut worked, mut waited) = (Duration::ZERO, Duration::ZERO);
        let (mut any, mut told) = (false, Instant::now());
        loop {
            unsafe { waits.write(0) };
            let t = Instant::now();
            if get(under_way + at::FIRST) != 0 {
                any = true;
                // (Where we are, for whoever takes packages out of the list: where the next one stands, then who walks behind us.)
                let mut me = std::mem::MaybeUninit::<[usize; 2]>::uninit();
                let (mine, walkers) = (me.as_mut_ptr() as usize, host::at(at::WALKERS as u32));
                let mut package = get(under_way + at::FIRST);
                put(mine, package + at::NEXT);
                put(mine + 8, get(walkers));
                put(walkers, mine);
                while package != 0 {
                    theirs::step()(package);
                    if sys::counter() >= until {
                        break;
                    }
                    package = get(get(mine));
                    put(mine, package + at::NEXT);
                }
                // (Out of theirs again, wherever we stand in it by now.)
                let mut link = walkers;
                while get(link) != 0 && get(link) != mine {
                    link = get(link) + 8;
                }
                if get(link) != 0 {
                    put(link, get(mine + 8));
                }
            }
            worked += t.elapsed();
            let left = get(under_way + at::FIRST) != 0;
            if sys::counter() >= until || !(as_it_was && held) && !(left && (held || unsafe { waits.read() } != 0)) {
                break;
            }
            // (For what the reading threads do meanwhile. It is soon there: too soon for the system's timers.)
            let t = Instant::now();
            while t.elapsed() < Duration::from_micros(20) {
                std::hint::spin_loop();
            }
            std::thread::yield_now();
            waited += t.elapsed();
            if held && !as_it_was && told.elapsed() > Duration::from_micros(300) {
                theirs::news()(host::at(at::NEWS as u32));
                told = Instant::now();
            }
        }
        put(under_way + at::UNTIL, 0);
        if any || !held {
            RESTS.store(0, Relaxed);
        } else if RESTS.load(Relaxed) == 0 {
            RESTS.store(milliseconds(), Relaxed);
        }
        match (held, LOAD.get()) {
            (true, l) => {
                let mut l = l.unwrap_or(Load { began: now, worked: Duration::ZERO, waited: Duration::ZERO, frames: 0, shown: crate::window::SHOWN.load(Relaxed), busy_until: now });
                (l.worked, l.waited, l.frames) = (l.worked + worked, l.waited + waited, l.frames + 1);
                if any {
                    l.busy_until = Instant::now();
                }
                LOAD.set(Some(l));
            }
            (false, Some(l)) => {
                LOAD.set(None);
                let s = |d: Duration| d.as_secs_f64();
                say!("a load held the game for {:.2} s ({} frames, {} of them shown), the last package under way until {:.2} s; the main thread worked {:.2} s of it and waited {:.2} s", s(now - l.began), l.frames, crate::window::SHOWN.load(Relaxed) - l.shown, s(l.busy_until - l.began), s(l.worked), s(l.waited));
            }
            (false, None) => {}
        }
    }
    /// The loading screen, once a frame. The engine lets it come when a load has lasted a second, and holds the place back until then even if it was ready long before (step 25 waits for it):
    /// every change of place took 1.06 s here, of which 0.4 were work. A place that is ready opens at once instead, and one whose screen stands already doesn't wait out the two seconds that
    /// stands at least. (After another port of the author's, 53f2332, where the same function is at 0x4001a0.)
    fn loading_screen(s: usize) {
        if SLICE.load(Relaxed) != 0 {
            // SAFETY: the engine's own object, on its thread.
            unsafe {
                let (does, since) = (s as *mut i32, (s + screen::SINCE) as *mut i32);
                let now = *(host::at(screen::CLOCK) as *const i32);
                let (ready, dropped) = (*((s + screen::READY) as *const u8) != 0, *((s + screen::DROPPED) as *const u8) != 0);
                match *does {
                    screen::COMES if (ready || dropped) && screens_package_is_there() => {
                        (*does, *since) = (screen::OVER, now);
                        theirs::let_go()();
                    }
                    screen::STANDS if ready => *since = (*since).min(now - screen::AT_LEAST),
                    _ => {}
                }
            }
        }
        own::loading_screen()(s)
    }
    /// Step 0x14 of a package: what it brought leaves the world. When a part of the city goes, the engine takes all that stood in it out within one frame: a tenth of one of the console's, 2 to 5 ms,
    /// which here is a whole one. So it goes on for as long as this frame's share of the loading lasts and comes back in the next, as the engine itself does where things are made (step 0x12); where
    /// the game waits for all of it (0x388240), that share has no end. (After another port of the author's, `crates/iss/src/packages.rs` there, 758e54e.)
    fn leaves(package: usize) {
        // SAFETY: the engine's package, which this thread takes through its steps; the list is as its own loop reads it.
        unsafe {
            let first = || *((package + at::THINGS) as *const usize);
            if first() != 0 && SLICE.load(Relaxed) != 0 {
                let until = *((host::at(at::UNDER_WAY as u32) + at::UNTIL) as *const u64);
                let _s = sys::spans::span("things leave", 0);
                loop {
                    theirs::remove()(*((first() + 8) as *const usize));
                    LEFT[0].fetch_add(1, Relaxed);
                    if first() == 0 || sys::counter() >= until {
                        break;
                    }
                }
                LEFT[1].fetch_add(1, Relaxed);
                // (The engine goes on in a later frame than the step began in: what has just gone is given back at the end of this one.)
                *((package + at::STEP_SINCE) as *mut i32) = *(host::at(at::FRAME as u32) as *const i32);
                if first() != 0 {
                    return;
                }
            }
        }
        own::leaves()(package)
    }
    /// Whether a change of place may go on to its next steps, and on it goes: once a frame. (What the last frame left to be taken in is taken in first: here a whole place goes.)
    fn may_go_on(change: usize) -> i32 {
        crate::compute::settle(true);
        own::may_go_on()(change)
    }
    /// A change of place goes on to one of its 27 steps: for the log, how long it took, how long behind a cover (2 the cover closes, 3 the old place goes, 17 the new one is there, 18 to 24 its
    /// packages, 26 the cover opens), and whether the engine took it for a load that holds the game. (In another port of the author's a mission's start didn't count as one and loaded with a
    /// tenth of each frame behind its cover. Here whatever closes the cover sets the bit that makes it count: 0x5d1e30, step 2.)
    fn goes_on(change: usize, step: i32) {
        thread_local!(static STEPS: std::cell::RefCell<Vec<(i32, Instant, bool)>> = const { std::cell::RefCell::new(Vec::new()) });
        STEPS.with_borrow_mut(|l| {
            if step <= 1 {
                l.clear();
            }
        });
        own::goes_on()(change, step);
        let held = theirs::held()(host::at(at::WORLD as u32)) != 0;
        STEPS.with_borrow_mut(|l| {
            l.push((step, Instant::now(), held));
            if step == 27 {
                let from = l[0].1;
                // SAFETY: the engine's object, still there.
                let kind = unsafe { *((change + 8) as *const i32) };
                let steps: Vec<String> = l.iter().map(|(n, t, h)| format!("{:.2} {n}{}", (*t - from).as_secs_f64(), if *h { "" } else { " open" })).collect();
                say!("a change of place of kind {kind} took {:.2} s; its steps from {}", from.elapsed().as_secs_f64(), steps.join(", "));
                l.clear();
            }
        });
    }
    /// `package`: the engine's; `l`: how many kinds of things to put right, each kind with the size of its list, then the lists.
    ///
    /// What they name is made ready by a thread of the port's own (`names_go_through`), from a copy: the engine gives the lists' memory back at once. (Until 2026-12-25 the main thread did it here,
    /// 10 to 30 ms for a package of the city: at light speed about one frame a second took that much longer.)
    fn put_right(package: usize, l: *const i32) {
        own::put_right()(package, l);
        if draw::card().is_none() {
            return;
        }
        let word = |at: usize| unsafe { (at as *const usize).read_unaligned() };
        let about = word(package + 0x80);
        let parts = if about == 0 { 0 } else { word(about + 0xb8) };
        if parts == 0 {
            return;
        }
        // SAFETY: the engine's lists, which it has just gone through itself.
        let lists = unsafe {
            let kinds = (*l).max(0) as usize;
            let places: usize = (0..kinds).map(|i| *l.add(2 + 2 * i) as usize).sum();
            let mut lists = vec![0i32; 1 + 2 * kinds + places.div_ceil(2)];
            std::ptr::copy_nonoverlapping(l as *const u8, lists.as_mut_ptr() as *mut u8, (1 + 2 * kinds) * 4 + places * 2);
            lists
        };
        static HELPERS: Once = Once::new();
        HELPERS.call_once(|| {
            for i in 0..2 {
                std::thread::Builder::new().name(format!("packages {i}")).stack_size(4 << 20).spawn(names_helper).ok();
            }
        });
        let mut n = NAMES.lock().unwrap();
        n.todo.push_back(Names { package, parts, lists });
        n.under_way.push(package);
        drop(n);
        NAMES_COME.notify_one();
    }
    /// The memory of a package that nobody wants any more goes back: nobody of ours reads there then.
    fn all_back(package: usize) {
        let mut n = NAMES.lock().unwrap();
        while n.under_way.contains(&package) {
            n = NAMES_DONE.wait(n).unwrap();
        }
        drop(n);
        own::all_back()(package)
    }
}

/// Places of packages that nobody needs any more go back (0x38bec0): of the engine's list of them the first `most`, which stood there when this frame began. What came since is for the next one:
/// the frame under way may still be drawn from it. (For an hour on 2026-12-25 all of them went in the middle of a frame: a run wrote into a particle system that was gone, another lost the
/// card, a test run.)
pub fn news(most: usize) {
    let list = host::at(at::NEWS as u32);
    // (Where they stand, 0x18 bytes each, and how many.)
    // SAFETY: the engine's own list, on its main thread, which alone changes it.
    unsafe {
        let count = (list + 8) as *mut i32;
        let n = (*count).max(0) as usize;
        if n <= most {
            return theirs::news()(list);
        }
        let from = *(list as *const usize) as *mut [u64; 3];
        let later = std::slice::from_raw_parts(from.add(most), n - most).to_vec();
        *count = most as i32;
        theirs::news()(list);
        // (It has counted down to nothing; its room is as large as before.)
        let from = *(list as *const usize) as *mut [u64; 3];
        std::ptr::copy_nonoverlapping(later.as_ptr(), from, later.len());
        *count = later.len() as i32;
    }
}
/// Those that wait there now.
fn waiting() -> Vec<(crate::memory::Place, usize)> {
    use crate::memory::Place;
    let list = host::at(at::NEWS as u32);
    // SAFETY: as above. (Each: whose, what kind of place, a slot's kind, where. A package's clothes lie elsewhere.)
    unsafe {
        let n = (*((list + 8) as *const i32)).max(0) as usize;
        let from = *(list as *const usize);
        let one = |i: usize| {
            let e = from + i * 0x18;
            let (package, what, kind, at) = (*(e as *const usize), *((e + 8) as *const u32), *((e + 0xc) as *const i8), *((e + 0x10) as *const usize));
            let p = match what {
                0 | 1 if package != 0 && *((package + 0x78) as *const i32) == 0xf => Place::Clothes,
                0 | 1 => Place::Slot(kind),
                // (The others go to the heap and the pools, which see to themselves: nothing to do before.)
                2 => Place::Heap,
                _ => Place::Clothes,
            };
            (p, if what <= 2 { at } else { 0 })
        };
        (0..n).map(one).collect()
    }
}

/// What a package names: the package, its directory, the engine's lists of what to put right in it.
struct Names {
    package: usize,
    parts: usize,
    lists: Vec<i32>,
}
/// Those that wait, and the packages of all that aren't done (a package may have several).
struct AllNames {
    todo: VecDeque<Names>,
    under_way: Vec<usize>,
}
static NAMES: Mutex<AllNames> = Mutex::new(AllNames { todo: VecDeque::new(), under_way: Vec::new() });
static NAMES_COME: Condvar = Condvar::new();
static NAMES_DONE: Condvar = Condvar::new();
/// Whether all is ready that a package names.
fn is_ready(package: usize) -> bool {
    !NAMES.lock().unwrap().under_way.contains(&package)
}
fn names_helper() {
    // (It calls functions of the engine's.)
    clib::threads::enter("packages");
    sys::cores::mine(sys::cores::Side::Away);
    loop {
        let x = {
            let mut n = NAMES.lock().unwrap();
            loop {
                match n.todo.pop_front() {
                    Some(x) => break x,
                    None => n = NAMES_COME.wait(n).unwrap(),
                }
            }
        };
        // SAFETY: the package's directory and memory stay while it is under way here (`closing`, `all_back`).
        unsafe { names_go_through(&x) };
        let mut n = NAMES.lock().unwrap();
        if let Some(i) = n.under_way.iter().position(|p| *p == x.package) {
            n.under_way.swap_remove(i);
        }
        drop(n);
        NAMES_DONE.notify_all();
    }
}
/// Programs are read and made, textures and buffers sent, long before something is drawn with them.
/// # Safety
/// The package is in memory with its addresses put right, and stays until this is over.
unsafe fn names_go_through(x: &Names) {
    let Some(k) = draw::card() else { return };
    let (t, parts, l) = (Instant::now(), x.parts, x.lists.as_ptr());
    let at = |i: usize| unsafe { *l.add(i) };
    let kinds = at(0).max(0) as usize;
    let (mut n, mut textures, mut buffers) = (0, 0, 0);
    // (Textures and programs first: where their pixels lie says what of the package is data for the card, `side::unit`.)
    let mut lists = Vec::with_capacity(kinds);
    let mut from = unsafe { l.add(1 + 2 * kinds) } as *const u8;
    for i in 0..kinds {
        let end = unsafe { from.add(at(2 + 2 * i) as usize * 2) };
        // (The others: pointers.)
        lists.push((at(1 + 2 * i), from, end));
        from = end;
    }
    lists.sort_by_key(|l| l.0 == 2);
    for (kind, list, end) in lists {
        if kind == 2 && !no_buffers_ahead() {
            // Buffers: what the memory they lie in holds goes to the card now, with the next list handed over.
            draw::space::LOADING.with(|l| l.set(true));
            let (mut p, mut hint) = (Places { next: list, end, base: -1, last: -1, again: 0 }, 0usize);
            loop {
                let o = theirs::next_place()(&mut p);
                if o < 0 {
                    break;
                }
                let address = theirs::in_memory()(parts + 0x30, o, &mut hint);
                if address == 0 {
                    continue;
                }
                // SAFETY: a buffer's description the engine has just put its address into.
                let w = unsafe { (address as *const [u32; 2]).read_unaligned() };
                let base = w[0] as usize | (w[1] as usize & 0xfff) << 32;
                if base != 0 && k.space.own(base) && k.space.find(base, &k.work).is_some() {
                    buffers += 1;
                }
            }
            draw::space::LOADING.with(|l| l.set(false));
        }
        if kind == 1 || kind == 4 {
            let (mut p, mut hint) = (Places { next: list, end, base: -1, last: -1, again: 0 }, 0usize);
            loop {
                let o = theirs::next_place()(&mut p);
                if o < 0 {
                    break;
                }
                let address = theirs::in_memory()(parts + 0x30, o, &mut hint);
                if address == 0 {
                    continue;
                }
                // SAFETY: what the engine has just put an address into: a texture's description or a program's record.
                let mut w = unsafe { (address as *const [u32; 8]).read_unaligned() };
                if kind == 1 || is_texture(&w) {
                    // (Complete, since its address is right.) Its number goes into the last word, which the card doesn't read, so
                    // that draws naming it find it at once.
                    w[7] = k.images.number(&w);
                    // SAFETY: the package's own memory, as above.
                    unsafe { ((address + 28) as *mut u32).write_unaligned(w[7]) };
                    if let Some((from, to)) = draw::ahead::pixels(&w) {
                        crate::side::pixels(from, to);
                    }
                    k.ahead.texture(w);
                    textures += 1;
                } else if let Some(p) = unsafe { k.programs.of(address - 8) } {
                    // (The address of the code is the third word of a program's record.)
                    k.programs.soon(p);
                    n += 1;
                }
            }
        }
    }
    SEEN[0].fetch_add(n, Relaxed);
    SEEN[1].fetch_add(textures, Relaxed);
    SEEN[3].fetch_add(buffers, Relaxed);
    let us = t.elapsed().as_micros() as u64;
    SEEN[2].fetch_add(us, Relaxed);
    if us > 60_000 {
        say!("a package with {n} programs, {textures} textures and {buffers} buffers took {} ms to be made ready", us / 1000);
    }
}
/// For comparisons (IFL_NO_BUFFERS_AHEAD=1): buffers are made ready only when first drawn with.
fn no_buffers_ahead() -> bool {
    static NO: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *NO.get_or_init(|| std::env::var("IFL_NO_BUFFERS_AHEAD").is_ok())
}
/// Kind 4 puts the address shifted by 8 into a word: the first of a texture's description or the third of a program's record.
fn is_texture(w: &[u32; 8]) -> bool {
    let t = gnm::Texture(*w);
    (gnm::words::kind::D1..=gnm::words::kind::SAMPLES_ARRAY).contains(&t.kind()) && t.format().data() != 0 && w[5..] == [0; 3]
}
ours! {
    goes_on (also): 0x5d1e30, fn(usize, i32), goes_on;
    loading_screen (also): 0x494140, fn(usize), loading_screen;
    may_go_on (also): 0x5d5210, fn(usize) -> i32, may_go_on;
    stream: 0x387420, fn(usize), stream;
    closing (also): 0x392ac0, fn(usize), closing;
    leaves (also): 0x393260, fn(usize), leaves;
    put_right (also): 0x38e260, fn(usize, *const i32), put_right;
    all_back (also): 0x3936b0, fn(usize), all_back;
}
