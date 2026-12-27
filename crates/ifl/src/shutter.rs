//! The blur of what moves spans a sixtieth of a second of the camera's way as it was.
//!
//! The engine blurs each point by its way since the frame before, times the time its blur spans (a sixtieth of a second) over the frame's (`effects.rs`). On the console a frame is as long as that or
//! longer. At 240 frames a second it is four times what one single frame did, and single frames differ: a mouse tells its way 125 to 1,000 times a second, so that frames get now more, now less of
//! it, and with a slow mouse every second picture was sharp and every other one blurred twice.
//!
//! So the camera's part of it is worked out from where the camera really was a sixtieth of a second ago: a step of the port's own in front of the engine's steps for the blur (`draw::blur`). What things
//! did by themselves counts as before. Everybody else goes by the engine's motion, as it is. **A leap is blurred in the frame it happens in, once**, as on the console: what comes behind it looks back
//! as if there had been none. While the camera goes evenly both are the same, and the step is left out. Pictures between two frames (`between.rs`) have it as well.
//!
//! **A hand turns the view ten times as fast as a stick**, which is all the console's blur was made for: a sixtieth of a second of a quick flick smears the picture over a fiftieth of its width, three
//! pictures long at 165 a second, and nothing can be made out in it (the author's play of 2026-12-26). So the part of the turn that the mouse made is blurred as a film camera would: for half the time
//! a picture is shown, and never further than `SMEARS` (`exposed`). A stick's turns stay as the console has them. (After another port of the author's, `native/camera.rs` there.)
//!
//! Made in another port of the author's (`crates/iss/src/graphics/shutter.rs` there, the author's own work), measured there with a mouse of 125 reports at 240 frames a second: 78 % from one
//! picture's blur to the next before, 1 % with it. (`switch shutter off` in a script: the engine's own way.)

use crate::between::View;
use draw::blur::Block;
use host::{for_game, ours};
use std::collections::VecDeque;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};

/// The time the engine's blur spans.
pub const SPAN: f64 = 0.0166;
/// How far a turn by the mouse is smeared at most, in parts of the picture's width.
const SMEARS: f64 = 0.005;
/// How strongly the engine blurs what moves, and its word that it doesn't at all.
const STRONG: u32 = 0xfadfa8;
const NEVER: u32 = 0xfa3a88;
/// The library's command buffer in one of the engine's drawing contexts.
const COMMANDS: usize = 8;
pub static ON: AtomicBool = AtomicBool::new(true);
/// Frames, and pictures between, that were given their camera's real way.
static GIVEN: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

type V3 = [f64; 3];
/// When a camera was there, how far leaps had taken it by then in all, and how far the mouse had turned it (radians).
struct Went(f64, View, V3, f64);
/// The camera's way as the last frames had it.
#[derive(Default)]
struct Line {
    /// The clock slow motion doesn't slow (the blur goes by it).
    now: f64,
    went: VecDeque<Went>,
    /// What the frame at hand is given.
    plan: Option<Plan>,
    /// How long a picture is shown now.
    shown: f64,
}
static LINE: Mutex<Option<Line>> = Mutex::new(None);
/// A picture between the last two frames: from where it is seen and how far on the way that is, from where the one it follows was seen, and how far on the way from the frame before those two that
/// is (1: it follows the frame itself).
pub struct Between<'a> {
    pub from: &'a View,
    pub part: f64,
    pub before: &'a View,
    pub past: f64,
}
/// What a picture's blur is given.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plan {
    /// From a point of the picture to where it was in the frame before, and a sixtieth of a second ago.
    frame: [f32; 12],
    span: [f32; 12],
    /// The frame's time over the blur's.
    part: f32,
    /// How much of what things did by themselves counts.
    own: f32,
}
impl Plan {
    fn block(&self) -> Block {
        let row = |m: &[f32; 12], r: usize| [m[r * 4], m[r * 4 + 1], m[r * 4 + 2], m[r * 4 + 3]];
        std::array::from_fn(|r| match r {
            0..=2 => row(&self.frame, r),
            3..=5 => row(&self.span, r - 3),
            _ => [self.part, self.own, 0.0, 0.0],
        })
    }
}
/// For a picture whose blur the engine does as well: its motion is handed on as it is.
const AS_IT_IS: Block = [[0.0; 4]; 7];

fn less(a: V3, b: V3) -> V3 {
    std::array::from_fn(|k| a[k] - b[k])
}
fn long(a: V3) -> f64 {
    a.iter().map(|x| x * x).sum::<f64>().sqrt()
}
/// How far a camera went from there to here that its turning doesn't explain: it goes round whom it looks at, with a mouse by 20 cm and more in one frame, and that is no leap. (By the point on its
/// line of sight, up to 10 m ahead, that went the least: the one it turned about.)
fn went(from: &View, to: &View) -> V3 {
    let ((a, b), (c, d)) = (from.looks(), to.looks());
    let (way, turn) = (less(c, a), less(d, b));
    let by = |x: V3, y: V3| x.iter().zip(y).map(|(x, y)| x * y).sum::<f64>();
    let far = if by(turn, turn) > 1e-12 { (-by(way, turn) / by(turn, turn)).clamp(0.0, 1000.0) } else { 0.0 };
    std::array::from_fn(|k| way[k] + turn[k] * far)
}
/// Where a point of a picture came from, in parts of the picture.
fn way(m: &[f32; 12], at: [f32; 3]) -> Option<[f32; 2]> {
    let row = |r: usize| m[r * 4] * at[0] + m[r * 4 + 1] * at[1] + m[r * 4 + 2] * at[2] + m[r * 4 + 3];
    let z = row(2);
    (z > 0.0).then(|| [at[0] - row(0) / z, at[1] - row(1) / z])
}
/// For a picture from `now` so long after the one before it (`before`), with the camera a blur's time ago (`then`) and where its blur begins (`from`, the same where it isn't cut short): nothing where
/// the game's own does as well.
fn plan(now: &View, before: &View, then: &View, from: &View, step: f64, size: (u32, u32)) -> Option<Plan> {
    /// So far apart (points, and of the longest blur) the two may be at the places looked at: at the corners and in the middle, 3 m and 12 m off and as far as one sees.
    /// (A blur is straight and a turn isn't: they never are quite the same.)
    const ALIKE: (f32, f32) = (0.75, 0.08);
    let (frame, span) = (now.since(before)?, now.since(from)?);
    let times = (SPAN / step) as f32;
    // What goes along with the camera in a leap (the hero at a wall) did that part of its own way in that one frame too, not as much in each of the others.
    let (one, all) = (long(went(before, now)), long(went(then, now)));
    let own = if one > 20.0 { (all / (one * times as f64)).min(1.0) as f32 } else { 1.0 };
    let places = [[0.05, 0.05], [0.95, 0.05], [0.5, 0.5], [0.05, 0.95], [0.95, 0.95]].into_iter().flat_map(|[x, y]| [10.0 / 300.0, 10.0 / 1200.0, 0.0].map(|d| [x, y, d]));
    let points = |v: [f32; 2]| (v[0] * size.0 as f32).hypot(v[1] * size.1 as f32);
    let (longest, apart) = places.filter_map(|p| way(&frame, p).zip(way(&span, p))).fold((0f32, 0f32), |m, (a, b)| (m.0.max(points(b)), m.1.max(points([a[0] * times - b[0], a[1] * times - b[1]]))));
    let alike = apart <= ALIKE.0 + ALIKE.1 * longest;
    (!alike || own < 0.95).then_some(Plan { frame, span, part: 1.0 / times, own })
}
/// How much of the blur's time is looked back over, where the mouse made `by` radians of the `turned` that the camera turned in it, by which what is far off went `points` of a picture so `wide`; a
/// picture is shown for so long.
fn exposed(by: f64, turned: f64, points: f64, wide: f64, shown: f64) -> f64 {
    if by < 1e-5 || turned < 1e-5 {
        return 1.0;
    }
    let time = (0.5 * shown / SPAN).min(1.0);
    let hand = time * (SMEARS * wide / (points * time).max(1e-6)).min(1.0);
    1.0 - (by / turned).min(1.0) * (1.0 - hand)
}
impl Line {
    fn seen(&mut self, now: Option<&View>, cut: bool, step: f64, size: (u32, u32), by_mouse: f64) {
        self.plan = None;
        self.now += step;
        self.shown = step / crate::between::share().max(1) as f64;
        let Some(now) = now else { return self.went.clear() };
        if cut {
            self.went.clear();
        }
        if step <= 0.0 {
            // (The clock stands: the camera is where it is now.)
            self.went.pop_back();
        }
        let leapt = self.leapt(now, step);
        let by_mouse = self.went.back().map_or(0.0, |w| w.3) + by_mouse;
        self.went.push_back(Went(self.now, *now, leapt, by_mouse));
        // (Pictures between the frame before and this one look back from there.)
        let ago = self.went[self.went.len().saturating_sub(2)].0 - SPAN;
        while self.went.len() > 2 && self.went[1].0 <= ago {
            self.went.pop_front();
        }
        // (The console's rates and below, and for a sixtieth of a second behind a cut: as the game has it.)
        if self.went.len() > 2 {
            self.plan = self.plan(now, &self.went[self.went.len() - 2].1, self.now, step, size);
        }
    }
    /// How far leaps have taken it in all with this frame: a step out of all proportion to the one before.
    fn leapt(&self, now: &View, step: f64) -> V3 {
        let Some(last) = self.went.back() else { return [0.0; 3] };
        let one = went(&last.1, now);
        // (As it would have gone on.)
        let usual = match self.went.len() {
            0 | 1 => [0.0; 3],
            n => went(&self.went[n - 2].1, &last.1).map(|x| x * step / (last.0 - self.went[n - 2].0).max(1e-6)),
        };
        if long(one) > 20.0 && long(one) > 3.0 * long(usual) { std::array::from_fn(|k| last.2[k] + one[k] - usual[k]) } else { last.2 }
    }
    /// For a picture at a time, so long after the one before it.
    fn plan(&self, from: &View, before: &View, at: f64, step: f64, size: (u32, u32)) -> Option<Plan> {
        if step <= 0.0 {
            return None;
        }
        // (Leaps before this frame are taken out of the way: where it would have been, had they come before. One in this very frame isn't.)
        let known = self.went.get(self.went.len().checked_sub(2)?)?.2;
        let on = |w: &Went| w.1.put_by(less(known, w.2));
        // Where the camera was at a time, and how far the mouse had turned it by then.
        let there = |time: f64| -> Option<(View, f64)> {
            let k = self.went.iter().position(|w| w.0 > time).filter(|k| *k > 0)?;
            let (a, b) = (&self.went[k - 1], &self.went[k]);
            let part = (time - a.0) / (b.0 - a.0);
            Some((on(a).toward(&on(b), part), a.3 + (b.3 - a.3) * part))
        };
        let (then, by) = there(at - SPAN)?;
        let by = there(at).map_or(self.went.back()?.3, |t| t.1) - by;
        let share = if by < 1e-5 {
            1.0
        } else {
            // (In the middle and halfway to the corners: who looks down from a roof turns the picture round its middle, which stays where it is. Until 2026-12-27 only the middle was looked at, and
            // then a quick turn smeared the rest over 35 to 55 points of 1920, found in a test run.)
            let m = from.since(&then)?;
            let far = |p: [f32; 2]| way(&m, [p[0], p[1], 0.0]).map_or(size.0 as f64, |d| (d[0] as f64 * size.0 as f64).hypot(d[1] as f64 * size.1 as f64));
            let points = [[0.5, 0.5], [0.25, 0.25], [0.75, 0.25], [0.25, 0.75], [0.75, 0.75]].map(far).into_iter().fold(0.0, f64::max);
            exposed(by, from.turned_from(&then), points, size.0 as f64, self.shown)
        };
        // (Slow frames are as the game has them.)
        if share > 0.95 {
            return if step > 0.95 * SPAN { None } else { plan(from, before, &then, &then, step, size) };
        }
        plan(from, before, &then, &there(at - SPAN * share)?.0, step, size)
    }
    /// For one between the last two frames.
    fn between(&self, b: &Between, size: (u32, u32)) -> Option<Plan> {
        let n = self.went.len();
        let (from, to) = (self.went.get(n.checked_sub(2)?)?.0, self.went[n - 1].0);
        let last = n.checked_sub(3).map_or(from - (to - from), |i| self.went[i].0);
        let at = from + (to - from) * b.part;
        self.plan(b.from, b.before, at, at - from + (1.0 - b.past) * (from - last), size)
    }
}
/// The engine has set its main view up for a frame: where the camera is, whether a cut brought it there, and how long the frame is by the clock the blur goes by.
/// `hand`: how far the mouse turned it in this frame, in radians.
pub fn seen(now: Option<&View>, cut: bool, step: f32, hand: f64) {
    LINE.lock().unwrap().get_or_insert_default().seen(now, cut, step.clamp(0.0, 0.1) as f64, crate::display::sizes().1, hand);
}
/// The numbers for a picture between, in the place of its frame's.
pub fn between(b: &Between) -> Block {
    let p = LINE.lock().unwrap().as_ref().and_then(|l| l.between(b, crate::display::sizes().1));
    GIVEN[1].fetch_add(p.is_some() as u64, Relaxed);
    p.map_or(AS_IT_IS, |p| p.block())
}
/// The numbers the last frame was given, for a picture that is to be the same.
pub fn frames() -> Block {
    LINE.lock().unwrap().as_ref().and_then(|l| l.plan).map_or(AS_IT_IS, |p| p.block())
}
/// For a line of the log: how many since last asked.
pub fn told() -> Option<String> {
    let n = GIVEN.each_ref().map(|n| n.swap(0, Relaxed));
    let done = draw::card().map_or([0; 2], |k| k.blurred.each_ref().map(|n| n.swap(0, Relaxed)));
    (n != [0; 2]).then(|| format!("  the blur by the camera's real way in {} frames and {} pictures between (the card's step ran {} times, had nothing to work with {} times)", n[0], n[1], done[0], done[1]))
}
for_game! {
    /// The blur's steps, all written down with one command buffer: from how far everything moved to the picture with its blur.
    fn blurs(o: usize, c: usize, view: usize) {
        // SAFETY: numbers of the engine's.
        let wanted = ON.load(Relaxed) && unsafe { *(host::at(STRONG) as *const f32) > 0.0 && *(host::at(NEVER) as *const u8) == 0 };
        let plan = LINE.lock().unwrap().as_ref().and_then(|l| l.plan);
        // (Pictures between may want it where the frame itself doesn't.)
        let on = wanted && (plan.is_some() || crate::between::on());
        if on {
            GIVEN[0].fetch_add(plan.is_some() as u64, Relaxed);
            crate::graphics::of(c + COMMANDS).blur(&plan.map_or(AS_IT_IS, |p| p.block()));
        }
        own::blurs()(o, c, view);
        if on {
            crate::graphics::of(c + COMMANDS).blur_over();
        }
    }
}
ours! {
    blurs (also): 0x1c1a20, fn(usize, usize, usize), blurs;
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: (u32, u32) = (2560, 1440);
    /// A camera at a place, turned so far round the axis up (degrees).
    fn at(place: V3, round: f64) -> View {
        View::plain_one(place, round.to_radians())
    }
    /// How long the blur is at a place of the picture, in points, as the engine takes it: its strength times what is in the picture then.
    fn blur(p: &Plan, spot: [f32; 3]) -> f32 {
        let b = way(&p.span, spot).unwrap();
        (b[0] * SIZE.0 as f32).hypot(b[1] * SIZE.1 as f32)
    }
    #[test]
    fn an_even_way_is_left_to_the_game() {
        for rate in [30.0, 60.0, 90.0, 165.0, 450.0, 1000.0] {
            let mut l = Line::default();
            for i in 0..100 {
                l.seen(Some(&at([8.9e4 + i as f64 * 900.0 / rate, -5.9e4, 2200.0], i as f64 * 60.0 / rate)), i == 0, 1.0 / rate, SIZE, 0.0);
                assert_eq!(l.plan, None, "{rate}: {i}");
            }
        }
    }
    #[test]
    fn a_leap_is_blurred_over_its_own_length() {
        // At 450 frames a second: walking on at 2 m/s, and one frame that goes 44 cm.
        let mut l = Line::default();
        let mut x = 0.0;
        let mut long = vec![];
        for i in 0..40 {
            x += if i == 20 { 44.0 } else { 0.45 };
            l.seen(Some(&at([x, 0.0, 200.0], 0.0)), i == 0, 1.0 / 450.0, SIZE, 0.0);
            long.push(l.plan.map(|p| (blur(&p, [0.05, 0.05, 10.0 / 1200.0]), p.own, p.part)));
        }
        assert!(long[..20].iter().all(Option::is_none), "{long:?}");
        // The leap has its own length once, and things that went along count for that one frame's part. Behind it all is as before: an even walk.
        let (_, own, part) = long[20].unwrap();
        assert!((own - 47.0 / (44.0 * 7.47)).abs() < 0.01 && (part - 1.0 / 7.47).abs() < 1e-3, "{own} {part}");
        assert!(long[21..].iter().all(Option::is_none), "{long:?}");
    }
    #[test]
    fn a_quick_hand_smears_little_wherever_one_looks() {
        // 400 degrees a second, looking ahead and down from a roof, where the picture turns round its middle.
        for (rate, down) in [(60.0, 0.0), (165.0, 0.0), (165.0, 45.0f64), (60.0, 80.0), (165.0, 80.0), (165.0, 89.9)] {
            let mut l = Line::default();
            let each = 400f64.to_radians() / rate;
            for i in 0..40 {
                l.seen(Some(&View::tilted_one([0.0, 0.0, 3000.0], i as f64 * each, down.to_radians())), i == 0, 1.0 / rate as f32 as f64, SIZE, each);
                let Some(p) = l.plan else { continue };
                let most = [[0.5, 0.5], [0.25, 0.25], [0.75, 0.25], [0.25, 0.75], [0.75, 0.75]].map(|[x, y]| blur(&p, [x, y, 0.0])).into_iter().fold(0.0, f32::max);
                assert!(most < 1.1 * SMEARS as f32 * SIZE.0 as f32, "{rate} {down}: {most}");
            }
            assert!(l.plan.is_some(), "{rate} {down}");
        }
    }
    #[test]
    fn a_frame_without_the_mouse_is_blurred_as_the_others() {
        // A mouse that tells its way 125 times a second, a game at 165: some frames turn by nothing.
        let mut l = Line::default();
        let (mut round, mut told) = (0.0, 0);
        let (mut shown, mut games) = (vec![], vec![]);
        let mut last = at([0.0, 0.0, 200.0], 0.0);
        for i in 0..165 {
            let now = (i as f64 / 165.0 * 125.0) as i32;
            round += (now - told) as f64 * 0.8;
            told = now;
            let camera = at([0.0, 0.0, 200.0], round);
            l.seen(Some(&camera), i == 0, 1.0 / 165.0, SIZE, 0.0);
            let by_frame = way(&camera.since(&last).unwrap(), [0.5, 0.5, 0.0]).unwrap()[0].abs() * SIZE.0 as f32 * (SPAN * 165.0) as f32;
            last = camera;
            if i > 4 {
                games.push(by_frame);
                shown.push(l.plan.map_or(by_frame, |p| blur(&p, [0.5, 0.5, 0.0])));
            }
        }
        let spread = |l: &[f32]| {
            let mean = l.iter().sum::<f32>() / l.len() as f32;
            l.iter().map(|x| (x / mean - 1.0).abs()).fold(0.0, f32::max)
        };
        assert!(spread(&games) > 0.95 && spread(&shown) < 0.4, "{} {}: {shown:?}", spread(&games), spread(&shown));
    }
    #[test]
    fn whom_the_camera_goes_round_stays_sharp() {
        // Round somebody 3.5 m ahead who goes on slowly, by a mouse that tells its way in every second of 240 frames: 24 cm of the camera's at once.
        let mut l = Line::default();
        let (mut round, mut most) = (0.0f64, 0f32);
        for i in 0..60 {
            round += if i % 2 == 0 { 4.0 } else { 0.0 };
            let her = [i as f64 * 0.8, 100.0, 150.0];
            // (The line of sight goes from the camera through her.)
            let ahead = at([0.0; 3], round).looks().1;
            let camera = at(std::array::from_fn(|k| her[k] - ahead[k] * 350.0), round);
            l.seen(Some(&camera), i == 0, 1.0 / 240.0, SIZE, 0.0);
            if i > 6 {
                let p = l.plan.unwrap();
                assert_eq!(p.own, 1.0, "{i}");
                // (She stands in the middle of the picture, and went 3 cm in that time, some 10 points; all behind her goes by 300.)
                most = most.max(blur(&p, [0.5, 0.5, 10.0 / 350.0]));
                assert!(blur(&p, [0.5, 0.5, 0.0]) > 200.0, "{i}: {}", blur(&p, [0.5, 0.5, 0.0]));
            }
        }
        assert!(most < 25.0, "{most}");
    }
    #[test]
    fn a_flick_of_the_mouse_stays_sharp_and_a_sticks_turn_as_it_is() {
        for (rate, degrees, by_mouse) in [(165.0, 1500.0, true), (165.0, 120.0, true), (60.0, 600.0, true), (30.0, 600.0, true), (165.0, 140.0, false), (240.0, 140.0, false)] {
            let mut l = Line::default();
            for i in 0..40 {
                let turn: f64 = degrees / rate;
                l.seen(Some(&at([0.0, 0.0, 200.0], i as f64 * turn)), i == 0, 1.0 / rate, SIZE, if by_mouse { turn.to_radians() } else { 0.0 });
                if i < 5 {
                    continue;
                }
                match l.plan {
                    // Never further than a two hundredth of the width, nor for longer than half of the time it is shown.
                    Some(p) if by_mouse => {
                        let half = way(&at([0.0; 3], 0.0).since(&at([0.0; 3], -turn / 2.0)).unwrap(), [0.5, 0.5, 0.0]).unwrap()[0].abs() * SIZE.0 as f32;
                        assert!(blur(&p, [0.5, 0.5, 0.0]) < half.min(12.8) * 1.05 + 0.1, "{rate}, {degrees}: {} of {half}", blur(&p, [0.5, 0.5, 0.0]));
                    }
                    p => assert!(!by_mouse && p.is_none(), "{rate}, {degrees}"),
                }
            }
        }
    }
    #[test]
    fn a_leap_between_two_frames_is_shared_out() {
        // At 100 frames a second with a picture between: each of the two has half of the leap, and no more of a blur than the leap itself.
        let mut l = Line::default();
        for i in 0..10 {
            l.seen(Some(&at([i as f64 * 2.0 + if i == 9 { 44.0 } else { 0.0 }, 0.0, 200.0], 0.0)), i == 0, 0.01, SIZE, 0.0);
        }
        let (a, b) = (at([16.0, 0.0, 200.0], 0.0), at([62.0, 0.0, 200.0], 0.0));
        let half = a.toward(&b, 0.5);
        let p = l.between(&Between { from: &half, part: 0.5, before: &a, past: 1.0 }, SIZE).unwrap();
        // (23 cm in this picture, which stands for 5 ms; 1.16 frames before it, at the usual 2 cm.)
        let real = half.since(&at([16.0 - 2.32, 0.0, 200.0], 0.0)).unwrap();
        let spot = [0.05, 0.05, 10.0 / 1200.0];
        let (x, y) = (way(&p.span, spot).unwrap(), way(&real, spot).unwrap());
        assert!((x[0] / y[0] - 1.0).abs() < 0.02 && (p.part - 0.005 / 0.0166).abs() < 1e-4, "{x:?} {y:?} {}", p.part);
    }
    #[test]
    fn a_cut_begins_anew() {
        let mut l = Line::default();
        for i in 0..20 {
            l.seen(Some(&at([i as f64 * 5.0, 0.0, 200.0], 0.0)), i == 0, 1.0 / 450.0, SIZE, 0.0);
        }
        l.seen(Some(&at([9e4, 0.0, 200.0], 90.0)), true, 1.0 / 450.0, SIZE, 0.0);
        assert!(l.plan.is_none() && l.went.len() == 1);
        l.seen(None, true, 1.0 / 450.0, SIZE, 0.0);
        assert!(l.went.is_empty());
    }
}
