//! For test runs: reads and writes the game's numbers, calls its functions, lists its power sources and puts the hero beside things,
//! on its main thread between two frames.
//!
//! A place is the program's offset in hex (or an address, where it is too large for one), then steps: `+2dc`, `-8`, and `*` for "what
//! stands there is the next address": `1f2a240*+1a308` is what the code reads as `*(*(base + 0x1f2a240) + 0x1a308)`. A name may stand
//! first: `hero` (the hero's object), `player` (the object of the hero's states: the neon reserve at +0x1a308 and as much as it can
//! hold at +0x1a310, the recovery after a hit), `boom` (what the camera's boom came to in the last frame: `boom.rs`), `source<n>` (the nth nearest power source of the last `sources`), `object<n>` (the nth
//! nearest object of the last `objects`), `camera` (the player camera's object: its heading and pitch at +0x330, their speeds at +0x340).
//!
//! After another port of the author's (`crates/iss/src/probe.rs` there, the author's own work), made to fit this game's places.

use crate::say;
use crate::warp::there;
use host::{game_fn, theirs};
use std::sync::Mutex;

/// The object of the hero's states: the game's own pointer to it, beside the hero's (0x2c2d92 reads it to fill the reserve).
const PLAYER: u32 = 0x1f2a240;
/// The power sources of the objects in the world: their manager (0x46d9a0 hands it to 0x46c590, which puts an object's sources in its
/// list), the first of the list at +0x58, the last at +0x60.
const SOURCES: u32 = 0x7f963f0;

/// The object of the hero's states (0 while there is none).
pub fn player() -> u64 {
    // SAFETY: a word of the program's own data.
    unsafe { *(host::at(PLAYER) as *const u64) }
}

fn word(at: usize) -> Result<u64, String> {
    let mut b = [0; 8];
    if sys::memory::peek(at, &mut b) { Ok(u64::from_le_bytes(b)) } else { Err(format!("nothing lies at {at:#x}")) }
}
fn float(at: usize) -> Result<f32, String> {
    let mut b = [0; 4];
    if sys::memory::peek(at, &mut b) { Ok(f32::from_le_bytes(b)) } else { Err(format!("nothing lies at {at:#x}")) }
}

/// The address a place names now.
pub fn place(text: &str) -> Result<usize, String> {
    let mut at = 0usize;
    let mut rest = text;
    let numbered = |r: &str| {
        let n = r.find(|c: char| !c.is_ascii_digit()).unwrap_or(r.len());
        (r[..n].parse::<usize>().unwrap_or(0), n)
    };
    if let Some(r) = rest.strip_prefix("player") {
        at = player() as usize;
        if at == 0 {
            return Err("the hero's states aren't there".into());
        }
        rest = r;
    } else if let Some(r) = rest.strip_prefix("camera") {
        at = crate::mouse::CAMERA.load(std::sync::atomic::Ordering::Relaxed) as usize;
        if at == 0 {
            return Err("the camera hasn't turned yet".into());
        }
        rest = r;
    } else if let Some(r) = rest.strip_prefix("boom") {
        (at, rest) = (crate::boom::TOLD.as_ptr() as usize, r);
    } else if let Some(r) = rest.strip_prefix("hero") {
        at = crate::steps::hero() as usize;
        if at == 0 {
            return Err("the hero isn't in the world".into());
        }
        rest = r;
    } else if let Some(r) = rest.strip_prefix("ui") {
        // (A thing of the menus by its name, 16 digits, and, after a dot, which one of that name.)
        let name = r.get(..16).and_then(|h| u64::from_str_radix(h, 16).ok()).ok_or("ui wants a name of 16 digits")?;
        let mut r = &r[16..];
        let mut k = 0;
        if let Some(x) = r.strip_prefix('.') {
            let (v, n) = numbered(x);
            (k, r) = (v, &x[n..]);
        }
        at = *crate::menus::things(name).get(k).ok_or("no such thing is loaded")?;
        rest = r;
    } else if let Some(r) = rest.strip_prefix("source") {
        let (k, n) = numbered(r);
        at = FOUND_SOURCES.lock().unwrap().get(k).ok_or("`sources` didn't find so many")?.0 as usize;
        rest = &r[n..];
    } else if let Some(r) = rest.strip_prefix("object") {
        let (k, n) = numbered(r);
        at = *crate::steps::FOUND.lock().unwrap().get(k).ok_or("`objects` didn't find so many")? as usize;
        rest = &r[n..];
    }
    let mut sign = 1isize;
    while !rest.is_empty() {
        // (`@body`: the object's body in the physics' world, `bodies.rs`.)
        if let Some(r) = rest.strip_prefix("@body") {
            let mut b = [0; 4];
            let n = if sys::memory::peek(at + 0x294, &mut b) { i32::from_le_bytes(b) } else { -1 };
            if n < 0 || n == 0x7fff_ffff {
                return Err(format!("{text}: no body there"));
            }
            at = word(word(host::at(0x81ee270))? as usize + 0x20)? as usize + n as usize * 0x90;
            rest = r;
            continue;
        }
        // (`@motion` after `@body`: the body's motion.)
        if let Some(r) = rest.strip_prefix("@motion") {
            let mut b = [0; 4];
            let n = if sys::memory::peek(at + 0x68, &mut b) { i32::from_le_bytes(b) } else { 0 };
            if n <= 0 {
                return Err(format!("{text}: no motion there"));
            }
            at = word(word(host::at(0x81ee270))? as usize + 0xe0)? as usize + n as usize * 0x80;
            rest = r;
            continue;
        }
        if let Some(r) = rest.strip_prefix('*') {
            at = word(at)? as usize;
            rest = r;
            continue;
        }
        if let Some(r) = rest.strip_prefix(['+', '-']) {
            sign = if rest.starts_with('-') { -1 } else { 1 };
            rest = r;
            continue;
        }
        let n = rest.find(|c: char| !c.is_ascii_hexdigit()).unwrap_or(rest.len());
        let v = usize::from_str_radix(&rest[..n], 16).map_err(|_| format!("{text} is no place"))?;
        at = if at == 0 && v < 0x900_0000 { host::at(v as u32) } else { at.wrapping_add_signed(sign * v as isize) };
        rest = &rest[n..];
    }
    Ok(at)
}

/// What stands at a place. Kinds: x (32 bits in hex), q (64), d (a whole number with a sign), f (a float), b (bytes), s (text).
fn read(at: &str, kind: &str, n: u32) -> Result<String, String> {
    let a = place(at)?;
    if kind == "s" {
        let mut t = vec![];
        while t.len() < 400 {
            let w = word(a + t.len())?.to_le_bytes();
            let end = w.iter().position(|b| *b == 0);
            t.extend(&w[..end.unwrap_or(8)]);
            if end.is_some() {
                break;
            }
        }
        return Ok(format!("{:?}", String::from_utf8_lossy(&t)));
    }
    let size = match kind {
        "q" => 8,
        "b" => 1,
        _ => 4,
    };
    let mut b = vec![0; size * n.max(1) as usize];
    if !sys::memory::peek(a, &mut b) {
        return Err(format!("nothing lies at {a:#x}"));
    }
    let one = |c: &[u8]| match kind {
        "q" => format!("{:x}", u64::from_le_bytes(c.try_into().unwrap())),
        "b" => format!("{:02x}", c[0]),
        "f" => format!("{}", f32::from_le_bytes(c.try_into().unwrap())),
        "d" => format!("{}", i32::from_le_bytes(c.try_into().unwrap())),
        _ => format!("{:x}", u32::from_le_bytes(c.try_into().unwrap())),
    };
    Ok(b.chunks(size).map(one).collect::<Vec<_>>().join(" "))
}

/// `peek <place> [<kind>] [<how many>]`: into the log.
pub fn peek(at: &str, kind: &str, n: u32) -> Result<(), String> {
    let (a, k) = (at.to_string(), kind.to_string());
    let v = there(move || read(&a, &k, n))??;
    say!("{at} = {v}");
    Ok(())
}

/// `poke <place> <kind> <values>...`: written there, on the game's main thread.
pub fn poke(at: &str, kind: &str, values: &[&str]) -> Result<(), String> {
    let mut b = vec![];
    for v in values {
        let hex = || u64::from_str_radix(v.trim_start_matches("0x"), 16).map_err(|_| format!("{v} isn't a number"));
        match kind {
            "f" => b.extend(v.parse::<f32>().map_err(|e| e.to_string())?.to_le_bytes()),
            "d" => b.extend(v.parse::<i32>().map_err(|e| e.to_string())?.to_le_bytes()),
            "b" => b.push(hex()? as u8),
            "q" => b.extend(hex()?.to_le_bytes()),
            _ => b.extend((hex()? as u32).to_le_bytes()),
        }
    }
    let t = at.to_string();
    there(move || -> Result<(), String> {
        let a = place(&t)?;
        let mut was = vec![0; b.len()];
        if !sys::memory::peek(a, &mut was) {
            return Err(format!("nothing lies at {a:#x}"));
        }
        // SAFETY: memory of the game's, just looked at, written on the thread that uses it between two frames.
        unsafe { std::ptr::copy_nonoverlapping(b.as_ptr(), a as *mut u8, b.len()) };
        Ok(())
    })?
}

/// Places whose numbers go into the log every so many frames: how often, the place, the kind, how many.
static LOGGED: Mutex<Vec<(u32, String, String, u32)>> = Mutex::new(Vec::new());

/// `log <every> <place> [<kind>] [<how many>]`: what stands there into the log every so many frames, with the frame and the game's clock
/// 0 then (1/1440 s); `log 0`: no more.
pub fn log(every: u32, at: &str, kind: &str, n: u32) {
    let mut l = LOGGED.lock().unwrap();
    if every == 0 {
        return l.clear();
    }
    // (`objects+<steps>`: each object the last `objects` found, by its address, so a later `objects` changes nothing here.)
    match at.strip_prefix("objects") {
        Some(steps) => l.extend(crate::steps::FOUND.lock().unwrap().iter().map(|o| (every, format!("{o:x}{steps}"), kind.to_string(), n))),
        None => l.push((every, at.into(), kind.into(), n)),
    }
}

/// The heap's checked way (`IFL_HEAP=check`): all of it is gone through every thirty frames.
static HEAP: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub fn check_heap() {
    if std::env::var("IFL_HEAP").is_ok_and(|v| v == "check") {
        HEAP.store(true, std::sync::atomic::Ordering::Relaxed);
        fn now() -> clib::heap::checked::Way {
            let here = 0u64;
            let mut w = [0; 6];
            for (to, a) in w.iter_mut().zip(crate::report::callers(&raw const here as u64, 6)) {
                *to = a as u32;
            }
            w
        }
        clib::heap::checked::on(clib::heap::checked::Ways { now, tell: |t| say!("{t}") });
        say!("heap: checked");
    }
}
/// The scripts' pieces are given out and taken back without any lock: the engine counts on one thread doing it. Each place that does goes through these in test runs,
/// which tell of any other thread, and of two at once.
mod pieces {
    use crate::say;
    use host::theirs;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering::*};

    theirs! {
        // (Where the new one goes, the things it is made of): takes a piece from the pool; a piece's end; its beginning.
        takes: 0x584ed0, fn(usize, usize, usize, usize) -> usize;
        ends: 0x53f050, fn(usize);
        begins: 0x53ef70, fn(usize);
    }
    /// The thread that is inside, how deep, and how many times each kind of trouble was told.
    static INSIDE: AtomicUsize = AtomicUsize::new(0);
    static DEEP: AtomicU32 = AtomicU32::new(0);
    static OTHERS: Mutex<Vec<(String, u64, u32)>> = Mutex::new(Vec::new());
    static AT_ONCE: AtomicU32 = AtomicU32::new(0);
    static ALL: AtomicUsize = AtomicUsize::new(0);

    struct In(bool);
    fn enter(what: &str) -> In {
        let me = sys::thread::word();
        ALL.fetch_add(1, Relaxed);
        let who = INSIDE.load(Acquire);
        if who != me && who != 0 && AT_ONCE.fetch_add(1, Relaxed) < 20 {
            say!("FAULT: two threads at the scripts' pieces at once: {what} here, by way of {}", way());
        }
        let first = who != me && INSIDE.compare_exchange(0, me, AcqRel, Relaxed).is_ok();
        if who == me || first {
            DEEP.fetch_add(1, Relaxed);
        }
        let name = clib::threads::name().unwrap_or("?");
        if name != "Main" {
            let from = crate::report::callers(&raw const me as u64, 3).get(1).copied().unwrap_or(0);
            let mut l = OTHERS.lock().unwrap();
            match l.iter_mut().find(|o| o.0 == name && o.1 == from) {
                Some(o) => o.2 += 1,
                None => {
                    l.push((name.into(), from, 1));
                    if l.len() < 60 {
                        say!("the scripts' pieces on another thread: {what}, by way of {}", way());
                    }
                }
            }
        }
        In(who == me || first)
    }
    impl Drop for In {
        fn drop(&mut self) {
            if self.0 && DEEP.fetch_sub(1, Relaxed) == 1 {
                INSIDE.store(0, Release);
            }
        }
    }
    fn way() -> String {
        let here = 0u64;
        crate::report::callers(&raw const here as u64, 14).iter().map(|a| format!("{a:x}")).collect::<Vec<_>>().join(" ")
    }
    pub fn told() {
        say!("the scripts' pieces: {} times given out, begun or ended, {} times two at once; other threads: {:x?}", ALL.load(Relaxed), AT_ONCE.load(Relaxed), OTHERS.lock().unwrap());
    }
    host::for_game! {
        fn a_piece(out: usize, a: usize, b: usize, c: usize) -> usize {
            let _in = enter("taken");
            theirs::takes()(out, a, b, c)
        }
        fn an_end(p: usize) {
            let _in = enter("ended");
            theirs::ends()(p)
        }
        fn a_beginning(p: usize) {
            let _in = enter("begun");
            theirs::begins()(p)
        }
    }
    pub fn calls() -> Vec<host::Call> {
        const TAKEN: [u32; 2] = [0x2ddb39, 0x584eb7];
        #[rustfmt::skip]
        const ENDED: [u32; 48] = [0x7a38c, 0x7a3bc, 0xbc757, 0xbcb0f, 0xbcb46, 0xbcb78, 0xbcbdc, 0xbe3c1, 0xbe3f1, 0x1e8c9a, 0x1e8e39, 0x1e9bfb, 0x1ea2d4, 0x1eab48, 0x1ead8b, 0x1ecaa3, 0x1ecbeb, 0x1ecc28, 0x1ecf9e, 0x1ed208, 0x1ed932, 0x1ed9c6, 0x1ee625, 0x1eea59, 0x206c67, 0x22d272, 0x2ddb62, 0x2ddb91, 0x475fbd, 0x487542, 0x487571, 0x53e596, 0x53e5d6, 0x53e62c, 0x53e68b, 0x53f0b2, 0x53f711, 0x53f96b, 0x53f9bb, 0x53fb0e, 0x53fb66, 0x53fbd5, 0x53fc6e, 0x53fcf1, 0x53fd61, 0x585103, 0x5b2821, 0x5b29c5];
        const BEGUN: [u32; 4] = [0x1ea78f, 0x1eca7d, 0x584f61, 0x584f85];
        let l = |at: &[u32], from: u32, ours: usize| at.iter().map(|at| host::Call { at: *at, from, ours, hand: &[] }).collect::<Vec<_>>();
        [l(&TAKEN, 0x584ed0, a_piece as *const () as usize), l(&ENDED, 0x53f050, an_end as *const () as usize), l(&BEGUN, 0x53ef70, a_beginning as *const () as usize)].concat()
    }
}
pub use pieces::{calls, told as pieces_told};

/// Of the scripts' pieces (the pool at 0xf18878) the engine clears away those nobody reaches any more when all are taken: its collector (0x22cea0, on the
/// object at 0x1133a88, not while the byte before it says that it is at it) goes from the scripts' threads and the things in the world. For finding faults it
/// can be made to run whenever an object gets its first script piece (0x584ed0), one of the places it is called from (`collect often`).
static OFTEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static COLLECTED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
pub fn collect(how: &str) {
    OFTEN.store(how == "often", std::sync::atomic::Ordering::Relaxed);
    say!("the scripts' collector: {how}, run {} times so far", COLLECTED.load(std::sync::atomic::Ordering::Relaxed));
}
host::for_game! {
    fn collects(o: usize) {
        let n = COLLECTED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        own::collects()(o);
        if POOL.lock().unwrap().0 != 0 {
            let (all, used): (Result<u64, _>, Result<u64, _>) = (word(host::at(0xf188d4) & !7), word(host::at(0xf188d8)));
            if n < 40 || n.is_multiple_of(500) {
                say!("the scripts' pieces were collected: {} of {} in use afterwards (frame {})", used.unwrap_or(0) as u32, all.unwrap_or(0) >> 32, crate::display::frames());
            }
            let _ = look_at_pool();
        }
    }
    fn begins(out: usize, of: usize, who: usize, how: usize) -> usize {
        // SAFETY: the engine's own words; its collector on the thread that runs it.
        if OFTEN.load(std::sync::atomic::Ordering::Relaxed) && unsafe { *(host::at(0x1133a84) as *const u8) } == 0 {
            theirs::collect()(host::at(0x1133a88));
        }
        own::begins()(out, of, who, how)
    }
}
host::ours! {
    collects (also): 0x22cea0, fn(usize), collects;
    begins (also): 0x584ed0, fn(usize, usize, usize, usize) -> usize, begins;
}
/// One of the engine's pools of equal pieces that is looked at (`pool <place>`), and its free pieces at the last frame's end.
static POOL: Mutex<(usize, Vec<usize>)> = Mutex::new((0, Vec::new()));
/// Goes through a pool's free pieces at each frame's end from now on, and says when one of them is no longer what a free one is.
pub fn pool(at: &str) -> Result<(), String> {
    *POOL.lock().unwrap() = (if at == "off" { 0 } else { place(at)? }, Vec::new());
    Ok(())
}
fn look_at_pool() -> Result<(), String> {
    let mut l = POOL.lock().unwrap();
    let p = l.0;
    if p == 0 {
        return Ok(());
    }
    let half = |at: usize| word(at).map(|w| w as u32 as usize);
    // (So many pieces in the first block, if it is of another size, and in each other; how large one is; the first free one; the blocks; all, those in use.)
    let (first, each, size) = (half(p + 4)?, half(p + 0x10)?, word(p + 0x28)? as usize);
    let (blocks, count, all, used) = (word(p + 0x40)? as usize, half(p + 0x48)?, half(p + 0x5c)?, half(p + 0x60)?);
    let blocks: Vec<(usize, usize)> = (0..count).map(|i| Ok((word(blocks + i * 8)? as usize, if i == 0 && first != 0 { first } else { each }))).collect::<Result<_, String>>()?;
    let is_one = |a: usize| blocks.iter().any(|(b, n)| (*b..b + n * size).contains(&a) && (a - b).is_multiple_of(size));
    let mut now = Vec::new();
    let mut next = word(p + 0x38)? as usize;
    while next != 0 {
        if !is_one(next) || now.len() > all {
            let from = now.last().copied().unwrap_or(0);
            let was = l.1.iter().position(|a| *a == from).map(|i| (i, l.1.get(i + 1).copied().unwrap_or(0)));
            let words: Vec<String> = (0..size / 8).map(|i| word(from + i * 8).map_or("?".into(), |w| format!("{w:x}"))).collect();
            say!("pool {p:#x}: broken at frame {}: free piece {} of {} ({from:#x}) says that {next:#x} is next; a frame ago it was the {was:x?}; it holds {}", crate::display::frames(), now.len(), all - used, words.join(" "));
            l.0 = 0;
            return Ok(());
        }
        now.push(next);
        next = word(next)? as usize;
    }
    if now.len() + used != all {
        say!("pool {p:#x}: {} free and {used} used pieces of {all} at frame {}", now.len(), crate::display::frames());
        l.0 = 0;
        return Ok(());
    }
    // (The scripts' threads: each in use names the one before it and the one behind it, by numbers.)
    if p == host::at(0xf18878) {
        let base = half(p + 0x58)?;
        let place = |n: usize| -> usize {
            let Some(i) = n.checked_sub(base).filter(|_| n != 0) else { return 0 };
            if i < first { return blocks[0].0 + i * size }
            blocks.get((first != 0) as usize + (i - first) / each).map_or(0, |b| b.0 + (i - first) % each * size)
        };
        let free: std::collections::HashSet<usize> = now.iter().copied().collect();
        for a in blocks.iter().flat_map(|(b, n)| (0..*n).map(move |i| b + i * size)).filter(|a| !free.contains(a)) {
            let link = |a: usize, at: usize| half(a + at).map(|n| place(n & 0x3fff_ffff));
            let (before, behind) = (link(a, 4)?, link(a, 8)?);
            let wrong = if before != 0 && (free.contains(&before) || link(before, 8)? != a) { Some(("before", before)) } else if behind != 0 && (free.contains(&behind) || link(behind, 4)? != a) { Some(("behind", behind)) } else { None };
            if let Some((which, b)) = wrong {
                let words = |a: usize| (0..size / 8).map(|i| word(a + i * 8).map_or("?".into(), |w| format!("{w:x}"))).collect::<Vec<_>>().join(" ");
                say!("pool {p:#x}: at frame {} the piece {a:#x} names {b:#x} as the one {which} it, which {}; it holds {}; that one {}", crate::display::frames(), if free.contains(&b) { "is free" } else { "doesn't name it" }, words(a), words(b));
                l.0 = 0;
                return Ok(());
            }
        }
    }
    l.1 = now;
    Ok(())
}

/// The end of a frame, on the game's main thread: the numbers asked for.
pub fn frame() {
    if HEAP.load(std::sync::atomic::Ordering::Relaxed)
        && crate::display::frames().is_multiple_of(30)
        && let Some(at) = clib::heap::checked::check()
    {
        // (Who writes there again, by the processor's own watch over one word: some of them told.)
        static WATCHED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        static TOLD: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        if WATCHED.swap(at, std::sync::atomic::Ordering::Relaxed) != at {
            TOLD.store(0, std::sync::atomic::Ordering::Relaxed);
            sys::fault::each_use(at, false, |code, word, way| {
                if TOLD.fetch_add(1, std::sync::atomic::Ordering::Relaxed) < 4 {
                    let way: Vec<String> = way.iter().take(12).map(|a| crate::report::place(*a)).collect();
                    say!("heap: {word:#x} is written by the code before {}, called from {}", crate::report::place(code), way.join(" "));
                }
            });
        }
    }
    if let Err(e) = look_at_pool() {
        say!("pool: {e}");
        POOL.lock().unwrap().0 = 0;
    }
    if let Err(e) = far_particles() {
        say!("particles: {e}");
        WATCHED.lock().unwrap().0 = 0;
    }
    let l = LOGGED.lock().unwrap();
    if l.is_empty() {
        return;
    }
    let n = crate::display::frames();
    // SAFETY: a word of the program's own data: the game's clock 0 (`docs/ENGINE.md`, Time).
    let now = unsafe { *((host::at(0xf297a0) + 4) as *const i32) };
    for (every, at, kind, count) in l.iter() {
        if !n.is_multiple_of(*every as u64) {
            continue;
        }
        say!("log {at} = {} (frame {n}, clock {now})", read(at, kind, *count).unwrap_or_else(|e| e));
    }
}

/// The point `local` on a joint of an object's skeleton (the joint's matrix at `m`), in the world.
fn on_joint(local: [f32; 3], m: usize) -> Result<[f32; 3], String> {
    let mut p = [0.0; 3];
    for (k, x) in p.iter_mut().enumerate() {
        *x = local[0] * float(m + 0x40 + 4 * k)? + local[1] * float(m + 0x50 + 4 * k)? + local[2] * float(m + 0x60 + 4 * k)? + float(m + 0x70 + 4 * k)?;
    }
    Ok(p)
}

/// Where an object is in the world, as the game's own getter of an object's place works it out (0x68f280): its place (+0x120), through
/// its parent's (+0x38) joint (+0xec) where it hangs on one (+0xf0).
pub fn in_world(o: usize) -> Result<[f32; 3], String> {
    let local = [float(o + 0x120)?, float(o + 0x124)?, float(o + 0x128)?];
    let parent = word(o + 0x38)? as usize;
    if parent == 0 || word(o + 0xf0)? as u8 == 0 {
        return Ok(local);
    }
    let joint = (word(o + 0xe8)? >> 32) as u32 as i32 as isize;
    on_joint(local, (word(parent + 0x288)? as usize).wrapping_add_signed(joint * 64))
}

/// Where a place of a list of steps is in the world: three numbers with commas between, or an object (`object0`).
pub fn stands(at: &str) -> Result<[f32; 3], String> {
    if let Ok(p) = <[f32; 3]>::try_from(at.split(',').filter_map(|n| n.parse().ok()).collect::<Vec<f32>>()) {
        return Ok(p);
    }
    let at = at.to_string();
    there(move || in_world(place(&at)?))?
}

/// The map (0x821e910): its layers from +0x20 on, the next at +0x198, each with the signs it is given (+0x130, how many +0x138, 0x60 bytes each: where twice, what it stands for +0x18, its number
/// +0x38, its name +0x48, its kind the byte +0x59). (After another port of the author's, `crates/iss/src/probe.rs` there, 25fcb20.)
const MAP: u32 = 0x821e910;
/// The names of the signs that say where the task under way wants the player: a place or a thing (0x377640 puts it there), and those to be beaten. (In another port their kind is 0x49.)
const GOALS: [u64; 2] = [0xbb41_f3fd_af82_a30f, 0x8448_4926_01e2_db08];
struct Sign {
    layer: usize,
    kind: u8,
    of: usize,
    at: [f32; 3],
    name: u64,
}
fn signs() -> Result<Vec<Sign>, String> {
    let mut l = Vec::new();
    let mut layer = word(host::at(MAP) + 0x20)? as usize;
    for k in 0..64 {
        if layer == 0 {
            break;
        }
        let (list, n) = (word(layer + 0x130)? as usize, word(layer + 0x138)? as i32);
        for s in (0..n.clamp(0, 5000) as usize).map(|i| list + i * 0x60) {
            let of = word(s + 0x18)? as usize;
            let at = if of != 0 { in_world(of).unwrap_or([f32::NAN; 3]) } else { [float(s)?, float(s + 4)?, float(s + 8)?] };
            l.push(Sign { layer: k, kind: (word(s + 0x58)? >> 8) as u8, of, at, name: word(s + 0x48)? });
        }
        layer = word(layer + 0x198)? as usize;
    }
    Ok(l)
}
fn far(a: &[f32; 3], b: &[f32; 3]) -> f32 {
    a.iter().zip(b).map(|(a, b)| (a - b) * (a - b)).sum::<f32>().sqrt()
}
/// Where the task under way wants the player: its sign's place, with several the nearest to the hero.
pub fn goal() -> Result<[f32; 3], String> {
    let me = in_world(crate::steps::hero() as usize)?;
    let l = signs()?;
    l.iter().filter(|s| GOALS.contains(&s.name) && s.at[0].is_finite()).map(|s| s.at).min_by(|a, b| far(a, &me).total_cmp(&far(b, &me))).ok_or("no sign of a task stands on the map".into())
}
/// Where those stand who are to be beaten, if the task under way says so.
pub fn to_beat() -> Option<[f32; 3]> {
    signs().ok()?.into_iter().find(|s| s.name == GOALS[1] && s.at[0].is_finite()).map(|s| s.at)
}
/// `signs <name>`: every sign of the map into <own folder>/signs-<name>.txt, how many of each kind into the log.
pub fn list_signs(name: &str) -> Result<(), String> {
    let (l, me) = there(|| signs().map(|l| (l, in_world(crate::steps::hero() as usize).unwrap_or_default())))??;
    let mut kinds = std::collections::BTreeMap::<(usize, u8), usize>::new();
    let mut lines: Vec<(f32, String)> = Vec::new();
    for s in &l {
        *kinds.entry((s.layer, s.kind)).or_default() += 1;
        let d = far(&s.at, &me) / 100.0;
        lines.push((d, format!("layer {} kind {:02x} {:.0},{:.0},{:.0} {d:.0} m away of {:x} named {:016x}", s.layer, s.kind, s.at[0], s.at[1], s.at[2], s.of, s.name)));
    }
    lines.sort_by(|a, b| a.0.total_cmp(&b.0));
    say!("signs {name}: the goal {:?}; {}", there(goal)?, kinds.iter().map(|((l, k), n)| format!("{l}:{k:02x} {n} times")).collect::<Vec<_>>().join(", "));
    let _ = std::fs::write(crate::places::own().join(format!("signs-{name}.txt")), lines.iter().map(|l| l.1.as_str()).collect::<Vec<_>>().join("\n"));
    Ok(())
}
/// `kind <number> [<metres>]`: everything of one of the engine's kinds that is that near, by its own lists (the kinds' names: 0xea8480; 24 a helicopter, 30 a door, 51 a prompt). They are `object0`
/// and so on afterwards.
pub fn kind(kind: usize, within: f32) -> Result<(), String> {
    let l = there(move || {
        let me = in_world(crate::steps::hero() as usize).unwrap_or_default();
        let mut o = word(host::at(0x8187ec0) + 0x18178 + kind * 16).unwrap_or(0) as usize;
        let mut l = Vec::new();
        for _ in 0..20_000 {
            if o == 0 {
                break;
            }
            if let Ok(p) = in_world(o) && far(&p, &me) <= within * 100.0 {
                let b = |k: usize| word(o + k).map_or(0, |w| w as u8);
                l.push((o, word(o).unwrap_or(0) as usize, far(&p, &me) / 100.0, p, b(0xe5)));
            }
            o = word(o + 0x88).unwrap_or(0) as usize;
        }
        l.sort_by(|a, b| a.2.total_cmp(&b.2));
        *crate::steps::FOUND.lock().unwrap() = l.iter().map(|p| p.0 as u64).collect();
        l
    })?;
    say!("{} of kind {kind} within {within} m", l.len());
    let start = host::at(0);
    l.iter().take(40).enumerate().for_each(|(i, (o, table, far, p, there))| {
        say!("  object{i} {o:x} of table {:x}, {far:.0} m away at {:.0},{:.0},{:.0}{}", table.wrapping_sub(start), p[0], p[1], p[2], if *there != 0 { "" } else { ", not in the world" })
    });
    Ok(())
}
/// `people [<metres>]`: who is that near, with what the fighter goes by. They are `object0` and so on afterwards.
pub fn people(within: f32) -> Result<(), String> {
    let l = there(move || {
        let me = in_world(crate::steps::hero() as usize).unwrap_or_default();
        let through = |a: usize, k: usize| word(a + k).ok().filter(|w| *w != 0 && *w >> 47 == 0 && w & 7 == 0).map(|w| w as usize);
        let mut o = word(host::at(0x8187ec0) + crate::fighter::PEOPLE).unwrap_or(0) as usize;
        let mut l = Vec::new();
        for _ in 0..5000 {
            if o == 0 {
                break;
            }
            if let Ok(p) = in_world(o) && far(&p, &me) <= within * 100.0 {
                let name = through(o, 0x30).and_then(|a| through(a, 0x28)).and_then(|a| word(a + 0x18).ok()).unwrap_or(0);
                l.push((o, name, far(&p, &me) / 100.0, p, crate::fighter::how(o)));
            }
            o = word(o + 0x88).unwrap_or(0) as usize;
        }
        l.sort_by(|a, b| a.2.total_cmp(&b.2));
        *crate::steps::FOUND.lock().unwrap() = l.iter().map(|p| p.0 as u64).collect();
        l
    })?;
    say!("{} people within {within} m", l.len());
    l.iter().enumerate().for_each(|(i, (o, name, far, p, how))| say!("  object{i} {o:x} called {name:016x}, {far:.0} m away at {:.0},{:.0},{:.0}, {how}", p[0], p[1], p[2]));
    Ok(())
}

/// The power sources the last `sources` found, the nearest to the hero first, with where each is in the world.
static FOUND_SOURCES: Mutex<Vec<(u64, [f32; 3])>> = Mutex::new(Vec::new());

/// Every power source in the world (`sources`), as the game keeps them: a list from its manager's +0x58, an entry (0x68 bytes) for each
/// source of the objects that entered the world, the next at +0x40. An entry has its definition at +0x18 (its place on a joint of its
/// object's skeleton at +0, the joint at +0xc, as much as it holds when full at +0x2c), a pointer to its object at +0x20, its state at
/// +0x28, what it holds at +0x30. Where it is in the world as 0x46ad40 works it out. Into the log, the nearest to the hero first, and
/// `<own folder>/sources.txt`; `source<n>` in a place is the nth of them.
pub fn sources() -> Result<(), String> {
    let (lines, all) = there(move || -> Result<(Vec<String>, Vec<(u64, [f32; 3])>), String> {
        let hero = crate::steps::hero() as usize;
        let me = if hero != 0 { in_world(hero).ok() } else { None };
        let mut l: Vec<(f32, String, u64, [f32; 3])> = Vec::new();
        let mut e = word(host::at(SOURCES) + 0x58)? as usize;
        while e != 0 && l.len() < 100_000 {
            let def = word(e + 0x18)? as usize;
            let owner = word(word(e + 0x20)? as usize)? as usize;
            let joint = word(def + 0xc)? as u32 as i32 as isize;
            let p = on_joint([float(def)?, float(def + 4)?, float(def + 8)?], (word(owner + 0x288)? as usize).wrapping_add_signed(joint * 0x40))?;
            let far = me.map_or(f32::INFINITY, |m| p.iter().zip(m).map(|(a, b)| (a - b) * (a - b)).sum::<f32>().sqrt());
            let line = format!(
                "{e:x}: {} of {} (state {}), at {:.1} {:.1} {:.1}, {:.1} m away, on {owner:x} (table +{:x})",
                float(e + 0x30)?, float(def + 0x2c)?, word(e + 0x28)? as u32 as i32, p[0], p[1], p[2], far / 100.0,
                host::known(word(owner)? as usize)
            );
            l.push((far, line, e as u64, p));
            e = word(e + 0x40)? as usize;
        }
        l.sort_by(|a, b| a.0.total_cmp(&b.0));
        Ok((l.iter().map(|x| x.1.clone()).collect(), l.iter().map(|x| (x.2, x.3)).collect()))
    })??;
    say!("sources: {} in the world", lines.len());
    for l in lines.iter().take(40) {
        say!("  {l}");
    }
    let _ = std::fs::write(crate::places::own().join("sources.txt"), lines.join("\n"));
    *FOUND_SOURCES.lock().unwrap() = all;
    Ok(())
}

/// Everything of the menus and the HUD that is loaded (`menus`), as it hangs together: the engine's lists by class (a word each at 0x8187ec0
/// +0x18178, the next object at +0x88), for the classes made from its `CUi`. An object's name (a hash) stands at +0x28 +0x18, its size at
/// +0x4fc, how it is pegged at +0x504 (1 left, 2 right, 4 top, 8 bottom, 0x10 to what it hangs on, 0x20 with a scale of its own), its
/// state from +0x590 on (hidden behind black bars, hidden by the pause menu, asked for, there), then +0xe4 of any object. Places are in the menus' units, 1080 to the screen's height, from its middle. Into
/// `<own folder>/menus<n>.txt`.
pub fn menus() -> Result<(), String> {
    static TIMES: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    const NAMES: [&str; 18] = [
        "Ui", "Menu", "UiCounter", "HeroSkillMeter", "LiveMeter", "DamageMeter", "HealthMeter", "UpgradeMeter", "MagicMeter", "ControlPrompt", "KarmaInteractPrompt", "ControlBeacon", "UiMarker",
        "DialogBox", "MessageBox", "WorldMap", "MapDisplay", "MissionStamp",
    ];
    let lines = there(move || -> Result<Vec<String>, String> {
        let lists = host::at(0x8187ec0) + 0x18178;
        let mut all: Vec<(usize, usize, String)> = Vec::new();
        for (i, name) in NAMES.iter().enumerate() {
            let mut o = word(lists + (0x2a + i) * 16)? as usize;
            while o != 0 && all.len() < 20_000 {
                let short = |at: usize| word(at).map(|w| w as u32 as i32);
                let p = in_world(o).unwrap_or([f32::NAN; 3]);
                let line = format!(
                    "{name} {o:x} name {:016x} {}x{} peg {:x} at {:.1} {:.1} {:.3} scale {:.3} {:.3} state {:08x} {:08x} alpha {:.2}, comes in {:.2} s, goes in {:.2} s",
                    word(word(o + 0x28)? as usize + 0x18)?, short(o + 0x4fc)?, short(o + 0x500)?, short(o + 0x504)?, p[0], p[1], p[2], float(o + 0x100)?, float(o + 0x114)?,
                    word(o + 0x590)? as u32, word(o + 0xe4)? as u32, float(o + 0x50c)?, float(o + 0x598)?, float(o + 0x59c)?
                );
                all.push((o, word(o + 0x38)? as usize, line));
                o = word(o + 0x88)? as usize;
            }
        }
        fn tree(all: &[(usize, usize, String)], under: usize, deep: usize, l: &mut Vec<String>) {
            for (o, _, line) in all.iter().filter(|x| x.1 == under) {
                l.push(format!("{}{line}", "  ".repeat(deep)));
                if deep < 30 {
                    tree(all, *o, deep + 1, l);
                }
            }
        }
        let mut l = Vec::new();
        let mut roots: Vec<usize> = all.iter().map(|x| x.1).filter(|p| !all.iter().any(|x| x.0 == *p)).collect();
        roots.sort();
        roots.dedup();
        for r in roots {
            l.push(format!("on {r:x}"));
            tree(&all, r, 1, &mut l);
        }
        Ok(l)
    })??;
    let n = TIMES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    say!("menus: {} things, in menus{n}.txt", lines.len());
    let _ = std::fs::write(crate::places::own().join(format!("menus{n}.txt")), lines.join("\n"));
    Ok(())
}

// (A text by its number, the hash of its name: of the entry, at 8 its name and, behind that one's end, the words.)
// (And where a thing without a place of its own stands in the world, or on the screen.)
theirs! {
    collect: 0x22cea0, fn(usize);
    look_up: 0x6057d0, fn(usize, u64, usize) -> usize;
    stands: 0x68d7f0, fn(*mut [[f32; 4]; 4], usize) -> usize;
    strong: 0x637f50, fn(usize, i32) -> f32;
}
/// The texts in every language the packages brought.
const TEXTS: u32 = 0x81f7430;
/// Name and words of a text.
fn words_of(number: u64) -> Option<(String, String)> {
    let e = if number == u64::MAX { 0 } else { theirs::look_up()(host::at(TEXTS), number, 0) };
    // SAFETY: the game's own entry, found just now on its main thread.
    (e != 0).then(|| unsafe {
        let p = *((e + 8) as *const *const std::ffi::c_char);
        let name = std::ffi::CStr::from_ptr(p);
        let words = std::ffi::CStr::from_ptr(p.add(name.to_bytes().len() + 1));
        (name.to_string_lossy().into_owned(), words.to_string_lossy().replace('\n', "\\n"))
    })
}
/// The menu on top of their stack (`menu <name>`): its items, its actions, and every text on the things that hang on it, with where it is, its font,
/// size and colours. Into `<own folder>/menu-<name>.txt`.
pub fn menu(name: &str) -> Result<(), String> {
    let lines = there(move || -> Result<Vec<String>, String> {
        let four = |at: usize| word(at).map(|w| w as u32 as i32);
        let called = |o: usize| -> Result<String, String> { Ok(if o == 0 { "none".into() } else { format!("{o:x} name {:016x}", word(word(o + 0x28)? as usize + 0x18)?) }) };
        let mut l = Vec::new();
        let m = word(host::at(0x1f5e708))? as usize;
        if m != 0 {
            l.push(format!("menu {}: in focus {:x}, the stick {:x}, no buttons {}, pad {:x}", called(m)?, word(m + 0x638)?, four(m + 0x640)?, four(m + 0x670)?, word(m + 0x5d8)?));
            for i in 0..four(m + 0x610)?.clamp(0, 500) as usize {
                let e = word(m + 0x608)? as usize + i * 16;
                l.push(format!("  item {:x}: {}", word(e)?, called(word(e + 8)? as usize)?));
            }
            for i in 0..four(m + 0x628)?.clamp(0, 2000) as usize {
                let e = word(m + 0x620)? as usize + i * 0x18;
                l.push(format!("  action kind {} buttons {:x} from {:x} to {:x}", four(e)?, four(e + 4)?, word(e + 8)?, word(e + 16)?));
            }
        }
        // Every text on the things of the menus and the HUD.
        let lists = host::at(0x8187ec0) + 0x18178;
        for class in 0x2a..0x3c {
            let mut o = word(lists + class * 16)? as usize;
            let mut n = 0;
            while o != 0 && n < 20_000 {
                n += 1;
                let mut b = word(o + 0x2f8)? as usize;
                while b != 0 {
                    if word(word(b)? as usize + 0x28)? as usize == host::at(TEXT_BOX) {
                        let number = word(b + 0x1a0)?;
                        let p = word(b + 0x1a8)? as usize;
                        // SAFETY: the engine's kind of text: how many hold it, then the letters with their end.
                        let own = if p == 0 { String::new() } else { unsafe { std::ffi::CStr::from_ptr((p + 2) as *const std::ffi::c_char) }.to_string_lossy().into_owned() };
                        let shown = match words_of(number) {
                            Some((name, words)) => format!("{name} \"{words}\""),
                            None => format!("own text \"{own}\""),
                        };
                        let mut m = [[0f32; 4]; 4];
                        theirs::stands()(&mut m, b);
                        let strong = theirs::strong()(o, four(b + 0xec)?);
                        l.push(format!(
                            "text {shown} on {}, box {b:x} joint {} name {:016x}: at {:.1} {:.1} ({:.3} {:.3}), from {:.1} {:.1} to {:.1} {:.1}, strong {strong:.2}, across {} down {}, font {}, size {:.1}, flags {:x}, drawn {}, lines {}, {:.1} wide, colours {:08x} {:08x}",
                            called(o)?, four(b + 0xec)?, word(word(b + 0x28)? as usize + 0x18)?, m[3][0], m[3][1], m[0][0], m[1][1], float(b + 0x214)?, float(b + 0x218)?, float(b + 0x21c)?, float(b + 0x220)?,
                            four(b + 0x1cc)?, four(b + 0x1d0)?, four(b + 0x1d4)?, float(b + 0x194)?, four(b + 0x230)?, four(b + 0x24c)?, four(b + 0x170)?, float(b + 0x188)?, four(b + 0x1dc)?, four(b + 0x1e0)?
                        ));
                    }
                    b = word(b + 0x40)? as usize;
                }
                o = word(o + 0x88)? as usize;
            }
        }
        Ok(l)
    })??;
    say!("menu {name}: {} lines", lines.len());
    let _ = std::fs::write(crate::places::own().join(format!("menu-{name}.txt")), lines.join("\n"));
    Ok(())
}
/// What tells the class of a box with a text: the function behind +0x28 of its table (it returns 0x8f).
const TEXT_BOX: u32 = 0x34f080;

/// The particles' manager: its emitters in two tables (at +0x260 and +0x290: where their addresses stand, how many), each emitter's
/// systems in a list from +0x30 behind that, the next at +0xb0 (0x4809a0 walks them so once a frame).
const PARTICLES: u32 = 0x7f9bfa0;
/// Every particle system (`particles`): its definition's name (a hash), how many particles it had and has (its constants at +0xe8), how
/// many are to be born, and what the card counted of the frame before (+0xf0: how many live, the first of their drawn records and how
/// many of these, the box around them). The fullest first, into the log and `<own folder>/particles<n>.txt`; if wanted the records into
/// `particles<n>.bin` (12 MB, half a second; `tools/particles.py` looks at them).
pub fn particles(with_records: bool) -> Result<(), String> {
    static TIMES: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let (mut l, records, when) = there(move || -> Result<(Vec<(u32, String)>, Vec<u8>, (u64, i32)), String> {
        // (All records of the last step, 96 bytes each, as they are now.)
        let mut records = vec![0u8; if with_records { 0x20000 * 96 } else { 0 }];
        if with_records {
            sys::memory::peek(word(host::at(PARTICLES) + 0x30)? as usize, &mut records);
        }
        let mut l = Vec::new();
        for table in [0x260usize, 0x290] {
            let at = host::at(PARTICLES) + table;
            let (all, n) = (word(at)? as usize, word(at + 8)? as u32 as usize);
            for i in 0..n.min(100_000) {
                let node = word(all + 8 * i)? as usize;
                let mut s = if node == 0 { 0 } else { word(node + 0x30)? as usize };
                while s != 0 && l.len() < 100_000 {
                    let (def, own, seen) = (word(s + 0x28)? as usize, word(s + 0xe8)? as usize, word(s + 0xf0)? as usize);
                    let four = |at: usize| word(at).map(|x| x as u32);
                    let counted = if seen == 0 {
                        "nothing counted".to_string()
                    } else {
                        let b: Vec<f32> = (0..6).map(|i| float(seen + 0x10 + 4 * i)).collect::<Result<_, _>>()?;
                        format!("{} live, {} records from {}, x {:.0}..{:.0} y {:.0}..{:.0} z {:.0}..{:.0}", four(seen + 4)?, four(seen + 0xc)?, four(seen + 8)?, b[0], b[3], b[1], b[4], b[2], b[5])
                    };
                    // (The programs that let them be born and move them, by their names.)
                    let named = |at: usize| -> String {
                        let p = word(s + at).ok().and_then(|p| word(p as usize + 8).ok()).and_then(|p| word(p as usize + 0x30).ok()).unwrap_or(0) as usize;
                        // SAFETY: the engine's record of a program, as its compute queue is given it.
                        draw::card().filter(|_| p != 0).and_then(|k| unsafe { k.programs.of(p) }).map_or("-".into(), |p| p.name.clone())
                    };
                    let (births, moves) = (named(0xa0), named(0xa8));
                    // (How many are born a second, from one rate to the other over so many seconds; of a system born from another's
                    // particles, that one's name: below nought each of its particles gives birth to one every frame.)
                    let parent = word(def + 0x108)?;
                    let from = if parent == u64::MAX { String::new() } else { format!(" from {parent:016x} (kind {})", four(def + 0x100)?) };
                    let rate = format!("rate {} to {} over {} s{from}", float(s + 0x44)?, float(s + 0x48)?, float(s + 0x40)?);
                    let flags = four(def + 0x60)?;
                    let live = if seen == 0 { 0 } else { four(seen + 4)? };
                    l.push((live.max(four(own + 4)?), format!(
                        "{s:x} {:016x} ({table:x}, flags {flags:x}, {} bytes each): had {}, has {}, {} waiting to be born, {} born in all; {counted}; {rate}; programs {births} {moves}",
                        word(def + 0x18)?, four(def + 0x88)?, four(own + 8)?, four(own + 4)?, four(s + 0x78)? as i32, four(s + 0x84)?
                    )));
                    s = word(s + 0xb0)? as usize;
                }
            }
        }
        Ok((l, records, (crate::display::frames(), word(host::at(0xf297a4))? as i32)))
    })??;
    l.sort_by_key(|x| std::cmp::Reverse(x.0));
    say!("particles: {} systems, {} of them with any (frame {}, clock {})", l.len(), l.iter().filter(|x| x.0 > 0).count(), when.0, when.1);
    for x in l.iter().take(12) {
        say!("  {}", x.1);
    }
    let n = TIMES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let _ = std::fs::write(crate::places::own().join(format!("particles{n}.txt")), l.iter().map(|x| x.1.as_str()).collect::<Vec<_>>().join("\n"));
    if with_records {
        let _ = std::fs::write(crate::places::own().join(format!("particles{n}.bin")), records);
        // The table of what the kinds of particles look like, as the game has it and as the card has it.
        let (at, bytes) = (word(host::at(PARTICLES) + 0x190)? as usize, (word(host::at(PARTICLES) + 0x188)? as u32 as usize).min(0x10000) * 0x34);
        let mut here = vec![0u8; bytes];
        if at != 0 && sys::memory::peek(at, &mut here) {
            let there = draw::card().and_then(|k| k.copy_there(at, bytes)).unwrap_or_default();
            let others = here.chunks(0x34).zip(there.chunks(0x34)).filter(|(a, b)| a != b).count();
            say!("particles: {} kinds at {at:#x}; the card has {} of them, {others} otherwise than the game", bytes / 0x34, there.len() / 0x34);
            let _ = std::fs::write(crate::places::own().join(format!("particles{n}-kinds.bin")), here);
            let _ = std::fs::write(crate::places::own().join(format!("particles{n}-kinds-card.bin")), there);
        }
    }
    Ok(())
}

/// A layer of the texture whose description stands at a place, as the card has it: <own folder>/<file>-<width>x<height>-<the format's number>.bin, blocks or pixels one after the other.
pub fn layer(at: &str, layer: u32, file: &str) -> Result<(), String> {
    let a = place(at)?;
    let from = ((word(a)? & 0xff_ffff_ffff) << 8) as usize;
    let l = draw::card().map(|k| k.layer(from, layer)).unwrap_or_default();
    say!("the texture at {from:#x} ({at}), layer {layer}: {} pictures of it", l.len());
    for (d, f, b) in l {
        std::fs::write(crate::places::own().join(format!("{file}-{}x{}-{}.bin", d[0], d[1], f.0)), b).map_err(|e| e.to_string())?;
    }
    Ok(())
}
/// Frames that `particles watch` still looks at, and from how many centimetres on a drawn piece is told.
static WATCHED: Mutex<(u32, f32, u32)> = Mutex::new((0, 0.0, 0));
/// Of the frames looked at since it was last told: how many, how many had their order wrong, places out of order and records named twice in
/// the worst of them.
static ORDER: Mutex<[usize; 4]> = Mutex::new([0; 4]);
pub fn watch_particles(frames: u32, far: f32) {
    *WATCHED.lock().unwrap() = (frames, far, 0);
}
/// What the frame's one draw of all glowing particles is made of: for each piece that joins two records (a ribbon's) how far they are
/// apart, for the others how large they are. The long ones into the log with their system, the records into `<own folder>/far<n>.bin`.
fn far_particles() -> Result<(), String> {
    let mut w = WATCHED.lock().unwrap();
    if w.0 == 0 {
        return Ok(());
    }
    w.0 -= 1;
    let far = w.1;
    let m = host::at(PARTICLES);
    // (The list of what is drawn: its description at +0x24 of the first entry of the table at +0x70, the draw's numbers right behind it.)
    let order = word(word(m + 0x70)? as usize + 0x24)? as usize & 0xfff_ffff_ffff;
    let base = word(m + 0x30)? as usize;
    let drawn = (word(order + 0x100000)? as u32 / 4).min(0x20000) as usize;
    let (mut list, mut records) = (vec![0u8; drawn * 8], vec![0u8; 0x20000 * 96]);
    if !sys::memory::peek(order, &mut list) || !sys::memory::peek(base, &mut records) {
        return Err("the particles' memory can't be read".into());
    }
    // (From far to near, each record once: what the card's sort is for.)
    let (mut wrong, mut last, mut seen) = (0, f32::MAX, vec![false; 0x20000]);
    let mut twice = 0;
    for e in list.chunks_exact(8) {
        let key = f32::from_le_bytes(e[..4].try_into().unwrap());
        wrong += !(key <= last) as usize;
        last = key;
        if let Some(s) = seen.get_mut(u32::from_le_bytes(e[4..8].try_into().unwrap()) as usize) {
            twice += std::mem::replace(s, true) as usize;
        }
    }
    let mut o = ORDER.lock().unwrap();
    *o = [o[0] + 1, o[1] + (wrong + twice > 0) as usize, o[2].max(wrong), o[3].max(twice)];
    if o[0] == 120 {
        say!("particles: {drawn} drawn; in {} of the last 120 frames their order was wrong, at most {} places and {} records twice", o[1], o[2], o[3]);
        *o = [0; 4];
    }
    drop(o);
    let int = |r: usize, at: usize| u32::from_le_bytes(records[r * 96 + at..r * 96 + at + 4].try_into().unwrap());
    let three = |r: usize, at: usize| -> [f32; 3] { std::array::from_fn(|i| f32::from_bits(int(r, at + 4 * i))) };
    let long = |a: [f32; 3], b: [f32; 3]| a.iter().zip(b).map(|(x, y)| (x - y) * (x - y)).sum::<f32>().sqrt();
    let mut told = Vec::new();
    for (i, e) in list.chunks_exact(8).enumerate() {
        let r = u32::from_le_bytes(e[4..8].try_into().unwrap()) as usize;
        if r >= 0x20000 {
            told.push((f32::MAX, i, r, 0));
            continue;
        }
        let link = int(r, 0x1c) as usize;
        let (joined, d) = if link < 0x20000 && link != 0xffff && link != 0 && link < r && r - link < 0x4000 { (link, long(three(r, 0), three(link, 0))) } else { (0, 0.0) };
        if d > far {
            told.push((d, i, r, joined));
        }
    }
    if !told.is_empty() {
        told.sort_by(|a, b| b.0.total_cmp(&a.0));
        say!("particles: frame {}, {} of {drawn} drawn pieces are longer than {far} cm", crate::display::frames(), told.len());
        for t in told.iter().take(6) {
            say!("  {:.0} cm: number {} in the draw, record {} at {:?} joined to {} at {:?}, kind {:#x}", t.0, t.1, t.2, three(t.2.min(0x1ffff), 0), t.3, three(t.3, 0), int(t.2.min(0x1ffff), 0x2c));
        }
        if w.2 < 3 {
            let _ = std::fs::write(crate::places::own().join(format!("far{}.bin", w.2)), &records);
            let _ = std::fs::write(crate::places::own().join(format!("far{}-order.bin", w.2)), &list);
            w.2 += 1;
        }
    }
    Ok(())
}

/// Puts the hero beside something (`goto <place> [<ahead> [<up>]]`): so many centimetres from where it is in the world along its own
/// first axis (+0x160, its forward one, level; from a power source of the last `sources`, towards where the hero stands), so many
/// higher, and turned to face it. The place as the game's own setter does it (0x68fed0: written at +0x120, then the function at +0x118
/// of the object's table with 1), the heading by the game's setter of it (0x68e480).
pub fn goto(at: &str, ahead: f32, up: f32) -> Result<(), String> {
    let at = at.to_string();
    let told = there(move || -> Result<String, String> {
        // (`goal`: where the task's sign stands on the map; or a place in numbers; `sign`: before a door that wants a stroke, where she stands now in height.)
        if at == "sign" {
            let ((s, n), hero) = (crate::menus::sign_there().ok_or("no such sign was seen")?, crate::steps::hero() as usize);
            let z = in_world(hero)?[2];
            put_facing(hero, [s[0] + n[0] * ahead, s[1] + n[1] * ahead, z + up], [s[0], s[1], z])?;
            return Ok(format!("she stands {ahead} cm before the sign at {:.0} {:.0} {:.0}", s[0], s[1], s[2]));
        }
        let numbers: Vec<f32> = at.split(',').filter_map(|n| n.parse().ok()).collect();
        let free = if at == "goal" { Some(goal()?) } else { <[f32; 3]>::try_from(numbers).ok() };
        let o = if free.is_some() { 0 } else { place(&at)? };
        let hero = crate::steps::hero() as usize;
        if hero == 0 {
            return Err("the hero isn't in the world".into());
        }
        let listed = FOUND_SOURCES.lock().unwrap().iter().find(|s| s.0 == o as u64).map(|s| s.1);
        let (p, (fx, fy)) = match listed.or(free) {
            Some(p) => {
                let me = in_world(hero)?;
                (p, if me[0].to_bits() == p[0].to_bits() && me[1].to_bits() == p[1].to_bits() { (1.0, 0.0) } else { (me[0] - p[0], me[1] - p[1]) })
            }
            None => (in_world(o)?, (float(o + 0x160)?, float(o + 0x164)?)),
        };
        let n = (fx * fx + fy * fy).sqrt();
        if !(n > 1e-3) {
            return Err(format!("{at} has no forward axis to go by"));
        }
        let to = [p[0] + fx / n * ahead, p[1] + fy / n * ahead, p[2] + up];
        let mut b = Vec::new();
        to.iter().for_each(|x| b.extend(x.to_le_bytes()));
        let set = word(word(hero)? as usize + 0x118)? as usize;
        let heading = (p[1] - to[1]).atan2(p[0] - to[0]);
        // SAFETY: the hero's object, between two of the game's frames on its main thread; its place, then what the game's setter calls,
        // then the game's setter of its heading.
        unsafe {
            std::ptr::copy_nonoverlapping(b.as_ptr(), (hero + 0x120) as *mut u8, b.len());
            std::mem::transmute::<usize, game_fn!(fn(u64, u32))>(set)(hero as u64, 1);
            std::mem::transmute::<usize, game_fn!(fn(u64, f32))>(host::at(0x68e480))(hero as u64, heading);
        }
        Ok(format!("the hero put at {:.1} {:.1} {:.1}, facing {:.1} {:.1} {:.1} ({heading:.4})", to[0], to[1], to[2], p[0], p[1], p[2]))
    })??;
    say!("{told}");
    Ok(())
}

/// Puts the hero at a place: written into the object, then what the game's own setter of it calls. For the main thread, between two frames.
pub fn put(hero: usize, to: [f32; 3]) -> Result<(), String> {
    let set = word(word(hero)? as usize + 0x118)? as usize;
    // SAFETY: as in `goto`.
    unsafe {
        ((hero + 0x120) as *mut [f32; 3]).write_unaligned(to);
        std::mem::transmute::<usize, game_fn!(fn(u64, u32))>(set)(hero as u64, 1);
    }
    Ok(())
}
/// Puts the hero at a place of the world, turned so far round (radians), and the player's camera, too, with its pitch (`put <x> <y> <z> [<heading> [<pitch>]]`).
pub fn put_at(to: [f32; 3], turned: Option<[f32; 2]>) -> Result<(), String> {
    there(move || -> Result<(), String> {
        let hero = crate::steps::hero() as usize;
        if hero == 0 {
            return Err("the hero isn't in the world".into());
        }
        put(hero, to)?;
        turned.map_or(Ok(()), |t| turn(hero, t))
    })?
}
/// Puts the hero so far above where she is now (centimetres), to come down by herself (`drop <metres>`).
pub fn drop_from(up: f32) -> Result<(), String> {
    there(move || -> Result<(), String> {
        let hero = crate::steps::hero() as usize;
        if hero == 0 {
            return Err("the hero isn't in the world".into());
        }
        // SAFETY: as in `goto`.
        let at = unsafe { ((hero + 0x120) as *const [f32; 3]).read_unaligned() };
        put(hero, [at[0], at[1], at[2] + up])
    })?
}
/// Turns the hero and the player's camera so far round, and the camera up or down. For the main thread, between two frames.
fn turn(hero: usize, to: [f32; 2]) -> Result<(), String> {
    let camera = place("camera+330")?;
    // SAFETY: as in `goto`; the camera's object is there with the hero.
    unsafe {
        std::mem::transmute::<usize, game_fn!(fn(u64, f32))>(host::at(0x68e480))(hero as u64, to[0]);
        (camera as *mut [f32; 2]).write_unaligned(to);
    }
    Ok(())
}
/// Puts her at a place, looking at another. For the main thread, between two frames.
pub fn put_facing(hero: usize, to: [f32; 3], at: [f32; 3]) -> Result<(), String> {
    put(hero, to)?;
    turn(hero, [(at[1] - to[1]).atan2(at[0] - to[0]), 0.0])
}
/// Where something is to be opened or used near a place: the nearest of the engine's `USE_BUTTON`s (they stand where she has to stand).
pub fn use_button(near: [f32; 3], within: f32) -> Option<[f32; 3]> {
    of_kind(130).into_iter().map(|o| o.1).filter(|p| far(p, &near) < within).min_by(|a, b| far(a, &near).total_cmp(&far(b, &near)))
}
/// Everything of one of the engine's kinds that is in the world, with where it is. (Asked on the game's own thread.)
pub fn of_kind(kind: usize) -> Vec<(usize, [f32; 3])> {
    let mut o = word(host::at(0x8187ec0) + 0x18178 + kind * 16).unwrap_or(0) as usize;
    let mut l = Vec::new();
    for _ in 0..20_000 {
        if o == 0 {
            break;
        }
        if word(o + 0xe5).is_ok_and(|w| w as u8 != 0) && let Ok(p) = in_world(o) {
            l.push((o, p));
        }
        o = word(o + 0x88).unwrap_or(0) as usize;
    }
    l
}
/// Places in the world by names of a list's own (`mark`), read off the open map.
static MARKS: Mutex<Vec<(String, [f32; 2])>> = Mutex::new(Vec::new());
/// Remembers the place in the world that lies under a point of the open map (`mark <name> <x> <y>`, in points of a 1920x1080 picture).
pub fn mark(name: &str, x: f32, y: f32) -> Result<(), String> {
    let p = there(move || crate::pointer::on_the_map([x - 960.0, 540.0 - y]))?.ok_or("the map isn't open")?;
    say!("mark {name}: {:.0} {:.0}", p[0], p[1]);
    let mut l = MARKS.lock().unwrap();
    l.retain(|m| m.0 != name);
    l.push((name.into(), p));
    Ok(())
}
/// Puts the hero over a marked place (`land <name> [<cm up>]`), to come down there by herself: so high above where she is now, or above the world's zero.
pub fn land(name: &str, up: f32) -> Result<(), String> {
    let p = MARKS.lock().unwrap().iter().find(|m| m.0 == name).map(|m| m.1).ok_or_else(|| format!("nothing is marked as {name}"))?;
    let told = there(move || -> Result<String, String> {
        let hero = crate::steps::hero() as usize;
        if hero == 0 {
            return Err("the hero isn't in the world".into());
        }
        let to = [p[0], p[1], up];
        put(hero, to)?;
        Ok(format!("the hero put over {:.0} {:.0}, {:.0} up", to[0], to[1], to[2]))
    })??;
    say!("{told}");
    Ok(())
}

/// The number the game has for a name (each character, in lower case, added onto the sum times 101).
pub fn number(name: &str) -> u64 {
    name.bytes().fold(0, |h: u64, c| h.wrapping_mul(101).wrapping_add(c.to_ascii_lowercase() as u64))
}
/// A thing gets a speed, in centimetres a second, by the engine's own function of its class (0x6950f0 for what the physics has: it wakes the body too).
pub fn throw(what: &str, v: [f32; 3]) -> Result<(), String> {
    let name = what.to_string();
    there(move || -> Result<(), String> {
        let o = place(&name)?;
        let f = word(word(o)? as usize + 0x130)? as usize;
        // SAFETY: the engine's own, on its main thread; the speed comes in four floats at once.
        unsafe { std::mem::transmute::<usize, game_fn!(fn(usize, crate::moves::Four))>(f)(o, std::mem::transmute::<[f32; 4], crate::moves::Four>([v[0], v[1], v[2], 0.0])) };
        Ok(())
    })??;
    say!("{what} is thrown at {} {} {} cm/s", v[0], v[1], v[2]);
    Ok(())
}
/// What a function leaves, whichever kind it has: the first whole number and the first float.
#[repr(C)]
#[derive(Clone, Copy)]
struct Left(u64, f64);
/// `call <function> <arguments>...`: a function of the game's on its main thread. Arguments: numbers in hex, `f:1.5`, `@<place>` (its
/// address), `*<place>` (what stands there), `#name` (the game's number for it), `$text` (where it lies; `_` for a space).
pub fn call(function: &str, arguments: &[&str]) -> Result<(), String> {
    let (f, l): (String, Vec<String>) = (function.into(), arguments.iter().map(|a| a.to_string()).collect());
    let (whole, float) = there(move || -> Result<(u64, f32), String> {
        let f = place(&f)?;
        let (mut n, mut x) = (vec![], vec![]);
        for a in &l {
            match a.as_bytes()[0] {
                b'f' if a.starts_with("f:") => x.push(a[2..].parse::<f32>().map_err(|e| e.to_string())?),
                b'@' => n.push(place(&a[1..])? as u64),
                b'*' => n.push(word(place(&a[1..])?)?),
                b'#' => n.push(number(&a[1..])),
                b'$' => n.push(Box::leak(format!("{}\0", a[1..].replace('_', " ")).into_boxed_str()).as_ptr() as u64),
                _ => n.push(u64::from_str_radix(a.trim_start_matches("0x"), 16).map_err(|_| format!("{a} isn't a number"))?),
            }
        }
        n.resize(6, 0);
        x.resize(4, 0.0);
        type Any = game_fn!(fn(u64, u64, u64, u64, u64, u64, f32, f32, f32, f32) -> Left);
        // SAFETY: a test's word that this is a function of the game's that takes these.
        let r = unsafe { std::mem::transmute::<usize, Any>(f)(n[0], n[1], n[2], n[3], n[4], n[5], x[0], x[1], x[2], x[3]) };
        Ok((r.0, f32::from_bits(r.1.to_bits() as u32)))
    })??;
    say!("{function} gives {whole:x} or {float}");
    Ok(())
}
