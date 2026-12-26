//! The finger on the touchpad, for who has no touchpad: keyboard and mouse, an Xbox controller.
//!
//! Mostly the game wants the touchpad's button. But a few doors and levers of the story ("OPEN DOOR" in three missions, "PULL LEVER") want a finger drawn over it, and nothing else moves them: a
//! script of the game's follows the finger from where it touched, fills an arrow by how far it is on its way, and opens the door at its end. The prompt for it is a thing of its own, which `menus`
//! reads off the screen. While it stands there the touchpad's key draws a finger over the pad instead of pressing it.
//!
//! (After another port of the author's, `crates/iss/src/hand.rs` there, 6b88f9c, which has the same prompt.)

use crate::pads::{Stand, TOUCH, button};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// What the prompt on the screen wants of the touchpad: its button (with one thumb or both), or a finger drawn over it, and which way if that is known (`WAYS`).
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Wants {
    Press,
    BothThumbs,
    Stroke(Option<usize>),
}
static WANTS: Mutex<Option<(Wants, Instant)>> = Mutex::new(None);
/// A prompt is on the screen: said again with every picture of it.
pub fn prompted(what: Wants) {
    let mut w = WANTS.lock().unwrap();
    // (A way that was told once isn't forgotten because another shape of the prompt doesn't tell it.)
    let what = match (what, *w) {
        (Wants::Stroke(None), Some((Wants::Stroke(way), t))) if t.elapsed() < SEEN => Wants::Stroke(way),
        _ => what,
    };
    if w.is_none_or(|x| x.0 != what || x.1.elapsed() > SEEN) && crate::window::TEST.load(std::sync::atomic::Ordering::Relaxed) {
        crate::say!("hand: the prompt wants {what:?}");
    }
    *w = Some((what, Instant::now()));
}
/// Which button the prompt on the screen asks for, as the console's controller has it. (For the test player.)
static ASKS: Mutex<Option<(u32, Instant)>> = Mutex::new(None);
pub fn asks_for(button: u32) {
    *ASKS.lock().unwrap() = Some((button, Instant::now()));
}
pub fn asks() -> Option<u32> {
    ASKS.lock().unwrap().filter(|a| a.1.elapsed() < SEEN).map(|a| a.0)
}
/// After so long without its picture a prompt is gone.
const SEEN: Duration = Duration::from_millis(250);
/// A stroke: so long under way, then so long at its end, and so long off the pad before the next one, in seconds. (The game measures from the first look at the finger to the last, so its end must be
/// there at 30 pictures a second too, and a new one begins only after a look at an empty pad.)
const GOES: f32 = 0.2;
const STAYS: f32 = 0.12;
const RESTS: f32 = 0.1;
/// To the right, to the left, up and down. A stroke another way than the wanted one does nothing.
pub const WAYS: [[f32; 2]; 4] = [[1.0, 0.0], [-1.0, 0.0], [0.0, -1.0], [0.0, 1.0]];

/// While the touchpad's key is held a finger lies on the pad, as a thumb that presses it does; where the game wants a finger drawn over it, one is drawn instead, the way that is told or else one way
/// after another, until the key is let go (one that has begun is finished: a tap is enough for it).
struct Thumb {
    began: Option<Instant>,
    /// Which way comes next, and when the game last wanted one.
    way: usize,
    wanted: Option<Instant>,
}
static THUMB: Mutex<Thumb> = Mutex::new(Thumb { began: None, way: 0, wanted: None });
/// A place on the pad, from 0 to 1 each way, in its steps.
fn on_pad(x: f32, y: f32) -> Option<(u16, u16)> {
    Some(((x * (TOUCH[0] - 1) as f32) as u16, (y * (TOUCH[1] - 1) as f32) as u16))
}
impl Thumb {
    fn lay(&mut self, s: &mut Stand, wants: Option<Wants>, now: Instant) {
        // (A touchpad of the player's own has a finger on it.)
        if s.fingers[0].is_some() {
            self.began = None;
            return;
        }
        let pressed = s.buttons & button::TOUCH != 0;
        if let Some(Wants::Stroke(told)) = wants {
            if self.wanted.is_none_or(|t| now.saturating_duration_since(t) > Duration::from_secs(2)) {
                self.way = 0;
            }
            self.wanted = Some(now);
            if pressed && self.began.is_none() {
                self.began = Some(now);
                self.way = told.unwrap_or(self.way);
            }
        }
        if let Some(b) = self.began {
            // (The button itself isn't pressed meanwhile: a finger that glides doesn't.)
            s.buttons &= !button::TOUCH;
            let t = now.saturating_duration_since(b).as_secs_f32();
            if t < GOES + STAYS {
                let along = 0.04 + 0.92 * (t / GOES).min(1.0);
                let [x, y] = WAYS[self.way % 4].map(|d| if d == 0.0 { 0.5 } else if d > 0.0 { along } else { 1.0 - along });
                s.fingers[0] = on_pad(x, y);
            } else if t >= GOES + STAYS + RESTS {
                self.began = None;
                self.way += 1;
            }
        } else if pressed {
            s.fingers = if wants == Some(Wants::BothThumbs) { [on_pad(0.25, 0.5), on_pad(0.75, 0.5)] } else { [on_pad(0.5, 0.5), None] };
        }
    }
}
/// Puts the finger where it belongs, in how the controller stands.
pub fn thumb(s: &mut Stand) {
    let now = Instant::now();
    let wants = WANTS.lock().unwrap().filter(|w| now.saturating_duration_since(w.1) < SEEN).map(|w| w.0);
    THUMB.lock().unwrap().lay(s, wants, now);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_finger_is_drawn_over_the_pad_where_the_game_wants_one() {
        let mut thumb = Thumb { began: None, way: 0, wanted: None };
        let t = Instant::now();
        let mut look = |ms: u64, buttons: u32, wants: Option<Wants>| {
            let mut s = Stand { buttons, ..Stand::REST };
            thumb.lay(&mut s, wants, t + Duration::from_millis(ms));
            (s.buttons, s.fingers.map(|f| f.map(|(x, y)| [x as f32 / 1919.0, y as f32 / 941.0])))
        };
        let middle = Some([959.0 / 1919.0, 470.0 / 941.0]);
        // In play: a thumb presses the pad, or two.
        assert_eq!(look(0, 0, None), (0, [None; 2]));
        assert_eq!(look(10, button::TOUCH, Some(Wants::Press)), (button::TOUCH, [middle, None]));
        assert_eq!(look(20, button::TOUCH, Some(Wants::BothThumbs)).1.iter().flatten().count(), 2);
        assert_eq!(look(30, 0, None).1, [None; 2]);
        // At a door, at 30 pictures a second: a tap draws one stroke to its end, and the button isn't pressed by it.
        let l: Vec<_> = (0..12).map(|i| look(100 + 33 * i, if i < 2 { button::TOUCH } else { 0 }, Some(Wants::Stroke(None)))).collect();
        assert!(l.iter().all(|x| x.0 == 0));
        let x: Vec<f32> = l.iter().map_while(|x| x.1[0].map(|f| f[0])).collect();
        assert!(x.windows(2).all(|w| w[1] >= w[0]) && x[0] < 0.05 && *x.last().unwrap() > 0.95 && x.len() < 11, "{x:?}");
        // Held on: the next ways, each from an empty pad.
        let went = |l: &[Option<[f32; 2]>]| -> Vec<[f32; 2]> {
            l.split(|f| f.is_none()).filter(|s| !s.is_empty()).map(|s| (s[0].unwrap(), s.last().unwrap().unwrap())).map(|(a, b)| [(b[0] - a[0]).round(), (b[1] - a[1]).round()]).collect()
        };
        let l: Vec<_> = (0..60).map(|i| look(600 + 20 * i, button::TOUCH, Some(Wants::Stroke(None))).1[0]).collect();
        assert_eq!(went(&l), [[-1.0, 0.0], [0.0, -1.0], [0.0, 1.0]]);
        // Where the way is told: that one, again and again.
        let l: Vec<_> = (0..60).map(|i| look(9000 + 20 * i, button::TOUCH, Some(Wants::Stroke(Some(2)))).1[0]).collect();
        assert_eq!(went(&l), [[0.0, -1.0]; 3]);
        // (Let go, and pressed again where only the button is wanted.)
        assert_eq!(look(10_900, 0, None), (0, [None; 2]));
        assert_eq!(look(11_000, button::TOUCH, Some(Wants::Press)), (button::TOUCH, [middle, None]));
    }
}
