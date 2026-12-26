//! Pictures in line for the display, and what a frame waits for with V-Sync before it begins.
//!
//! Where a game makes pictures faster than the display takes them, each stands behind three or four others, and what the player does is seen as
//! many of the display's steps later: 70 ms at 60 a second. So a frame begins only once the one two before it is on the screen: its work and
//! the display's step have two steps, and one picture stands ready. Where there are pictures between two frames, it begins once the one before it is
//! on the screen: they lie on the way to its camera, so it has to begin before the first of them.
//!
//! Where that is too tight (a slower PC; a window that the desktop puts together with others, which takes a step more) pictures would come late:
//! then a frame begins one picture earlier, until there is room again. And where they still come late, the game is slower than the display: no picture stands in line, and a frame that waited
//! would only come later. So none waits for a certain picture, until pictures come at each step again, only until no more than three stand in line. (With nobody waiting at all, all eight of the
//! window's images stood in line behind another window, which the system shows seldom: a movement was seen 0.15 s later, and pictures between two frames found no image; the author's play of
//! 2026-12-26.) (Beside three other programs frames of 16 ms on a display of 165 a second became 20 ms, and with pictures
//! between them 25 became 41, while the second step was the last: 2026-12-24.)
//!
//! (After another port of the author's, `native/latency.rs`, `Shown`.)

use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// A picture's place among all that are shown: its frame; 0 for the frame itself, 1 and so on for those between it and the next.
pub type Place = (u64, u32);

/// So many pictures may stand in line where the display shows them late.
const MOST: usize = 3;
/// By so many pictures it is told how quickly the display takes them.
const LOOKED_AT: usize = 24;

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
    /// When the last pictures came, one behind the other, each of them while the next one stood in line already: so quickly the display takes them.
    takes: VecDeque<Instant>,
    /// Since somebody asked: pictures that came onto the screen, those more than a step and a half after the one before, and the longest time between two (microseconds).
    pub told: (u32, u32, u32),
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
            let apart = now.saturating_duration_since(t);
            self.pace.picture(now, apart, step);
            // (Not what a load takes.)
            if apart < step * 60 {
                self.told = (self.told.0 + 1, self.told.1 + (apart > step.mul_f32(1.5)) as u32, self.told.2.max(apart.as_micros() as u32));
            }
        }
        if self.on_the_way.is_empty() {
            self.takes.clear();
        } else {
            self.takes.push_back(now);
            if self.takes.len() > LOOKED_AT {
                self.takes.pop_front();
            }
        }
    }
    /// How many pictures a second the display really takes, where it is what holds them up: a window behind others gets fewer than the screen shows (60 of 165 a second under Windows 11). None: it isn't,
    /// or not for long enough.
    pub fn takes(&self) -> Option<f64> {
        let (a, b) = (self.takes.front()?, self.takes.back()?);
        (self.takes.len() == LOOKED_AT).then(|| (LOOKED_AT - 1) as f64 / b.saturating_duration_since(*a).as_secs_f64().max(1e-6))
    }
    /// None of them did, for long: the display takes nothing, or says nothing.
    pub fn given_up(&mut self) {
        self.on_the_way.clear();
        self.takes.clear();
        (self.quiet, self.at) = (true, None);
    }
    /// Whether too many stand in line for another one, where frames wait for no certain picture.
    pub fn is_full(&self) -> bool {
        self.pace.loose > 1 && self.on_the_way.len() > MOST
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
    fn how_quickly_the_display_takes_them_is_told_while_they_wait() {
        let (step, from) = (Duration::from_micros(16_667), Instant::now());
        let mut l = Line::default();
        for i in 0..40 {
            assert_eq!(l.takes().is_some(), i >= LOOKED_AT, "{i}");
            l.on_the_way.extend([(1, (1, 0), from), (2, (2, 0), from)]);
            l.came(from + step * i as u32, step);
            l.on_the_way.truncate(1);
        }
        assert!((l.takes().unwrap() - 60.0).abs() < 0.1);
        // The line runs empty: the display isn't what holds them up.
        l.on_the_way.truncate(1);
        l.came(from + step * 41, step);
        assert_eq!(l.takes(), None);
    }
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
        assert!(!l.is_full());
        run(&mut l, 6000, &|_| 2);
        assert_eq!((l.before(10, 1), l.before(10, 3)), ((0, 0), (0, 0)));
        // (Then only until the line is short.)
        for (many, full) in [(3, false), (4, true)] {
            l.on_the_way = (0..many).map(|i| (i, (i, 0), Instant::now())).collect();
            assert_eq!(l.is_full(), full);
        }
        l.on_the_way.clear();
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
