//! Pictures in line for the display, and what a frame waits for with V-Sync before it begins.
//!
//! Where a game makes pictures faster than the display takes them, each stands behind three or four others, and what the player does is seen as
//! many of the display's steps later: 70 ms at 60 a second. So a frame begins only once the one two before it is on the screen: its work and
//! the display's step have two steps, and one picture stands ready. Where there are pictures between two frames, it begins once the one before it is
//! on the screen: they lie on the way to its camera, so it has to begin before the first of them.
//!
//! Where that is too tight (a slower PC; a window that the desktop puts together with others, which takes a step more) pictures would come late:
//! then a frame begins one picture earlier, until there is room again. And where they still come late, the game is slower than the display: no picture stands in line, and a frame that waited
//! would only come later. So none waits, until pictures come at each step again. (Beside three other programs frames of 16 ms on a display of 165 a second became 20 ms, and with pictures
//! between them 25 became 41, while the second step was the last: 2026-12-24.)
//!
//! (After another port of the author's, `native/latency.rs`, `Shown`.)

use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// A picture's place among all that are shown: its frame; 0 for the frame itself, 1 and so on for those between it and the next.
pub type Place = (u64, u32);

#[derive(Default)]
pub(crate) struct Line {
    /// Handed to the display and not yet known to be on the screen: each one's number there, its place, when it was handed over.
    pub on_the_way: VecDeque<(u64, Place, Instant)>,
    /// The last one that came onto the screen, and when.
    pub seen: Place,
    at: Option<Instant>,
    /// Somebody waited and nothing came: nobody waits until something does.
    pub quiet: bool,
    /// The game's own frames that came onto the screen, and when, until somebody asks.
    pub came: Vec<(u64, Instant)>,
    pace: Pace,
}
/// Whether pictures come at each of the display's steps.
struct Pace {
    /// Of the last ones, so many, and those that came more than a step and a half after the one before.
    of: u32,
    late: u32,
    /// How loosely frames wait: 0 as they should, 1 begun one picture earlier, 2 not at all; since when; for how many seconds at least they begin earlier the next time.
    loose: u8,
    since: Option<Instant>,
    hold: u32,
}
impl Default for Pace {
    fn default() -> Pace {
        Pace { of: 0, late: 0, loose: 0, since: None, hold: 5 }
    }
}
impl Pace {
    /// A picture came so long after the one before; `step`: the display's.
    fn picture(&mut self, now: Instant, apart: Duration, step: Duration) {
        // (Something was loaded.)
        if apart > step * 8 {
            (self.of, self.late) = (0, 0);
            return;
        }
        self.of += 1;
        self.late += (apart > step.mul_f32(1.5)) as u32;
        if self.of < 60 {
            return;
        }
        let late = self.late;
        (self.of, self.late) = (0, 0);
        let held = self.since.is_some_and(|t| now.saturating_duration_since(t) < Duration::from_secs(self.hold as u64));
        match self.loose {
            // One in ten late: looser. Tried again as it should be after a while, a longer one each time that it doesn't do.
            l if late >= 6 => {
                if l == 0 {
                    self.hold = (self.hold * 2).min(120);
                }
                (self.loose, self.since) = ((l + 1).min(2), Some(now));
            }
            0 if late <= 1 => self.hold = (self.hold / 2).max(5),
            2 if late <= 1 => (self.loose, self.since) = (1, Some(now)),
            1 if !held => (self.loose, self.since) = (0, None),
            _ => {}
        }
    }
}

impl Line {
    pub fn new() -> Line {
        Line { quiet: true, ..Line::default() }
    }
    /// The first of those on the way came onto the screen.
    pub fn came(&mut self, now: Instant, step: Duration) {
        let Some((_, place, _)) = self.on_the_way.pop_front() else { return };
        self.seen = place;
        self.quiet = false;
        if place.1 == 0 && self.came.len() < 1000 {
            self.came.push((place.0, now));
        }
        if let Some(t) = self.at.replace(now) {
            self.pace.picture(now, now.saturating_duration_since(t), step);
        }
    }
    /// None of them did, for long: the display takes nothing, or says nothing.
    pub fn given_up(&mut self) {
        self.on_the_way.clear();
        (self.quiet, self.at) = (true, None);
    }
    /// The picture that has to be on the screen before `frame` begins; `pictures`: shown from one frame to the next. (The very first: none.)
    pub fn before(&self, frame: u64, pictures: u32) -> Place {
        match (self.pace.loose, pictures > 1) {
            (0, false) => (frame.saturating_sub(2), 0),
            (0, true) => (frame.saturating_sub(1), 0),
            (1, false) => (frame.saturating_sub(3), 0),
            (1, true) => (frame.saturating_sub(2), pictures - 1),
            _ => (0, 0),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn earlier_where_pictures_come_late() {
        let (step, mut now) = (Duration::from_micros(16_667), Instant::now());
        let mut l = Line::default();
        let mut n = 0;
        let mut run = |l: &mut Line, many: u32, each: &dyn Fn(u32) -> u32| {
            for i in 0..many {
                now += step * each(i);
                n += 1;
                l.on_the_way.push_back((n, (n, 0), now));
                l.came(now, step);
            }
        };
        // One at each step: the frame two before. (Looked at after every sixty.)
        run(&mut l, 181, &|_| 1);
        assert_eq!((l.before(10, 1), l.before(10, 2), l.seen), ((8, 0), (9, 0), (181, 0)));
        // At every second step: one picture earlier, then no waiting at all for as long as that goes on.
        run(&mut l, 60, &|_| 2);
        assert_eq!((l.before(10, 1), l.before(10, 2), l.before(10, 3)), ((7, 0), (8, 1), (8, 2)));
        run(&mut l, 6000, &|_| 2);
        assert_eq!((l.before(10, 1), l.before(10, 3)), ((0, 0), (0, 0)));
        // At each step again: one picture earlier, and ten seconds later the frame two before.
        run(&mut l, 60, &|_| 1);
        assert_eq!(l.before(10, 1), (7, 0));
        run(&mut l, 540, &|_| 1);
        assert_eq!(l.before(10, 1), (7, 0));
        run(&mut l, 60, &|_| 1);
        assert_eq!((l.before(10, 1), l.pace.hold), ((8, 0), 10));
        // It doesn't do at once: twice as long this time. Then it does, and what was learned fades.
        run(&mut l, 60, &|_| 2);
        run(&mut l, 1140, &|_| 1);
        assert_eq!((l.before(10, 1), l.pace.hold), ((7, 0), 20));
        run(&mut l, 240, &|_| 1);
        assert_eq!((l.before(10, 1), l.pace.hold), ((8, 0), 5));
        // A loading screen between two frames is no late one.
        run(&mut l, 590, &|i| if i % 5 == 0 { 400 } else { 1 });
        assert_eq!(l.before(10, 1), (8, 0));
    }
}
