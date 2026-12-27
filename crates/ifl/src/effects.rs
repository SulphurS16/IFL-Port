//! How strong the picture's effects are, and how far off things keep their detail.
//!
//! Once a frame the engine works out, from the time of day and from what scenes and places put over it, how much motion blur, focus, glow, darkening at the
//! edges and grain the picture gets (0x1f95a0), and its steps read that record. The player's share is taken right there; a step whose share is nought the engine
//! leaves out itself where it does so for scenes without it.
//!
//! Shadow maps have their sizes in the program's data, and all that draws or reads them goes by those numbers. The engine makes four sets of them when it
//! starts, which every shadow is drawn into in turn, with a description of its own made for each frame: so finer ones take their places between two frames.

use crate::targets::{self, Targets};
use host::{for_game, ours};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

/// In hundredths of the game's own.
static SHARES: [AtomicU32; 7] = [const { AtomicU32::new(100) }; 7];
/// The settings' names for them, and which numbers of the record each stands for.
const EFFECTS: [(&str, &[usize]); 7] = [
    // (0x65b800: all things go over to simpler forms so much further off, and are left out so much further off.)
    ("graphics.detail_distance", &[0x24]),
    ("graphics.motion_blur", &[0x108]),
    // (The focus' width, and how much what lies far off is blurred.)
    ("graphics.depth_of_field", &[0xe4, 0x104]),
    // (Of the scene, of the sky.)
    ("graphics.bloom", &[0x128, 0x12c]),
    ("graphics.lens_flares", &[0x140]),
    // (Across and down: how far in it begins.)
    ("graphics.vignette", &[0x150, 0x154]),
    ("graphics.film_grain", &[0x198]),
];
/// Whether a setting is one of these; then it is in force.
pub fn set(key: &str, hundredths: u32) -> bool {
    let i = EFFECTS.iter().position(|e| e.0 == key);
    i.into_iter().for_each(|i| SHARES[i].store(hundredths, Relaxed));
    i.is_some()
}

/// How fine the shadow maps are to be each way, in halves of the PS4's, and how fine they are.
static FINE: AtomicU32 = AtomicU32::new(2);
static ARE: AtomicU32 = AtomicU32::new(2);
pub fn shadows(halves: u32) {
    FINE.store(halves, Relaxed);
}
/// Where the sizes stand, how large the PS4's are, the largest each is to become: the sun's (four a frame, each further off; the first has a size of its own),
/// the lamps' (four in a set), the rain's.
const MAPS: [(u32, u32, u32); 4] = [(0xef8e5c, 2048, 8192), (0xef8e68, 2048, 8192), (0xef8e6c, 2048, 4096), (0xef8e60, 1024, 2048)];
/// The engine's sets of them, and which of the sizes each goes by.
const SETS: [(u32, usize); 4] = [(0xf97cc0, 0), (0xf99af0, 2), (0xf9a27c, 3), (0xf9aa08, 3)];
fn sizes_now() -> [u32; 4] {
    let halves = FINE.load(Relaxed);
    ARE.store(halves, Relaxed);
    MAPS.map(|(at, its, most)| {
        let n = (its * halves / 2).min(most);
        // SAFETY: the program's own number, read by nobody else at these two moments.
        unsafe { *(host::at(at) as *mut u32) = n };
        n
    })
}
/// Before the engine makes them, once.
pub fn before_the_maps() {
    sizes_now();
}
/// Between two frames: other maps in their places, if they are to be finer or coarser from now on.
pub fn look() {
    if FINE.load(Relaxed) == ARE.load(Relaxed) {
        return;
    }
    // (Nothing on its way may meet maps of another size.)
    if draw::card().is_some_and(|k| !k.all_through()) {
        return;
    }
    let sizes = sizes_now();
    for (o, which) in SETS {
        targets::maps_again(host::at(o) as *mut Targets, sizes[which]);
    }
    crate::say!("shadow maps: the sun's {}, the lamps' {}, the rain's {} points each way", sizes[0], sizes[2], sizes[3]);
}

/// How far off the sun's shadows are drawn, in hundredths of the game's own.
static REACH: AtomicU32 = AtomicU32::new(100);
pub fn reach(hundredths: u32) {
    REACH.store(hundredths, Relaxed);
}

/// Of the engine's object: where the record begins.
const RECORD: usize = 0x90;
/// In it: how much of what moved in a frame the motion blur shows. (0x1dd090 and 0x1dd7a0 multiply it by 0.0166 / the longer of 0.0166 and the second clock's step.)
const BLUR: usize = 0x108;
/// How long a frame was before the clock slowed it, and the second clock's step, which the blur goes by (`docs/ENGINE.md`, Time).
const FRAME: u32 = 0xf297a0;
const STEP: u32 = 0xf297b8;

/// How much more of a frame's movement its blur needs to be as long as on the console: the engine shows a sixtieth of a second of it, but never more than the frame has, so that at 240 frames
/// a second a quarter of the blur is left. On the console a frame has a thirtieth (of the game's time as slow as it goes: slow motion blurs less there too).
fn longer(step: f32, frame: f32) -> f32 {
    const LONG: f32 = 0.0166;
    if !(step > 1e-5 && frame > 1e-5) {
        return 1.0;
    }
    let as_there = (LONG / step).min(1.0 / 30.0 / frame);
    (as_there * step.max(LONG) / LONG).clamp(1.0, 60.0)
}
/// For tests: the focus, its width, how much what lies far off is blurred and the blur by motion, as the last frame had them.
static TOLD: std::sync::Mutex<[f32; 4]> = std::sync::Mutex::new([0.0; 4]);
pub fn told() -> [f32; 4] {
    *TOLD.lock().unwrap()
}
for_game! {
    /// How far off the sun's shadows end: the scene's own wish, or 200 m.
    fn sun_reach(sun: usize) -> f32 {
        own::sun_reach()(sun) * REACH.load(Relaxed) as f32 / 100.0
    }
    /// The frame's effects are worked out.
    fn worked_out(o: usize) {
        own::worked_out()(o);
        if crate::window::TEST.load(Relaxed) {
            // SAFETY: as below.
            *TOLD.lock().unwrap() = [0xd0, 0xe4, 0x104, 0x108].map(|n| unsafe { *((o + RECORD + n) as *const f32) });
        }
        // SAFETY: a number of the record the engine has just written, on the one thread that does; its clock's, which it set at the frame's beginning.
        unsafe { *((o + RECORD + BLUR) as *mut f32) *= longer(*(host::at(STEP) as *const f32), *(host::at(FRAME) as *const f32)) };
        for ((_, numbers), share) in EFFECTS.iter().zip(&SHARES) {
            let share = share.load(Relaxed);
            if share != 100 {
                for n in *numbers {
                    // SAFETY: a number of the record the engine has just written, on the one thread that does.
                    unsafe { *((o + RECORD + n) as *mut f32) *= share as f32 / 100.0 };
                }
            }
        }
    }
}
ours! {
    sun_reach (also): 0x2d4d50, fn(usize) -> f32, sun_reach;
    worked_out (also): 0x1f95a0, fn(usize), worked_out;
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn as_long_a_blur_at_every_rate() {
        // How much of a second's movement is blurred, as the engine then reckons it.
        let shown = |step: f32, frame: f32| step * longer(step, frame) * 0.0166 / step.max(0.0166);
        for rate in [30.0f32, 45.0, 60.0, 90.0, 120.0, 165.0, 240.0, 450.0] {
            assert!((shown(1.0 / rate, 1.0 / rate) - 0.0166).abs() < 1e-5, "{rate}");
            // Slowed to 0.3 of the pace: all of a console's frame, a hundredth of a second.
            assert!((shown(0.3 / rate, 1.0 / rate) - 0.01).abs() < 1e-5, "{rate}");
        }
        // Slower than the console's, and while the game stands still: as the engine has it.
        assert_eq!((longer(0.05, 0.05), longer(0.0, 0.004), longer(0.015, 0.05)), (1.0, 1.0, 1.0));
    }
}
