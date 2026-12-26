//! A controller held in space, for who has none that feels how it is held: keyboard and mouse, an Xbox controller.
//!
//! One thing in the game is aimed by turning the console's controller about: the reticle of a graffiti ("Move the Controller and hold R2"). In each frame of it the hero's reticle goes towards the
//! place the controller says (0x2524f0, while what she does is 0xe1; 0x2aafc0 of the controller, which scripts ask as `GYRO_RETICLE_POS`), and the engine reckons that at each look at the controller
//! (0x2a7c80): how far its heading and its pitch are from where they were when the painting began, 0.35 and 0.25 radians for the whole way to a side; further on the middle comes along. No stick moves
//! it, nor did the mouse until 2026-12-26: the paint stayed in the middle of the wall, and no graffiti could be finished. So while somebody asks for that place, the mouse and the right stick turn a
//! controller that isn't there, and the rest is the engine's own.

// (Four floats in one register, as the engine gives them.)
#![allow(improper_ctypes_definitions)]

use crate::moves::Four;
use host::{for_game, ours};
use std::sync::Mutex;

struct Turned {
    /// To the left and up are more, in radians.
    heading: f32,
    pitch: f32,
    /// The frame in which somebody last asked for the reticle's place.
    asked: Option<u64>,
}
static TURNED: Mutex<Turned> = Mutex::new(Turned { heading: 0.0, pitch: 0.0, asked: None });
/// So many frames later nobody aims by it any more.
const ASKED: u64 = 30;
/// How fast the right stick turns it, pushed all the way, in radians a second: from side to side in most of a second.
const STICK: f32 = 0.9;
/// No further up or down than this, and level again when nobody aims.
const MOST: f32 = 0.9;
/// The stick's rest, of its whole way.
const REST: f32 = 0.12;
impl Turned {
    fn aims(&self, frame: u64) -> bool {
        self.asked.is_some_and(|f| frame.saturating_sub(f) < ASKED)
    }
    fn turn(&mut self, right: f32, up: f32) {
        self.heading = (self.heading - right + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
        self.pitch = (self.pitch + up).clamp(-MOST, MOST);
    }
    /// How it is held, for a frame so long (the stick: to the right and up, -1 to 1).
    fn stands(&mut self, stick: [f32; 2], long: f32, frame: u64) -> [f32; 4] {
        if self.aims(frame) {
            let far = stick[0].hypot(stick[1]);
            let by = if far > REST { ((far - REST) / (1.0 - REST)).min(1.0) / far * STICK * long } else { 0.0 };
            self.turn(stick[0] * by, stick[1] * by);
        } else {
            self.pitch *= (-long / 0.2).exp();
        }
        // (The controller's own axes: x to its right, y up, z towards who holds it. First the pitch about x, then the heading about y.)
        let ((sy, cy), (sx, cx)) = ((self.heading * 0.5).sin_cos(), (self.pitch * 0.5).sin_cos());
        [cy * sx, sy * cx, -sy * sx, cy * cx]
    }
}
/// The mouse moved so far, in radians it would turn the view, to the right and up.
pub fn moved(right: f32, up: f32) {
    let mut t = TURNED.lock().unwrap();
    if t.aims(crate::display::frames()) {
        t.turn(right, up);
    }
}
/// How a controller is held that doesn't feel it, at a look of the game's: its sticks' bytes.
pub fn stands(sticks: [u8; 4]) -> [f32; 4] {
    // SAFETY: how long the last frame was, by the clock nothing slows.
    let long = unsafe { *(host::at(0xf297d8) as *const f32) }.clamp(0.0, 0.1);
    let far = |b: u8| ((b as f32 - 128.0) / 127.0).clamp(-1.0, 1.0);
    TURNED.lock().unwrap().stands([far(sticks[2]), -far(sticks[3])], long, crate::display::frames())
}

ours! {
    place (also): 0x2aafc0, fn(usize) -> Four, place;
}
for_game! {
    /// Where the reticle is to be, by the controller.
    fn place(pad: usize) -> Four {
        TURNED.lock().unwrap().asked = Some(crate::display::frames());
        own::place()(pad)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// The way it points, as the engine takes it: its heading and its pitch (0x2a7c80; the controller's -z ahead, -x to the left, y up).
    fn points([x, y, z, w]: [f32; 4]) -> [f32; 2] {
        // (What the turn makes of (0, 0, -1).)
        let ahead = [-2.0 * (x * z + w * y), -2.0 * (y * z - w * x), -(1.0 - 2.0 * (x * x + y * y))];
        [(-ahead[0]).atan2(-ahead[2]), ahead[1].atan2(ahead[0].hypot(ahead[2]))]
    }
    #[test]
    fn the_stick_and_the_mouse_turn_it_only_while_somebody_aims() {
        let mut t = Turned { heading: 0.0, pitch: 0.0, asked: None };
        assert_eq!(points(t.stands([1.0, 1.0], 0.1, 5)), [0.0, 0.0]);
        t.asked = Some(5);
        // Half a second of stick to the right: to the right is less, and level.
        for i in 0..5 {
            t.stands([1.0, 0.0], 0.1, 6 + i);
        }
        let [h, p] = points(t.stands([0.0, 0.0], 0.1, 12));
        assert!((h + 0.45).abs() < 1e-3 && p.abs() < 1e-3, "{h} {p}");
        // Up by the mouse, and back to the middle.
        t.turn(-0.45, 0.2);
        let [h, p] = points(t.stands([0.05, 0.05], 0.1, 13));
        assert!(h.abs() < 1e-3 && (p - 0.2).abs() < 1e-3, "{h} {p}");
        // Both at once stay what they are.
        t.turn(-0.3, 0.1);
        let [h, p] = points(t.stands([0.0, 0.0], 0.1, 14));
        assert!((h - 0.3).abs() < 1e-3 && (p - 0.3).abs() < 1e-3, "{h} {p}");
        // Nobody aims any more: level again after a while.
        for i in 0..30 {
            t.stands([1.0, 1.0], 0.1, 100 + i);
        }
        assert!(points(t.stands([0.0; 2], 0.1, 140))[1].abs() < 1e-3);
    }
}
