//! Where a scene of the game's own is: those the engine draws, with people who talk (the movies: `movies.rs`).
//!
//! The engine puts a scene once a frame, right after the clock was read, to where its sound is and 1/30 s further. The sound tells that in whole
//! milliseconds, and it was asked at some other moment of the frame before: so from frame to frame a scene went further by more or less than the frame
//! had lasted (by 3 ms a frame of 31, by 5 to 6 without a limit, once by 44; `tools/evenly.py`), and everybody in it trembled by as much in all they
//! did, while the pictures came evenly. Here a scene goes on by the frame's own length, as everything else does, and is drawn gently to its sound.
//! One without a sound goes by the game's clock, of which the engine took the whole 1/1440 s alone; here with what is left over.
//!
//! **At a cut** the camera switches 0.3 to 0.7 ms before a thirtieth of a second of the scene's time, its focus at it (measured on 2026-12-27 in seven cuts of `msn_ctr1`, in steps of half a millisecond:
//! `cuts on`). The console's times are thirtieths and hardly ever fall in between. Ours can be any: at 165 frames a second about one cut in ten had a first picture with the new view and the old focus. So
//! a scene's time keeps clear of that gap, by 0.65 ms at most (`clear`). (Found in another port of the author's, its 1dd4543, which has the same engine.)

use host::{for_game, ours, theirs};
use std::sync::Mutex;
use std::time::Instant;

theirs! {
    // Whether a sound is on, and where it is (seconds).
    sound_on: 0x530330, fn(usize) -> u8;
    sound_at: 0x530360, fn(usize) -> f32;
}
mod at {
    /// The game's clock: its step now (seconds, 0 while the game stands still), its time (1/1440 s) and what is left over (seconds).
    pub const STEP: u32 = 0xf297a8;
    pub const TIME: u32 = 0xf297a4;
    pub const REST: u32 = 0xf297ac;
    /// Of a scene: its shots and how many, how long it is, its sound's holder (the sound at +0x28), when it began if it has none.
    pub const SHOTS: usize = 0x68;
    pub const COUNT: usize = 0x70;
    pub const LONG: usize = 0x100;
    pub const SOUND: usize = 0x128;
    pub const BEGAN: usize = 0x130;
    /// No time (-10 s).
    pub const NEVER: i32 = -0x3840;
}
/// The scenes show what will be heard this much later.
const AHEAD: f64 = 1.0 / 30.0;

fn get<T: Copy>(at: usize) -> T {
    // SAFETY: a field of an object of the engine's, or a number of the program's own data.
    unsafe { (at as *const T).read_unaligned() }
}

/// A scene that goes with its sound.
#[derive(Default)]
struct Along {
    /// The sound it goes with (0: none yet), where the scene is, where the sound was when last asked and for how long.
    sound: usize,
    at: f64,
    heard: f64,
    still: f64,
    /// The sound has been seen to go on since the scene began, or since it last stood.
    runs: bool,
}
impl Along {
    /// A frame that lasts `step` further: the sound says `heard` now.
    fn go(&mut self, sound: usize, step: f64, heard: f64) -> f64 {
        // (Another one, or the same from an earlier place again.)
        if sound != self.sound || heard + 0.25 < self.heard {
            *self = Along { sound, at: heard, heard, still: 0.0, runs: false };
            return self.at;
        }
        self.still = if heard == self.heard { self.still + step } else { 0.0 };
        let on = self.at + step;
        if !self.runs || self.still > 0.1 || (heard - on).abs() > 0.1 {
            // (It hasn't begun to be heard, it stands, or a long frame has left it behind.)
            self.at = heard;
            self.runs = heard != self.heard;
        } else {
            self.at = on + (heard - on) * (1.0 - (-step / 0.5).exp());
        }
        self.heard = heard;
        self.at
    }
}
/// The scene that is on, and when it was last asked for its place.
static ON: Mutex<Option<(Along, Instant)>> = Mutex::new(None);

/// For tests (`cuts on` in a list of steps): what the frames around each cut of a scene are given, and each cut gone through once more in steps of half a millisecond, from the last frame before it
/// to the first behind it. (After another port of the author's, whose picture check had seen a cut's first picture with the focus and the lamps of the shot before.)
#[derive(Default)]
struct Cuts {
    on: bool,
    /// This frame's scene: its time, its shot, how long into that.
    scene: Option<(f32, i32, f32)>,
    /// The frame before: its scene's time, where its camera was and how it looked.
    was: Option<(f32, [f64; 3], [f64; 3])>,
    /// From where to where it is gone through slowly just now.
    slowly: Option<(f64, f64)>,
}
static CUTS: Mutex<Cuts> = Mutex::new(Cuts { on: false, scene: None, was: None, slowly: None });
pub fn cuts(on: bool) {
    *CUTS.lock().unwrap() = Cuts { on, ..Default::default() };
}
/// A frame is over, on the main thread.
pub fn frame() {
    let mut c = CUTS.lock().unwrap();
    if !c.on {
        return;
    }
    let (Some(scene), Some(view)) = (c.scene.take(), crate::between::looks()) else {
        c.was = None;
        return;
    };
    let ([focus, width, far, blur], lamps) = (crate::effects::told(), crate::between::lamps_listed());
    let line = format!("scene at {:.4} ({:.2} thirtieths) shot {} {:.4} in; camera {:.1?} looking {:.2?}; focus {focus:.1} {width:.2} {far:.3} blur {blur:.2}; {lamps} lamps", scene.0, scene.0 * 30.0, scene.1, scene.2, view.0, view.1);
    let far = |a: [f64; 3], b: [f64; 3]| (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f64>().sqrt();
    let was = c.was.replace((scene.0, view.0, view.1));
    if c.slowly.is_some() {
        crate::say!("  {line}");
    } else if let Some(w) = was.filter(|w| scene.0 > w.0 && (far(w.1, view.0) > 50.0 || far(w.2, view.1) > 0.15)) {
        crate::say!("a cut between {:.4} and {:.4}: {line}", w.0, scene.0);
        c.slowly = Some((w.0 as f64, scene.0 as f64 + 0.002));
    }
}

/// The gap before each thirtieth of a second of a scene's time in which not all of a cut has been made, and what lies safely behind it, in seconds.
const GAP: (f64, f64) = (0.0011, 0.0002);
/// A scene's time, kept clear of that.
fn clear(at: f64) -> f64 {
    let behind = at - (at * 30.0).round() / 30.0;
    match behind {
        b if b <= -GAP.0 || b >= GAP.1 => at,
        b if b < (GAP.1 - GAP.0) / 2.0 => at - GAP.0 - b,
        b => at + GAP.1 - b,
    }
}
/// Where in `long` parts, one after the other, `t` is: which part, and how long into it.
fn part_at(t: f32, count: usize, long: impl Fn(usize) -> f32) -> (usize, f32) {
    let mut before = 0.0;
    for i in 0..count.saturating_sub(1) {
        let end = before + long(i);
        if t < end {
            return (i, t - before);
        }
        before = end;
    }
    (count.saturating_sub(1), t - before)
}

for_game! {
    /// Where a scene is: seconds since it began, which shot, how long into that, and which part of the shot.
    fn place(scene: usize, time: *mut f32, shot: *mut i32, into: *mut f32, part: *mut i32) {
        let long: f32 = get(scene + at::LONG);
        let began: i32 = get(scene + at::BEGAN);
        let raw = if began == at::NEVER {
            let holder: usize = get(scene + at::SOUND);
            let sound: usize = if holder == 0 { 0 } else { get(holder + 0x28) };
            if sound != 0 && theirs::sound_on()(sound) != 0 {
                let mut on = ON.lock().unwrap();
                let (along, last) = on.get_or_insert_with(|| (Along::default(), Instant::now()));
                let now = Instant::now();
                // (While the game stands still its sounds do too.)
                let step = if get::<f32>(host::at(at::STEP)) > 0.0 { (now - *last).as_secs_f64() } else { 0.0 };
                *last = now;
                let mut cuts = CUTS.lock().unwrap();
                if let Some((at, to)) = cuts.slowly {
                    cuts.slowly = Some((at + 0.0005, to)).filter(|s| s.0 < s.1);
                    along.at = at - AHEAD;
                    at as f32
                } else {
                    clear(along.go(sound, step, theirs::sound_at()(sound) as f64) + AHEAD) as f32
                }
            } else {
                long
            }
        } else {
            clear((get::<i32>(host::at(at::TIME)).wrapping_sub(began)) as f64 / 1440.0 + get::<f32>(host::at(at::REST)) as f64) as f32
        };
        let t = raw.min(long).max(0.0);
        let shots: usize = get(scene + at::SHOTS);
        let one = |i: usize| get::<usize>(shots + 0x18 + i * 0x20);
        let (n, within) = part_at(t, get::<i32>(scene + at::COUNT).max(1) as usize, |i| get(one(i) + 0xc));
        let within = within.min(get(one(n) + 0xc));
        let (parts, count) = (get::<usize>(one(n) + 0x28), get::<i32>(one(n) + 0x30).max(1) as usize);
        let (p, _) = part_at(within, count, |i| get(parts + 8 + i * 12));
        // SAFETY: the engine's own places for the answers.
        unsafe { (*time, *shot, *into, *part) = (t, n as i32, within, p as i32) }
        let mut cuts = CUTS.lock().unwrap();
        if cuts.on {
            cuts.scene = Some((t, n as i32, within));
        }
    }
}
ours! {
    place: 0x462780, fn(usize, *mut f32, *mut i32, *mut f32, *mut i32), place;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// No time of a scene falls into the gap before a thirtieth, none is moved far, and none goes back.
    #[test]
    fn a_cut_is_whole_or_not_yet() {
        for rate in [30.0f64, 60.0, 144.0, 165.0, 240.0, 450.0] {
            let (mut last, mut moved) = (0.0f64, 0);
            for i in 0..(rate as usize * 60) {
                let at = i as f64 / rate + 0.0001 * (i % 7) as f64;
                let to = clear(at) as f32 as f64;
                let behind = to - (to * 30.0).round() / 30.0;
                assert!(behind <= -0.00105 || behind >= 0.00015, "{at}: {to}");
                assert!((to - at).abs() < 0.0007 && to > last - 1e-6 || i == 0, "{at}: {to} after {last}");
                moved += ((to - at).abs() > 1e-5) as usize;
                last = to;
            }
            assert!(rate < 100.0 || moved < rate as usize * 60 / 15, "{rate}: {moved}");
        }
    }
    #[test]
    fn a_scene_goes_as_evenly_as_its_frames() {
        for rate in [30.0, 60.0, 165.0, 450.0] {
            let (mut a, mut last, mut now) = (Along::default(), 0.0, 0.0);
            for n in 0..(20.0 * rate) as u64 {
                // (Frames of uneven length; the sound asked at another moment of each, in whole milliseconds.)
                let step = (1.0 + 0.3 * ((n * 7919 % 101) as f64 / 50.0 - 1.0)) / rate;
                now += step;
                let asked = now - 0.5 / rate * ((n * 104_729 % 97) as f64 / 97.0);
                let at = a.go(1, step, (asked * 1000.0).floor() / 1000.0);
                if now > 3.0 {
                    let off = (at - last) - step;
                    assert!(off.abs() < 0.04 * step.max(1e-3), "at {rate}: a step of {step} s became {}", at - last);
                    assert!((at - now).abs() < 0.02, "at {rate}: {} s from the sound", at - now);
                }
                last = at;
            }
        }
    }

    #[test]
    fn a_scene_waits_for_its_sound_and_stands_with_it() {
        let mut a = Along::default();
        // Not heard yet: it doesn't run ahead.
        for _ in 0..60 {
            assert_eq!(a.go(1, 0.01, 0.0), 0.0);
        }
        let mut heard = 0.0;
        for _ in 0..200 {
            heard += 0.01;
            a.go(1, 0.01, heard);
        }
        assert!((a.at - 2.0).abs() < 0.011);
        // The game stands still: so does the scene. Then the sound alone stands: the scene ends up where it is.
        for _ in 0..100 {
            a.go(1, 0.0, heard);
        }
        assert!((a.at - 2.0).abs() < 0.011);
        for _ in 0..100 {
            a.go(1, 0.01, heard);
        }
        assert_eq!(a.at, heard);
        // A frame of half a second: at once where the sound is. Another scene begins at its own beginning.
        heard += 0.5;
        assert_eq!(a.go(1, 0.5, heard).max(heard - 0.02), a.at);
        assert_eq!(a.go(2, 0.01, 0.0), 0.0);
    }

    #[test]
    fn the_part_and_how_long_into_it() {
        let long = [2.0, 3.0, 4.0];
        let at = |t: f32| part_at(t, 3, |i| long[i]);
        assert_eq!((at(0.0), at(1.5), at(2.0), at(6.0), at(9.5)), ((0, 0.0), (0, 1.5), (1, 0.0), (2, 1.0), (2, 4.5)));
        assert_eq!(part_at(1.0, 1, |_| 5.0), (0, 1.0));
    }
}
