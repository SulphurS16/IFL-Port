//! The D.U.P.'s helicopters fly as they do on the console, at every rate.
//!
//! A helicopter is flown by a script of its own (package `dup_helicopter`, its part from 0x9454 on, called once a frame by three loops). In each frame it makes the next place out of the last:
//! `place + speed * dt() + bob`, where the bob is a noise over time of up to 2.5 cm to each side and 5 cm up and down, **not multiplied by the time**. So at 240 frames a second a helicopter that
//! hovers rose and sank by twenty metres where it is two at 30. How far it leans into its flight comes from how much its speed changed since the last frame, so at 240 it leaned an eighth as far,
//! and the axis it leans about follows by 15 % a frame. (Found on 2026-12-26 by its places at two rates, a test run, and then in the script. `tools/re/mixed.py` and `calledby.py` looked for
//! the like in all scripts of all packages, in every function that asks how long the frame was and every one a loop calls once a frame: this is the only one.)
//!
//! So the script's thread that places a helicopter (`MATCH_MATRIX`, 0x1a220) goes on only thirty times a second, whenever the frame nearest to the time comes, and asked how long the frame was
//! (`dt`, 0x3107a0) it is told how long it is since its last turn. In between, the helicopter is shown on the way from the place before to the last one: it is a thirtieth of a second late, and moves in
//! every frame. Before the script's next turn it stands where the script put it, as the script goes on from there. Below thirty frames a second all is as the game has it.
//!
//! `switch flights off` in a list of steps: the game's own way.

use host::{for_game, ours, theirs};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};

/// A thing's place as the engine gives it: where its three axes point, then where it is.
type Rows = [[f32; 4]; 4];

ours! {
    dt (also): 0x3107a0, fn(usize, *mut f32), dt;
    match_matrix: 0x1a220, fn(usize, *const Rows), match_matrix;
}
theirs! {
    // Puts a thing where a matrix says.
    place: 0x68eca0, fn(usize, *const Rows);
}

/// The console's frame, as the script was made for.
const EVERY: f32 = 1.0 / 30.0;
/// Further than this in one step: it was put somewhere else, and doesn't fly there. And so far from where ours showed it: somebody else moved it. (Centimetres.)
const LEAPS: f32 = 1500.0;
const MOVED: f32 = 100.0;
/// The engine's kind for a helicopter.
const HELICOPTER: usize = 24;
/// The scripts' threads that run, one that another began on top of it: how many, and which.
const RUNNING: u32 = 0xf26cd8;
const DEEP: u32 = 0xf26d58;
/// Of a script's thread: what it is at (3: it waits for the next frame), when it goes on, the next one in the list of all.
const STATE: usize = 0xc0;
const WAKES: usize = 0xd8;
const NEXT: usize = 0xf8;
const NEXT_FRAME: i32 = 3;
/// How long the last frame was: for the game (the slow motion counts), and really.
const GAMES: u32 = 0xf297a8;
const REAL: u32 = 0xf297b8;

pub static ON: AtomicBool = AtomicBool::new(true);
/// Whether any flies, so that nothing is looked at where none does.
static ANY: AtomicBool = AtomicBool::new(false);
static FLIGHTS: Mutex<Vec<Flight>> = Mutex::new(Vec::new());
/// Turns the scripts took, frames shown in between, and how often somebody else had moved one.
static SEEN: [AtomicU32; 3] = [const { AtomicU32::new(0) }; 3];

struct Flight {
    thread: usize,
    thing: usize,
    /// Where the script put it last, and the time before.
    from: Rows,
    to: Rows,
    /// Where it was shown last.
    shown: [f32; 4],
    /// How long ago the last turn should have been, really, and how long it is since then for the game.
    since: f32,
    lasted: f32,
    /// Its script goes on in this frame, and has placed it.
    turn: bool,
    placed: bool,
}
impl Flight {
    fn new(thread: usize, thing: usize, at: Rows) -> Flight {
        Flight { thread, thing, from: at, to: at, shown: at[3], since: 0.0, lasted: 0.0, turn: true, placed: true }
    }
    /// Another frame, so long: whether the script goes on in it. (No other frame is nearer to the time.)
    fn frame(&mut self, real: f32, games: f32) -> bool {
        self.since += real;
        self.lasted += games;
        self.turn = self.since >= EVERY - real / 2.0;
        if self.turn {
            self.since = (self.since - EVERY).clamp(-EVERY / 2.0, EVERY / 2.0);
            self.placed = false;
        }
        self.turn
    }
    /// The script's next place for it.
    fn placed(&mut self, at: Rows) {
        self.from = if far(&at[3], &self.to[3]) > LEAPS { at } else { self.to };
        self.to = at;
        self.placed = true;
    }
    /// Where it is to be seen in this frame.
    fn now(&self) -> Rows {
        let share = (self.since / EVERY).clamp(-0.5, 1.0);
        let mut m = self.to;
        for (i, row) in m.iter_mut().enumerate() {
            for (x, (a, b)) in row.iter_mut().zip(self.from[i].iter().zip(&self.to[i])).take(3) {
                *x = a + (b - a) * share;
            }
            if i < 3 {
                // (A turn between two frames of the console is small: the axes stay square to each other.)
                let long = row[..3].iter().map(|x| x * x).sum::<f32>().sqrt();
                let was = self.to[i][..3].iter().map(|x| x * x).sum::<f32>().sqrt();
                if long > 1e-6 {
                    row[..3].iter_mut().for_each(|x| *x *= was / long);
                }
            }
        }
        m
    }
}
fn far(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).take(3).map(|(a, b)| (a - b) * (a - b)).sum::<f32>().sqrt()
}

/// The script's thread that runs now.
fn running() -> usize {
    // SAFETY: the engine's own stack of them, on the thread that works on it.
    unsafe {
        let deep = *(host::at(DEEP) as *const i32);
        if (1..=16).contains(&deep) { *(host::at(RUNNING) as *const usize).add(deep as usize - 1) } else { 0 }
    }
}

/// The scripts' pass of a frame, `pass`, on the game's main thread, with all that wait for the next frame due; `first`: where the first of them stands.
pub fn around(first: u32, pass: impl FnOnce()) {
    if !ANY.load(Relaxed) {
        return pass();
    }
    // SAFETY: the engine's clock.
    let (real, games) = unsafe { (*(host::at(REAL) as *const f32), *(host::at(GAMES) as *const f32)) };
    let on = ON.load(Relaxed);
    let there = crate::probe::of_kind(HELICOPTER);
    {
        let mut l = FLIGHTS.lock().unwrap();
        l.retain(|f| on && there.iter().any(|t| t.0 == f.thing));
        l.iter_mut().for_each(|f| _ = f.frame(real, games));
        let mut alive = vec![false; l.len()];
        // SAFETY: the engine's list of its scripts' threads, on the thread that works on it, right before it goes through it.
        unsafe {
            let now = *(host::at(GAMES - 4) as *const i32);
            let mut t = *(host::at(first) as *const usize);
            for _ in 0..1 << 20 {
                if t == 0 {
                    break;
                }
                if let Some(i) = l.iter().position(|f| f.thread == t) {
                    // (What waits for something else is about something else.)
                    alive[i] = *((t + STATE) as *const i32) == NEXT_FRAME;
                    if alive[i] && !l[i].turn {
                        *((t + WAKES) as *mut i32) = now + 1;
                    }
                }
                t = *((t + NEXT) as *const usize);
            }
        }
        let mut i = 0;
        l.retain(|_| (alive[i], i += 1).0);
        for f in l.iter_mut().filter(|f| f.turn) {
            let at = there.iter().find(|t| t.0 == f.thing).map_or([0.0; 3], |t| t.1);
            if far(&at, &f.shown) < MOVED {
                theirs::place()(f.thing, &f.to);
            } else {
                // (From where it is now, then.)
                SEEN[2].fetch_add(1, Relaxed);
                f.to[3][..3].copy_from_slice(&at);
            }
        }
    }
    pass();
    let there = crate::probe::of_kind(HELICOPTER);
    let mut l = FLIGHTS.lock().unwrap();
    // (One that had its turn and placed nothing flies no more.)
    l.retain(|f| f.placed && there.iter().any(|t| t.0 == f.thing));
    for f in l.iter_mut() {
        if f.turn {
            f.lasted = 0.0;
            SEEN[0].fetch_add(1, Relaxed);
        } else {
            SEEN[1].fetch_add(1, Relaxed);
        }
        let m = f.now();
        theirs::place()(f.thing, &m);
        f.shown = m[3];
    }
    ANY.store(!l.is_empty(), Relaxed);
}

for_game! {
    /// How long the last frame was, for the script that asks.
    fn dt(about: usize, to: *mut f32) {
        own::dt()(about, to);
        if ANY.load(Relaxed) && let Some(f) = FLIGHTS.lock().unwrap().iter().find(|f| f.turn && f.thread == running()) {
            // SAFETY: where the script wants it.
            unsafe { to.write(f.lasted) };
        }
    }
    /// A script puts a thing where a matrix says.
    fn match_matrix(thing: usize, at: *const Rows) {
        // SAFETY: a thing of the engine's, whose table says of which kind it is; one that hangs on another (+0x38, +0xf0) goes along with that.
        let flies = unsafe { *(thing as *const usize) == host::at(0xdc5bf0) && *((thing + 0x38) as *const usize) == 0 };
        let thread = if flies && ON.load(Relaxed) { running() } else { 0 };
        if thread != 0 {
            // SAFETY: the script's matrix, four rows.
            let m = unsafe { at.read_unaligned() };
            let mut l = FLIGHTS.lock().unwrap();
            if let Some(f) = l.iter_mut().find(|f| f.thing == thing) {
                f.thread = thread;
                f.placed(m);
                // (It is put there behind the pass, `around`.)
                return;
            }
            l.push(Flight::new(thread, thing, m));
            ANY.store(true, Relaxed);
        }
        theirs::place()(thing, at)
    }
}

/// For the log: what was done since the last time.
pub fn told() -> Option<String> {
    let [turns, between, moved] = [0, 1, 2].map(|i| SEEN[i].swap(0, Relaxed));
    (turns > 0).then(|| format!("  helicopters: {turns} turns of their scripts, {between} frames in between{}", if moved > 0 { format!(", {moved} times moved by somebody else") } else { String::new() }))
}

#[cfg(test)]
mod tests {
    use super::*;

    const LEVEL: Rows = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]];
    /// A helicopter that hovers for twenty seconds as the script flies it: the places it is shown at. `theirs`: the game's own way, a step in every frame.
    fn hovers(long: impl Fn(usize) -> f32, theirs: bool) -> Vec<(f32, f32)> {
        let step = |z: f32, speed: &mut f32, t: f32, dt: f32| {
            // (Back to its height with at most so much, and the bob on top, whatever the frame's length.)
            let wants = (-z).clamp(-150.0, 150.0);
            *speed += (wants - *speed).clamp(-400.0 * dt, 400.0 * dt);
            z + *speed * dt + 5.0 * (t * std::f32::consts::TAU / 4.0).sin()
        };
        let (mut f, mut speed, mut t, mut l) = (Flight::new(1, 1, LEVEL), 0.0, 0.0, Vec::new());
        let mut i = 0;
        while t < 20.0 {
            let dt = long(i);
            i += 1;
            t += dt;
            if theirs {
                f.to[3][2] = step(f.to[3][2], &mut speed, t, dt);
                l.push((t, f.to[3][2]));
                continue;
            }
            if f.frame(dt, dt) {
                let mut m = f.to;
                m[3][2] = step(m[3][2], &mut speed, t, f.lasted);
                f.placed(m);
                f.lasted = 0.0;
            }
            l.push((t, f.now()[3][2]));
        }
        l
    }
    fn swing(l: &[(f32, f32)]) -> f32 {
        let l: Vec<f32> = l.iter().filter(|x| x.0 > 8.0).map(|x| x.1).collect();
        l.iter().fold(f32::MIN, |a, b| a.max(*b)) - l.iter().fold(f32::MAX, |a, b| a.min(*b))
    }
    #[test]
    fn it_hovers_alike_at_every_rate() {
        let at_30 = swing(&hovers(|_| 1.0 / 30.0, true));
        // The game's own way at 240: many times as far. (So the test would see it.)
        assert!(swing(&hovers(|_| 1.0 / 240.0, true)) > at_30 * 3.0);
        for rate in [30.0, 45.0, 60.0, 75.0, 90.0, 120.0, 144.0, 165.0, 240.0, 450.0, 1000.0] {
            let s = swing(&hovers(|_| 1.0 / rate, false));
            assert!((s / at_30 - 1.0).abs() < 0.08, "{rate}: {s} against {at_30}");
        }
        // And while the rate goes up and down.
        let s = swing(&hovers(|i| 1.0 / [240.0, 60.0, 144.0, 45.0, 300.0][i / 7 % 5], false));
        assert!((s / at_30 - 1.0).abs() < 0.08, "uneven: {s} against {at_30}");
    }
    #[test]
    fn it_moves_in_every_frame_and_never_jumps() {
        for rate in [60.0f32, 144.0, 165.0, 240.0, 450.0] {
            // Straight on, ten metres a second.
            let (mut f, dt, mut x) = (Flight::new(1, 1, LEVEL), 1.0 / rate, 0.0);
            let mut last = None::<f32>;
            for i in 0..(rate * 3.0) as usize {
                if f.frame(dt, dt) {
                    x += 1000.0 * f.lasted;
                    f.lasted = 0.0;
                    let mut m = f.to;
                    m[3][0] = x;
                    f.placed(m);
                }
                let now = f.now()[3][0];
                if let Some(l) = last && i > rate as usize / 5 {
                    let went = (now - l) * rate;
                    assert!((went - 1000.0).abs() < 330.0, "{rate}: {went} cm/s in frame {i}");
                }
                last = Some(now);
            }
        }
    }
    #[test]
    fn one_put_elsewhere_is_there_at_once() {
        let mut f = Flight::new(1, 1, LEVEL);
        let mut m = LEVEL;
        m[3][0] = 50_000.0;
        f.frame(1.0 / 30.0, 1.0 / 30.0);
        f.placed(m);
        assert_eq!(f.now()[3][0], 50_000.0);
        // Half way round between two turns: its axes keep their length.
        let (s, c) = 0.1f32.sin_cos();
        let turned = [[c, s, 0.0, 0.0], [-s, c, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], m[3]];
        f.placed(turned);
        f.since = EVERY / 2.0;
        let now = f.now();
        assert!((now[0][..3].iter().map(|x| x * x).sum::<f32>() - 1.0).abs() < 1e-5 && (now[0][1].atan2(now[0][0]) - 0.05).abs() < 1e-3);
    }
}
