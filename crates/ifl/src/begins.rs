//! When each of the game's frames begins (`display::hand_over` is the end of the one before). Three work behind each other: the game on a frame, the thread that makes commands of it, the card.
//!
//! **How early it may.** On the PS4 the game waited behind each frame until the card was done with the one before: what the next frame writes over is what that one is drawn from. But a frame
//! begins with the game's own work (who moves where, two fifths of its time), and writes none of that before it comes to its lists (0x4b31b0; `ahead.rs` looks). So here it waits there, and may
//! begin sooner (`EARLY`). Waiting at the beginning left the card without work while the next commands were made, wherever the game and they together took longer than the card: a frame took half of what
//! the three take together, now as long as the longest of them. (What a frame's memory is taken from has three turns for it: `display::turn_parts`.)
//!
//! **How late it should.** The game reads the controls right at a frame's beginning, so the later that is, the sooner a movement is seen:
//!
//! - with V-Sync, once no more pictures stand in line for the display than have to (`screen::line`),
//! - and just so early that its work comes to the card in time (`latency`): before the card is done with the frame before the last, or after it where the card is what holds the game up.
//!
//! Both only wait where the frame would have waited later on. (The setting: `display.low_latency`; how long it takes stands in the log's frame lines.)
//!
//! The makers' own ways, where the driver says when a frame begins, are a choice (`Way`): NVIDIA's Reflex and AMD's Anti-Lag 2, after another port of the author's (`crates/iss/src/begins.rs`).

use crate::window;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering::*};
use std::time::{Duration, Instant};

/// How frames are begun late (`display.low_latency`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    Off,
    /// The port's own, for every card: as above.
    Own,
    /// NVIDIA's Reflex, where the driver itself says when; with the card's clocks kept up.
    Reflex,
    Boost,
    /// AMD's Anti-Lag 2: the same.
    AntiLag,
}
static WAY: AtomicU8 = AtomicU8::new(Way::Off as u8);
/// The player's choice, as the setting's word has it.
pub fn choose(word: &str) {
    let w = [("on", Way::Own), ("reflex", Way::Reflex), ("boost", Way::Boost), ("antilag", Way::AntiLag)].into_iter().find(|x| x.0 == word).map_or(Way::Off, |x| x.1);
    let before = WAY.swap(w as u8, Relaxed);
    if before == Way::AntiLag as u8 && w != Way::AntiLag && let Some(s) = window::SHOWS.get() {
        s.anti_lag(None);
    }
}
/// How they are begun now. (What this card or driver can't do is the port's own; so are pictures between two frames, which need the next frame's camera early.)
fn way(k: &draw::Card) -> Way {
    let caps = &k.g.caps;
    match WAY.load(Relaxed) {
        x if x == Way::Off as u8 => Way::Off,
        x if x == Way::Reflex as u8 && caps.reflex && !k.between_on.load(Relaxed) => Way::Reflex,
        x if x == Way::Boost as u8 && caps.reflex && !k.between_on.load(Relaxed) => Way::Boost,
        x if x == Way::AntiLag as u8 && caps.anti_lag && !k.between_on.load(Relaxed) => Way::AntiLag,
        _ => Way::Own,
    }
}
/// Reflex says when frames begin just now, and is told where they are.
static SAYS: AtomicBool = AtomicBool::new(false);
/// Tells the maker's driver where a frame is.
pub fn mark(frame: u64, at: gpu::Mark) {
    if SAYS.load(Relaxed) && let Some(s) = window::SHOWS.get() {
        s.mark(frame, at);
    }
}
/// Whether a frame may begin before the card is done with the one before the last (`early on|off` in a list of steps; `IFL_EARLY=0`). On since 2026-12-25: 5 to 6 % more pictures wherever the
/// game's thread and the card take about as long (a test run).
pub static EARLY: AtomicBool = AtomicBool::new(true);

struct State {
    learned: latency::Begins,
    /// From there until they were on the screen, with V-Sync: how many, milliseconds, the longest.
    screen: (u32, f64, f64),
}
static STATE: Mutex<Option<State>> = Mutex::new(None);
/// When the last frames began, by number. By itself, and never held for longer than a look: the card's thread asks for it before it shows a frame (`began`), while the main thread, which holds the
/// rest, sleeps or waits for that very thread. (Until 2026-12-26 it was one of `State`. Where the card's thread was a frame behind, at a slow start most likely, both waited for each other, and 15 s
/// later the port gave up with "the graphics card doesn't answer": a test run. And each picture of a game with a limit waited until the next frame had begun.)
static BEGUN: Mutex<[(u64, Option<Instant>); 64]> = Mutex::new([(u64::MAX, None); 64]);
/// Microseconds the frames waited to begin, and on their way.
static WAITED: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
/// The last frame that waited at its lists: only behind such a one the next may begin early. (While the game loads, other loops of the engine's draw.)
static THROUGH: AtomicU64 = AtomicU64::new(0);
/// The next frame may.
static MAY: AtomicBool = AtomicBool::new(false);

/// The frame handed over last came by its lists (`lists_begin`): so will the next, and what waits for that place is done there.
pub fn goes_through() -> bool {
    THROUGH.load(Relaxed) == crate::display::handed_over()
}
/// When a frame began, one of the last 64.
pub fn began(frame: u64) -> Option<Instant> {
    let (n, at) = BEGUN.lock().unwrap()[frame as usize % 64];
    at.filter(|_| n == frame)
}
thread_local! {
    /// The engine's main thread, once it has handed over a frame.
    static MAIN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}
/// How often the main thread waited for the card as it was about to give memory back.
static GIVING: AtomicU64 = AtomicU64::new(0);
/// Whether the card may still be at the frame before the one handed over last, and the calling thread is the one that gives back what frames before the last needed. It does so once a frame, behind
/// the hand-over (0x1c5bc0) and with the packages' work (0x38bec0): on the PS4 the card was done with that frame there.
fn too_early() -> Option<(&'static draw::Card, u64)> {
    if !MAIN.get() || !MAY.load(Relaxed) {
        return None;
    }
    let before = crate::display::handed_over().saturating_sub(1);
    draw::card().filter(|k| !k.drawn(before)).map(|k| (k, before))
}
/// Memory goes back to the engine, which may write over it from now on: the thread waits for the card if it has to.
pub fn gives_back() {
    if let Some((k, before)) = too_early() {
        GIVING.fetch_add(1, Relaxed);
        hold(k, before);
    }
}
/// The same for a piece of a pool. True: it goes back by itself once the card is done with that frame (`gives.rs`).
pub fn gives_later(pool: usize, at: usize) -> bool {
    too_early().map(|(_, before)| crate::gives::piece(before, pool, at)).is_some()
}
/// Waits until the card is done with a frame.
fn hold(k: &'static draw::Card, frame: u64) {
    let _s = sys::spans::span("waits for the card", frame);
    let t = Instant::now();
    if !k.wait_for(frame) {
        k.tell_where();
        // (Nothing of the driver's or of the system's said why, 2026-12-26 at 01:40: the card's thread stood somewhere, and nobody saw where.)
        crate::report::threads();
        crate::stop(config::exit::CARD_LOST, Err("the graphics card doesn't answer any more"));
    }
    crate::display::waited_for_the_card(t);
}
/// A frame was handed over: from here on nothing writes over what the one before the last is drawn from but what waits for it itself.
pub fn handed(k: &'static draw::Card, frame: u64) {
    MAIN.set(true);
    mark(frame, gpu::Mark::Ended);
    // (Pictures between two frames are made from the frame's own lists, again and again: they keep to one frame ahead.)
    let may = EARLY.load(Relaxed) && THROUGH.load(Relaxed) == frame && !k.between_on.load(Relaxed);
    MAY.store(may, Relaxed);
    if !may {
        hold(k, frame - 1);
    }
}
impl State {
    /// What the card has told since.
    fn learn(&mut self, k: &draw::Card) {
        for p in std::mem::take(&mut *k.passed.lock()) {
            sys::spans::was(if p.between { "between" } else { "frame" }, p.frame, p.begun, p.ended);
            if !p.between {
                crate::laps::passed(p.begun, p.ended);
                crate::trial::passed(p.frame, p.ended.saturating_sub(p.begun) as f64 * 1e3 / sys::time::per_second() as f64);
            }
            self.learned.passed(p);
        }
    }
}
/// The game is about to begin a frame, any limit's wait behind it.
pub fn begin(frame: u64) {
    let Some(k) = draw::card() else { return };
    let mut s = STATE.lock().unwrap();
    let s = s.get_or_insert_with(|| State { learned: latency::Begins::new(sys::time::per_second()), screen: (0, 0.0, 0.0) });
    s.learn(k);
    let (shows, begun) = (window::SHOWS.get(), *BEGUN.lock().unwrap());
    for (n, at) in shows.map(|w| w.came()).unwrap_or_default() {
        if let (f, Some(from)) = begun[n as usize % 64]
            && f == n
        {
            let ms = at.saturating_duration_since(from).as_secs_f64() * 1e3;
            s.screen = (s.screen.0 + 1, s.screen.1 + ms, s.screen.2.max(ms));
        }
    }
    let mut later = 0.0;
    let way = way(k);
    // (While something is loaded nobody plays, and the load goes on with every frame: none is held up, by the display either.)
    let loads = crate::display::loads();
    // (What NVIDIA's driver is to do follows the way there is now: the clocks are kept up with pictures between too.)
    static TOLD: Mutex<gpu::Late> = Mutex::new(gpu::Late { says: false, boost: false });
    let how = gpu::Late { says: matches!(way, Way::Reflex | Way::Boost), boost: WAY.load(Relaxed) == Way::Boost as u8 };
    if k.g.caps.reflex && let Some(w) = shows && std::mem::replace(&mut *TOLD.lock().unwrap(), how) != how {
        let _ = draw::TELLS.set(mark);
        SAYS.store(how.says, Relaxed);
        w.reflex(how);
    }
    if loads && way != Way::AntiLag {
    } else if how.says && let Some(w) = shows {
        let from = Instant::now();
        w.reflex_waits(Duration::from_millis(100));
        WAITED[0].fetch_add(from.elapsed().as_micros() as u64, Relaxed);
    } else if way == Way::AntiLag && let Some(w) = shows {
        let from = Instant::now();
        w.anti_lag(Some(frame));
        WAITED[0].fetch_add(from.elapsed().as_micros() as u64, Relaxed);
    } else if way != Way::Off {
        let from = Instant::now();
        if let (Some(w), Some(rate)) = (shows, window::rate()) {
            w.begin(frame, crate::between::share(), rate);
        }
        let tick = 1e3 / sys::time::per_second() as f64;
        // So much later than now, in milliseconds.
        let from_now = |at: u64| (at as f64 - sys::time::ticks() as f64) * tick;
        let before = frame.saturating_sub(2);
        let early = s.learned.later();
        let known = s.learned.done(k.given(before)).filter(|_| MAY.load(Relaxed) && early < 0.0 && !k.drawn(before));
        let wait = if let Some(done) = known {
            from_now(done) + early
        } else {
            if MAY.load(Relaxed) {
                hold(k, before);
                s.learn(k);
            }
            // (Counted from the card's end of that frame, which the thread hears of a little later.)
            later = (s.learned.ended(before).map_or(0.0, from_now) + s.learned.later().max(0.0)).max(0.0);
            later
        };
        if wait > 0.0 {
            sys::time::sleep_until(Instant::now() + Duration::from_secs_f64(wait.min(100.0) / 1e3));
        }
        WAITED[0].fetch_add(from.elapsed().as_micros() as u64, Relaxed);
    }
    BEGUN.lock().unwrap()[frame as usize % 64] = (frame, Some(Instant::now()));
    s.learned.begins(frame, sys::time::ticks(), later);
    // (The game reads the controls right behind.)
    mark(frame, gpu::Mark::Begin);
    mark(frame, gpu::Mark::Input);
}

host::for_game! {
    /// The game's own work for a frame is done; what it is drawn from comes next. (In the engine's main loop, once a frame.)
    fn lists_begin(o: usize) {
        if let Some(k) = draw::card() {
            let next = crate::display::handed_over() + 1;
            let before = next.saturating_sub(2);
            if !k.drawn(before) {
                let t = Instant::now();
                hold(k, before);
                if let Some(s) = &mut *STATE.lock().unwrap() {
                    s.learned.held(next, t.elapsed().as_secs_f64() * 1e3);
                }
                WAITED[1].fetch_add(t.elapsed().as_micros() as u64, Relaxed);
            }
            THROUGH.store(next, Relaxed);
            crate::compute::settle(true);
        }
        crate::ahead::point("before its lists");
        own::lists_begin()(o);
    }
}
host::ours! {
    lists_begin (also): 0x4b31b0, fn(usize), lists_begin;
}

/// For the log: how long frames take since this was last asked.
pub fn told() -> String {
    let mut s = STATE.lock().unwrap();
    let Some(s) = s.as_mut() else { return String::new() };
    let c = s.learned.counted();
    let n = c.frames.max(1) as f64;
    let (shown, all, longest) = std::mem::take(&mut s.screen);
    let screen = if shown > 0 { format!(", {:.1} to the screen (at most {longest:.0})", all / shown as f64) } else { String::new() };
    // (Every step and a half of the display's without another picture counts as late.)
    let screen = screen + &match window::SHOWS.get().map(|s| s.told()) {
        Some((n, late, longest)) if n > 0 => format!(" with {late} of {n} pictures late there, the longest wait {:.1} ms", longest as f64 / 1e3),
        _ => String::new(),
    };
    let [begin, way] = WAITED.each_ref().map(|w| w.swap(0, Relaxed) as f64 / 1e3 / n);
    format!(
        "; from the controls {:.1} ms to the card's end (at most {:.0}){screen}: {begin:.2} waited to begin ({:.2} for the card), {way:.2} on its way ({} times to give memory back, {} pieces and {} places by the way), {:.2} in line, {} too late",
        c.through / n,
        c.longest,
        c.later / n,
        GIVING.swap(0, Relaxed),
        crate::gives::MANY[0].swap(0, Relaxed),
        crate::gives::MANY[1].swap(0, Relaxed),
        c.in_line / n,
        c.missed
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_cards_thread_is_answered_while_the_main_thread_waits() {
        // (As the main thread has it while it waits for the card's.)
        let _waits = STATE.lock().unwrap();
        BEGUN.lock().unwrap()[5] = (69, Some(Instant::now()));
        let (tell, told) = std::sync::mpsc::channel();
        std::thread::spawn(move || tell.send((began(69).is_some(), began(5).is_some())));
        assert_eq!(told.recv_timeout(Duration::from_secs(5)), Ok((true, false)));
    }
}
