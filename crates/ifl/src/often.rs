//! What the engine does once a frame without asking how long the frame was, held to as often as the console usually does it: 40 times a second. (In play the PS4 made 33 to 49 frames a second,
//! measured by Digital Foundry in 2014; its players could hold it to 30.) Below that rate it stays once a frame.
//!
//! **New cars** (0x6172b0 on the object at 0x81f8008, once a frame while the game's time goes on): for each of eleven kinds it knows how many are wanted (+0xf0, 0x20 apart) and how many are
//! about (+0xf4). While there are fewer, it tries twice to put one somewhere: some street, some lane, some place on it, all by chance, and most tries come to nothing (too near, in sight,
//! another car in the way). So streets filled up as many times faster as there were more frames. Found on 2026-12-25 by counting who throws the game's dice (`dice.rs`). In the frames
//! between, the engine's own hold on new cars (+0x3ac: how many scripts want none) is one higher; all else it does there goes on.
//!
//! **What people and enemies make up their minds to do** (0xc0b00, for each of them once a frame, from 0x2f310): their behaviours stand in a tree, and which one is the right one now is worked out from
//! its top each time, with all that each asks for. What they are doing goes on in each frame apart from that (0xc00d0 calls it right behind). At 240 frames a second they changed their minds up to 240
//! times a second. Here each does so 60 times a second, as on a PS4 at its fastest, not all in the same frame; one that does nothing yet is asked every time. (Found in other ports of the author's
//! port, `crates/iss/src/often.rs` there, 758e54e.) **What they are at has to be right in every frame all the same**: it goes on right behind the question and takes for granted what its conditions
//! made sure of: that the opponent is there for one, or the line somebody stands in (0x125390 looks their place in it up). So the conditions of what is on, and of all it is part of, are asked in every frame, as the
//! engine does it, and only the search for something better waits. Without that a fight ended the game (another port). Asking them changes nothing and throws no dice in any of the 66 classes.
//!
//! **Ways through the city** (0x40bf80 on the object at 0x1f841d0, once a frame): whoever wants to go somewhere asks for a way, and one after the other is looked for until 1.67 ms are over, a twentieth
//! of one of the console's frames of 30 a second (0x37a5b0). Many ask again in every frame, those who find none above all, so at some hundred frames a second it was a good part of each. Here each wish
//! has its turn 60 times a second as well: of those that wait as many a frame as that needs, the oldest first as the engine has it, and one that comes after a while without any at once. No search is any
//! shorter: one that is cut off isn't gone on with later, it takes the way that came nearest. (Found in another port of the author's, `crates/iss/src/often.rs` there, 1a80d94, 2026-12-30.)
//!
//! `IFL_OFTEN=0`: once a frame, as the engine has it (to compare); `switch minds off`, `switch ways off` in a list of steps: the minds or the ways alone.

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, Ordering::Relaxed};

const EVERY: f32 = 1.0 / 40.0;
static THEIRS: LazyLock<bool> = LazyLock::new(|| std::env::var("IFL_OFTEN").is_ok_and(|v| v == "0"));

/// Something done so often: how long ago the last time was (the bits of a float in seconds).
pub struct Often(AtomicU32);
impl Often {
    pub const fn new() -> Often {
        Often(AtomicU32::new(0))
    }
    /// Whether it is time for it in a frame of so many seconds.
    pub fn now(&self, frame: f32) -> bool {
        let (now, since) = due(frame, f32::from_bits(self.0.load(Relaxed)));
        self.0.store(since.to_bits(), Relaxed);
        now || *THEIRS
    }
}
fn due(frame: f32, since: f32) -> (bool, f32) {
    let since = since + frame;
    // (No other frame is nearer to the time.)
    if since >= EVERY - frame / 2.0 { (true, (since - EVERY).clamp(-EVERY, EVERY / 2.0)) } else { (false, since) }
}

/// How long the last frame was, whatever the game's time makes of it (clock 1: the slow motion doesn't change it).
const FRAME: u32 = 0xf297b8;
const HOLD: usize = 0x3ac;
/// The people in the streets: so many places for them at +0x2290, each 0x40 bytes with its person at +0x2c8.
const CROWD: u32 = 0x7fa2ec0;
/// A sixtieth of a second in ticks, and the time of the clock slow motion doesn't slow.
const MIND: i32 = 24;
const PLAIN: u32 = 0xf297b4;
/// Of a tree of behaviours: the one that is on now; whose it is, and what of them the conditions go by.
const IS_ON: usize = 0x108;
const WHOSE: usize = 0x118;
const GOES_BY: usize = 0x370;
/// Of a behaviour: the one it is part of.
const PART_OF: usize = 0x40;
host::theirs! {
    // Whether a behaviour can be on now: for one that is, whether it can go on.
    can_be: 0xbe9e0, fn(usize, usize) -> u8;
}
/// A behaviour and all it is part of, from the top. (Nothing where there are more than any tree of the game's is deep.)
fn from_the_top(one: usize, part_of: impl Fn(usize) -> usize) -> Option<([usize; 32], usize)> {
    let (mut way, mut n, mut one) = ([0; 32], 0, one);
    while one != 0 {
        *way.get_mut(n)? = one;
        (n, one) = (n + 1, part_of(one));
    }
    way[..n].reverse();
    Some((way, n))
}
/// Whether what is on can go on: everything it is part of first, as the engine asks.
fn still(tree: usize, is_on: usize) -> bool {
    // SAFETY: the engine's own tree, on the thread that works on it.
    let get = |at: usize| unsafe { *(at as *const usize) };
    let whose = get(tree + WHOSE);
    let by = if whose == 0 { 0 } else { whose + GOES_BY };
    from_the_top(is_on, |b| get(b + PART_OF)).is_some_and(|(way, n)| way[..n].iter().all(|b| theirs::can_be()(*b, by) != 0))
}
pub static MINDFUL: AtomicBool = AtomicBool::new(true);
/// The object that finds ways: how many wishes were looked at, and how many there are; how much time is left for them in this frame (0: the rest waits).
const WAYS: u32 = 0x1f841d0;
const WISHES: usize = 0x288;
const TIME_LEFT: u32 = 0x1f84770;
/// The clock of `rdtsc`, ticks a second.
const TICKS: u32 = 0x8222818;
pub static WAYS_IN_TURN: AtomicBool = AtomicBool::new(true);
/// Wishes that may be looked at now, and parts of one (the bits of a float); since this was last told: how many there were, how many were looked at, and frames.
static MAY: AtomicU32 = AtomicU32::new(0);
static LOOKED: [AtomicU32; 3] = [const { AtomicU32::new(0) }; 3];
/// How many of so many wishes may be looked at in a frame of so many seconds, if so many could have been before it: each has its turn sixty times a second.
fn turns(may: f32, wishes: u32, frame: f32) -> f32 {
    let n = wishes.max(1) as f32;
    // (What is over of one stays for the next frame, or a single wish at 165 frames a second had 55.)
    (may + n * (frame * 60.0).clamp(0.0, 1.0)).min(n + 0.999)
}
/// When each mind is to be made up next.
#[derive(Default)]
struct Minds {
    due: HashMap<usize, i32>,
    looked: i32,
}
impl Minds {
    /// Whether it is time for one.
    fn now(&mut self, who: usize, now: i32) -> bool {
        // (Those that are gone: nobody has asked for them for ten seconds.)
        if (now - self.looked).abs() > 10 * 1440 {
            self.looked = now;
            self.due.retain(|_, due| (now - *due).abs() < 10 * 1440);
        }
        match self.due.get_mut(&who) {
            Some(due) if now < *due && *due - now <= MIND => false,
            Some(due) => {
                // (On from when it was due, so that it comes out at sixty a second at any rate; late by more than one turn, from now on.)
                *due = if (0..MIND).contains(&(now - *due)) { *due + MIND } else { now + MIND };
                true
            }
            None => {
                // (Those who come together don't think together.)
                self.due.insert(who, now + 1 + (who >> 5) as i32 % MIND);
                true
            }
        }
    }
}
/// (One for all threads, whichever they think on.)
static MINDS: LazyLock<Mutex<Minds>> = LazyLock::new(Default::default);
/// How often minds were made up, how often they stayed as they were, and how often what was on couldn't go on before the time was there, since this was last asked.
static MADE_UP: [AtomicU32; 3] = [const { AtomicU32::new(0) }; 3];
pub fn told() -> Option<String> {
    let [made, stayed, over] = MADE_UP.each_ref().map(|n| n.swap(0, Relaxed));
    let [asked, looked, frames] = LOOKED.each_ref().map(|n| n.swap(0, Relaxed));
    let a_frame = |n: u32| n as f64 / frames.max(1) as f64;
    (made + stayed + over > 0).then(|| format!("  minds were made up {made} times and stayed as they were {stayed} times, {over} times what was on was over early; {:.1} wishes for a way a frame, {:.1} looked at", a_frame(asked), a_frame(looked)))
}

/// For tests: each second how many cars and people are about (`about on|off` in a list of steps).
pub static TOLD: AtomicBool = AtomicBool::new(false);

host::for_game! {
    fn mind(tree: usize) -> usize {
        // SAFETY: the engine's tree and its clock, on the thread that works on it.
        let (is_on, now) = unsafe { (*((tree + IS_ON) as *const usize), *(host::at(PLAIN) as *const i32)) };
        let time = MINDS.lock().unwrap().now(tree, now);
        let waits = is_on != 0 && !time && MINDFUL.load(Relaxed) && !*THEIRS;
        let stays = waits && still(tree, is_on);
        MADE_UP[if stays { 1 } else if waits { 2 } else { 0 }].fetch_add(1, Relaxed);
        if stays { is_on } else { own::mind()(tree) }
    }
    /// The time for ways in this frame, as the engine has it.
    fn time_for_ways(left: *mut i64) {
        // SAFETY: the engine's own numbers, on its main thread.
        unsafe {
            *left = ((*(host::at(TICKS) as *const i64) / 30) as f32 * 0.05) as i64;
            let [done, all] = *((host::at(WAYS) + WISHES) as *const [i32; 2]);
            let n = (all - done).max(0) as u32;
            let ours = WAYS_IN_TURN.load(Relaxed) && !*THEIRS;
            let may = if ours { turns(f32::from_bits(MAY.load(Relaxed)), n, *(host::at(FRAME) as *const f32)) } else { n as f32 };
            MAY.store(may.to_bits(), Relaxed);
            LOOKED[0].fetch_add(n, Relaxed);
            LOOKED[2].fetch_add(1, Relaxed);
        }
    }
    /// One of them is looked for.
    fn way(o: usize, wish: usize) -> u8 {
        // (Who works through them goes on while there is time. One that wasn't looked at waits with the rest, as where the time was over.)
        let may = f32::from_bits(MAY.load(Relaxed));
        let mut found = 0;
        if may > 0.999 {
            found = own::way()(o, wish);
            LOOKED[1].fetch_add(1, Relaxed);
            MAY.store((may - 1.0).to_bits(), Relaxed);
        }
        if may < 1.999 {
            // SAFETY: as above.
            unsafe { *(host::at(TIME_LEFT) as *mut i64) = 0 };
        }
        found
    }
    fn cars(o: usize) {
        static PACE: Often = Often::new();
        // SAFETY: the game's clock; the engine's own object, on its main thread, which alone counts that hold up and down.
        unsafe {
            let hold = (o + HOLD) as *mut i32;
            let wait = !PACE.now(*(host::at(FRAME) as *const f32)) as i32;
            *hold += wait;
            own::cars()(o);
            *hold -= wait;
            if TOLD.load(Relaxed) {
                static LAST: AtomicI32 = AtomicI32::new(0);
                let second = *(host::at(0xf297a4) as *const i32) / 1440;
                if LAST.swap(second, Relaxed) != second {
                    let sum = |at: usize| (0..11).map(|i| *((o + at + i * 0x20) as *const i32)).sum::<i32>();
                    let crowd = *(host::at(CROWD) as *const usize);
                    let people = if crowd == 0 { 0 } else { (0..(*((crowd + 0x2290) as *const i32)).clamp(0, 128) as usize).filter(|i| *((crowd + 0x2c8 + i * 0x40) as *const usize) != 0).count() };
                    crate::say!("about: {} of {} cars, {people} people at {second} s", sum(0xf4), sum(0xf0));
                }
            }
        }
    }
}
host::ours! {
    time_for_ways: 0x37a5b0, fn(*mut i64), time_for_ways;
    way(also): 0x415260, fn(usize, usize) -> u8, way;
    cars(also): 0x6172b0, fn(usize), cars;
    mind(also): 0xc0b00, fn(usize) -> usize, mind;
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn each_wish_has_its_turn_sixty_times_a_second() {
        // (After a while without any the first is looked at when it comes.)
        let l = [turns(1.0, 0, 0.005), turns(1.9, 0, 0.005), turns(0.0, 10, 1.0 / 60.0), turns(3.0, 10, 0.2)];
        assert_eq!(l.map(|n| n as u32), [1, 1, 10, 10], "{l:?}");
        // Some who ask again at once: how long each waits at most, and how many are looked at.
        for (rate, all) in [30.0f32, 60.0, 165.0, 300.0].into_iter().flat_map(|r| [(r, 1), (r, 3), (r, 10)]) {
            let mut waits = vec![0u32; all];
            let (mut longest, mut may, mut looked) = (0, 1.0, 0);
            for _ in 0..(20.0 * rate) as u32 {
                let mut l: Vec<usize> = (0..all).collect();
                l.sort_by_key(|i| std::cmp::Reverse(waits[*i]));
                waits.iter_mut().for_each(|w| *w += 1);
                may = turns(may, all as u32, 1.0 / rate);
                for i in l {
                    if may <= 0.999 {
                        break;
                    }
                    may -= 1.0;
                    looked += 1;
                    waits[i] = 0;
                }
                longest = longest.max(*waits.iter().max().unwrap());
            }
            assert!(longest as f32 / rate <= 1.0 / 60.0 + 1.0 / rate + 1e-3, "{all} at {rate}: {longest}");
            let most = all as f32 * rate.min(60.0);
            assert!((looked as f32 / 20.0 - most).abs() <= most * 0.02 + 1.0, "{all} at {rate}: {looked}");
        }
    }
    #[test]
    fn minds_are_made_up_sixty_times_a_second() {
        for rate in [30.0f64, 60.0, 90.0, 165.0, 240.0, 450.0] {
            let mut m = Minds::default();
            let who: Vec<usize> = (0..50).map(|i| 0x2000_0000 + i * 0x140).collect();
            let (mut n, mut most) = (0, 0);
            for f in 0..(10.0 * rate) as u32 {
                let now = 5000 + (f as f64 * 1440.0 / rate) as i32;
                let k = who.iter().filter(|w| m.now(**w, now)).count();
                n += k;
                if f > 100 {
                    most = most.max(k);
                }
            }
            let each = n as f64 / 50.0 / 10.0;
            assert!((each - rate.min(60.0)).abs() < 1.0, "{rate}: {each} times a second");
            // (Spread over the frames there are.)
            assert!(rate < 200.0 || most < 30, "{rate}: {most} of 50 in one frame");
        }
        // The clock went back (another place), or stood still for long.
        let mut m = Minds::default();
        assert!(m.now(1, 100_000) && m.now(1, 50) && m.now(1, 51) && !m.now(1, 52) && m.now(1, 90_000));
    }
    #[test]
    fn all_it_is_part_of_from_the_top() {
        // (1 is part of nothing, each other one of the one before.)
        let (way, n) = from_the_top(5, |b| b - 1).unwrap();
        assert_eq!(&way[..n], [1, 2, 3, 4, 5]);
        assert!(from_the_top(32, |b| b - 1).is_some_and(|(way, n)| n == 32 && way[0] == 1) && from_the_top(33, |b| b - 1).is_none());
    }
    #[test]
    fn as_often_as_on_the_console() {
        for (rate, want) in [(20.0f32, 20.0), (30.0, 30.0), (40.0, 40.0), (45.0, 40.0), (60.0, 40.0), (90.0, 40.0), (144.0, 40.0), (240.0, 40.0), (450.0, 40.0), (1000.0, 40.0)] {
            let (mut since, mut n) = (0.0, 0);
            for _ in 0..(10.0 * rate) as u32 {
                let (now, s) = due(1.0 / rate, since);
                (since, n) = (s, n + now as u32);
            }
            assert!((n as f32 / 10.0 - want).abs() <= 1.0, "{rate}: {n} in 10 s");
        }
        // (A rate that jumps about: a long frame counts once, as one of the console's.)
        let (mut since, mut n, mut t) = (0.0, 0, 0.0);
        while t < 10.0 {
            for f in [1.0 / 500.0, 1.0 / 500.0, 1.0 / 500.0, 1.0 / 20.0] {
                let (now, s) = due(f, since);
                (since, n, t) = (s, n + now as u32, t + f);
            }
        }
        assert!((150..=400).contains(&n), "{n}");
    }
}
