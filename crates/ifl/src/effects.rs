//! How strong the picture's effects are, and how far off things keep their detail.
//!
//! Once a frame the engine works out, from the time of day and from what scenes and places put over it, how much motion blur, focus, glow, darkening at the
//! edges and grain the picture gets (0x1f95a0), and its steps read that record. The player's share is taken right there; a step whose share is nought the engine
//! leaves out itself where it does so for scenes without it.
//!
//! Shadow maps have their sizes in the program's data, and all that draws or reads them goes by those numbers; finer ones count from the next start, when the
//! engine makes its targets.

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

/// How many times finer each way the shadow maps are to be.
static FINER: AtomicU32 = AtomicU32::new(1);
pub fn shadows(times: u32) {
    FINER.store(times, Relaxed);
}
/// Where the sizes stand, and the largest each is to become: the sun's (2048 on the PS4), the lamps' (2048, four of them), the rain's (1024).
const MAPS: [(u32, i32); 3] = [(0xef8e5c, 8192), (0xef8e6c, 4096), (0xef8e60, 2048)];
/// Before the engine makes them, once.
pub fn before_the_maps() {
    let by = FINER.load(Relaxed) as i32;
    if by > 1 {
        for (at, most) in MAPS {
            // SAFETY: the program's own numbers, before anybody has read them.
            unsafe {
                let n = host::at(at) as *mut i32;
                *n = (*n * by).min(most);
            }
        }
    }
}

/// Of the engine's object: where the record begins.
const RECORD: usize = 0x90;
for_game! {
    /// The frame's effects are worked out.
    fn worked_out(o: usize) {
        own::worked_out()(o);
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
    worked_out (also): 0x1f95a0, fn(usize), worked_out;
}
