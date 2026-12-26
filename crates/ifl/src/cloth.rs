//! Cloth, hair, straps and all else that hangs on a body, at the console's pace at any frame rate.
//!
//! The engine has a small cloth of its own (0x14d9e0, once a frame for each body it poses): points that go on as they went, their weight, and then a few turns in which all that holds
//! them together is put right: links, chains, the bodies they rest on, how far each may stray from where the skin has it. One step of that is 0x14f0a0, and ours is in its place.
//!
//! The engine takes one step a frame. Speeds, weight and damping follow how long the frame lasted. What holds the cloth together doesn't: each step pulls links back by the same part,
//! however short it is. With eight times as many steps a coat is eight times as stiff and settles eight times as fast, or, where stiffness is what slows it down, swings on far longer.
//! And the points' speed is carried over from frame to frame by how long both were, but by a quarter at least and four times at most: where a frame of 2 ms follows one of 40, the
//! cloth flew on five times too fast.
//!
//! So a cloth takes the console's steps here, one every sixtieth of a second, whatever the frame rate. In between, each frame works out the step under way from where the last whole one
//! left off, and shows as much of the way there as has gone by. What drives the cloth is the body of that very frame: the skin, the bodies it rests on and the way the whole figure goes
//! are taken further, to where they will be when the step ends if they go on like this. So nothing lags behind the body, a cloth at rest stands still, and at the end of each step it is
//! where the console would have it. A frame costs one step, as before (two at 30 frames a second).
//!
//! (The way of another port of the author's, `crates/runtime/src/cloth.rs`, which does the same for Havok's cloth; the author's own work. The solver is written anew after this game's code.)

use host::{for_game, ours};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Mutex, RwLock};

/// A step of the console's in seconds of real time: at its best, 60 frames a second, which a PS4 has in small places and a PS4 Pro nearly always. (At 30 to 49, a PS4's in the city, some of the
/// game's cloth trembles by itself while who wears it stands still, 60 cm/s at 30, 23 at 40, 0.5 at 60: a test run.) While the game's time goes slower than that, a step has less of it:
/// on the console too.
const STEP: f32 = 1.0 / 60.0;
/// The cloth's weight (0xb968f0), in centimetres.
const WEIGHT: f32 = -1500.0;
/// How long the frame lasted before the game's clock made its time slower or faster (`docs/ENGINE.md`, Time).
const FRAME: u32 = 0xf297a0;

/// Three numbers, as the engine keeps them; the fourth means nothing.
type Place = [f32; 4];
fn add(a: Place, b: Place) -> Place {
    std::array::from_fn(|k| a[k] + b[k])
}
fn sub(a: Place, b: Place) -> Place {
    std::array::from_fn(|k| a[k] - b[k])
}
fn times(a: Place, n: f32) -> Place {
    std::array::from_fn(|k| a[k] * n)
}
fn dot(a: Place, b: Place) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn fine(a: &Place) -> bool {
    (a[0] + a[1] + a[2]).is_finite()
}

/// What a cloth is made of (0x60 bytes, out of the game's packages).
#[repr(C)]
pub struct Made {
    damping: f32,
    /// How much of the figure's own way its points go along with.
    carried: f32,
    turns: i32,
    _a: i32,
    points: *const Point,
    n: i32,
    _b: i32,
    links: *const Links,
    link_sets: i32,
    _c: i32,
    chains: *const Chain,
    chain_count: i32,
    _d: i32,
    bodies: usize,
    body_count: i32,
    _e: i32,
    bones: usize,
    bone_count: i32,
    _f: i32,
}
#[repr(C)]
struct Point {
    place: Place,
    /// How far it may stray from where the skin has it. How easily it is moved (0: held).
    free: f32,
    light: f32,
    bones: [i16; 4],
    shares: [f32; 4],
}
#[repr(C)]
struct Links {
    list: *const Link,
    n: i32,
    _a: i32,
    /// How much of what a link is too long or too short is taken back in a whole step.
    stiff: f32,
    _b: i32,
}
#[repr(C)]
struct Link {
    a: i16,
    b: i16,
    long: f32,
}
#[repr(C)]
struct Chain {
    points: *const i16,
    long: *const f32,
    n: i32,
    stiff: f32,
}
/// A body that cloth rests on: a ball of radius 1 put into the world by `m`, the way back, and that way there and back again for directions.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Body {
    m: [Place; 4],
    back: [Place; 4],
    away: [Place; 4],
}
/// A cloth on a figure (0x40 bytes).
#[repr(C)]
pub struct Hung {
    before: *mut Place,
    now: *mut Place,
    root_before: Place,
    root_now: Place,
    /// How long its last step was; 1 right after it was put where the skin has it.
    last: f32,
    anew: u8,
    _a: [u8; 3],
    /// A script's own numbers instead of the cloth's, if above 0.
    carried: f32,
    turns: i32,
}
const _: () = assert!(size_of::<Made>() == 0x60 && size_of::<Point>() == 0x30 && size_of::<Links>() == 0x18 && size_of::<Chain>() == 0x18 && size_of::<Body>() == 0xc0 && size_of::<Hung>() == 0x40);

/// (No list at all where the engine has none.)
unsafe fn list<'a, T>(p: *const T, n: i32) -> &'a [T] {
    if p.is_null() || n <= 0 { &[] } else { unsafe { std::slice::from_raw_parts(p, n as usize) } }
}

/// What a step begins from: where the points are and were a step before, the figure's place then and then, and how long that step was.
#[derive(Default, Clone)]
struct State {
    at: Vec<Place>,
    before: Vec<Place>,
    root: Place,
    root_before: Place,
    lasted: f32,
}
/// What drives it: the figure's place, where the skin has each point, the bodies it rests on.
#[derive(Default, Clone)]
struct Drive {
    root: Place,
    skin: Vec<Place>,
    bodies: Vec<Body>,
}
/// Room for a step: the points in columns, so that eight are worked on at once, where the skin has them, how far they may stray and how easily each moves; and a chain's numbers.
#[derive(Default)]
struct Room {
    x: [Vec<f32>; 3],
    skin: [Vec<f32>; 3],
    free: Vec<f32>,
    light: Vec<f32>,
    ways: Vec<Place>,
    y: Vec<f32>,
    c: Vec<f32>,
    /// Which eights of points each body may meet: where its own begin in `near` (and the last one's end), found when the points were at `then`.
    begins: Vec<u32>,
    near: Vec<u16>,
    then: [Vec<f32>; 3],
    /// How often that was looked for (for tests).
    looked: u32,
}
/// So many points at once.
const WIDE: usize = 8;
/// Bodies near a point are those it could meet within so many centimetres. (Of the 38 Fetch's cloth rests on each of its points is near two or three, and it looked at all of them twelve times a
/// step: more than half of what a step costs.)
const NEAR: f32 = 3.0;
impl Room {
    /// `n` points in columns, filled up to whole eights by some that are nowhere.
    fn lay_out(&mut self, points: &[Point], skin: &[Place]) {
        let n = points.len().next_multiple_of(WIDE);
        for (k, (x, s)) in self.x.iter_mut().zip(&mut self.skin).enumerate() {
            (x.clear(), s.clear());
            x.resize(n, f32::INFINITY);
            s.extend(skin.iter().map(|p| p[k]));
            s.resize(n, 0.0);
        }
        (self.free.clear(), self.light.clear());
        self.free.extend(points.iter().map(|p| p.free));
        self.free.resize(n, f32::INFINITY);
        self.light.extend(points.iter().map(|p| p.light));
    }
    fn at(&self, i: usize) -> Place {
        [self.x[0][i], self.x[1][i], self.x[2][i], 0.0]
    }
    fn put(&mut self, i: usize, p: Place) {
        (self.x[0][i], self.x[1][i], self.x[2][i]) = (p[0], p[1], p[2]);
    }
    /// All heavier by so much; then none further from where the skin has it than it may be.
    #[inline(always)]
    fn keep_near(&mut self, weight: f32) {
        let ([x, y, z], [sx, sy, sz]) = (&mut self.x, &self.skin);
        let l = x.chunks_exact_mut(WIDE).zip(y.chunks_exact_mut(WIDE)).zip(z.chunks_exact_mut(WIDE));
        let r = sx.chunks_exact(WIDE).zip(sy.chunks_exact(WIDE)).zip(sz.chunks_exact(WIDE)).zip(self.free.chunks_exact(WIDE));
        for (((x, y), z), (((sx, sy), sz), free)) in l.zip(r) {
            for i in 0..WIDE {
                z[i] += weight;
                let (a, b, c) = (x[i] - sx[i], y[i] - sy[i], z[i] - sz[i]);
                let far = a * a + b * b + c * c;
                let out = far > free[i] * free[i];
                let part = free[i] / far.sqrt();
                x[i] = if out { sx[i] + a * part } else { x[i] };
                y[i] = if out { sy[i] + b * part } else { y[i] };
                z[i] = if out { sz[i] + c * part } else { z[i] };
            }
        }
    }
    /// Which of these eight points lie less than so many of its own radii (squared) from a body's middle.
    #[inline(always)]
    fn within(&self, b: &Body, from: usize, far: f32) -> u32 {
        let m = &b.back;
        let [x, y, z] = [0, 1, 2].map(|k| <&[f32; WIDE]>::try_from(&self.x[k][from..from + WIDE]).unwrap());
        let mut deep = [0.0f32; WIDE];
        for i in 0..WIDE {
            let l: [f32; 3] = std::array::from_fn(|k| m[0][k] * x[i] + m[1][k] * y[i] + m[2][k] * z[i] + m[3][k]);
            deep[i] = l[0] * l[0] + l[1] * l[1] + l[2] * l[2];
        }
        let mut inside = 0u32;
        for (i, d) in deep.iter().enumerate() {
            inside |= ((*d < far) as u32) << i;
        }
        inside
    }
    /// None of these eight inside a body. Whether one was put further from where it was when the bodies near it were found than those hold for.
    #[inline(always)]
    fn push_out(&mut self, b: &Body, from: usize) -> bool {
        let mut inside = self.within(b, from, 1.0);
        let mut strays = false;
        while inside != 0 {
            let i = from + inside.trailing_zeros() as usize;
            inside &= inside - 1;
            let mut p = self.at(i);
            b.push_out(&mut p);
            self.put(i, p);
            let d = sub(p, [self.then[0][i], self.then[1][i], self.then[2][i], 0.0]);
            strays |= !(dot(d, d) <= NEAR * NEAR);
        }
        strays
    }
    /// Which eights each body may meet as long as no point goes further than `NEAR` from where it is now. (In a body's own measure a way is at most as many times as long as all of its way back
    /// into it taken together.)
    #[inline(always)]
    fn look_round(&mut self, bodies: &[Body]) {
        for (t, x) in self.then.iter_mut().zip(&self.x) {
            t.clone_from(x);
        }
        self.looked += 1;
        (self.begins.clear(), self.near.clear());
        for b in bodies {
            self.begins.push(self.near.len() as u32);
            let long = b.back[..3].iter().map(|r| dot(*r, *r)).sum::<f32>().sqrt();
            // (A little more, for the rounding.)
            let far = (1.001 + NEAR * 1.001 * long).powi(2);
            for from in (0..self.x[0].len()).step_by(WIDE) {
                // (What is no number is near.)
                if self.within(b, from, far) != 0 || !far.is_finite() {
                    self.near.push((from / WIDE) as u16);
                }
            }
        }
        self.begins.push(self.near.len() as u32);
    }
    /// Whether a point is further than `NEAR` from where it was at the last `look_round`.
    #[inline(always)]
    fn strays(&self) -> bool {
        let ([x, y, z], [a, b, c]) = (&self.x, &self.then);
        let l = x.chunks_exact(WIDE).zip(y.chunks_exact(WIDE)).zip(z.chunks_exact(WIDE));
        let r = a.chunks_exact(WIDE).zip(b.chunks_exact(WIDE)).zip(c.chunks_exact(WIDE));
        let mut out = false;
        for (((x, y), z), ((a, b), c)) in l.zip(r) {
            let mut near = true;
            for i in 0..WIDE {
                let (a, b, c) = (x[i] - a[i], y[i] - b[i], z[i] - c[i]);
                // (Those that are nowhere, at the end, stay there.)
                near &= a * a + b * b + c * c <= NEAR * NEAR || x[i] == f32::INFINITY;
            }
            out |= !near;
        }
        out
    }
    /// No point inside a body, one body after the other: each looks at the eights near it alone, which leaves out nothing it could meet.
    #[inline(always)]
    fn push_all_out(&mut self, bodies: &[Body], known: &mut bool) {
        if !*known || self.strays() {
            self.look_round(bodies);
            *known = true;
        }
        for (k, b) in bodies.iter().enumerate() {
            if *known {
                for n in self.begins[k]..self.begins[k + 1] {
                    let from = self.near[n as usize] as usize * WIDE;
                    *known &= !self.push_out(b, from);
                }
            } else {
                // (One was put far away: the rest of the bodies look at all.)
                for from in (0..self.x[0].len()).step_by(WIDE) {
                    self.push_out(b, from);
                }
            }
        }
    }
    /// The turns of a step (0x14f0a0): what holds the cloth together, one after the other.
    #[inline(always)]
    fn turns(&mut self, turns: i32, weight: f32, made: &Made, bodies: &[Body]) {
        // SAFETY: the engine's own record of the cloth; its lists stay as long as the figure does.
        let (links, chains) = unsafe { (list(made.links, made.link_sets), list(made.chains, made.chain_count)) };
        let mut known = false;
        for turn in 0..turns {
            // (Its weight comes in over the first four turns, for the whole step.)
            self.keep_near(if turn < 4 { weight } else { 0.0 });
            for set in links {
                let part = 1.0 - (1.0 - set.stiff).powf(1.0 / turns as f32);
                // SAFETY: as above.
                for l in unsafe { list(set.list, set.n) } {
                    let (a, b) = (l.a as usize, l.b as usize);
                    let (pa, pb) = (self.at(a), self.at(b));
                    let d = sub(pb, pa);
                    let far = dot(d, d);
                    let long = far.sqrt();
                    let way = if far > 1e-30 { times(d, 1.0 / long) } else { [0.0, 1.0, 0.0, 0.0] };
                    let (u, v) = (self.light[a], self.light[b]);
                    let pull = times(way, part * (long - l.long) / (u + v));
                    self.put(a, add(pa, times(pull, u)));
                    self.put(b, sub(pb, times(pull, v)));
                }
            }
            for c in chains {
                // SAFETY: as above: one length fewer than points.
                let (order, long) = unsafe { (list(c.points, c.n), list(c.long, c.n - 1)) };
                self.straighten(order, long, c.stiff);
            }
            self.push_all_out(bodies, &mut known);
        }
        self.keep_near(0.0);
        TOLD[1].fetch_add(std::mem::take(&mut self.looked) as u64, Relaxed);
        TOLD[2].fetch_add(self.near.len() as u64, Relaxed);
        TOLD[3].fetch_add((bodies.len() * self.x[0].len().div_ceil(WIDE)) as u64, Relaxed);
    }
    /// The same with the processor's wide registers, which the game's own code can't do without either.
    #[cfg(target_arch = "x86_64")]
    #[target_feature(enable = "avx")]
    unsafe fn turns_wide(&mut self, turns: i32, weight: f32, made: &Made, bodies: &[Body]) {
        self.turns(turns, weight, made, bodies);
    }
}

/// Steps, how often bodies near were looked for in them, how many pairs of a body and eight points there were of all, nanoseconds, since last asked.
static TOLD: [std::sync::atomic::AtomicU64; 5] = [const { std::sync::atomic::AtomicU64::new(0) }; 5];
/// For the log.
pub fn told() -> Option<String> {
    let [n, looked, near, all, took] = TOLD.each_ref().map(|t| t.swap(0, Relaxed) as f64);
    (n > 0.0).then(|| format!("  cloth: {n:.0} steps of {:.0} us, bodies near looked for {:.1} times a step, {:.0} pairs of a body and eight points of {:.0}", took / n / 1e3, looked / n, near / n, all / n))
}

impl State {
    /// One step of `t` seconds (0x14f0a0), its points into `new`.
    fn step(&self, t: f32, made: &Made, hung: &Hung, drive: &Drive, new: &mut Vec<Place>, room: &mut Room) {
        let began = std::time::Instant::now();
        // SAFETY: the engine's own record of the cloth; its lists stay as long as the figure does.
        let points = unsafe { list(made.points, made.n) };
        let carried = if hung.carried > 0.0 { hung.carried } else { made.carried };
        let turns = if hung.turns > 0 { hung.turns } else { made.turns };
        let goes = if t > 0.0 && self.lasted > 0.0 { (t / self.lasted).clamp(0.25, 4.0) } else { 0.0 };
        let (on, went) = (times(sub(drive.root, self.root), carried), times(sub(self.root, self.root_before), carried));
        room.lay_out(points, &drive.skin);
        for (i, ((p, &at), &before)) in points.iter().zip(&self.at).zip(&self.before).enumerate() {
            let kept = (1.0 - t * made.damping * p.light) * goes;
            room.put(i, add(add(at, on), times(sub(sub(at, before), went), kept)));
        }
        let weight = WEIGHT * t * t / turns.clamp(1, 4) as f32;
        #[cfg(target_arch = "x86_64")]
        if std::arch::is_x86_feature_detected!("avx") {
            // SAFETY: just asked for.
            unsafe { room.turns_wide(turns, weight, made, &drive.bodies) };
        } else {
            room.turns(turns, weight, made, &drive.bodies);
        }
        #[cfg(not(target_arch = "x86_64"))]
        room.turns(turns, weight, made, &drive.bodies);
        new.clear();
        new.extend((0..points.len()).map(|i| room.at(i)).zip(&drive.skin).map(|(p, &skin)| if fine(&p) { p } else { skin }));
        TOLD[0].fetch_add(1, Relaxed);
        TOLD[4].fetch_add(began.elapsed().as_nanos() as u64, Relaxed);
    }
}

impl Room {
    /// All lengths of a chain put right at once (0x14d610): how hard each link must pull so that all are right together.
    #[inline(always)]
    fn straighten(&mut self, order: &[i16], long: &[f32], stiff: f32) {
        if order.len() < 2 {
            return;
        }
        (self.ways.clear(), self.y.clear(), self.c.clear());
        let (mut d, mut last, mut light) = (0.0, self.at(order[0] as usize), self.light[order[0] as usize]);
        for (i, &long) in long.iter().enumerate() {
            let next = order[i + 1] as usize;
            let (p, l) = (self.at(next), self.light[next]);
            let between = sub(p, last);
            let far = dot(between, between);
            let is = far.sqrt();
            let way = if far > 1e-30 { times(between, 1.0 / is) } else { [0.0, 0.0, 1.0, 0.0] };
            let (both, wrong) = (light + l, is - long);
            if i == 0 {
                d = 1.0 / both;
                self.y.push(wrong * d);
            } else {
                let turns = -light * dot(self.ways[i - 1], way);
                let c = turns * d;
                self.c.push(c);
                d = 1.0 / (both - turns * c);
                self.y.push((wrong - turns * self.y[i - 1]) * d);
            }
            self.ways.push(way);
            (last, light) = (p, l);
        }
        for i in (0..self.c.len()).rev() {
            self.y[i] -= self.y[i + 1] * self.c[i];
        }
        for i in 0..self.ways.len() {
            let (way, pull) = (self.ways[i], self.y[i] * stiff);
            let (a, b) = (order[i] as usize, order[i + 1] as usize);
            self.put(a, add(self.at(a), times(way, pull * self.light[a])));
            self.put(b, sub(self.at(b), times(way, pull * self.light[b])));
        }
    }
}

impl Body {
    /// A point inside is put onto the surface, straight away from it as the world has it.
    fn push_out(&self, p: &mut Place) {
        let through = |m: &[Place; 4], v: Place| add(add(times(m[0], v[0]), times(m[1], v[1])), times(m[2], v[2]));
        let mut l = add(through(&self.back, *p), self.back[3]);
        let deep = dot(l, l);
        if deep < 1.0 {
            let away = through(&self.away, l);
            let long = dot(away, away);
            let away = if long > 1e-30 { times(away, 1.0 / long.sqrt()) } else { [0.0; 4] };
            let (a, b) = (dot(away, away), dot(l, away));
            let d = (b * b - a * (deep - 1.0)).max(0.0).sqrt();
            l = add(l, times(away, (d - b) / a.max(1e-30)));
            *p = add(through(&self.m, l), self.m[3]);
        }
    }
    /// The body put into the world by `m`.
    fn of(m: [Place; 4]) -> Body {
        let cross = |u: Place, v: Place| [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0], 0.0];
        let (x, y, z) = (cross(m[1], m[2]), cross(m[2], m[0]), cross(m[0], m[1]));
        let one = 1.0 / dot(m[0], x);
        let mut back: [Place; 4] = std::array::from_fn(|k| if k < 3 { [x[k] * one, y[k] * one, z[k] * one, 0.0] } else { [0.0; 4] });
        back[3] = times(add(add(times(back[0], m[3][0]), times(back[1], m[3][1])), times(back[2], m[3][2])), -1.0);
        let away = std::array::from_fn(|k| if k < 3 { add(add(times(back[0], back[0][k]), times(back[1], back[1][k])), times(back[2], back[2][k])) } else { [0.0; 4] });
        Body { m, back, away }
    }
    /// Where it will be if it goes on `on` times as far as it has come since `was`: as big as it is.
    fn further(&self, was: &Body, on: f32) -> Body {
        let mut m = self.m;
        for (k, (v, w)) in m.iter_mut().zip(&was.m).enumerate() {
            let end = add(*v, times(sub(*v, *w), on));
            let (is, will) = (dot(*v, *v), dot(end, end));
            *v = if k < 3 && will > 1e-12 { times(end, (is / will).sqrt()) } else { end };
        }
        Body::of(m)
    }
}
impl Drive {
    /// Where all that drives the cloth will be when the step ends: `on` times as much further as it has come since it began (`was`).
    fn further(&self, was: &Drive, on: f32, end: &mut Drive) {
        let go = |now: Place, was: Place| add(now, times(sub(now, was), on));
        end.root = go(self.root, was.root);
        end.skin.clear();
        end.skin.extend(self.skin.iter().zip(&was.skin).map(|(&now, &was)| go(now, was)));
        end.bodies.clear();
        end.bodies.extend(self.bodies.iter().zip(&was.bodies).map(|(now, was)| now.further(was, on)));
    }
    /// How far the skin's points have come since, on the mean.
    fn come(&self, was: &Drive) -> f32 {
        let far = |(a, b): (&Place, &Place)| dot(sub(*a, *b), sub(*a, *b)).sqrt();
        self.skin.iter().zip(&was.skin).map(far).sum::<f32>() / self.skin.len().max(1) as f32
    }
}

/// So much of a step is taken as gone where the figure has come so far (`come`) since it began, after a step of `way`: the time's share, but never so little that it would go more than twice as
/// far as in the last step and ten metres a second more. What drives a cloth is stretched to the step's end by it: where something holds the PC up, a frame of a
/// thousandth of a second follows one of a twentieth, and the way it shows was not gone in that thousandth. (another port: stretched thirty times it tore a skirt apart.)
fn gone(share: f32, come: f32, way: f32) -> f32 {
    share.max((come / (2.0 * way + 1000.0 * STEP)).min(1.0)).max(0.02)
}

/// A cloth between two steps: what the last whole one left, what drove it then, and how long ago that was, by the clock on the wall and by the game's.
#[derive(Default)]
struct Cloth {
    is: State,
    was: Drive,
    real: f32,
    game: f32,
    /// How far the figure went in the last whole step.
    way: f32,
    /// Steps still to come of the five it takes to settle, all in the frame it was put on.
    settle: u32,
    known: bool,
    /// The frame it was stepped in last.
    frame: u32,
    // (Room, kept from frame to frame.)
    now: Drive,
    end: Drive,
    new: Vec<Place>,
    room: Room,
}
/// Where a frame ends in the step under way, `real` seconds after that began: the step ended before (its end lies inside the frame), it ends with this frame (no other frame is nearer, or it is
/// near enough), or it goes on.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Ends {
    Before,
    Now,
    Later,
}
fn ends(frame: f32, real: f32) -> Ends {
    let near = (frame / 2.0).clamp(0.0, STEP / 8.0);
    match real - STEP {
        d if d > near => Ends::Before,
        d if d >= -near => Ends::Now,
        _ => Ends::Later,
    }
}

impl Cloth {
    /// A step of `t` seconds towards `end`, and what comes after begins where it ends.
    fn go(&mut self, t: f32, made: &Made, hung: &Hung) {
        self.is.step(t, made, hung, &self.end, &mut self.new, &mut self.room);
        std::mem::swap(&mut self.was, &mut self.end);
        std::mem::swap(&mut self.is.before, &mut self.is.at);
        std::mem::swap(&mut self.is.at, &mut self.new);
        (self.is.root_before, self.is.root, self.is.lasted) = (self.is.root, self.was.root, t);
    }
    /// A frame: `game` seconds of the game's, which took `frame`. Where its points are to be seen in it.
    fn frame(&mut self, game: f32, frame: f32, made: &Made, hung: &Hung) -> &[Place] {
        // (Longer than so many steps: as if it had been that long.)
        self.real = (self.real + frame.max(0.0)).min(8.0 * STEP);
        self.game += game;
        // Steps that ended inside this frame, each with the body where it was then.
        while ends(frame, self.real) == Ends::Before {
            let part = STEP / self.real;
            let long = self.game * part;
            self.way = self.now.come(&self.was) * part;
            self.now.further(&self.was, part - 1.0, &mut self.end);
            self.go(long, made, hung);
            (self.real, self.game) = (self.real - STEP, self.game - long);
        }
        // The step under way: to where its end will be, and of that as much as is gone.
        let come = self.now.come(&self.was);
        let share = gone(self.real / STEP, if come.is_finite() { come } else { 0.0 }, self.way);
        self.now.further(&self.was, 1.0 / share - 1.0, &mut self.end);
        let long = (self.game + if frame > 0.0 { game / frame * (STEP - self.real) } else { 0.0 }).max(0.0);
        let shown = |from: &[Place], to: &mut [Place]| to.iter_mut().zip(from).for_each(|(p, &a)| *p = add(a, times(sub(*p, a), share)));
        if ends(frame, self.real) == Ends::Now {
            self.go(long, made, hung);
            (self.real, self.game, self.way) = (self.real - STEP, self.game - long, come / share);
            self.new.clone_from(&self.is.at);
            shown(&self.is.before, &mut self.new);
        } else {
            self.is.step(long, made, hung, &self.end, &mut self.new, &mut self.room);
            shown(&self.is.at, &mut self.new);
        }
        &self.new
    }
    /// A whole step from what stands in the game's own memory, as the engine would do it.
    fn whole(&mut self, t: f32, made: &Made, hung: &Hung) -> &[Place] {
        // SAFETY: the engine's two lists, one place for each point.
        let (before, at) = unsafe { (list(hung.before, made.n), list(hung.now, made.n)) };
        let is = &mut self.is;
        (is.before.clear(), is.at.clear());
        (is.before.extend_from_slice(before), is.at.extend_from_slice(at));
        (is.root_before, is.root, is.lasted) = (hung.root_before, hung.root_now, hung.last);
        is.step(t, made, hung, &self.now, &mut self.new, &mut self.room);
        std::mem::swap(&mut is.before, &mut is.at);
        is.at.clear();
        is.at.extend_from_slice(&self.new);
        (is.root_before, is.root, is.lasted) = (is.root, self.now.root, t);
        std::mem::swap(&mut self.was, &mut self.now);
        (self.real, self.game, self.way, self.known) = (0.0, 0.0, 0.0, true);
        &self.new
    }
}

static CLOTHS: RwLock<Option<HashMap<usize, Arc<Mutex<Cloth>>>>> = RwLock::new(None);
fn cloth(at: usize) -> Arc<Mutex<Cloth>> {
    if let Some(c) = CLOTHS.read().unwrap().as_ref().and_then(|all| all.get(&at)) {
        return c.clone();
    }
    CLOTHS.write().unwrap().get_or_insert_default().entry(at).or_default().clone()
}
/// The end of a frame: cloths that weren't stepped for long are forgotten now and then. (One that comes back begins from what stands in the game's memory.)
pub fn frame() {
    let now = crate::display::frames() as u32;
    if now.is_multiple_of(1024)
        && let Some(all) = CLOTHS.write().unwrap().as_mut()
    {
        all.retain(|_, c| c.try_lock().is_ok_and(|c| now.wrapping_sub(c.frame) < 1024));
    }
}

/// (For tests: `cloth steps`, 0; `cloth own`, 1: the engine's own step, one a frame; `cloth check`, 2: that, and how far ours is from it.)
static HOW: AtomicU32 = AtomicU32::new(0);

for_game! {
    /// A frame's step of a cloth. `t`: the frame's time for the figure; the seven at the end: room for the engine's own way with chains.
    #[allow(clippy::too_many_arguments)]
    fn step(t: f32, hung: *mut Hung, root: *const [Place; 4], made: *const Made, skin: *const Place, bodies: *const Body,
            a: usize, b: usize, c: usize, d: usize, e: usize, f: usize, g: usize) -> *mut Place {
        // SAFETY: the engine's records of this cloth, which this thread alone works on; its lists have the lengths the record says.
        unsafe {
            let _s = sys::spans::span("cloth", (*made).n as u64);
            let how = HOW.load(Relaxed);
            let first = (*hung).last == 1.0;
            let own = || own::step()(t, hung, root, made, skin, bodies, a, b, c, d, e, f, g);
            if how == 1 {
                let at = own();
                look::note(&*made, hung as usize, t, list(at, (*made).n), list(skin, (*made).n), first);
                return at;
            }
            let state = cloth(hung as usize);
            let mut state = state.lock().unwrap();
            let c = &mut *state;
            c.frame = crate::display::frames() as u32;
            c.now.root = (*root)[3];
            (c.now.skin.clear(), c.now.bodies.clear());
            c.now.skin.extend_from_slice(list(skin, (*made).n));
            c.now.bodies.extend_from_slice(list(bodies, (*made).body_count));
            if how == 2 {
                let ours = c.whole(t, &*made, &*hung).to_vec();
                c.known = false;
                let at = own();
                look::differs(&ours, list(at, (*made).n));
                return at;
            }
            let real = *(host::at(FRAME) as *const f32);
            // Put where the skin has it: the engine asks for five steps at once, and takes away the speed they leave.
            if first {
                c.settle = 5;
            }
            // (Each leaves the points to be seen in `new`.)
            if c.settle > 0 {
                c.settle -= 1;
                c.whole(if real > 0.0 { t / real * STEP } else { t }, &*made, &*hung);
                if c.settle == 0 {
                    c.is.before.clone_from(&c.is.at);
                    c.is.root_before = c.is.root;
                }
            } else if !c.known || c.is.at.len() != c.now.skin.len() || c.was.bodies.len() != c.now.bodies.len() {
                c.whole(t, &*made, &*hung);
            } else {
                c.frame(t, real, &*made, &*hung);
            }
            let (new, hung) = (&c.new, &mut *hung);
            let at = hung.before;
            std::ptr::copy_nonoverlapping(new.as_ptr(), at, new.len());
            (hung.before, hung.now) = (hung.now, at);
            (hung.root_before, hung.root_now, hung.last) = (hung.root_now, (*root)[3], t);
            look::note(&*made, hung as *const _ as usize, t, new, list(skin, (*made).n), first);
            look::beside(c, hung, &*made, t, real, first || c.settle > 0);
            at
        }
    }
}
ours! {
    step(also): 0x14f0a0, fn(f32, *mut Hung, *const [Place; 4], *const Made, *const Place, *const Body, usize, usize, usize, usize, usize, usize, usize) -> *mut Place, step;
}

/// For development: films of every point, and whose step it is.
pub mod look {
    use super::*;
    use std::sync::atomic::AtomicBool;

    static FILMING: AtomicBool = AtomicBool::new(false);
    /// What was filmed; how near to the hero a cloth must be (centimetres).
    static FILM: Mutex<Vec<u8>> = Mutex::new(Vec::new());
    static NEAR: AtomicU32 = AtomicU32::new(0);
    /// The cloths' own lists, once each: by the record's address.
    static MADE: Mutex<Option<HashMap<usize, String>>> = Mutex::new(None);
    /// How far ours lay from the engine's own at most, their mean over how many points, and how many lay further than a tenth of a millimetre.
    static APART: Mutex<(f64, f64, u64, u64)> = Mutex::new((0.0, 0.0, 0, 0));

    /// The same cloth, moved by the same body, as the console has it at sixty frames a second and as the engine has it at the frames there are; and how far ours and that one are from the
    /// console's, step by step. (`cloth beside`, then `cloth say`.)
    #[derive(Default)]
    struct Beside {
        console: State,
        own: State,
        was: Drive,
        since: f32,
        ours: Vec<Place>,
        engine: Vec<Place>,
        kind: String,
        /// How often, how far ours and the engine's were from the console's, how far the console's swung (squares, summed over the free points), and its middle.
        n: u32,
        off: [f64; 2],
        far: [f64; 2],
        swing: f64,
        mean: Vec<[f64; 3]>,
        /// The way they went beside the skin from one step to the next: the console's, ours, the engine's.
        way: [f64; 3],
        last: [Vec<Place>; 3],
        frame: u32,
    }
    static BESIDE: AtomicBool = AtomicBool::new(false);
    static SIDES: Mutex<Option<HashMap<usize, Beside>>> = Mutex::new(None);
    pub(super) fn beside(c: &Cloth, hung: &Hung, made: &Made, t: f32, real: f32, first: bool) {
        if !BESIDE.load(Relaxed) || real <= 0.0 {
            return;
        }
        // SAFETY: the engine's own record.
        let points = unsafe { list(made.points, made.n) };
        let mut sides = SIDES.lock().unwrap();
        let b = sides.get_or_insert_default().entry(hung as *const Hung as usize).or_default();
        let now = Drive { root: hung.root_now, skin: c.now.skin.clone(), bodies: c.now.bodies.clone() };
        let beside_skin = |p: &[Place], skin: &[Place]| -> Vec<Place> { p.iter().zip(skin).map(|(&p, &s)| sub(p, s)).collect() };
        let frame = crate::display::frames() as u32;
        if first || now.skin.is_empty() || b.was.skin.len() != now.skin.len() || b.was.bodies.len() != now.bodies.len() || frame.wrapping_sub(b.frame) > 1 {
            // (Both begin where ours is.)
            b.console = State { at: c.new.clone(), before: c.new.clone(), root: now.root, root_before: now.root, lasted: STEP };
            b.own = b.console.clone();
            (b.ours, b.engine, b.since) = (beside_skin(&c.new, &now.skin), beside_skin(&c.new, &now.skin), 0.0);
            (b.last, b.was, b.frame) = (Default::default(), now, frame);
            if b.kind.is_empty() {
                b.kind = format!("{} points, damping {}, turns {}, {} chains, {} bodies, stray up to {:.0} cm", made.n, made.damping, made.turns, made.chain_count, made.body_count, points.iter().fold(0.0f32, |m, p| m.max(p.free)));
                b.mean = vec![[0.0; 3]; points.len()];
            }
            return;
        }
        b.frame = frame;
        let (mut new, mut room) = (Vec::new(), Room::default());
        let go = |s: &mut State, t: f32, d: &Drive, new: &mut Vec<Place>, room: &mut Room| {
            s.step(t, made, hung, d, new, room);
            std::mem::swap(&mut s.before, &mut s.at);
            s.at.clone_from(new);
            (s.root_before, s.root, s.lasted) = (s.root, d.root, t);
        };
        go(&mut b.own, t, &now, &mut new, &mut room);
        let (ours, engine) = (beside_skin(&c.new, &now.skin), beside_skin(&b.own.at, &now.skin));
        b.since += real;
        while b.since >= STEP {
            // The console's picture falls into this frame: the body where it was then.
            let part = 1.0 - (b.since - STEP) / real;
            let mut then = Drive::default();
            now.further(&b.was, part - 1.0, &mut then);
            go(&mut b.console, t / real * STEP, &then, &mut new, &mut room);
            let console = beside_skin(&b.console.at, &then.skin);
            let between = |a: &[Place], z: &[Place]| -> Vec<Place> { a.iter().zip(z).map(|(&a, &z)| add(a, times(sub(z, a), part))).collect() };
            let all = [console, between(&b.ours, &ours), between(&b.engine, &engine)];
            let free: Vec<usize> = (0..points.len()).filter(|&i| points[i].free > 0.05).collect();
            let d2 = |a: Place| dot(a, a) as f64;
            let k = 1.0 / free.len().max(1) as f64;
            for w in 0..2 {
                let off = free.iter().map(|&i| d2(sub(all[w + 1][i], all[0][i]))).sum::<f64>() * k;
                b.off[w] += off;
                b.far[w] = b.far[w].max(free.iter().map(|&i| d2(sub(all[w + 1][i], all[0][i]))).fold(0.0, f64::max).sqrt());
            }
            b.n += 1;
            for &i in &free {
                for x in 0..3 {
                    let v = all[0][i][x] as f64;
                    let was = b.mean[i][x];
                    b.mean[i][x] += (v - was) / b.n as f64;
                    b.swing += (v - was) * (v - b.mean[i][x]) * k;
                }
            }
            for w in 0..3 {
                if b.last[w].len() == all[w].len() {
                    b.way[w] += free.iter().map(|&i| d2(sub(all[w][i], b.last[w][i])).sqrt()).sum::<f64>() * k;
                }
            }
            b.last = all;
            b.since -= STEP;
        }
        (b.ours, b.engine, b.was) = (ours, engine, now);
    }
    fn say_beside() {
        let Some(sides) = SIDES.lock().unwrap().take() else { return };
        let mut kinds: HashMap<String, Vec<Beside>> = HashMap::new();
        sides.into_values().filter(|b| b.n >= 15).for_each(|b| kinds.entry(b.kind.clone()).or_default().push(b));
        for (kind, l) in kinds {
            let n = l.iter().map(|b| b.n as f64).sum::<f64>();
            let root = |f: &dyn Fn(&Beside) -> f64| (l.iter().map(f).sum::<f64>() / n).sqrt();
            let way = |w: usize| l.iter().map(|b| b.way[w]).sum::<f64>() / n / STEP as f64;
            crate::say!(
                "cloth beside the console's: {} of {kind}: over {:.1} s the console's swings {:.2} cm and goes {:.1} cm/s beside the skin; ours is {:.2} cm off (at most {:.1}) and goes {:.1}; the engine's at this rate {:.2} off (at most {:.1}) and goes {:.1}",
                l.len(), n * STEP as f64 / l.len() as f64, root(&|b| b.swing), way(0), root(&|b| b.off[0]), l.iter().fold(0.0, |m: f64, b| m.max(b.far[0])), way(1), root(&|b| b.off[1]), l.iter().fold(0.0, |m: f64, b| m.max(b.far[1])), way(2)
            );
        }
    }

    /// `own`, `steps`, `check`, `beside`, `film <name> [<cm from the hero>]`, `end <name>`, `say`.
    pub fn told(words: &[String]) -> Result<(), String> {
        match words.first().map(String::as_str) {
            Some("steps") => HOW.store(0, Relaxed),
            Some("own") => HOW.store(1, Relaxed),
            Some("check") => HOW.store(2, Relaxed),
            Some("beside") => {
                *SIDES.lock().unwrap() = None;
                BESIDE.store(true, Relaxed);
            }
            Some("say") if BESIDE.swap(false, Relaxed) => say_beside(),
            Some("film") => {
                NEAR.store(words.get(1).and_then(|w| w.parse().ok()).unwrap_or(200), Relaxed);
                FILM.lock().unwrap().clear();
                *MADE.lock().unwrap() = Some(HashMap::new());
                FILMING.store(true, Relaxed);
            }
            Some("end") => {
                FILMING.store(false, Relaxed);
                let name = words.get(1).ok_or("cloth end <name>")?;
                let film = std::mem::take(&mut *FILM.lock().unwrap());
                let made: Vec<String> = MADE.lock().unwrap().take().unwrap_or_default().into_values().collect();
                let at = |end: &str| crate::places::own().join(format!("{name}.{end}"));
                std::fs::write(at("cloth"), &film).and_then(|()| std::fs::write(at("cloth.txt"), made.join("\n"))).map_err(|e| e.to_string())?;
                crate::say!("cloth: {} MB filmed of {} kinds", film.len() >> 20, made.len());
            }
            Some("say") => {
                let (most, sum, n, off) = std::mem::take(&mut *APART.lock().unwrap());
                crate::say!("cloth: ours lay {most:.5} cm from the engine's own at most, {:.6} on the mean of {n} points, {off} further than 0.01", sum / n.max(1) as f64);
            }
            _ => return Err("cloth own|steps|check|beside|say, film [<cm>], end <name>".into()),
        }
        Ok(())
    }
    pub(super) fn differs(ours: &[Place], own: &[Place]) {
        let mut a = APART.lock().unwrap();
        for (x, y) in ours.iter().zip(own) {
            let d = (dot(sub(*x, *y), sub(*x, *y)) as f64).sqrt();
            a.0 = a.0.max(d);
            a.1 += d;
            a.2 += 1;
            a.3 += (d > 0.01) as u64;
        }
    }
    /// One step of one cloth: when (clock 0), which, how long, its points and where the skin has them.
    pub(super) fn note(made: &Made, hung: usize, t: f32, at: &[Place], skin: &[Place], first: bool) {
        if !FILMING.load(Relaxed) || at.is_empty() {
            return;
        }
        let h = crate::steps::hero();
        if h == 0 {
            return;
        }
        // SAFETY: the hero's place, and the game's clock: a frame's worth of change at most.
        let (hero, clock) = unsafe { (*((h + 0x120) as *const Place), *(host::at(FRAME + 4) as *const i32)) };
        let d = sub(skin[0], hero);
        if dot(d, d).sqrt() > NEAR.load(Relaxed) as f32 {
            return;
        }
        let kind = made as *const Made as usize;
        if let Some(all) = MADE.lock().unwrap().as_mut() {
            all.entry(kind).or_insert_with(|| about(made));
        }
        let mut f = FILM.lock().unwrap();
        f.extend_from_slice(&(kind as u64).to_le_bytes());
        f.extend_from_slice(&(hung as u64).to_le_bytes());
        f.extend_from_slice(&(crate::display::frames() as u32).to_le_bytes());
        f.extend_from_slice(&clock.to_le_bytes());
        f.extend_from_slice(&t.to_le_bytes());
        f.extend_from_slice(&(at.len() as u32 | (first as u32) << 31).to_le_bytes());
        for v in at.iter().chain(skin) {
            v[..3].iter().for_each(|v| f.extend_from_slice(&v.to_le_bytes()));
        }
    }
    /// The record in words, its links by number.
    fn about(made: &Made) -> String {
        // SAFETY: the engine's own record and its lists.
        unsafe {
            let points = list(made.points, made.n);
            let mut s = format!("{:x} points {} turns {} damping {} carried {} bodies {} bones {}", made as *const Made as usize, made.n, made.turns, made.damping, made.carried, made.body_count, made.bone_count);
            s += &format!(" free {}", points.iter().map(|p| format!("{:.2}/{:.3}", p.free, p.light)).collect::<Vec<_>>().join(","));
            for l in list(made.links, made.link_sets) {
                s += &format!(" links {} {}", l.stiff, list(l.list, l.n).iter().map(|l| format!("{}-{}:{:.3}", l.a, l.b, l.long)).collect::<Vec<_>>().join(","));
            }
            for c in list(made.chains, made.chain_count) {
                s += &format!(" chain {} {}", c.stiff, list(c.points, c.n).iter().map(|p| p.to_string()).collect::<Vec<_>>().join("-"));
            }
            s
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A strap of so many points, held at its first, each 10 cm below the last; links between them with that stiffness.
    struct Strap {
        points: Vec<Point>,
        links: Vec<Link>,
        sets: Vec<Links>,
    }
    impl Strap {
        fn new(n: usize, stiff: f32) -> Strap {
            let point = |i: usize| Point { place: [0.0; 4], free: if i == 0 { 0.0 } else { 1000.0 }, light: if i == 0 { 0.0 } else { 1.0 }, bones: [0; 4], shares: [0.0; 4] };
            let links: Vec<Link> = (1..n).map(|i| Link { a: i as i16 - 1, b: i as i16, long: 10.0 }).collect();
            let sets = vec![Links { list: links.as_ptr(), n: links.len() as i32, _a: 0, stiff, _b: 0 }];
            Strap { points: (0..n).map(point).collect(), links, sets }
        }
        fn made(&self) -> Made {
            assert_eq!(self.links.len() + 1, self.points.len());
            Made {
                damping: 0.5, carried: 0.0, turns: 4, _a: 0, points: self.points.as_ptr(), n: self.points.len() as i32, _b: 0, links: self.sets.as_ptr(), link_sets: self.sets.len() as i32, _c: 0,
                chains: std::ptr::null(), chain_count: 0, _d: 0, bodies: 0, body_count: 0, _e: 0, bones: 0, bone_count: 0, _f: 0,
            }
        }
    }
    const NONE: Hung = Hung { before: std::ptr::null_mut(), now: std::ptr::null_mut(), root_before: [0.0; 4], root_now: [0.0; 4], last: 0.0, anew: 0, _a: [0; 3], carried: 0.0, turns: 0 };
    /// Where the body has the points at a time: it stands, goes to the side by a metre and a half within half a second, and stands.
    fn skin(n: usize, t: f32) -> Drive {
        let s = (t / 0.5).clamp(0.0, 1.0);
        let x = 150.0 * s * s * (3.0 - 2.0 * s);
        Drive { root: [x, 0.0, 0.0, 1.0], skin: (0..n).map(|i| [x, 0.0, -10.0 * i as f32, 1.0]).collect(), bodies: Vec::new() }
    }
    /// The last point's place beside the body, at every step of the console's for two seconds, at frames of these lengths in turn; as we have it, or as the engine does.
    fn swings(frames: &[f32], ours: bool) -> Vec<f32> {
        const LONG: usize = (2.0 / STEP) as usize;
        let strap = Strap::new(6, 0.6);
        let made = strap.made();
        let begin = skin(6, 0.0);
        let mut c = Cloth { is: State { at: begin.skin.clone(), before: begin.skin.clone(), root: begin.root, root_before: begin.root, lasted: STEP }, was: begin, known: true, ..Default::default() };
        let (mut t, mut i, mut out, mut last) = (0.0f32, 0, Vec::new(), (0.0f32, 0.0f32));
        while out.len() < LONG {
            let d = frames[i % frames.len()];
            (t, i) = (t + d, i + 1);
            c.now = skin(6, t);
            let x = if ours {
                c.frame(d, d, &made, &NONE)[5][0]
            } else {
                c.is.step(d, &made, &NONE, &c.now, &mut c.new, &mut c.room);
                std::mem::swap(&mut c.is.before, &mut c.is.at);
                c.is.at.clone_from(&c.new);
                (c.is.root_before, c.is.root, c.is.lasted) = (c.is.root, c.now.root, d);
                c.new[5][0]
            } - c.now.skin[5][0];
            // (Between two frames: on the straight line.)
            while out.len() < LONG && t >= (out.len() + 1) as f32 * STEP - 1e-5 {
                let at = (out.len() + 1) as f32 * STEP;
                let s = if t - last.0 > 1e-6 { (at - last.0) / (t - last.0) } else { 1.0 };
                out.push(last.1 + (x - last.1) * s.clamp(0.0, 1.0));
            }
            last = (t, x);
        }
        out
    }
    fn apart(a: &[f32], b: &[f32]) -> f32 {
        (a.iter().zip(b).map(|(a, b)| (a - b) * (a - b)).sum::<f32>() / a.len() as f32).sqrt()
    }
    #[test]
    fn a_strap_swings_as_on_the_console() {
        let console = swings(&[STEP], false);
        let far = console.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(far > 15.0, "it swings: {far}");
        for rate in [30.0f32, 45.0, 60.0, 90.0, 120.0, 144.0, 165.0, 240.0, 450.0] {
            let (ours, own) = (apart(&console, &swings(&[1.0 / rate], true)), apart(&console, &swings(&[1.0 / rate], false)));
            println!("{rate}: ours {ours}, the engine's own {own}, of {far}");
            assert!(ours < far * 0.06, "{rate}: {ours} of {far} (the engine's own {own})");
            if rate >= 120.0 {
                assert!(own > ours * 5.0, "{rate}: the engine's own {own}, ours {ours}");
            }
        }
        // Frames that come as they like.
        for frames in [&[0.002f32, 0.002, 0.03, 0.004][..], &[0.001, 0.05], &[0.004, 0.004, 0.004, 0.021, 0.0015], &[0.05], &[0.022, 0.028]] {
            let (ours, own) = (apart(&console, &swings(frames, true)), apart(&console, &swings(frames, false)));
            println!("{frames:?}: ours {ours}, the engine's own {own}, of {far}");
            assert!(ours < far * 0.06, "{frames:?}: {ours} of {far} (the engine's own {own})");
        }
    }
    #[test]
    fn at_rest_it_stands_still() {
        let strap = Strap::new(5, 0.4);
        let made = strap.made();
        let begin = skin(5, 0.0);
        let mut c = Cloth { is: State { at: begin.skin.clone(), before: begin.skin.clone(), root: begin.root, root_before: begin.root, lasted: STEP }, was: begin.clone(), known: true, ..Default::default() };
        let mut last = Vec::new();
        for i in 0..4000 {
            c.now = begin.clone();
            let p = c.frame(1.0 / 240.0, 1.0 / 240.0, &made, &NONE).to_vec();
            if i > 3000 {
                assert!(p.iter().zip(&last).all(|(a, b): (&Place, &Place)| dot(sub(*a, *b), sub(*a, *b)).sqrt() < 2e-3), "{i}");
            }
            last = p;
        }
    }
    /// Steps a second, and how long each is for the game, at a tenth of the pace too: as on the console at thirty frames, however long the frames are.
    #[test]
    fn as_many_steps_a_second_whatever_the_frames() {
        let strap = Strap::new(3, 0.5);
        let made = strap.made();
        for slow in [1.0f32, 0.1] {
            for frames in [&[1.0 / 240.0][..], &[1.0 / 60.0], &[1.0 / 50.0], &[1.0 / 40.0], &[1.0 / 31.0, 1.0 / 29.0], &[0.05], &[0.12], &[0.002, 0.002, 0.03, 0.004], &[0.001, 0.05]] {
                let begin = skin(3, 0.0);
                let mut c = Cloth { is: State { at: begin.skin.clone(), before: begin.skin.clone(), root: begin.root, root_before: begin.root, lasted: STEP * slow }, was: begin.clone(), known: true, ..Default::default() };
                let (mut t, mut steps, mut i) = (0.0f64, 0, 0);
                while t < 10.0 {
                    let d = frames[i % frames.len()];
                    (t, i) = (t + d as f64, i + 1);
                    c.now = begin.clone();
                    let before = c.real + d;
                    c.frame(d * slow, d, &made, &NONE);
                    steps += ((before - c.real) / STEP).round() as i32;
                    assert!((c.is.lasted - STEP * slow).abs() < STEP * slow * 0.01, "{frames:?}: a step of {}", c.is.lasted);
                }
                assert!((steps as f64 - t / STEP as f64).abs() <= 1.0, "{frames:?}: {steps} steps in {t} s");
            }
        }
    }
    #[test]
    fn a_body_pushes_out_and_goes_on_as_big() {
        let turn = |a: f32, x: f32| -> [Place; 4] { [[a.cos() * 10.0, a.sin() * 10.0, 0.0, 0.0], [-a.sin() * 20.0, a.cos() * 20.0, 0.0, 0.0], [0.0, 0.0, 5.0, 0.0], [x, 7.0, -3.0, 1.0]] };
        let (was, now) = (Body::of(turn(0.2, 0.0)), Body::of(turn(0.3, 4.0)));
        let end = now.further(&was, 2.0);
        for (k, long) in [(0, 10.0f32), (1, 20.0), (2, 5.0)] {
            assert!((dot(end.m[k], end.m[k]).sqrt() - long).abs() < 1e-3);
        }
        assert!((end.m[3][0] - 12.0).abs() < 1e-4);
        assert!((end.m[0][1].atan2(end.m[0][0]) - 0.5).abs() < 0.01);
        // From inside to the surface: its distance by the way back is 1.
        let mut p = add(now.m[3], [3.0, 2.0, 1.0, 0.0]);
        now.push_out(&mut p);
        let l: Place = std::array::from_fn(|k| now.back[0][k] * p[0] + now.back[1][k] * p[1] + now.back[2][k] * p[2] + now.back[3][k]);
        assert!((dot(l, l) - 1.0).abs() < 1e-3, "{l:?}");
        // Outside: left alone.
        let mut q = add(now.m[3], [30.0, 0.0, 0.0, 0.0]);
        now.push_out(&mut q);
        assert_eq!(q, add(now.m[3], [30.0, 0.0, 0.0, 0.0]));
    }
    #[test]
    fn a_short_frame_after_a_long_one_tears_nothing() {
        for share in [0.05f32, 0.3, 1.0, 1.4] {
            for (speed, way) in [(600.0f32, 20.0f32), (600.0, 0.0), (0.0, 0.0), (2600.0, 87.0)] {
                assert_eq!(gone(share, speed * STEP * share, way), share);
            }
        }
        for share in [0.03f32, 0.0, -0.01] {
            let g = gone(share, 20.0, 5.0);
            assert!(20.0 / g < 44.0, "{g}");
        }
        assert_eq!(gone(-0.01, 0.0, 0.0), 0.02);
    }
    /// How long a step of Fetch's cloth takes: 175 points, 93 chains, 38 bodies, 12 turns. (`cargo test --release -p ifl cloth -- --ignored --nocapture`)
    #[test]
    fn bodies_near_are_all_it_meets() {
        // Points thrown about among bodies: looking only at the near ones leaves each where looking at all does, to the last bit.
        let mut dice = 7u32;
        let mut throw = |most: f32| {
            dice = dice.wrapping_mul(1664525).wrapping_add(1013904223);
            ((dice >> 8) as f32 / 8388608.0 - 1.0) * most
        };
        let mut met = 0;
        for round in 0..300 {
            let far = [1.0, 6.0, 40.0][round % 3];
            let bodies: Vec<Body> = (0..38).map(|_| Body::of([[4.0 + throw(2.0), throw(1.0), 0.0, 0.0], [throw(1.0), 7.0 + throw(3.0), throw(2.0), 0.0], [0.0, throw(2.0), 11.0 + throw(4.0), 0.0], [throw(40.0), throw(40.0), throw(60.0), 1.0]])).collect();
            let places: Vec<Place> = (0..175).map(|_| [throw(45.0), throw(45.0), throw(65.0), 0.0]).collect();
            let points: Vec<Point> = places.iter().map(|_| Point { place: [0.0; 4], free: 1000.0, light: 1.0, bones: [0; 4], shares: [0.0; 4] }).collect();
            let (mut near, mut all) = (Room::default(), Room::default());
            for r in [&mut near, &mut all] {
                r.lay_out(&points, &places);
                places.iter().enumerate().for_each(|(i, p)| r.put(i, *p));
            }
            let mut known = false;
            for _ in 0..12 {
                for i in 0..175 {
                    let way = [throw(far * 0.2), throw(far * 0.2), throw(far * 0.2), 0.0];
                    for r in [&mut near, &mut all] {
                        let p = add(r.at(i), way);
                        r.put(i, p);
                    }
                }
                let before = all.x.clone();
                near.push_all_out(&bodies, &mut known);
                all.then.clone_from(&all.x);
                for b in &bodies {
                    (0..all.x[0].len()).step_by(WIDE).for_each(|from| { all.push_out(b, from); });
                }
                met += (0..175).filter(|&i| before[0][i] != all.x[0][i]).count();
                for k in 0..3 {
                    assert!(near.x[k].iter().zip(&all.x[k]).all(|(a, b)| a.to_bits() == b.to_bits()), "round {round}");
                }
            }
        }
        assert!(met > 1000, "{met} met one");
    }
    #[test]
    #[ignore]
    fn how_long_a_step_takes() {
        const N: usize = 175;
        let points: Vec<Point> = (0..N).map(|i| Point { place: [0.0; 4], free: if i < 5 { 0.0 } else { 16.0 }, light: if i < 5 { 0.0 } else { 0.05 + (i % 7) as f32 * 0.02 }, bones: [0; 4], shares: [0.0; 4] }).collect();
        let at = |i: usize| [(i % 12) as f32 * 5.0, (i / 12) as f32 * 4.0, 150.0 - (i % 17) as f32 * 6.0, 1.0f32];
        let far = |a: usize, b: usize| dot(sub(at(a), at(b)), sub(at(a), at(b))).sqrt();
        let links: Vec<Link> = (0..400).map(|i| (i * 7 % N, (i * 11 + 3) % N)).filter(|(a, b)| a != b && far(*a, *b) < 40.0).map(|(a, b)| Link { a: a as i16, b: b as i16, long: far(a, b) }).collect();
        let sets = vec![Links { list: links.as_ptr(), n: links.len() as i32, _a: 0, stiff: 0.5, _b: 0 }];
        let orders: Vec<Vec<i16>> = (0..93).map(|c| (0..5).map(|k| ((c + k * 12) % N) as i16).collect()).collect();
        let longs: Vec<Vec<f32>> = orders.iter().map(|o| o.windows(2).map(|w| far(w[0] as usize, w[1] as usize)).collect()).collect();
        let chains: Vec<Chain> = orders.iter().zip(&longs).map(|(o, l)| Chain { points: o.as_ptr(), long: l.as_ptr(), n: 5, stiff: 0.8 }).collect();
        let made = Made {
            damping: 190.0, carried: 0.0, turns: 12, _a: 0, points: points.as_ptr(), n: N as i32, _b: 0, links: sets.as_ptr(), link_sets: 1, _c: 0,
            chains: chains.as_ptr(), chain_count: 93, _d: 0, bodies: 0, body_count: 38, _e: 0, bones: 0, bone_count: 0, _f: 0,
        };
        let body = |i: usize, t: f32| Body::of([[8.0, 0.0, 0.0, 0.0], [0.0, 9.0, 0.0, 0.0], [0.0, 0.0, 14.0, 0.0], [(i % 6) as f32 * 9.0 + t, (i / 6) as f32 * 9.0, 100.0 + (i % 5) as f32 * 10.0, 1.0]]);
        let drive = |t: f32| Drive { root: [t, 0.0, 0.0, 1.0], skin: (0..N).map(|i| add(at(i), [t, 0.0, 0.0, 0.0])).collect(), bodies: (0..38).map(|i| body(i, t)).collect() };
        for (what, chains, bodies) in [("all of it", true, true), ("without chains", false, true), ("without bodies", true, false), ("without both", false, false)] {
            let made = Made { chain_count: if chains { made.chain_count } else { 0 }, ..unsafe { std::ptr::read(&made) } };
            let drive = |t: f32| if bodies { drive(t) } else { Drive { bodies: Vec::new(), ..drive(t) } };
            let begin = drive(0.0);
            let mut c = Cloth { is: State { at: begin.skin.clone(), before: begin.skin.clone(), root: begin.root, root_before: begin.root, lasted: STEP }, was: begin, known: true, ..Default::default() };
            let mut took = Vec::new();
            for i in 1..2000 {
                c.now = drive(i as f32 * 1.5);
                let t = std::time::Instant::now();
                c.frame(1.0 / 240.0, 1.0 / 240.0, &made, &NONE);
                took.push(t.elapsed().as_secs_f64() * 1e6);
            }
            took.sort_by(f64::total_cmp);
            println!("a step, {what}: {:.0} us in the middle, {:.0} at least; {} links; bodies looked for {:.1} times a step, {} pairs of a body and eight points of {}", took[1000], took[0], links.len(), TOLD[1].swap(0, Relaxed) as f32 / 2000.0, c.room.near.len(), 38 * N.div_ceil(8));
        }
    }
}
