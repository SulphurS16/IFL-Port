//! Rain and snow at a cut.
//!
//! The engine draws rain, snow and sparks as streaks: from where a flake is to where it was on the picture a moment ago. Where the camera is put somewhere else
//! (+0x67c of the view) everything else that looks back is told that the frame before was seen from the same place; what makes the streaks isn't, so
//! after a cut they are lines across the whole picture. Three things hold the way from the one camera to the other then:
//!
//! * Snow (`TAILS`): each flake keeps where it was in the camera's own space, and its tail goes on towards that place, as seen from the camera of now, by
//!   `min(1, 30 x the frame's time)` of the way each frame. At the PS4's 30 frames a second that is all of it at once, and the lines are there for one or
//!   two frames; at higher rates it takes a tenth of a second and more until they are gone. In the frame of a cut the program is told that no time went
//!   by: then its tails stay where they are in the world, and from the next frame on all is told in the new camera's space.
//! * Rain takes the camera's speed, which 0x47f630 makes of the way the frame's origin went (+0x410 of the view, by 0x65ba40).
//! * An emitter's block for the card has where it was the frame before in its second half (0x488ff0); one that goes along with the camera jumps with it.
//!
//! (A slip of the game's own: a PS4 shows the lines too, for a shorter time. `docs/ENGINE.md`, "Rain and snow at a cut".)

use crate::display::frames;
use draw::List;
use gnm::{Buffer, Stage};
use host::{for_game, ours};
use std::sync::atomic::{AtomicU64, Ordering::*};

/// Whether it is mended (`IFL_CUTS=0`: the game's own way, to compare).
fn mended() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("IFL_CUTS").map_or(true, |v| v != "0"))
}
/// Of a view: whether it was put somewhere else this frame, the way its origin went.
const PUT_ELSEWHERE: usize = 0x67c;
const WAY: usize = 0x410;
/// The scene's view and the player's camera.
const VIEWS: [u32; 2] = [0x81a41f8, 0x81a4208];
/// The frame in which one of them was last put somewhere else. (An emitter that goes along with the camera gets its place at the end of its turn, for the next
/// frame's block: 0x482670.)
static CUT: AtomicU64 = AtomicU64::new(0);
/// Whoever goes further in the frame of a cut (centimetres) went along with the camera.
const FAR: f32 = 100.0;

/// The programs that move such flakes, and what they are given of the camera: in which slot, and where the frame's time stands in it.
const TAILS: [&str; 1] = ["8c41efe6497354c2"];
const CAMERA: usize = 8;
const TIME: usize = 0x3c8;
/// A run of the particles' work, with what is bound for it.
pub fn run(c: &mut List, run: impl FnOnce(&mut List)) {
    let tails = |place: usize| {
        // SAFETY: the engine's own record of the program it has just bound.
        draw::card().and_then(|k| unsafe { k.programs.of(place) }).is_some_and(|p| TAILS.contains(&&p.name[..]))
    };
    if frames() != CUT.load(Relaxed) || !mended() || !tails(c.stage(Stage::Compute).program) {
        return run(c);
    }
    let was = c.stage(Stage::Compute).constants[CAMERA];
    let size = was.size() as usize;
    if size > TIME + 4 {
        let its = c.memory(size, 256);
        // SAFETY: the engine's own block, as it is bound, into new memory of the frame's, as large.
        unsafe {
            std::ptr::copy_nonoverlapping(was.address() as *const u8, its, size);
            (its.add(TIME) as *mut f32).write(0.0);
        }
        c.stage(Stage::Compute).constants[CAMERA] = Buffer::constants(its as u64, size as u32);
    }
    run(c);
    c.stage(Stage::Compute).constants[CAMERA] = was;
}

for_game! {
    /// A view gets its place for the frame, and what it needs of the frame before.
    fn view_placed(view: usize) {
        own::view_placed()(view);
        // SAFETY: the engine's own view, on the thread that has just written it.
        unsafe {
            if mended() && *((view + PUT_ELSEWHERE) as *const i32) != 0 {
                *((view + WAY) as *mut [f32; 4]) = [0.0; 4];
                if VIEWS.iter().any(|v| *(host::at(*v) as *const usize) == view) {
                    CUT.store(frames(), Relaxed);
                }
            }
        }
    }
    /// An emitter's block for the card: where it is, then the same of the frame before (0x100 bytes each, its place at 0x30).
    fn emitter_placed(emitter: usize) {
        own::emitter_placed()(emitter);
        // SAFETY: the engine's own emitter, whose block it has just written.
        unsafe {
            let block = *((emitter + 0x70) as *const *mut [f32; 64]);
            let far = |a: &[f32; 64], b: &[f32; 64]| (12..15).map(|i| (a[i] - b[i]).powi(2)).sum::<f32>();
            if mended() && far(&*block, &*block.add(1)) > FAR * FAR && frames() <= CUT.load(Relaxed) + 2 {
                block.copy_to(block.add(1), 1);
            }
        }
    }
}
ours! {
    view_placed (also): 0x65ba40, fn(usize), view_placed;
    emitter_placed (also): 0x488ff0, fn(usize), emitter_placed;
}
