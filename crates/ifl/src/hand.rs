//! The finger on the touchpad, for who has no touchpad: keyboard and mouse, an Xbox controller.
//!
//! Mostly the game wants the touchpad's button. But a few doors and levers of the story ("OPEN DOOR" in three missions, "PULL LEVER") want a finger drawn over it as well, and nothing else moves them.
//! One script does it wherever it is needed (read with `tools/re/splice.py`, `docs/ENGINE.md`): the button begins it, then the script looks for a finger that isn't at the pad's edge yet, follows it from
//! there, and opens the door once it has gone a little way (an eighth of the pad to the side, a tenth up or down) to the side it is to go to. Which side that is the prompt's picture shows, a finger that
//! moves. So while such a prompt stands there the touchpad's key presses the button with the finger in the pad's middle and then draws it to all four sides, one after another, without lifting it.
//!
//! (The idea is another port's, `crates/iss/src/hand.rs` there, 6b88f9c, where a finger alone is enough.)

use crate::pads::{Stand, TOUCH, button};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// What the prompt on the screen wants of the touchpad: its button (with one thumb or both), or its button and then a finger drawn over it.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Wants {
    Press,
    BothThumbs,
    Stroke,
}
static WANTS: Mutex<Option<(Wants, Instant)>> = Mutex::new(None);
/// A prompt is on the screen: said again with every picture of it.
pub fn prompted(what: Wants) {
    let mut w = WANTS.lock().unwrap();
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
/// While the thing is taken into use its prompt is away for a moment: the finger stays on the pad so long without one.
const AWAY: Duration = Duration::from_millis(1500);
/// A tap of the key is enough: the finger goes on for so many seconds from its beginning, or as long as the key is held.
const TAP: f32 = 3.0;
/// One round of the finger: at so many seconds it is there on the pad (0 to 1 each way), in a straight line between. The button is pressed until it leaves the middle. (It stays a moment at each side,
/// so that who looks 30 times a second or less sees it there.)
const ROUND: [(f32, [f32; 2]); 12] = [
    (0.0, [0.5, 0.5]),
    (0.12, [0.5, 0.5]),
    (0.24, [0.92, 0.5]),
    (0.28, [0.92, 0.5]),
    (0.46, [0.08, 0.5]),
    (0.5, [0.08, 0.5]),
    (0.62, [0.5, 0.5]),
    (0.74, [0.5, 0.08]),
    (0.78, [0.5, 0.08]),
    (0.96, [0.5, 0.92]),
    (1.0, [0.5, 0.92]),
    (1.12, [0.5, 0.5]),
];
fn on_its_way(t: f32) -> [f32; 2] {
    let t = t % ROUND[ROUND.len() - 1].0;
    let i = ROUND.iter().rposition(|p| p.0 <= t).unwrap_or(0).min(ROUND.len() - 2);
    let ((from, a), (to, b)) = (ROUND[i], ROUND[i + 1]);
    std::array::from_fn(|c| a[c] + (b[c] - a[c]) * (t - from) / (to - from))
}

/// While the touchpad's key is held a finger lies on the pad, as a thumb that presses it does; where the game wants it drawn over the pad it goes its rounds, until the prompt is gone.
struct Thumb {
    /// Since when it goes over the pad, and when the game last wanted it to.
    began: Option<Instant>,
    wanted: Option<Instant>,
    /// Whether the key was down when last looked at; the key that drew it presses nothing more until it was let go: the door is open, and it may still be held.
    held: bool,
    spent: bool,
    /// Two of them lie there: the game wanted both. They stay for as long as the key is held, whether the prompt still stands there or not. (Until 2026-12-31 the second one went with the prompt. In the
    /// other ports of the author's that kept players from the first thing they had to lift, whose prompt goes away as the hero puts his hands to it.)
    both: bool,
}
impl Thumb {
    const AWAY: Thumb = Thumb { began: None, wanted: None, held: false, spent: false, both: false };
}
static THUMB: Mutex<Thumb> = Mutex::new(Thumb::AWAY);
/// A place on the pad, from 0 to 1 each way, in its steps.
fn on_pad([x, y]: [f32; 2]) -> Option<(u16, u16)> {
    Some(((x * (TOUCH[0] - 1) as f32) as u16, (y * (TOUCH[1] - 1) as f32) as u16))
}
impl Thumb {
    fn lay(&mut self, s: &mut Stand, wants: Option<Wants>, now: Instant) {
        // (A touchpad of the player's own has a finger on it.)
        if s.fingers[0].is_some() {
            *self = Thumb::AWAY;
            return;
        }
        let pressed = s.buttons & button::TOUCH != 0;
        // (Whoever holds the key already as they come to a door, to drain some neon there, has to press it anew, as on the console.)
        let anew = !std::mem::replace(&mut self.held, pressed) && pressed;
        self.spent &= pressed;
        self.both = pressed && (self.both || wants == Some(Wants::BothThumbs));
        if wants == Some(Wants::Stroke) {
            self.wanted = Some(now);
            if anew {
                self.began.get_or_insert(now);
            }
        }
        if let Some(b) = self.began {
            let t = now.saturating_duration_since(b).as_secs_f32();
            if self.wanted.is_none_or(|w| now.saturating_duration_since(w) > AWAY) || !pressed && t > TAP {
                self.began = None;
                self.spent = pressed;
            } else {
                s.buttons &= !button::TOUCH;
                if t % ROUND[ROUND.len() - 1].0 < ROUND[1].0 {
                    s.buttons |= button::TOUCH;
                }
                s.fingers[0] = on_pad(on_its_way(t));
                return;
            }
        }
        if self.spent {
            s.buttons &= !button::TOUCH;
        } else if pressed {
            s.fingers = if self.both { [on_pad([0.25, 0.5]), on_pad([0.75, 0.5])] } else { [on_pad([0.5, 0.5]), None] };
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
    /// The game's script for such a door, as read from it: the button takes it into use (which takes a while), then a finger is waited for that isn't at the edge it is to go to, and followed.
    struct Door {
        side: usize,
        used: Option<u64>,
        from: Option<f32>,
        open: bool,
        cancels: bool,
        was: u32,
    }
    impl Door {
        fn new(side: usize, cancels: bool) -> Door {
            Door { side, used: None, from: None, open: false, cancels, was: 0 }
        }
        fn look(&mut self, ms: u64, s: &Stand) {
            let edge = s.buttons & !self.was & button::TOUCH != 0;
            self.was = s.buttons;
            let Some(used) = self.used else {
                self.used = edge.then_some(ms);
                return;
            };
            if ms < used + 400 {
                return;
            }
            let Some((x, y)) = s.fingers[0] else {
                self.from = None;
                self.used = self.used.filter(|_| !self.cancels);
                return;
            };
            // (From -1 to 1 each way; how far it is towards its side.)
            let [x, y] = [x as f32 / 1919.0 * 2.0 - 1.0, y as f32 / 941.0 * 2.0 - 1.0];
            let (to, far, edge) = [(x, 0.12, 0.85), (-x, 0.12, 0.85), (y, 0.2, 0.4), (-y, 0.2, 0.4)][self.side];
            match &mut self.from {
                None if to < edge => self.from = Some(to),
                None => {}
                Some(from) => {
                    *from = from.min(to);
                    self.open |= to - *from >= far;
                }
            }
        }
    }
    #[test]
    fn a_tap_opens_a_door_whichever_way_it_is_drawn() {
        for looks in [12, 30, 60, 240] {
            for side in 0..4 {
                for cancels in [false, true] {
                    let mut thumb = Thumb::AWAY;
                    let mut door = Door::new(side, cancels);
                    let t = Instant::now();
                    for i in 0..3 * looks {
                        let ms = 1000 * i / looks;
                        // (The key for a tenth of a second.)
                        let mut s = Stand { buttons: if ms < 100 { button::TOUCH } else { 0 }, ..Stand::REST };
                        // (While it is taken into use there is no prompt.)
                        let wants = (door.used.is_none_or(|u| ms > u + 400) && !door.open).then_some(Wants::Stroke);
                        thumb.lay(&mut s, wants, t + Duration::from_millis(ms));
                        door.look(ms, &s);
                    }
                    assert!(door.open, "to side {side} at {looks} looks a second, leaving it when the finger goes: {cancels}");
                }
            }
        }
    }
    #[test]
    fn the_key_presses_the_pad_and_does_no_more_once_the_door_is_open() {
        let mut thumb = Thumb::AWAY;
        let t = Instant::now();
        let mut look = |ms: u64, buttons: u32, wants: Option<Wants>| {
            let mut s = Stand { buttons, ..Stand::REST };
            thumb.lay(&mut s, wants, t + Duration::from_millis(ms));
            (s.buttons, s.fingers)
        };
        let middle = Some((959, 470));
        // In play: a thumb presses the pad, or two.
        assert_eq!(look(0, 0, None), (0, [None; 2]));
        assert_eq!(look(10, button::TOUCH, Some(Wants::Press)), (button::TOUCH, [middle, None]));
        assert_eq!(look(20, button::TOUCH, Some(Wants::BothThumbs)).1.iter().flatten().count(), 2);
        // Both stay for as long as the key is held, though the prompt is gone or another one is there; with the next press it is one again.
        for (ms, wants) in [(22, None), (24, Some(Wants::Press)), (26, None)] {
            assert_eq!(look(ms, button::TOUCH, wants).1.iter().flatten().count(), 2);
        }
        assert_eq!(look(28, 0, None), (0, [None; 2]));
        assert_eq!(look(29, button::TOUCH, None), (button::TOUCH, [middle, None]));
        assert_eq!(look(30, 0, None), (0, [None; 2]));
        // At a door: the button with the finger in the middle, then the finger alone, for as long as the key is held and the prompt is there.
        assert_eq!(look(100, button::TOUCH, Some(Wants::Stroke)), (button::TOUCH, [middle, None]));
        for ms in 230..1200 {
            let l = look(ms, button::TOUCH, Some(Wants::Stroke));
            assert!(l.0 == 0 && l.1[0].is_some() && l.1[1].is_none());
        }
        assert_eq!(look(1230, button::TOUCH, Some(Wants::Stroke)).0, button::TOUCH);
        // The prompt is gone, the key still held: nothing more until it is pressed again.
        assert!(look(2600, button::TOUCH, None).1[0].is_some());
        for ms in [2900, 3500, 4000] {
            assert_eq!(look(ms, button::TOUCH, None), (0, [None; 2]));
        }
        assert_eq!(look(4100, 0, None), (0, [None; 2]));
        assert_eq!(look(4200, button::TOUCH, Some(Wants::Press)), (button::TOUCH, [middle, None]));
        assert_eq!(look(4300, 0, None), (0, [None; 2]));
        // A tap goes on for three seconds, then a prompt that is still there waits for the next one.
        assert_eq!(look(5000, button::TOUCH, Some(Wants::Stroke)).0, button::TOUCH);
        assert!(look(7900, 0, Some(Wants::Stroke)).1[0].is_some());
        assert_eq!(look(8100, 0, Some(Wants::Stroke)), (0, [None; 2]));
        assert_eq!(look(8200, button::TOUCH, Some(Wants::Stroke)), (button::TOUCH, [middle, None]));
        assert_eq!(look(12_000, 0, None), (0, [None; 2]));
        // Held since before the prompt came: it goes on pressing the button and draws nothing.
        assert_eq!(look(12_100, button::TOUCH, Some(Wants::Press)), (button::TOUCH, [middle, None]));
        for ms in [12_200, 12_400, 12_900] {
            assert_eq!(look(ms, button::TOUCH, Some(Wants::Stroke)), (button::TOUCH, [middle, None]));
        }
        // A finger on a touchpad of the player's own counts for itself.
        let mut own = Stand { fingers: [Some((5, 5)), None], ..Stand::REST };
        thumb.lay(&mut own, Some(Wants::Stroke), t + Duration::from_millis(13_000));
        assert!(own.fingers[0] == Some((5, 5)) && thumb.began.is_none());
    }
}
