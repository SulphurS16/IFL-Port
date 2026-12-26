//! Mouse look: the mouse turns the game's own camera, raw: no curve, no smoothing, no acceleration and no limit of speed, and the same
//! at every frame rate.
//!
//! Each frame 0x171410 turns the player camera's heading and pitch (`docs/ENGINE.md`, Cameras): it works out the turning speeds from
//! the stick, turns the angles by them, and hands both back to its one caller (0x171c00), which keeps them at +0x330 and +0x340 of the
//! camera's object. Ours lets the game do all of that, then adds to the angles it hands back what the mouse moved since, at so many
//! radians a count: the stick works as before, and the mouse turns the camera by exactly its movement, however long the frames last.
//! The pitch stays within what the game's camera allows.
//!
//! The game's scripts ask where the right stick is (`X2`, `Y2`, `U2` of a pad), and the mouse turns the view past it. They are told the stick that would have turned it as fast: the first
//! mission's lesson of looking around waits for that and for nothing else, and none of its later ones comes before (`msn_st1`; found in another port of the author's, bdaff04).
//!
//! Test runs never read the real mouse: `mouse <dx> <dy>` in a list of steps moves it.

use host::ours;
use std::f64::consts::{PI, TAU};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

/// What the mouse moved since the camera last took it, in its own counts (right and down are more), and when that was, by the clock and in the game's frames.
static MOVED: Mutex<(f64, f64, Option<(Instant, u64)>)> = Mutex::new((0.0, 0.0, None));
/// While a menu is open or a scene plays the camera takes nothing: what the mouse did then is over, and doesn't turn it at once afterwards. That is so once both have gone by: by the time
/// alone every movement during a frame that took longer was lost. (another port.)
const OVER: (Duration, u64) = (Duration::from_millis(250), 3);
fn over(time: Duration, frames: u64) -> bool {
    time >= OVER.0 && frames >= OVER.1
}
/// The camera's object as the game last turned it (for tests: `camera` in a place).
pub static CAMERA: AtomicU64 = AtomicU64::new(0);
/// Radians a count of the mouse turns the camera, sideways and up and down; less than nought: the other way round. (The settings' 100 is 0.0012.)
static RADIANS: Mutex<[f64; 2]> = Mutex::new([RADIANS_A_COUNT; 2]);
const RADIANS_A_COUNT: f64 = 0.0012;
/// How much of that the player wants, sideways and up and down.
pub fn sensitivity(shares: [f64; 2]) {
    *RADIANS.lock().unwrap() = shares.map(|s| s * RADIANS_A_COUNT);
}
/// The pitch the game's camera reaches with the stick, in radians of its own angle (+0x334: less looks up; measured 2026-12-23,
/// -83.2 to 87.5 degrees, `tools/mouse.py`).
const PITCH: [f32; 2] = [-1.4526, 1.5277];

/// How far the mouse has turned the view since somebody last asked, in radians (for the blur, `shutter.rs`).
pub fn has_turned() -> f64 {
    f64::from_bits(TURNED.swap(0, Relaxed))
}
static TURNED: AtomicU64 = AtomicU64::new(0);
/// For tests (`hand <seconds> [<how strongly>] [<which>]`): a hand that looks about as players do, a thousand times a second: quick, uneven turns of a tenth to a third of a second, some back at once,
/// a little up and down with each, rests between them, and the small shake every hand has. In menus it goes about with the pointer. (After another port of the author's,
/// `crates/runtime/src/window.rs` there, `inject_hand`.)
pub fn by_hand(seconds: f64, strong: f64, which: u64) {
    let run = move || {
        let mut seed = which.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
        let mut dice = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 11) as f64 / (1u64 << 53) as f64
        };
        let start = Instant::now();
        // Where the hand goes from, by how much, from when on, for how long (milliseconds); what was told of it; where the pointer is.
        let (mut from, mut by, mut at, mut long) = ([0f64; 2], [0f64; 2], 0.0, 1.0);
        let (mut told, mut pointer) = ([0f64; 2], [0f64; 2]);
        while start.elapsed().as_secs_f64() < seconds {
            let t = start.elapsed().as_secs_f64() * 1e3;
            if t >= at + long {
                (0..2).for_each(|i| from[i] += by[i]);
                let back = by[0] != 0.0 && dice() < 0.35;
                let far = (150.0 + 1900.0 * dice() * dice()) * strong;
                let side = if back { -by[0].signum() } else if dice() < 0.5 { -1.0 } else { 1.0 };
                by = [side * far, (dice() - 0.5) * 0.5 * far];
                // (A long way goes quicker, but takes longer.)
                long = 80.0 + 60.0 * dice() + 160.0 * (far / 2000.0).sqrt();
                at = t + if dice() < 0.4 { 0.0 } else { 160.0 * dice() };
            }
            let p = ((t - at) / long).clamp(0.0, 1.0);
            let way = p * p * p * (10.0 - 15.0 * p + 6.0 * p * p);
            let shake = |k: f64| if p > 0.0 && p < 1.0 { 1.5 * (t * 0.0628 * k).sin() } else { 0.0 };
            let to: [f64; 2] = [0, 1].map(|i| (from[i] + by[i] * way + shake(1.0 + 0.3 * i as f64)).round());
            let d = [to[0] - told[0], to[1] - told[1]];
            if d != [0.0; 2] {
                told = to;
                if crate::menus::at_hand() {
                    pointer = [(pointer[0] + d[0] * 0.7).clamp(-940.0, 940.0), (pointer[1] - d[1] * 1.2).clamp(-520.0, 520.0)];
                    crate::pointer::point(Some(pointer.map(|v| v as f32)));
                } else {
                    moved(d[0], d[1]);
                }
            }
            std::thread::sleep(Duration::from_micros(900));
        }
    };
    let _ = std::thread::Builder::new().name("a hand".into()).spawn(run);
}
/// The mouse moved so many counts (from the window, or from a list of steps in test runs).
pub fn moved(dx: f64, dy: f64) {
    let [sideways, up] = *RADIANS.lock().unwrap();
    crate::held::moved((dx * sideways) as f32, -(dy * up) as f32);
    let mut m = MOVED.lock().unwrap();
    m.0 += dx;
    m.1 += dy;
}
/// What it moved since the last frame.
fn since() -> (f64, f64) {
    let mut m = MOVED.lock().unwrap();
    let now = (Instant::now(), crate::display::frames());
    let (dx, dy, last) = std::mem::replace(&mut *m, (0.0, 0.0, Some(now)));
    if last.is_some_and(|l| !over(now.0 - l.0, now.1 - l.1)) { (dx, dy) } else { (0.0, 0.0) }
}

/// How fast the mouse turns the view, by what it did lately: to the right and up, radians a second; and when that was said.
static TURNS: Mutex<([f64; 2], Option<(Instant, u64)>)> = Mutex::new(([0.0; 2], None));
/// Lately, in seconds; the speed that a stick pushed all the way stands for.
const LATELY: f64 = 0.1;
const WHOLE: f64 = 2.5;
fn turns(right: f64, up: f64) {
    // SAFETY: how long the frame lasts for the game.
    let step = (unsafe { *(host::at(0xf297a8) as *const f32) } as f64).max(1e-4);
    let share = 1.0 - (-step / LATELY).exp();
    let mut t = TURNS.lock().unwrap();
    t.0 = std::array::from_fn(|i| t.0[i] + ([right, up][i] / step - t.0[i]) * share);
    t.1 = Some((Instant::now(), crate::display::frames()));
}
/// The right stick that would do the same, to the right and up; nothing where the mouse doesn't turn the view (`OVER`).
fn as_stick() -> [f32; 2] {
    let t = TURNS.lock().unwrap();
    let still = t.1.is_none_or(|l| over(l.0.elapsed(), crate::display::frames().saturating_sub(l.1)));
    if still { [0.0; 2] } else { stick_of(t.0) }
}
fn stick_of(speeds: [f64; 2]) -> [f32; 2] {
    let far = (speeds[0].hypot(speeds[1]) / WHOLE).max(1.0);
    speeds.map(|s| (s / WHOLE / far) as f32)
}

ours! {
    turn(also): 0x171410, fn(u64, u64, u64, u64, *mut [f32; 2], *mut [f32; 2], f32, f32), turn_;
    right(also): 0x2aa450, fn(usize) -> f32, right;
    up(also): 0x2aa460, fn(usize) -> f32, up;
    far(also): 0x2aa470, fn(usize) -> f32, far;
    invert_x(also): 0x315390, fn(usize, usize), invert_x;
    invert_y(also): 0x3153c0, fn(usize, usize), invert_y;
}
host::for_game! {
    /// The right stick's place for a script: to the right, up, and how far it is pushed.
    fn right(pad: usize) -> f32 {
        (own::right()(pad) + as_stick()[0]).clamp(-1.0, 1.0)
    }
    fn up(pad: usize) -> f32 {
        (own::up()(pad) + as_stick()[1]).clamp(-1.0, 1.0)
    }
    fn far(pad: usize) -> f32 {
        let [x, y] = as_stick();
        own::far()(pad).max(x.hypot(y))
    }
    /// That first lesson also takes from the way the stick goes, against where the light is, whether the player wants it inverted, and keeps that as the option. A mouse that wavers says nothing about a
    /// stick, and has a setting of its own. (The page of options comes here too: the mouse turns nothing then.)
    fn invert_x(script: usize, to: usize) {
        if as_stick() == [0.0; 2] {
            own::invert_x()(script, to)
        }
    }
    fn invert_y(script: usize, to: usize) {
        if as_stick() == [0.0; 2] {
            own::invert_y()(script, to)
        }
    }
    fn turn_(camera: u64, a: u64, b: u64, c: u64, angles: *mut [f32; 2], speeds: *mut [f32; 2], x: f32, y: f32) {
        turn(camera, a, b, c, angles, speeds, x, y)
    }
}
#[allow(clippy::too_many_arguments)]
fn turn(camera: u64, a: u64, b: u64, c: u64, angles: *mut [f32; 2], speeds: *mut [f32; 2], x: f32, y: f32) {
    own::turn()(camera, a, b, c, angles, speeds, x, y);
    CAMERA.store(camera, Relaxed);
    let (dx, dy) = since();
    let [sideways, up] = *RADIANS.lock().unwrap();
    turns(dx * sideways, -dy * up);
    if (dx == 0.0 && dy == 0.0) || angles.is_null() {
        return;
    }
    TURNED.store((f64::from_bits(TURNED.load(Relaxed)) + (dx * sideways).hypot(dy * up)).to_bits(), Relaxed);
    // SAFETY: where the one caller of 0x171410 takes the angles from, just written by the game's own function.
    let a = unsafe { &mut *angles };
    // (Right turns the heading down, as the stick does; up, less on the mouse's axis, looks up, less on the camera's.)
    a[0] = ((a[0] as f64 - dx * sideways + PI).rem_euclid(TAU) - PI) as f32;
    a[1] = pitched(a[1], (dy * up) as f32);
}
/// The pitch moved by the mouse: never past the camera's limits by it, nor pulled back from beyond them where the game put it.
fn pitched(p: f32, by: f32) -> f32 {
    let to = p + by;
    if by > 0.0 && to > PITCH[1] {
        p.max(PITCH[1])
    } else if by < 0.0 && to < PITCH[0] {
        p.min(PITCH[0])
    } else {
        to
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_long_frame_loses_nothing_but_a_menu_does() {
        let s = Duration::from_millis;
        // (A frame of half a second, two of them; a menu open for a moment at 240 frames a second, and for a while.)
        assert!(!over(s(500), 1) && !over(s(900), 2));
        assert!(!over(s(100), 24) && over(s(1000), 240));
    }
    #[test]
    fn a_fast_mouse_is_a_stick_pushed_all_the_way() {
        assert_eq!(stick_of([0.0, 0.0]), [0.0, 0.0]);
        assert_eq!(stick_of([1.25, 0.0]), [0.5, 0.0]);
        let [x, y] = stick_of([-30.0, 40.0]);
        assert!((x + 0.6).abs() < 1e-6 && (y - 0.8).abs() < 1e-6);
    }
    #[test]
    fn the_mouse_stops_at_the_pitchs_limits_and_pulls_nothing_back() {
        assert_eq!(pitched(0.0, 0.5), 0.5);
        assert_eq!(pitched(1.5, 0.5), PITCH[1]);
        assert_eq!(pitched(-1.4, -0.5), PITCH[0]);
        // (Beyond a limit where the game put it: the mouse doesn't pull it back, but may turn it inwards.)
        assert_eq!(pitched(1.6, 0.1), 1.6);
        assert_eq!(pitched(1.6, -0.2), 1.6 - 0.2);
    }
}
