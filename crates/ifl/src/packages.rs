//! What a package of the game's files brings for the card, seen when the engine has loaded it and puts its addresses right: the shader
//! programs in it are made then and its textures sent, long before something is drawn with them.

use crate::say;
use host::{for_game, ours, theirs};
use std::cell::Cell;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::*};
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

/// Where the engine keeps the packages under way, and what it needs beside them.
mod at {
    pub const WORLD: usize = 0x8187ec0;
    pub const NEWS: usize = 0x1f7c190;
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
    busy_until: Instant,
}
thread_local! {
    static LOAD: Cell<Option<Load>> = const { Cell::new(None) };
    static LAST: Cell<Option<Instant>> = const { Cell::new(None) };
}

/// Programs and textures seen, microseconds spent on finding them, buffers.
pub static SEEN: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

/// Memory of loads given up in step 10 that was given back (`closing`): segments.
pub static GIVEN_BACK: AtomicU64 = AtomicU64::new(0);

// SAFETY: the engine's own lists, as its function has just read them.
for_game! {
    /// Step 10 of a package's load: everything is read, its file is being closed. If nobody wants the package any more by then, the engine sends it back to its
    /// first step and forgets that its segments have memory: that is never given back, and whoever waits for it (the clothes' places, whenever the game
    /// goes somewhere else) waits for ever. In the step before, it gives all of them back first (0x3936b0); so does this now.
    /// (A gap of the game's own, found by another port of the author's, which hung after a second jump between missions.)
    fn closing(package: usize) {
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
        theirs::news()(host::at(at::NEWS as u32));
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
        match (held, LOAD.get()) {
            (true, l) => {
                let mut l = l.unwrap_or(Load { began: now, worked: Duration::ZERO, waited: Duration::ZERO, frames: 0, busy_until: now });
                (l.worked, l.waited, l.frames) = (l.worked + worked, l.waited + waited, l.frames + 1);
                if any {
                    l.busy_until = Instant::now();
                }
                LOAD.set(Some(l));
            }
            (false, Some(l)) => {
                LOAD.set(None);
                let s = |d: Duration| d.as_secs_f64();
                say!("a load held the game for {:.2} s ({} frames), the last package under way until {:.2} s; the main thread worked {:.2} s of it and waited {:.2} s", s(now - l.began), l.frames, s(l.busy_until - l.began), s(l.worked), s(l.waited));
            }
            (false, None) => {}
        }
    }
    /// `package`: the engine's; `l`: how many kinds of things to put right, each kind with the size of its list, then the lists.
    fn put_right(package: usize, l: *const i32) {
        own::put_right()(package, l);
        let Some(k) = draw::card() else { return };
        let t = Instant::now();
        let word = |at: usize| unsafe { (at as *const usize).read_unaligned() };
        let about = word(package + 0x80);
        let parts = if about == 0 { 0 } else { word(about + 0xb8) };
        if parts == 0 {
            return;
        }
        let at = |i: usize| unsafe { *l.add(i) };
        let kinds = at(0).max(0) as usize;
        let (mut list, mut n, mut textures, mut buffers) = (unsafe { l.add(1 + 2 * kinds) } as *const u8, 0, 0, 0);
        for i in 0..kinds {
            let end = unsafe { list.add(at(2 + 2 * i) as usize * 2) };
            // (The others: pointers.)
            let kind = at(1 + 2 * i);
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
                        k.ahead.texture(w);
                        textures += 1;
                    } else if let Some(p) = unsafe { k.programs.of(address - 8) } {
                        // (The address of the code is the third word of a program's record.)
                        k.programs.soon(p);
                        n += 1;
                    }
                }
            }
            list = end;
        }
        SEEN[0].fetch_add(n, Relaxed);
        SEEN[1].fetch_add(textures, Relaxed);
        SEEN[3].fetch_add(buffers, Relaxed);
        let us = t.elapsed().as_micros() as u64;
        SEEN[2].fetch_add(us, Relaxed);
        if us > 20_000 {
            say!("a package with {n} programs, {textures} textures and {buffers} buffers took {} ms more", us / 1000);
        }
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
/// The city's blocks without their finest textures (a setting, for graphics cards with little memory): each block's table (at 0xf221e0) has the number of
/// the package that holds them, -1 where there is none, and the engine does without then. Counts from the next world that is loaded.
pub static WITHOUT_FINEST: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
for_game! {
    fn blocks(o: usize, world: usize) {
        own::blocks()(o, world);
        if WITHOUT_FINEST.load(Relaxed) {
            // SAFETY: the table the engine has just written: 0x14 bytes a block from +0x98, as many as +0x1498 says.
            unsafe { (0..(*((o + 0x1498) as *const i32)).clamp(0, 256) as usize).for_each(|i| *((o + 0xa0 + i * 0x14) as *mut i32) = -1) };
        }
    }
}
ours! {
    blocks (also): 0x112580, fn(usize, usize), blocks;
    stream: 0x387420, fn(usize), stream;
    closing (also): 0x392ac0, fn(usize), closing;
    put_right (also): 0x38e260, fn(usize, *const i32), put_right;
}
