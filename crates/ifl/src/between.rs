//! Pictures between the game's frames: what of a frame's constants follows the camera and what moves by itself, worked out anew for a
//! moment between the frame and the next (`draw::again` runs the frame's commands again with it).
//!
//! **Where the camera goes on to is known**: the game works out a frame's camera right after the world's update (0x649df0 in its main loop),
//! before it makes anything to draw, while the card is still at the frame before. So the pictures after a frame lie exactly on the way from
//! its camera to the next one's; nothing is guessed, and no frame of the game's comes later for it. Things and characters are there by
//! then too: each draw is noted with the joint of an object it hangs on (`Drawn`), and that joint is the next frame's as soon as that one's
//! camera is known. So a thing lies on the way to where it will be, as the camera does. Only where that can't be told in time does it go on as it
//! went from the frame before to this one, that part of the way further, and particles do, which the card moves (by what their programs note:
//! `draw::Moves`).
//!
//! **Each picture follows the one that was in its place after the frame before** (the first after a frame the first, and so on): the images
//! that carry something from frame to frame are kept for each place (`again`), and the "frame before" of its constants is that
//! picture. So each place's pictures are a sequence like the game's own, one frame's time apart: its anti-aliasing, its motion blur and an
//! upscaler of its own see what they see in the game's.
//!
//! Which constants, and how, was read from the functions that fill them and measured with the world standing still and only the camera
//! turning (`docs/ENGINE.md`, "The camera in a frame's constants"; `tools/constants.py`). Matrices take row vectors here, as the engine's
//! do: a point times a matrix. All places of the scene are given from an origin near the camera (+0x420 of its view); the new constants
//! keep the frame's, so nothing that stands still changes but by the way to the picture.
//!
//! Tests: `between same <name>` draws the next frame again as it is; `between keep <name>` remembers the next frame's camera and writes its
//! images, `between with <name>` draws the next frame for that camera: with the world standing still its images must be the same
//! `between look <name>` writes the images of a frame in play and of the first picture after it (`docs/TESTING.md`; `tools/same.py`).
//!
//! (After another port of the author's, `native/{between,follow,things}.rs`, and another port of theirs, `render/between.rs`: `docs/PROVENANCE.md`.)

// (Four floats go in a vector register, as the game's code passes them.)
#![allow(improper_ctypes_definitions)]

use crate::moves::Four;
use crate::say;
use draw::again::{Changes, Follow, MOST, Rows};
use draw::list::{Made, Set};
use draw::SlotKind;
use draw::quick::QuickMap;
use draw::{Card, Frame, Wanted};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU8, AtomicU32, AtomicU64, Ordering::*};
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

type M4 = [[f64; 4]; 4];
type M3 = [[f64; 3]; 3];
type V3 = [f64; 3];

const ONE: M4 = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]];
/// From a texture's place (0 to 1, down) to the picture's (-1 to 1, up), as 0x13cc70 gives it.
const PLACE: M4 = [[2.0, 0.0, 0.0, 0.0], [0.0, -2.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [-1.0, 1.0, 0.0, 1.0]];

fn mul(a: &M4, b: &M4) -> M4 {
    std::array::from_fn(|r| std::array::from_fn(|c| (0..4).map(|k| a[r][k] * b[k][c]).sum()))
}
fn mul3(a: &M3, b: &M3) -> M3 {
    std::array::from_fn(|r| std::array::from_fn(|c| (0..3).map(|k| a[r][k] * b[k][c]).sum()))
}
fn turned(a: &M3) -> M3 {
    std::array::from_fn(|r| std::array::from_fn(|c| a[c][r]))
}
fn four(a: &M3) -> M4 {
    std::array::from_fn(|r| std::array::from_fn(|c| if r < 3 && c < 3 { a[r][c] } else { (r == c) as u32 as f64 }))
}
fn moved(by: V3) -> M4 {
    let mut m = ONE;
    m[3][..3].copy_from_slice(&by);
    m
}
fn inverse(m: &M4) -> Option<M4> {
    // (Gauss and Jordan, with the largest number of each column.)
    let mut a = *m;
    let mut o = ONE;
    for i in 0..4 {
        let p = (i..4).max_by(|&x, &y| a[x][i].abs().total_cmp(&a[y][i].abs()))?;
        if a[p][i].abs() < 1e-14 {
            return None;
        }
        a.swap(i, p);
        o.swap(i, p);
        let k = 1.0 / a[i][i];
        (a[i], o[i]) = (a[i].map(|x| x * k), o[i].map(|x| x * k));
        for r in (0..4).filter(|r| *r != i) {
            let k = a[r][i];
            for c in 0..4 {
                a[r][c] -= k * a[i][c];
                o[r][c] -= k * o[i][c];
            }
        }
    }
    Some(o)
}
fn m4(f: &[f32]) -> M4 {
    std::array::from_fn(|r| std::array::from_fn(|c| f[4 * r + c] as f64))
}
/// A part `f` of a turn: about the same axis.
fn part(q: &M3, f: f64) -> M3 {
    let cos = ((q[0][0] + q[1][1] + q[2][2] - 1.0) / 2.0).clamp(-1.0, 1.0);
    let axis = [q[1][2] - q[2][1], q[2][0] - q[0][2], q[0][1] - q[1][0]];
    let l = axis.iter().map(|x| x * x).sum::<f64>().sqrt();
    // (By sine and cosine both: exact for small turns too.)
    let angle = (l / 2.0).atan2(cos) * f;
    if l < 1e-12 {
        return [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    }
    let a = axis.map(|x| x / l);
    let (s, c) = angle.sin_cos();
    let cross = [[0.0, a[2], -a[1]], [-a[2], 0.0, a[0]], [a[1], -a[0], 0.0]];
    std::array::from_fn(|r| std::array::from_fn(|k| (r == k) as u32 as f64 * c + (1.0 - c) * a[r] * a[k] + s * cross[r][k]))
}

/// By how much a turn turns.
fn part_of(q: &M3) -> f64 {
    let axis = [q[1][2] - q[2][1], q[2][0] - q[0][2], q[0][1] - q[1][0]];
    (axis.iter().map(|x| x * x).sum::<f64>().sqrt() / 2.0).atan2((q[0][0] + q[1][1] + q[2][2] - 1.0) / 2.0)
}

/// The scene's camera, as its view object has it when a frame is handed over.
#[derive(Clone, Copy, Debug)]
pub struct View {
    /// Its axes in the world (rows), where it stands and the origin the scene's places are given from, in centimetres.
    axes: M3,
    eye: V3,
    origin: V3,
    /// From places given from the origin to the picture: without the anti-aliasing's shift, and what that adds behind it.
    plain: M4,
    shift: M4,
}
/// Bytes of the view object that are kept with a frame, from +0.
pub const VIEW: usize = 0x680;
/// Whether the camera was put somewhere else this frame (the engine then says the frame before was seen from the same place).
pub const CUT: usize = 0x67c;
impl View {
    pub fn read(b: &[u8]) -> Option<View> {
        if b.len() < VIEW {
            return None;
        }
        let f = |at: usize, n: usize| -> Vec<f32> { b[at..at + 4 * n].chunks_exact(4).map(|x| f32::from_le_bytes(x.try_into().unwrap())).collect() };
        let v3 = |at: usize| -> V3 { let x = f(at, 3); std::array::from_fn(|i| x[i] as f64) };
        let axes: M3 = [v3(0x100), v3(0x110), v3(0x120)];
        let (shifted, plain) = (m4(&f(0x430, 16)), m4(&f(0x470, 16)));
        let near_one = |x: f64| (x - 1.0).abs() < 1e-3;
        if !axes.iter().all(|a| near_one(a.iter().map(|x| x * x).sum())) {
            return None;
        }
        Some(View { axes, eye: v3(0x130), origin: v3(0x420), plain, shift: mul(&inverse(&plain)?, &shifted) })
    }
    /// Where the camera stands, and the way it looks.
    pub fn looks(&self) -> ([f64; 3], [f64; 3]) {
        (self.eye, self.axes[0])
    }
    /// How far it is turned from another, in radians, about whatever axis.
    pub fn turned_from(&self, a: &View) -> f64 {
        part_of(&mul3(&turned(&a.axes), &self.axes))
    }
    /// How far the anti-aliasing shifts the picture: to the right and up, from -1 to 1 over all of it.
    pub fn shifted_by(&self) -> (f64, f64) {
        (self.shift[3][0], self.shift[3][1])
    }
    fn shifted(&self) -> M4 {
        mul(&self.plain, &self.shift)
    }
    /// This view for a camera with these axes that stands there, its places still given from this one's origin.
    fn at(&self, axes: &M3, eye: V3) -> View {
        // (A world turned the other way in front of the same camera.)
        let turn = mul3(&turned(axes), &self.axes);
        let to = std::array::from_fn(|i| self.origin[i] - eye[i]);
        let from = std::array::from_fn(|i| self.eye[i] - self.origin[i]);
        View { axes: *axes, eye, origin: self.origin, plain: mul(&mul(&mul(&moved(to), &four(&turn)), &moved(from)), &self.plain), shift: self.shift }
    }
    /// The same camera with its places given from another origin.
    fn from(&self, origin: V3) -> View {
        let by = std::array::from_fn(|i| origin[i] - self.origin[i]);
        View { origin, plain: mul(&moved(by), &self.plain), ..*self }
    }
    /// From where the camera is, looking along its axes, to the picture.
    fn lens(&self) -> M4 {
        let to = std::array::from_fn(|i| self.eye[i] - self.origin[i]);
        mul(&mul(&four(&self.axes), &moved(to)), &self.plain)
    }
    /// What makes of a vector of the world that leads from here to a place in the picture the one that leads to the same place in `to`'s.
    fn rays(&self, to: &View) -> Option<M3> {
        // (Of a direction only the picture's x, y and w count. The camera's first axis is the way it looks.)
        let flat = |v: &View| -> M3 { let l = v.lens(); std::array::from_fn(|r| [l[r][0], l[r][1], l[r][3]]) };
        let back = inverse(&four(&flat(to)))?;
        let back: M3 = std::array::from_fn(|r| std::array::from_fn(|c| back[r][c]));
        Some(mul3(&mul3(&mul3(&turned(&self.axes), &flat(self)), &back), &to.axes))
    }
    /// From a point of the picture and its depth to where it was in `then`'s: three rows, as the engine gives them to its step for all that stands still.
    pub fn since(&self, then: &View) -> Option<[f32; 12]> {
        let m = mul(&mul(&PLACE, &mul(&inverse(&self.plain)?, &then.from(self.origin).plain)), &inverse(&PLACE)?);
        Some(std::array::from_fn(|i| m[i % 4][[0, 1, 3][i / 4]] as f32))
    }
    /// The same camera, so far from there.
    pub fn put_by(&self, by: V3) -> View {
        View { eye: std::array::from_fn(|i| self.eye[i] + by[i]), plain: mul(&moved(by.map(|x| -x)), &self.plain), ..*self }
    }
    /// For tests: a camera at a place, turned so far round the axis up (radians), as the game's own are.
    #[cfg(test)]
    pub fn plain_one(place: V3, round: f64) -> View {
        View::tilted_one(place, round, 0.0)
    }
    /// The same, looking down by so much (radians).
    #[cfg(test)]
    pub fn tilted_one(place: V3, round: f64, down: f64) -> View {
        let ((s, c), (t, u)) = (round.sin_cos(), down.sin_cos());
        let axes = [[u * c, u * s, -t], [-s, c, 0.0], [t * c, t * s, u]];
        // (Ahead, left, up: across the picture to the right, up, the depth 10 over the way ahead.)
        let lens = [[0.0, 0.0, 0.0, 1.0], [-1.43, 0.0, 0.0, 0.0], [0.0, 2.54, 0.0, 0.0], [0.0, 0.0, 10.0, 0.0]];
        View { axes, eye: place, origin: place, plain: mul(&four(&turned(&axes)), &lens), shift: ONE }
    }
    /// A part `f` of the way from here to `next`, its places still given from this one's origin.
    pub fn toward(&self, next: &View, f: f64) -> View {
        let step = mul3(&turned(&self.axes), &next.axes);
        let mut v = self.at(&mul3(&self.axes, &part(&step, f)), std::array::from_fn(|i| self.eye[i] + f * (next.eye[i] - self.eye[i])));
        // (How much it sees changes while aiming.)
        let (now, then) = (self.lens(), next.lens());
        if (0..4).any(|r| (0..4).any(|c| (now[r][c] - then[r][c]).abs() > 1e-5 * (1.0 + now[r][c].abs())))
            && let Some(back) = inverse(&now)
        {
            let on: M4 = std::array::from_fn(|r| std::array::from_fn(|c| now[r][c] + f * (then[r][c] - now[r][c])));
            v.plain = mul(&mul(&v.plain, &back), &on);
        }
        v
    }
    /// The camera's step from `before` to here: how far along each axis, how many degrees it turned.
    fn step(&self, before: &View) -> (V3, f64) {
        (std::array::from_fn(|i| self.eye[i] - before.eye[i]), part_of(&mul3(&turned(&before.axes), &self.axes)).to_degrees())
    }
    /// Whether the camera went on from `before` to here, and wasn't put somewhere else; `last`: its step before that one; `hand`: how far the mouse turned it in this one (radians).
    fn follows(&self, before: &View, last: Option<(V3, f64)>, hand: f64) -> bool {
        goes_on(by_itself(self.step(before), hand), last)
    }
}
fn long(v: V3) -> f64 {
    v.iter().map(|x| x * x).sum::<f64>().sqrt()
}
fn less(a: V3, b: V3) -> V3 {
    std::array::from_fn(|i| a[i] - b[i])
}
/// Further than this from one frame to the next (centimetres, degrees) is a cut, or a thing put somewhere else, unless the step before was like it. (Until 2026-12-24 these lengths alone: at 30
/// frames a second a quick turn with the mouse was one, and what flies at more than 45 metres a second hung in the air in every picture between. The rule: another port of the author's.)
const FAR: f64 = 150.0;
const TURNED: f64 = 20.0;
/// A camera's step without what the player's hand did: a quick one turns it by thirty degrees from one frame to the next at 60 a second, and round whom it looks at it goes by metres then, up to 5 m off.
/// That is no cut. (Until 2026-12-26 it was one, and in a flick a sixth of the frames at 60 a second and a third at 40 had nothing between them. another port of the author's found that.)
fn by_itself(step: (V3, f64), hand: f64) -> (V3, f64) {
    let far = long(step.0);
    let share = if far > 0.0 { (1.0 - 1000.0 * (hand.min(3.0) / 2.0).sin() / far).max(0.0) } else { 0.0 };
    (step.0.map(|x| x * share), (step.1 - hand.to_degrees()).max(0.0))
}
fn goes_on(step: (V3, f64), last: Option<(V3, f64)>) -> bool {
    let (way, turn) = last.unwrap_or(([0.0; 3], 0.0));
    let far = long(step.0) <= FAR.max(2.5 * long(way)) && step.1 <= TURNED.max(2.5 * turn);
    // (Or it flies on as it did, however far.)
    far || long(less(step.0, way)) <= 0.5 * long(way) + 50.0 && step.1 <= 2.5 * turn + 5.0
}
/// Whether what goes so far in a step after one of `last` was put somewhere else: what flies goes on about as it went, by its way and not by its length alone.
fn elsewhere(step: V3, last: V3) -> bool {
    // (What is no number is put somewhere else too.)
    !(long(step) <= FAR || long(less(step, last)) <= long(last).max(FAR))
}

/// How words of a constant buffer follow the camera.
#[derive(Clone, Copy, PartialEq, Debug)]
enum How {
    /// The view's block (0x13baf0): the way to the picture, the frame before's, where the camera stands.
    View,
    /// A thing's block (0x13c2a0): its place, its place before, its normals, the way from it to the picture.
    Thing,
    /// Four rows, something fixed times the way back from the picture; or three of them (a point's x, y and 1).
    Back,
    Back3,
    /// The same as `Back`, but to places from the camera's own: of a step that takes the eye to be where places are given from. In the game's own frames it
    /// is; in a picture between it has gone on (`Between::follow_light`).
    FromEye,
    /// Four rows, the way back from the picture (from a texture's place: `true`) times something fixed.
    BackTo(bool),
    /// Three rows, from corner to corner of what the camera sees, in the world.
    Rays,
    /// Three rows, the columns for x, y and w of the way from the picture to the picture before, both by places on a texture (`PLACE`).
    Before { shifted: bool },
    /// Three rows, the world's axes in the camera's, scaled.
    Axes,
    /// The way the camera looks.
    Ahead,
    /// So many rows, each a direction in the world that hangs on the camera, as long as it was; the fourth number is something else.
    Directions(usize),
    /// Four rows, something fixed times the way to the picture.
    To,
    /// The same, of the shape by which the card counts how much of a lamp is seen: it goes along with its lamp (`Lamp`).
    Lamp,
    /// A number that makes a frame's movement one of a sixtieth of a second, by how long the frame was: here by how long it is since the picture before this one in its place (`spans`).
    Blur,
}
/// By program (none: every one), slot and size: from which byte, how.
struct Rule {
    program: Option<&'static str>,
    slot: u8,
    size: u64,
    at: usize,
    how: How,
}
const fn all(slot: u8, size: u64, at: usize, how: How) -> Rule {
    Rule { program: None, slot, size, at, how }
}
const fn of(program: &'static str, slot: u8, size: u64, at: usize, how: How) -> Rule {
    Rule { program: Some(program), slot, size, at, how }
}
/// The step that lights everything solid, tile by tile, and the slots it has the lamps' two lists in.
const LIGHTS: &str = crate::tiles::STEP;
const LIGHTS_LAMPS: [u8; 2] = [9, 10];
/// (The engine's own blocks by slot and size, whatever program reads them; full-screen steps by their program.)
const RULES: &[Rule] = &[
    all(0, 240, 0, How::View),
    all(1, 320, 0, How::Thing),
    // 0x13cd90: the lights' and other full-screen steps' view.
    all(4, 176, 0, How::Back),
    all(4, 176, 64, How::Back),
    all(4, 176, 128, How::Rays),
    // 0x4dbe20: a shadow map's.
    all(6, 816, 0, How::BackTo(false)),
    all(6, 816, 64, How::BackTo(true)),
    // A shadow map brought into the picture's mask; the see-through things' low picture put over the scene.
    // (Several programs have the way back at 80: that its third row leads to the picture's near corner tells it from anything else.)
    of("38e3bf42b07080b6", 12, 128, 0, How::To),
    // Letters that stand in the world (the same program writes the HUD's, whose way isn't the camera's).
    of("9580b5c3ebdbbd15", 12, 144, 0, How::To),
    all(12, 128, 80, How::Back3),
    // The light of the frame in tiles: the way the camera looks, places from the eye, the tiles' sides (planes through the eye).
    // (The port's own block: `tiles.rs`.)
    of(LIGHTS, 0, crate::tiles::SIZE as u64, 0, How::Ahead),
    of(LIGHTS, 0, crate::tiles::SIZE as u64, 32, How::FromEye),
    of(LIGHTS, 0, crate::tiles::SIZE as u64, crate::tiles::COLUMNS, How::Directions(crate::tiles::MOST)),
    of(LIGHTS, 0, crate::tiles::SIZE as u64, crate::tiles::ROWS, How::Directions(crate::tiles::MOST)),
    // Lamps, for how much of them is seen (0x233df0).
    of("8b673dd9373b4d62", 12, 64, 0, How::Lamp),
    // The fog against its last picture, the motion of all that stands still.
    of("da16a211298f5122", 12, 96, 0, How::Before { shifted: true }),
    of("23f973f6b4ea90b1", 12, 112, 0, How::Before { shifted: false }),
    // The motion blur: what everything moved, brought to a sixtieth of a second (0x1dd090, by two programs), and how much of it counts at last (0x1dd7a0).
    of("3911ffce3ef7a74b", 12, 112, 48, How::Blur),
    of("f95a2cf98cd965cf", 12, 112, 48, How::Blur),
    of("a5b889aa0f8d2812", 12, 16, 0, How::Blur),
    // The occlusion's normals; the sky.
    of("7b8aa6e8a2f18761", 12, 928, 864, How::Axes),
    of("64cab9f0518dea2b", 12, 240, 0, How::BackTo(false)),
];

/// A block of the camera's, given anew for each picture: where the card reads it, how it changes, the words as the frame has them.
struct Block {
    to: u64,
    how: How,
    was: Vec<f32>,
}
/// A thing of the scene among the constants: its block (0x13c2a0), or its record among many (0x1d3ea0).
struct Thing {
    /// Where the game has it, where the card reads it.
    at: usize,
    to: u64,
    record: bool,
    /// The block says where it was the frame before.
    says: bool,
    /// Its axes and its place, from the frame's origin.
    place: [[f32; 3]; 4],
}
impl Thing {
    /// The numbers of its block or record.
    fn words(&self) -> &'static [f32] {
        // SAFETY: the game's constants, which stay as they are until the frame's last picture is done.
        unsafe { std::slice::from_raw_parts(self.at as *const f32, if self.record { 41 } else { 80 }) }
    }
}
/// A way from one place to another: how a thing turns about its own place, and where it goes.
type Step = (M3, V3);
const STAYS: Step = ([[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]], [0.0; 3]);
/// None: it was put somewhere else (it went `last` in the step before), or changed its size.
fn step_to(from: &M4, to: &M4, last: V3) -> Option<Step> {
    let way: V3 = std::array::from_fn(|i| to[3][i] - from[3][i]);
    if elsewhere(way, last) {
        return None;
    }
    let three = |m: &M4| -> M4 { std::array::from_fn(|r| std::array::from_fn(|c| if r < 3 && c < 3 { m[r][c] } else { (r == c) as u32 as f64 })) };
    // (A row of a place turned: `from` times the turn.)
    let t = mul(&inverse(&three(from))?, &three(to));
    let turn: M3 = std::array::from_fn(|r| std::array::from_fn(|c| t[r][c]));
    let even = (0..3).all(|r| (0..3).all(|c| ((0..3).map(|k| turn[r][k] * turn[c][k]).sum::<f64>() - (r == c) as u32 as f64).abs() < 0.02));
    even.then_some((turn, way))
}
/// What takes a thing at `at` a part `f` of a step further: turned about its own place, then on its way.
fn along(step: &Step, at: &[f64; 4], f: f64) -> M4 {
    let turn = part(&step.0, f);
    let mut o = four(&turn);
    for c in 0..3 {
        let turned: f64 = (0..3).map(|k| at[k] * turn[k][c]).sum();
        o[3][c] = at[c] - turned + f * step.1[c];
    }
    o
}
/// Where something goes until the next frame: nowhere, or by this; or that frame doesn't say (it isn't drawn there any more), so it goes on as it went.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Goes<T> {
    Stands,
    By(T),
    Unknown,
}
/// Something that moves by itself: its place in the frame and in the frame before (from the frame's origin both), and the step from one to
/// the other.
struct Moving {
    now: M4,
    before: M4,
    step: Step,
    /// The step to the next frame, once that is known.
    next: Option<Step>,
}
/// Whether two places are the same, but for the last digits.
fn still(a: &M4, b: &M4) -> bool {
    let far = (0..3).map(|i| (a[3][i] - b[3][i]).powi(2)).sum::<f64>().sqrt();
    let of = |f: &dyn Fn(f64, f64) -> f64| (0..3).flat_map(|r| (0..3).map(move |c| (r, c))).fold(0.0f64, |m, (r, c)| m.max(f(a[r][c], b[r][c]).abs()));
    far < 2e-3 && of(&|x, y| x - y) / of(&|x, _| x).max(1e-9) < 2e-5
}
impl Moving {
    /// None: it stood still, or was put somewhere else, or changed its size.
    fn new(now: M4, before: M4) -> Option<Moving> {
        if still(&now, &before) {
            return None;
        }
        Some(Moving { step: step_to(&before, &now, [0.0; 3])?, now, before, next: None })
    }
    /// What moved in the frame's step, or moves in the next one. What is put somewhere else by the next frame stays until then. None: it stands all the time.
    fn of(now: M4, before: M4, goes: Goes<&M4>) -> Option<Moving> {
        let last = std::array::from_fn(|i| now[3][i] - before[3][i]);
        let next = match goes {
            Goes::By(by) => Some(step_to(&now, &mul(&now, by), last).unwrap_or(STAYS)),
            Goes::Stands => Some(STAYS),
            Goes::Unknown => None,
        };
        match Moving::new(now, before) {
            Some(m) => Some(Moving { next, ..m }),
            None => matches!(goes, Goes::By(_)).then_some(Moving { now, before, step: STAYS, next }),
        }
    }
    /// What takes it from where it is in the frame (`now`; else from where it was the frame before) a part `f` of its last step further.
    fn on(&self, now: bool, f: f64) -> M4 {
        along(&self.step, if now { &self.now[3] } else { &self.before[3] }, f)
    }
    /// What takes it from where it is in the frame to where it is in a picture: `part` of the way to the next frame, or where that way isn't
    /// known so many shares of its last step.
    fn further(&self, part: f64, shares: f64) -> M4 {
        match &self.next {
            Some(s) => along(s, &self.now[3], part),
            None => self.on(true, shares),
        }
    }
    /// How it has turned by then.
    fn turned(&self, by: f64, shares: f64) -> M3 {
        self.next.as_ref().map_or_else(|| part(&self.step.0, shares), |s| part(&s.0, by))
    }
    /// How far it has gone by then.
    fn gone(&self, part: f64, shares: f64) -> V3 {
        self.next.map_or_else(|| self.step.1.map(|x| x * shares), |s| s.1.map(|x| x * part))
    }
}
/// Bones (three rows of four numbers each, places in the world) as the frame has them and as the frame before had them.
struct Bones {
    now: Vec<[f32; 4]>,
    before: Vec<[f32; 4]>,
    /// The next frame's; none: they aren't known.
    next: Vec<[f32; 4]>,
    /// Where the game has those now and those before.
    at: (usize, usize),
    /// Where the card reads those now, and those before (`true`), and how many rows each of these copies has: a draw takes along as many bones as it reads, not all somebody has. (Until 2026-12-27
    /// all of somebody's went to each. What was too much came to stand in whatever lay behind the copy: in the best case somebody else's bones; and where it was another list's records, a
    /// program took two of the numbers for an address, and the card was lost, a test run.)
    to: Vec<(u64, usize, bool)>,
}

/// A lamp with a glare. The card counts how much is seen of a small shape in its place, and by that the glare is as bright (0x1c2370): so the shape has to
/// go along with what the lamp hangs on. Left where the frame had it, it was inside the front of a car that came nearer, and the glare went out in every
/// picture between.
struct Lamp {
    /// Where the card reads its shape's way to the picture.
    to: u64,
    /// The shape in the world (its axes as long as it is large; a mirror's upside down), its place last.
    shape: M4,
    /// Where it is on the picture, as the glare's record says it (from 0 to 1, down).
    at: [f64; 2],
    /// Which lamp of the game's it is (`Notes::glows`), and whether it is seen in a mirror; its way to the next frame, once that is known.
    glow: Option<(u32, bool)>,
    next: Option<V3>,
    /// How it goes on where that isn't known.
    way: Way,
}
#[derive(Clone, Copy, PartialEq, Debug)]
enum Way {
    /// It stands (or nothing is known of it).
    Stands,
    /// It hangs on the thing with this number (`Between::moving`); the mirrored one of such a lamp.
    With(u32, bool),
    /// It went so far in the frame's step.
    Step(V3),
}
/// The glares of a pass over the picture (`6deab5003f63df59`): for each a place on the picture, its size and colour, 24 bytes.
struct Glare {
    at: usize,
    to: u64,
    count: usize,
}
const GLARES: &str = "6deab5003f63df59";
/// Where a point of the scene is on the picture, from 0 to 1, down. None: behind the camera.
fn on_picture(p: &V3, way: &M4) -> Option<[f64; 2]> {
    let c: [f64; 4] = std::array::from_fn(|c| (0..3).map(|k| p[k] * way[k][c]).sum::<f64>() + way[3][c]);
    (c[3] > 1e-3).then(|| [0.5 + 0.5 * c[0] / c[3], 0.5 - 0.5 * c[1] / c[3]])
}
fn apart(a: &V3, b: &V3) -> f64 {
    (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f64>().sqrt()
}
fn changed(p: &V3, by: &M4) -> V3 {
    std::array::from_fn(|c| (0..3).map(|k| p[k] * by[k][c]).sum::<f64>() + by[3][c])
}
/// How a lamp at `p` got there: `before` are the places of the frame before's lamps.
fn way_of(p: &V3, before: &[V3], moving: &[Moving]) -> Way {
    let near = |q: &V3| before.iter().map(|b| apart(b, q)).fold(f64::MAX, f64::min);
    if near(p) < 0.3 {
        return Way::Stands;
    }
    // (What hangs on a thing was where that thing's step came from.)
    let with = moving.iter().enumerate().filter(|(_, m)| apart(&[m.now[3][0], m.now[3][1], m.now[3][2]], p) < 600.0);
    let with = with.map(|(n, m)| (n, near(&changed(p, &m.on(true, -1.0))))).filter(|x| x.1 < 3.0).min_by(|a, b| a.1.total_cmp(&b.1));
    if let Some((n, _)) = with {
        return Way::With(n as u32, false);
    }
    // (A torch in somebody's hand: a person isn't one thing.)
    match before.iter().min_by(|a, b| apart(a, p).total_cmp(&apart(b, p))) {
        Some(b) if apart(b, p) < 60.0 => Way::Step(std::array::from_fn(|i| p[i] - b[i])),
        _ => Way::Stands,
    }
}

/// The way of a thing into a map of shadows (four rows): where the game has it, where the card reads it. Whose map, and what thing, is
/// found by the lights' matrices.
struct Cast {
    at: usize,
    to: u64,
}
/// From a map of shadows to a texture's place in it, as the steps that use one have it behind the light's matrix.
const MAP: M4 = [[0.5, 0.0, 0.0, 0.0], [0.0, -0.5, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.5, 0.5, 0.0, 1.0]];

/// What one of the threads found in some of a frame's lists.
#[derive(Default)]
struct Part {
    blocks: Vec<Block>,
    things: Vec<Thing>,
    /// Every thing's way to the picture, one place each in the order of `things`, as if none moved by itself; and which of them say where they were.
    ways: Rows,
    say: Vec<u32>,
    casts: Vec<Cast>,
    /// The ways from the scene to places on maps of shadows, as the steps that use the maps have them.
    maps: Vec<[f32; 16]>,
    /// Two lots of bones one draw reads (from where in the game's memory, how many bytes); one that a draw reads alone.
    pairs: Vec<(usize, usize, usize)>,
    singles: Vec<usize>,
    /// Every lot of bones a draw reads, with whatever else.
    lots: Vec<usize>,
    lamps: Vec<Lamp>,
    glares: Vec<Glare>,
    /// The plane that cuts a draw's triangles, in the picture's space, and where the card reads it.
    planes: Vec<(u64, [f32; 4])>,
    /// Where the lights' step reads which of the lamps' lists: the words that say so, and where those are on the card.
    lists: Vec<(u64, usize, [u32; 4])>,
    /// Where the card reads what the motion blur's own step works with (`shutter`).
    blurs: Vec<u64>,
    seen: std::collections::HashSet<usize, std::hash::BuildHasherDefault<draw::quick::Quick>>,
    /// Bytes carried along: from where in the game's memory, by where they went.
    from: QuickMap<usize, usize>,
}
impl Part {
    fn clear(&mut self) {
        self.blocks.clear();
        self.things.clear();
        self.ways.clear();
        self.say.clear();
        self.casts.clear();
        self.maps.clear();
        self.pairs.clear();
        self.singles.clear();
        self.lots.clear();
        self.lamps.clear();
        self.glares.clear();
        self.planes.clear();
        self.lists.clear();
        self.blurs.clear();
    }
}

/// The scene's camera of a frame, as its constants are compared with it.
struct Scene {
    shifted: M4,
    absolute: M4,
    /// Back from the picture.
    back: M4,
}

/// `between rules <file>` (for development): rules tried instead of these, a line each: `<program or *> <slot> <size> <at> <how>`.
static TRIED: Mutex<Option<Vec<Rule>>> = Mutex::new(None);
fn read_rules(text: &str) -> Result<Vec<Rule>, String> {
    let how = |w: &str| {
        Ok(match w {
            "view" => How::View,
            "thing" => How::Thing,
            "back" => How::Back,
            "back3" => How::Back3,
            "fromeye" => How::FromEye,
            "backto" => How::BackTo(false),
            "placeto" => How::BackTo(true),
            "rays" => How::Rays,
            "before" => How::Before { shifted: false },
            "beforeshifted" => How::Before { shifted: true },
            "axes" => How::Axes,
            "ahead" => How::Ahead,
            "to" => How::To,
            w => return Err(format!("{w}?")),
        })
    };
    let mut l = Vec::new();
    for line in text.lines().map(|l| l.split('#').next().unwrap_or("").trim()).filter(|l| !l.is_empty()) {
        let w: Vec<&str> = line.split_whitespace().collect();
        let n = |i: usize| w.get(i).and_then(|x| x.parse::<u64>().ok()).ok_or(format!("{line}?"));
        l.push(Rule { program: if w[0] == "*" { None } else { Some(Box::leak(w[0].to_string().into_boxed_str())) }, slot: n(1)? as u8, size: n(2)?, at: n(3)? as usize, how: how(w.get(4).unwrap_or(&""))? });
    }
    Ok(l)
}

/// A particle that went further in one frame (centimetres) was put somewhere else.
const FURTHEST: f32 = 400.0;

/// What tests ask for.
#[derive(Default, Clone)]
struct Test {
    /// The next frame is drawn again as it is.
    same: Option<String>,
    /// The next frame's camera is remembered, and its images written.
    keep: Option<String>,
    /// The next frame is drawn again for the remembered camera.
    with: Option<String>,
    /// The images of the next frame and of the first picture after it, as in play.
    look: Option<String>,
}
static TEST: Mutex<Test> = Mutex::new(Test { same: None, keep: None, with: None, look: None });
/// What was asked for, by the frame it is for.
static ASKED: Mutex<Vec<(u64, Test)>> = Mutex::new(Vec::new());

/// Pictures of the images a frame draws, at half their size but the shown one and those of the lit scene, by their numbers.
fn images(name: &str, shown: usize) -> Vec<Wanted> {
    let Some(k) = draw::card() else { return Vec::new() };
    let file = |n: String| crate::places::own().join(n);
    let large = |what: &str| what.split('-').nth(1).and_then(|s| s.split('x').next()?.parse::<u32>().ok()).is_some_and(|w| (400..=2048).contains(&w));
    let plain = |what: &str| !what.contains("d32") && !what.ends_with("-r32");
    let mut l: Vec<Wanted> = k.images.drawn().into_iter().filter(|(_, _, what)| large(what) && plain(what)).map(|(at, n, _)| (at, 0, file(format!("{name}-{n:03}.png")), 1.0, 2)).collect();
    l.push((shown, 0, file(format!("{name}-shown.png")), 1.0, 1));
    l
}

pub fn on() -> bool {
    draw::card().is_some_and(|k| k.between_on.load(Relaxed))
}

// --- The next frame's camera ----------------------------------------------------------------------------------------------------

struct Next {
    /// The last frame that was handed over, and the frame `view` is of.
    handed: u64,
    of: u64,
    view: Vec<u8>,
    /// The last frames, and by how much the game's clock went on to each of them (seconds; slow motion is in it), and its second one, which the motion blur goes by.
    steps: [(u64, f32, f32); 4],
    /// The last frames, and how far the mouse turned the camera in the step to each of them (radians).
    hand: [(u64, f64); 4],
    /// The last frames, and whether the scene was cut to each of them.
    cut: [(u64, bool); 4],
    /// The last frames, and what moved in the step to each of them.
    known: [Notes; 4],
}
/// What is noted of a frame while its draws are made, for the pictures after it.
#[derive(Default)]
struct Notes {
    frame: u64,
    /// Whether all of it was noted (`NOTING`). Else there is nothing of it.
    whole: bool,
    drawn: Vec<Vec<Drawn>>,
    people: Vec<Person>,
    lamps: Vec<LampOf>,
    glows: Vec<Glow>,
    lit: Lit,
    /// The HUD's signs that hang on something, and what of them is drawn.
    hud: crate::marks::Drawn,
}
static NEXT: Mutex<Next> = Mutex::new(Next { handed: 0, of: 0, view: Vec::new(), steps: [(0, 0.0, 0.0); 4], hand: [(0, 0.0); 4], cut: [(0, false); 4], known: [const { Notes { frame: 0, whole: false, drawn: Vec::new(), people: Vec::new(), lamps: Vec::new(), glows: Vec::new(), lit: Lit { count: 0, room: 0, lists: [0; 2], size: [0; 2], own: Vec::new() }, hud: crate::marks::Drawn { signs: Vec::new(), shapes: Vec::new(), letters: Vec::new(), slides: Vec::new(), texts: Vec::new() } } }; 4] });
static CAME: Condvar = Condvar::new();
/// This long after a frame its pictures are given up when the next frame's camera hasn't come (or the next frame comes without one).
const PATIENCE: Duration = Duration::from_millis(200);

host::ours! {
    cameras(also): 0x649df0, fn(usize), cameras_;
    place_before(also): 0x1d3a00, fn(*mut f32, usize, usize, usize, Four) -> *mut f32, place_before_;
    record_one(also): 0x1c92f0, fn(usize, u32, u32, u32, usize, usize, usize), record_one_;
    record_two(also): 0x1c9810, fn(usize, usize, usize, usize, usize), record_two_;
    record_three(also): 0x1c9d10, fn(usize, usize, usize, usize, usize), record_three_;
    object_lamp(also): 0x1ca550, fn(usize, usize, usize, usize), object_lamp_;
    lamp_seen(also): 0x1dc090, fn(usize) -> usize, lamp_seen_;
}
host::for_game! {
    /// The world has been updated: every camera gets its place, the scene's view with it.
    fn cameras_(o: usize) {
        own::cameras()(o);
        let view = scene_view();
        // SAFETY: the program's own data: the step of clock 1.
        let hand = crate::mouse::has_turned();
        // SAFETY: as above.
        crate::shutter::seen(View::read(&view).as_ref(), view.get(CUT).is_none_or(|c| *c != 0), unsafe { *((host::at(0xf297a0) + 0x18) as *const f32) }, hand);
        if on() {
            let mut n = NEXT.lock().unwrap();
            *WIDER.lock().unwrap() = if looks_wider() { wider(&n.view, &view, hand) } else { [0.0; 2] };
            (n.of, n.view) = (n.handed + 1, view);
            let of = n.of;
            n.hand[of as usize % 4] = (of, hand);
            // SAFETY: numbers of the program's own data: the steps of clocks 0 and 1 (`docs/ENGINE.md`, Time).
            let step = |clock: usize| unsafe { *((host::at(0xf297a0) + 0x10 * clock + 8) as *const f32) };
            n.steps[of as usize % 4] = (of, step(0), step(1));
            n.cut[of as usize % 4] = (of, n.view.get(CUT).is_none_or(|c| *c != 0));
            drop(n);
            CAME.notify_all();
        }
    }
}

/// A joint of an object, as it is in a frame. (`docs/ENGINE.md`, "Where a draw's place comes from".) It lies there until the world is updated again: by the
/// time the next frame's camera is known it is the next frame's.
#[derive(Clone, Copy)]
pub struct Joint {
    object: usize,
    number: u32,
    /// Where it is, in the world: three axes and its place, four numbers each.
    pub now: [f32; 16],
    /// What tells the object from another one that may lie there by then: its joints, its owner, how many bones it has.
    joints: usize,
    owner: usize,
    count: u32,
    /// Where the game has those bones for this frame, as the card reads them.
    bones: usize,
}
impl Joint {
    /// The joint a part of an object hangs on (or a lamp on it).
    ///
    /// # Safety
    /// An object of the engine's while a frame's draws are made of it, and one of its parts.
    pub unsafe fn of(object: usize, part: usize) -> Joint {
        // SAFETY: as the caller says.
        unsafe {
            let word = |at: usize| *((object + at) as *const usize);
            let (number, joints) = (*((part + 0x1a) as *const u16) as u32, word(0x30));
            Joint { object, number, now: *((joints + 64 * number as usize) as *const [f32; 16]), joints, owner: word(0x88), count: *((object + 0x54) as *const u16) as u32, bones: word(8) }
        }
    }
    /// What tells it from others.
    pub fn name(&self) -> (usize, u32) {
        (self.object, self.number)
    }
    /// Where it is by now, wherever that is.
    fn looked_at(&self) -> Option<[f32; 16]> {
        look::<16>(self.joints + 64 * self.number as usize)
    }
    #[cfg(test)]
    pub fn at(now: [f32; 16]) -> Joint {
        Joint { object: 0, number: 0, now, joints: 0, owner: 0, count: 0, bones: 0 }
    }
    /// Whether its object is still the one it was.
    fn is_there(&self) -> bool {
        let mut b = [0u8; 0x90];
        let word = |b: &[u8], at: usize| usize::from_le_bytes(b[at..at + 8].try_into().unwrap());
        sys::memory::peek(self.object, &mut b) && word(&b, 0x30) == self.joints && word(&b, 0x88) == self.owner && u16::from_le_bytes([b[0x54], b[0x55]]) as u32 == self.count
    }
    /// What takes a place that is given from a frame's origin (`world` leads from there into the world, `back` back) and hangs on the joint to where it is
    /// by now.
    fn goes(&self, world: &M4, back: &M4) -> Goes<M4> {
        match self.looked_at() {
            Some(n) if n == self.now => Goes::Stands,
            Some(n) if self.is_there() => self.goes_to(&n, world, back),
            _ => Goes::Unknown,
        }
    }
    /// The same to where the next frame has it.
    fn goes_to(&self, next: &[f32; 16], world: &M4, back: &M4) -> Goes<M4> {
        let (now, next) = (m4(&self.now), m4(next));
        if still(&now, &next) {
            return Goes::Stands;
        }
        inverse(&now).map_or(Goes::Stands, |n| Goes::By(mul(&mul(&mul(world, &n), &next), back)))
    }
    /// Whether that is the same joint in another frame.
    fn is(&self, o: &Joint) -> bool {
        (self.object, self.number, self.joints, self.owner, self.count) == (o.object, o.number, o.joints, o.owner, o.count)
    }
}
/// A draw as the engine puts it down for a frame, whatever it is for: its place from the frame's origin, and the joint it hangs on.
#[derive(Clone, Copy)]
struct Drawn {
    place: [f32; 12],
    on: Joint,
}
/// Each of the threads that make draws has a list of its own; those that were read, to be filled again.
type Drawings = Mutex<Vec<Drawn>>;
static DRAWINGS: Mutex<Vec<&'static Drawings>> = Mutex::new(Vec::new());
static EMPTY: Mutex<Vec<Vec<Drawn>>> = Mutex::new(Vec::new());
thread_local! {
    static MINE: &'static Drawings = {
        let l: &'static Drawings = Box::leak(Box::default());
        DRAWINGS.lock().unwrap().push(l);
        l
    };
}
/// The record that was made last in a thread's list of them (`to`: where they lie +0x78, how many +0x88; 128 bytes each: the object +0x10, its part +0x18, the
/// place +0x40).
fn note(to: usize) {
    if !noting() {
        return;
    }
    // SAFETY: the engine's own list, which this thread alone fills, and what the engine's own function has just read to fill it.
    let d = unsafe {
        let n = *((to + 0x88) as *const i32);
        let at = *((to + 0x78) as *const usize) + (n - 1).max(0) as usize * 0x80;
        let place = &*((at + 0x40) as *const [f32; 16]);
        Drawn { place: std::array::from_fn(|i| place[i / 3 * 4 + i % 3]), on: Joint::of(*((at + 0x10) as *const usize), *((at + 0x18) as *const usize)) }
    };
    MINE.with(|l| l.lock().unwrap().push(d));
}
/// Somebody whose bones the card reads twice in a frame, as they are and as they were: where the game has those (by the two together somebody is found:
/// one alone could be left over from a frame before).
#[derive(Clone, Copy)]
struct Person {
    bones: (usize, usize),
    of: Joint,
}
static PEOPLE: Mutex<Vec<Person>> = Mutex::new(Vec::new());
impl Person {
    /// The first `n` bones for the card as the joints are by now (as 0x4b2620 makes them): what leads back from a bone to its joint at rest, and where that
    /// one is.
    fn bones(&self, n: usize) -> Option<Vec<[f32; 4]>> {
        if n == 0 || n > self.of.count as usize {
            return None;
        }
        let rest = look_word(look_word(look_word(self.of.owner + 0x3f0)? + 0x10)? + 0x80)?;
        let (mut back, mut joints) = (vec![0.0; 12 * n], vec![0.0; 16 * n]);
        if !look_into(rest, &mut back) || !look_into(self.of.joints + 64, &mut joints) {
            return None;
        }
        Some(back.chunks_exact(12).zip(joints.chunks_exact(16)).flat_map(|(b, j)| card_bone(b, j)).collect())
    }
}
/// A lamp of an object: where it is (from the frame's origin, to find its entry by), and what it hangs on.
struct LampOf {
    at: [u32; 3],
    of: Joint,
}
static LAMPS: Mutex<Vec<LampOf>> = Mutex::new(Vec::new());
/// A lamp with a glare (class 0x76) that a view of the frame looks for: where it is, in the world, and what it hangs on (nought: nothing).
#[derive(Clone, Copy)]
struct Glow {
    lamp: usize,
    on: usize,
    at: [f32; 3],
}
static GLOWS: Mutex<Vec<Glow>> = Mutex::new(Vec::new());
impl Glow {
    /// As the engine works it out each time somebody asks (0x68f280): from its own place on a joint of what it hangs on.
    fn of(lamp: usize) -> Option<Glow> {
        let on = {
            let mut b = [0; 8];
            sys::memory::peek(lamp + 0x38, &mut b).then(|| usize::from_le_bytes(b))?
        };
        // (Which joint +0xec, whether it hangs on one +0xf0, its place there or in the world +0x120.)
        let own = look::<16>(lamp + 0xec)?;
        let p = [own[13], own[14], own[15]];
        if on == 0 || own[1].to_bits() & 0xff == 0 {
            return Some(Glow { lamp, on: 0, at: p });
        }
        let joint = look::<16>((look_word(on + 0x288)? as isize + 0x40 * (own[0].to_bits() as i32 as isize + 1)) as usize)?;
        Some(Glow { lamp, on, at: std::array::from_fn(|c| (0..3).map(|k| p[k] * joint[4 * k + c]).sum::<f32>() + joint[12 + c]) })
    }
    /// How far it goes until it is as it is there. (Hung on something else by then, or put somewhere else: nobody knows.)
    fn goes(&self, next: &Glow) -> Option<V3> {
        let s: V3 = std::array::from_fn(|i| next.at[i] as f64 - self.at[i] as f64);
        (next.on == self.on && s.iter().all(|x| x.abs() < 150.0)).then_some(s)
    }
}
/// The frame's lamps: how many (one that shines nowhere comes behind them), how many there is room for, where their two lists lie, how large the picture is
/// that their planes are given for.
#[derive(Clone, Default)]
struct Lit {
    count: usize,
    room: usize,
    lists: [usize; 2],
    size: [i32; 2],
    /// Those the engine wrote itself, by the first's number and how many. (For the lights of particles it only keeps places: a program of the card's writes
    /// them, and what the game's memory has there is left from another frame.)
    own: Vec<(u32, u32)>,
}
/// Bytes of a lamp in the two: how it shines (its place first, a cone's way at +0x30), and where (its place, its reach, four planes).
const LAMP: [usize; 2] = [176, 80];
static LISTED: Mutex<Lit> = Mutex::new(Lit { count: 0, room: 0, lists: [0; 2], size: [0; 2], own: Vec::new() });
static ADDED: Mutex<Vec<(u32, u32)>> = Mutex::new(Vec::new());
/// The engine added `n` lamps, the first of them with this number.
pub fn lamps_added(first: i32, n: usize) {
    if noting() && n > 0 {
        ADDED.lock().unwrap().push((first.max(0) as u32, n as u32));
    }
}
/// For tests (`between check`): the lists as they were when they were done, to see whether they still are that when the pictures between are made.
static CHECK: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static CHECKED: Mutex<Option<(usize, [Vec<u32>; 2])>> = Mutex::new(None);
/// The frame's lists of lamps are done (0x1927c0, which forgets where they lie): so many lamps, there.
pub fn lamps(count: usize, room: usize, lists: [usize; 2]) {
    if noting() {
        // SAFETY: the engine's own numbers: how large the scene is drawn.
        let size = unsafe { *(host::at(0xf8_4ee0) as *const [i32; 2]) };
        let own = std::mem::take(&mut *ADDED.lock().unwrap());
        *LISTED.lock().unwrap() = Lit { count, room, lists, size, own };
        if CHECK.load(Relaxed) {
            // SAFETY: the engine's own lists, just filled.
            let copy = |i: usize| unsafe { std::slice::from_raw_parts(lists[i] as *const u32, (count + 1) * LAMP[i] / 4) }.to_vec();
            *CHECKED.lock().unwrap() = Some((lists[0], [copy(0), copy(1)]));
        }
    }
}
host::for_game! {
    /// Where a draw's thing was the frame before: into `to` (four rows), from its object, the part of it and the part's mesh.
    fn place_before_(to: *mut f32, object: usize, part: usize, mesh: usize, origin: Four) -> *mut f32 {
        let r = own::place_before()(to, object, part, mesh, origin);
        // (Asked for in the step that draws how far everything moved, which reads somebody's bones at +8 and +0x10.)
        // SAFETY: what the engine's own function has just read.
        unsafe {
            let bones = *((object + 8) as *const (usize, usize));
            if noting() && *((object + 0x54) as *const u16) > 1 && bones.0 != 0 && bones.1 != 0 {
                PEOPLE.lock().unwrap().push(Person { bones, of: Joint::of(object, part) });
            }
        }
        r
    }
    fn record_one_(to: usize, a: u32, b: u32, flags: u32, pass: usize, object: usize, part: usize) {
        own::record_one()(to, a, b, flags, pass, object, part);
        crate::look::gave();
        note(to);
    }
    fn record_two_(to: usize, pass: usize, view: usize, object: usize, part: usize) {
        own::record_two()(to, pass, view, object, part);
        crate::look::gave();
        note(to);
    }
    fn record_three_(to: usize, order: usize, pass: usize, object: usize, part: usize) {
        own::record_three()(to, order, pass, object, part);
        note(to);
    }
    /// Whether a lamp with a glare is there to be seen: asked for each before its shape is drawn that the card counts (0x1c2370).
    fn lamp_seen_(lamp: usize) -> usize {
        let r = own::lamp_seen()(lamp);
        if r & 0xff != 0 && noting()
            && let Some(g) = Glow::of(lamp)
        {
            GLOWS.lock().unwrap().push(g);
        }
        r
    }
    /// An object's lamp is added to those a thread has found so far (`to`: how many at +0xa0, how they shine at +0x90).
    fn object_lamp_(to: usize, pass: usize, object: usize, lamp: usize) {
        // SAFETY: the engine's own list, which this thread alone fills, and the object the lamp is on, as the engine's own function reads them.
        let count = || unsafe { *((to + 0xa0) as *const i32) };
        let were = count();
        own::object_lamp()(to, pass, object, lamp);
        let n = count();
        // SAFETY: as above.
        let part = |i: usize| unsafe { *((to + 0x90 + 8 * i) as *const usize) } + (n - 1) as usize * LAMP[i];
        let entry = || part(0);
        let there = n != were && n > 0;
        crate::look::lamp(object, lamp, if there { entry() } else { 0 }, if there { part(1) } else { 0 });
        if noting() && n != were && n > 0 {
            // (Where the object has its place before, +0x38 and +0x48, stands the one it had before it was last put anywhere, for a lamp of a scene metres away and minutes old. So its last step is told
            // by the frame before, `lamps_on`.)
            let (at, of) = unsafe { (*(entry() as *const [u32; 3]), Joint::of(object, lamp)) };
            LAMPS.lock().unwrap().push(LampOf { at, of });
        }
    }
}
/// Numbers of the game's, read by the system: what the object that had them was may be gone by now.
fn look<const N: usize>(at: usize) -> Option<[f32; N]> {
    let mut to = [0.0f32; N];
    look_into(at, &mut to).then_some(to)
}
fn look_into(at: usize, to: &mut [f32]) -> bool {
    // SAFETY: plain numbers either way.
    sys::memory::peek(at, unsafe { std::slice::from_raw_parts_mut(to.as_mut_ptr().cast::<u8>(), 4 * to.len()) })
}
fn look_word(at: usize) -> Option<usize> {
    let mut b = [0; 8];
    sys::memory::peek(at, &mut b).then(|| usize::from_le_bytes(b)).filter(|a| *a != 0)
}
/// A bone as the card reads it, three rows: each has one of the world's axes for the three of the bone's and for its place.
fn card_bone(back: &[f32], joint: &[f32]) -> [[f32; 4]; 3] {
    std::array::from_fn(|c| std::array::from_fn(|k| (0..3).map(|j| back[4 * j + k] * joint[4 * j + c]).sum::<f32>() + if k == 3 { joint[12 + c] } else { 0.0 }))
}
/// How much further to each side the engine looks for what a frame shows (parts of half the picture), so that nothing is missing along the
/// edge that the pictures after it turn to: the next camera isn't known yet, so it is taken to go on as it went, somewhat faster.
static WIDER: Mutex<[f32; 2]> = Mutex::new([0.0; 2]);
/// For tests: so many hundredths of a degree at least (a frame is to be drawn for a camera that far away: `between wide`), and whether the lights' step gets
/// its places from the picture's eye (`between eye`, to compare).
static WIDE: AtomicU32 = AtomicU32::new(0);
static NO_EYE: AtomicU8 = AtomicU8::new(0);
/// Whether the engine is to look for more than the frame itself shows.
pub fn looks_wider() -> bool {
    noting() || WIDE.load(Relaxed) > 0
}
fn wider(last: &[u8], now: &[u8], hand: f64) -> [f32; 2] {
    let (Some(l), Some(n)) = (View::read(last), View::read(now)) else { return [0.0; 2] };
    static LAST: Mutex<Option<(V3, f64)>> = Mutex::new(None);
    let before = LAST.lock().unwrap().replace(n.step(&l));
    if !n.follows(&l, before, hand) {
        return [0.0; 2];
    }
    let far = (0..3).map(|i| (n.eye[i] - l.eye[i]).powi(2)).sum::<f64>().sqrt();
    let cos = ((0..3).map(|i| (0..3).map(|k| n.axes[i][k] * l.axes[i][k]).sum::<f64>()).sum::<f64>() - 1.0) / 2.0;
    // (Something two metres away goes by at the side as fast as the way says.)
    let more = (0.3f64.to_radians() + 1.25 * cos.clamp(-1.0, 1.0).acos() + (far / 200.0).atan()).max((WIDE.load(Relaxed) as f64 / 100.0).to_radians());
    [0x5a0, 0x5a4].map(|at| {
        let half = f32::from_le_bytes(now[at..at + 4].try_into().unwrap()) as f64;
        (((half.atan() + more).min(1.45).tan() / half.max(1e-3)) - 1.0).clamp(0.0, 1.0) as f32
    })
}
/// Lets the engine make the planes it looks for things by (from the part of the picture at +0x5bc of the view, all of it as a rule) that much
/// further out.
pub fn looking_wider(view: usize, planes: impl FnOnce()) {
    let by = *WIDER.lock().unwrap();
    // SAFETY: the engine's view, on the main thread, which made it and uses it next.
    unsafe {
        let part = (view + 0x5bc) as *mut [f32; 4];
        let was = part.read_unaligned();
        part.write_unaligned([was[0] - by[0], was[1] - by[1], was[2] + by[0], was[3] + by[1]]);
        planes();
        part.write_unaligned(was);
    }
}
/// Where the scene's camera stands now, and the way it looks. For the game's main thread.
pub fn looks() -> Option<([f64; 3], [f64; 3])> {
    View::read(&scene_view()).map(|v| v.looks())
}
/// The origin the scene's places are given from while a frame is made. For whoever works on its lists.
pub fn origin() -> Option<[f64; 3]> {
    View::read(&scene_view()).map(|v| v.origin)
}
fn scene_view() -> Vec<u8> {
    // SAFETY: the engine's own pointer to the scene's view, an object larger than what is read of it.
    unsafe {
        match *(host::at(0x81a41f8) as *const usize) {
            0 => Vec::new(),
            camera => std::slice::from_raw_parts(camera as *const u8, VIEW).to_vec(),
        }
    }
}
/// How many times as long the game's step to the frame after `frame` is as the one to it was. The camera's way to the next frame is known, but how far
/// everything else goes until then isn't: only how far it went in its last step. Where frames don't come evenly that is too far or not far enough by as
/// much as the steps differ (at a frame of the pause menu, which has none: at all).
fn longer(frame: u64) -> f64 {
    let n = NEXT.lock().unwrap();
    let step = |f: u64| Some(n.steps[f as usize % 4]).filter(|s| s.0 == f).map(|s| s.1 as f64);
    match (step(frame), step(frame + 1)) {
        (Some(last), Some(next)) if last > 1e-6 => next.max(0.0) / last,
        _ => 1.0,
    }
}
/// How much of the frame's own motion blur a picture `part` of the way from `frame` to the next one gets, whose picture before was `past` of the way from the frame before to this one. The
/// blur shows so much of a second's movement, whatever the frame's length (`effects.rs`, `longer`); such a picture moved for as long as lies between those two, which is longer or shorter where
/// frames don't come evenly. (Seen on 2026-12-24 with a frame of 65 ms behind one of 24: between them nearly twice the blur of either.)
fn spans(frame: u64, past: f64, part: f64) -> f64 {
    let n = NEXT.lock().unwrap();
    let step = |f: u64| Some(n.steps[f as usize % 4]).filter(|s| s.0 == f).map(|s| s.2 as f64).filter(|s| (0.0..1.0).contains(s));
    let Some(last) = step(frame) else { return 1.0 };
    blurs(last, step(frame + 1).unwrap_or(last), past, part)
}
fn blurs(last: f64, next: f64, past: f64, part: f64) -> f64 {
    let span = (1.0 - past).max(0.0) * last + part * next;
    if last > 1e-5 && span > 1e-5 { (last / span).min(20.0) } else { 1.0 }
}
/// The share of its last step that a thing goes on in a picture `part` of the way to the next frame. (Not so far that a limb which turns would come out
/// longer than it is.)
fn share_of_step(part: f64, longer: f64) -> f64 {
    (part * longer).min(1.5)
}
/// How well the next places of things were foreseen, since this was last asked. Test runs only.
#[derive(Default)]
pub struct Foreseen {
    /// Steps compared with the ones before them, and how far off those were as a forecast, as they are and as long as the clock says (centimetres, summed).
    pub steps: u64,
    pub as_last: f64,
    pub by_clock: f64,
    /// How many of them had been known ahead, and how far off that was.
    pub known: u64,
    pub off: f64,
    /// Parts that were found by the object they belong to alone; how often the next frame had been handed over before its places were read.
    pub parts: u64,
    pub late: u64,
    /// How often what was noted of the next frame didn't say it either.
    pub blind: u64,
    /// Lamps that went along with something; what noting all this takes of the game's own time (nanoseconds).
    pub lamps: u64,
    pub noting: u64,
    /// People whose bones are found twice, now and as they were; those found once; those of whom the next frame's were known.
    pub people: [u64; 3],
    /// Draws noted, and joints they hang on; microseconds to look those up, and to lay everything on its way after that.
    pub draws: u64,
    pub joints: u64,
    pub looking: u64,
    pub laying: u64,
    /// Lamps of the frames, those noted on objects, those with glares.
    pub lit: [u64; 3],
    /// The laying out by its parts (microseconds): what moves, shadows, all ways to the picture, people, lamps, light.
    pub parts_of_it: [u64; 6],
}
static FORESEEN: Mutex<Foreseen> =
    Mutex::new(Foreseen { steps: 0, as_last: 0.0, by_clock: 0.0, known: 0, off: 0.0, parts: 0, late: 0, blind: 0, lamps: 0, noting: 0, people: [0; 3], draws: 0, joints: 0, looking: 0, laying: 0, lit: [0; 3], parts_of_it: [0; 6] });
pub fn foreseen() -> Foreseen {
    std::mem::take(&mut *FORESEEN.lock().unwrap())
}
/// The camera of the frame after `frame`, waited for until then. None: it hasn't come, or that frame has come without one (the game's
/// clock stands still).
fn next_view(frame: u64, until: Instant) -> Option<Vec<u8>> {
    let mut n = NEXT.lock().unwrap();
    loop {
        if n.of > frame {
            return Some(n.view.clone());
        }
        let left = until.saturating_duration_since(Instant::now());
        if n.handed > frame || left.is_zero() {
            return None;
        }
        n = CAME.wait_timeout(n, left).unwrap().0;
    }
}

/// For tests: how many lamps the frame has.
pub fn lamps_listed() -> usize {
    LISTED.lock().unwrap().count
}
/// All that was noted since the last frame was handed over.
fn notes_of(frame: u64, whole: bool) -> Notes {
    let drawn = {
        let mut empty = EMPTY.lock().unwrap();
        DRAWINGS.lock().unwrap().iter().map(|l| std::mem::replace(&mut *l.lock().unwrap(), empty.pop().unwrap_or_default())).filter(|l| !l.is_empty()).collect()
    };
    let (people, lamps, glows) = (std::mem::take(&mut *PEOPLE.lock().unwrap()), std::mem::take(&mut *LAMPS.lock().unwrap()), std::mem::take(&mut *GLOWS.lock().unwrap()));
    Notes { frame, whole, drawn, people, lamps, glows, lit: std::mem::take(&mut *LISTED.lock().unwrap()), hud: crate::marks::of_this() }
}
/// What goes with a frame that is handed over: the scene's camera, and the pictures tests want of the frame itself (`shown`: where the
/// picture to be shown lies).
pub fn noted(frame: u64, shown: usize) -> (Vec<u8>, Vec<Wanted>) {
    // (What was noted until now is this frame's, all else the next one's.)
    let whole = NOTING.swap(on() && (MODE.load(Relaxed) != AUTO || RIGHT.load(Relaxed) > 0), Relaxed);
    if !on() {
        if whole {
            drop(notes_of(frame, whole));
        }
        // (An upscaler wants to know the camera, and so does the watch over the pictures.)
        return if crate::upscaler::on() || crate::watching::on() { (scene_view(), Vec::new()) } else { Default::default() };
    }
    {
        let t = Instant::now();
        let notes = notes_of(frame, whole);
        let mut n = NEXT.lock().unwrap();
        n.handed = frame;
        n.known[frame as usize % 4] = notes;
        FORESEEN.lock().unwrap().noting += t.elapsed().as_nanos() as u64;
    }
    CAME.notify_all();
    let notes = scene_view();
    let t = std::mem::take(&mut *TEST.lock().unwrap());
    let mut wanted = Vec::new();
    if let Some(name) = &t.same {
        wanted.extend(images(&format!("{name}-a"), shown));
    }
    if let Some(name) = &t.keep {
        wanted.extend(images(name, shown));
    }
    if let Some(name) = &t.look {
        wanted.extend(images(&format!("{name}-a"), shown));
    }
    if t.keep.is_some() || t.same.is_some() || t.with.is_some() || t.look.is_some() {
        ASKED.lock().unwrap().push((frame, t));
    }
    (notes, wanted)
}

// --- How many -------------------------------------------------------------------------------------------------------------------

/// How many pictures between two frames: 0 none, up to `MOST` that many, `AUTO` as many as there is room for.
static MODE: AtomicU8 = AtomicU8::new(0);
const AUTO: u8 = 9;
/// Microseconds the card takes for one of the game's frames, and for a picture between.
static TAKES: [AtomicU32; 2] = [const { AtomicU32::new(0) }; 2];
pub fn takes(between: bool) -> Duration {
    Duration::from_micros(TAKES[between as usize].load(Relaxed) as u64)
}
/// Pictures shown from one of the game's frames to the next, that one among them (1: none between).
static SHARE: AtomicU32 = AtomicU32::new(1);
pub fn share() -> u32 {
    SHARE.load(Relaxed)
}
/// How many between two frames there is room for (`Room`).
static RIGHT: AtomicU32 = AtomicU32::new(0);
/// Whether it is noted now what the frame under way is drawn from (who hangs on what, people, lamps, signs), and the engine looks further to its sides, for pictures to come after it.
///
/// It changes only where a frame is handed over. So all of a frame is noted or nothing, and one of which nothing is gets no pictures. (On 2026-12-26 it went by how many pictures the last frame
/// had really got: the first frame after a pause had none of it or half, the one a scene is cut to always. What moved in it then went on as in the step before, across the cut too: for one
/// picture a head was somewhere else, a hand came up in front of the face, the lamps' light lay otherwise.)
static NOTING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub fn noting() -> bool {
    NOTING.load(Relaxed)
}
/// Since this was last asked: pictures between frames made, frames without because the next camera didn't come, because the camera was put
/// somewhere else, because nothing moved; microseconds waited for cameras, and gathering what changes; how often there were more or fewer from then on.
static COUNTS: [AtomicU64; 7] = [const { AtomicU64::new(0) }; 7];
pub fn counted() -> [u64; 7] {
    std::array::from_fn(|i| COUNTS[i].swap(0, Relaxed))
}

/// Since this was last asked: how far at most a frame's camera was from where its pictures had been told it would be (centimetres, degrees).
static OFF: Mutex<[f64; 2]> = Mutex::new([0.0; 2]);
pub fn off() -> [f64; 2] {
    std::mem::take(&mut *OFF.lock().unwrap())
}

/// How long the last frames took, and how many pictures there is room for. (The rule is another port's, `native/between.rs`, as the
/// another port has it, `render/between.rs`.)
#[derive(Default)]
struct Room {
    /// For each of the last frames: when it was handed over, what the card had worked on frames and on pictures between them by then
    /// (nanoseconds), how many of these there were; how long the game had waited in all, and how much of that for the card (microseconds).
    past: VecDeque<(Instant, u64, u64, u64, (u64, u64))>,
    /// So many now, and since when another number would have been right.
    number: usize,
    other: Option<Instant>,
    /// When there may be more again.
    more: More,
    /// Milliseconds the game would take from one frame to the next with none between and no limit; what the card takes for a frame, and for a picture between.
    own: f64,
    work: (f64, f64),
    /// By how much that is longer than what the game or the card works on a frame, the longer of the two: they don't work side by side all the time. Learned while there are none between.
    over: f64,
    /// From one frame to the next.
    each: f64,
    /// Milliseconds from picture to picture with none between, as it was last; when it is to be seen whether more come with them; until when there are none because they brought too little, and how long
    /// that is.
    alone: f64,
    looks: Option<Instant>,
    none: Option<(Instant, Duration)>,
}
/// Frames looked back over.
const PAST: usize = 24;
/// So long after the first pictures between came it is looked at what they brought, and so many times as many pictures have to be shown.
const LOOKS: Duration = Duration::from_millis(700);
const BRINGS: f64 = 1.15;
/// Whether that many pictures between are worth it: `each` milliseconds from one frame of the game's to the next with them, `alone` without any.
fn brings(alone: f64, each: f64, number: usize) -> bool {
    alone <= 0.0 || each / (number + 1) as f64 * BRINGS <= alone
}
impl Room {
    /// A frame was handed over: how many pictures after it.
    fn frame(&mut self, k: &Card) -> usize {
        let c = |i: usize| k.worked[i].load(Relaxed);
        let now = (Instant::now(), c(0), c(1), c(3), crate::display::waits());
        // (Something was loaded, or it stood still: counted anew.)
        if self.past.back().is_some_and(|p| now.0 - p.0 > Duration::from_millis(100)) {
            self.past.clear();
        }
        self.past.push_back(now);
        if self.past.len() <= PAST {
            return self.number;
        }
        let old = self.past.pop_front().unwrap();
        let ms = |n: u64| n as f64 / 1e6;
        self.each = (now.0 - old.0).as_secs_f64() * 1e3 / PAST as f64;
        let card = ms(now.1 - old.1) / PAST as f64;
        // (Where none was made lately: most of what the frame takes.)
        let made = now.3 - old.3;
        let more = if made > 4 { ms(now.2 - old.2) / made as f64 } else { card * 0.9 };
        self.work = (card, more);
        [card, more].iter().zip(&TAKES).for_each(|(ms, to)| to.store((ms * 1e3) as u32, Relaxed));
        let waited = [now.4.0 - old.4.0, now.4.1 - old.4.1].map(|us| us as f64 / 1e3 / PAST as f64);
        (self.own, self.over) = own_time(self.number == 0, self.over, self.each, waited, card);
        let mut right = room(self.number, self.own, self.work, limit());
        // (What they cost differs from PC to PC, and with what else goes on there. So it is seen whether they bring anything; and if not there are none for a while, longer each time. After the author's
        // another port. Until 2026-12-29 a street where the card was the limit went from 314 frames a second to 150 and as many between, for no more pictures shown and the controls later: `bc1`.)
        if self.number == 0 {
            (self.alone, self.looks) = (self.each, None);
            if self.none.is_some_and(|x| now.0 < x.0) {
                right = 0;
            }
        } else if self.looks.is_some_and(|t| now.0 >= t) {
            self.looks = None;
            if !brings(self.alone, self.each, self.number) {
                let wait = self.none.map_or(Duration::from_secs(20), |x| (x.1 * 2).min(Duration::from_secs(320)));
                say!("{} pictures between two frames brought {:.2} times as many as none: none for {} s", self.number, self.alone * (self.number + 1) as f64 / self.each, wait.as_secs());
                self.none = Some((now.0 + wait, wait));
                (self.number, self.other) = (0, None);
                RIGHT.store(0, Relaxed);
                return 0;
            }
            self.none = None;
        }
        // (Soon fewer, more only after a while: the number is to stay the same while the player looks about.)
        if right == self.number {
            self.other = None;
            self.more.holds(now.0);
        } else if self.other.get_or_insert(now.0).elapsed() >= if right > self.number { self.more.after() } else { Duration::from_millis(150) } {
            self.more.changes(right > self.number, now.0);
            COUNTS[6].fetch_add(1, Relaxed);
            if self.number == 0 {
                self.looks = Some(now.0 + LOOKS);
            }
            (self.number, self.other) = (right, None);
        }
        RIGHT.store(self.number as u32, Relaxed);
        self.number
    }
}
/// How long more pictures have to be right before there are more. Where that didn't hold (beside other programs what the card takes for the same work goes up and down, and there was one between two
/// frames for a third of a second, then none for half a second, over and over) it is twice as long each time, up to eight seconds, until a number has held for ten.
#[derive(Default)]
struct More {
    waits: Duration,
    since: Option<Instant>,
}
impl More {
    fn after(&self) -> Duration {
        self.waits.max(Duration::from_millis(500))
    }
    fn changes(&mut self, up: bool, now: Instant) {
        if up {
            self.since = Some(now);
        } else if self.since.take().is_some_and(|t| now - t < Duration::from_secs(10)) {
            self.waits = (self.after() * 2).min(Duration::from_secs(8));
        }
    }
    fn holds(&mut self, now: Instant) {
        if self.since.is_some_and(|t| now - t >= Duration::from_secs(10)) {
            *self = More::default();
        }
    }
}
/// How many a number of the player's own choice, `most`, may bring: as many as leave the game thirty frames a second of its own, under a limit or V-Sync, which hold all pictures together, as by what the
/// card can do. (With 4x at a limit of 60 it had fifteen, and moved and answered like that: the author, 2026-12-29. After their other ports ports, `allowed` and `Leaves` there.)
#[derive(Default)]
struct Leaves {
    number: Option<usize>,
    other: Option<Instant>,
    more: More,
}
impl Leaves {
    fn frame(&mut self, work: (f64, f64), limit: f64, most: usize) -> usize {
        let most = under(limit, most);
        let is = self.number.unwrap_or(most).min(most);
        if work.0 == 0.0 {
            return is;
        }
        let (right, now) = (leaves(is, work, most), Instant::now());
        self.more.holds(now);
        if right == is {
            self.other = None;
        } else if self.other.get_or_insert(now).elapsed() >= if right > is { self.more.after() } else { Duration::from_millis(250) } {
            self.more.changes(right > is, now);
            self.other = None;
            self.number = Some(right);
            return right;
        }
        self.number = Some(is);
        is
    }
}
/// So many of these fit under a limit of so many pictures a second. (A hair more than thirty isn't asked: 59.94 is a limit of 60.)
fn under(limit: f64, most: usize) -> usize {
    ((limit / 29.5) as usize).saturating_sub(1).min(most)
}
/// By the card's milliseconds for a frame and for one between, with `is` of them now. (More only where they surely leave the game its thirty.)
fn leaves(is: usize, work: (f64, f64), most: usize) -> usize {
    let whole = |n: usize| work.0 + n as f64 * work.1;
    if is > 0 && whole(is) > 34.0 {
        return (1..is).rev().find(|n| whole(*n) <= 34.0).unwrap_or(0);
    }
    (is + 1..=most).take_while(|n| whole(*n) <= 30.0).last().unwrap_or(is)
}

/// How long the game would take from one frame to the next by itself, without a limit and with none between, and how much longer that is than the work on one (`Room::over`). A frame came every
/// `each` milliseconds, `waited` of them the game stood still (in all, and of that for the card), and the card worked `card` on it. While there are none between (`alone`) that is what a frame takes
/// less what it was held for the limit and the display; with some it is held for them too, so there it goes by the work on it. (Until 2026-12-26 the time from frame to frame counted as the
/// game's own, however long it was held in it: with one between and V-Sync a frame lasts two of the display's steps, so the one between was always found to be right, and a game that made 165 frames
/// a second by itself stayed at 83 with one between them each.)
fn own_time(alone: bool, over: f64, each: f64, waited: [f64; 2], card: f64) -> (f64, f64) {
    let work = (each - waited[0]).max(card).max(0.05);
    let mut over = if over == 0.0 { 1.15 } else { over };
    if alone {
        let took = each - (waited[0] - waited[1]);
        over += ((took / work).clamp(1.0, 1.6) - over) * 0.1;
    }
    (work * over, over)
}
/// The most pictures a second: the limit that is set, and the display's own rate where frames wait for it.
fn limit() -> f64 {
    let set = match crate::display::most() {
        0 => f64::MAX,
        n => n as f64 / 1e3,
    };
    // (Behind other windows it may take far fewer than it shows.)
    let takes = crate::window::SHOWS.get().and_then(|s| s.takes()).map_or(f64::MAX, |t| t * 1.02);
    // (And nobody sees more than the display shows, whether frames wait for it or not.)
    let display = match crate::window::display_rate() {
        n @ 20_001.. => n as f64 / 1e3,
        _ => f64::MAX,
    };
    set.min(display).min(takes)
}
/// How many pictures to put in between. The game takes `own` milliseconds for a frame by itself, the card `work` for it and for each one
/// between, and no more than `limit` a second are shown. One more is right
/// - where nearly a third more pictures are shown with it,
/// - and where neither the card's work for it nor the limit's share hold the game's own frames up much (an eighth longer at most), or they
///   still come so fast that nobody feels a difference (240 a second; under a limit 60, as on the console).
///
/// What there is `now` stays where it wouldn't come: the number is not to change all the time.
fn room(now: usize, own: f64, work: (f64, f64), limit: f64) -> usize {
    let own = own.max(work.0);
    // The game's own frame with so many between: by the card's work, and held for the limit; what is shown then.
    let held = |n: usize| (n + 1) as f64 * 1e3 / limit;
    let with = |n: usize| own.max(work.0 + n as f64 * work.1).max(held(n));
    let shown = |n: usize| (n + 1) as f64 / with(n);
    let right = |n: usize| {
        let (more, longer, k) = if n > now { (1.3, 1.12, 1.0) } else { (1.12, 1.3, 1.05) };
        let least = if held(n) >= work.0 + n as f64 * work.1 { 16.9 } else { 4.2 };
        with(n) <= (own * longer).max(least * k) && shown(n) >= shown(n - 1) * more
    };
    (1..=MOST).take_while(|n| right(*n)).last().unwrap_or(0)
}

/// `between ...` in a list of steps.
static TELL_PEOPLE: AtomicU8 = AtomicU8::new(0);
static EVERY: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
static AHEAD: AtomicU8 = AtomicU8::new(0);
/// The number holds whatever the game is left with: for tests.
static FIXED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub fn step(words: &[&str]) -> Result<(), String> {
    let k = draw::card().ok_or("there is no card")?;
    let on = |on: bool| {
        if on && k.follow.lock().is_none() {
            *k.follow.lock() = Some(Box::<Between>::default());
        }
        k.g.for_more.store(on, Relaxed);
        k.between_on.store(on, Relaxed);
    };
    let mut t = TEST.lock().unwrap();
    match words {
        ["auto"] => {
            MODE.store(AUTO, Relaxed);
            on(true);
        }
        // (The player's choice: twice, three or four times the game's own frames, where that leaves it thirty.)
        [n @ ("2x" | "3x" | "4x")] => {
            FIXED.store(false, Relaxed);
            MODE.store(n.as_bytes()[0] - b'1', Relaxed);
            on(true);
        }
        ["off"] => {
            MODE.store(0, Relaxed);
            SHARE.store(1, Relaxed);
            on(false);
        }
        ["same", name] => t.same = Some(name.to_string()),
        ["keep", name] => t.keep = Some(name.to_string()),
        ["with", name] => t.with = Some(name.to_string()),
        ["look", name] => t.look = Some(name.to_string()),
        ["wide", degrees] => WIDE.store((degrees.parse::<f64>().map_err(|e| e.to_string())? * 100.0) as u32, Relaxed),
        ["check"] => CHECK.store(true, Relaxed),
        // (Pictures only behind every so many frames, each the first behind a pause: as it is where the PC has room for one now and then.)
        ["every", n] => EVERY.store(n.parse().map_err(|_| "between every <frames>")?, Relaxed),
        // (Every picture between is handed to the card so many milliseconds later, for the next frame's work to get as far ahead of it as it can: what comes too
        // early for the pictures once in ten thousand on a busy PC does so all the time then.)
        // (To compare: whether the engine's compute lists take everything that waits to be sent along, as until 2026-12-24.)
        ["takes", what @ ("all" | "needs")] => k.take_all.store(*what == "all", Relaxed),
        // (To try what is seldom otherwise: the next frame is always read too late, so that all comes from what was noted of it; or nothing is known of it, and everything goes on as it went.)
        ["ahead", what @ ("now" | "notes" | "guessed")] => AHEAD.store(match *what { "now" => 0, "notes" => 1, _ => 2 }, Relaxed),
        ["late", ms] => k.late.store(ms.parse().map_err(|_| "between late <milliseconds>")?, Relaxed),
        ["eye", on @ ("on" | "off")] => NO_EYE.store((*on == "off") as u8, Relaxed),
        ["rules", file] => {
            let text = std::fs::read_to_string(file).map_err(|e| format!("{file}: {e}"))?;
            *TRIED.lock().unwrap() = Some(read_rules(&text)?);
        }
        // (With none: the frames are made so that they can be run again, and nothing more.)
        [n] if n.parse::<u8>().is_ok_and(|n| n as usize <= MOST) => {
            FIXED.store(true, Relaxed);
            MODE.store(n.parse().unwrap(), Relaxed);
            on(true);
        }
        ["signs", on] => crate::marks::ON.store(*on != "off", Relaxed),
        // (Whose bones the next frames' draws read, and who of them is known: into the log.)
        ["people"] => TELL_PEOPLE.store(2, Relaxed),
        _ => return Err("between auto | off | 2x | 3x | 4x | signs on|off | 0 to 3 | same <name> | keep <name> | with <name> | look <name>".into()),
    }
    if t.same.is_some() || t.keep.is_some() || t.with.is_some() {
        on(true);
    }
    Ok(())
}

// --- What a frame's pictures are made from --------------------------------------------------------------------------------------

/// A picture to come after the frame: for which camera, how far from the frame to the next, and for tests the files' name.
struct Planned {
    to: View,
    part: f64,
    /// How much further everything else is by then, in shares of its last step (`share_of_step`).
    on: f64,
    name: String,
    test: bool,
}
/// What the picture in a place was drawn for: after which frame, for which camera, how far from it to the next.
struct Past {
    frame: u64,
    view: View,
    part: f64,
}

/// Where things are in the next frame (`Between::look_ahead`).
#[derive(Default)]
struct Ahead {
    /// By a joint's number: which of `ways` it goes.
    of: Vec<Goes<u32>>,
    /// What takes a place that hangs on a joint to where it is in the next frame, given from this one's origin both.
    ways: Vec<M4>,
    /// People's bones, by where the game has this frame's and those of the one before.
    bones: Vec<((usize, usize), Vec<[f32; 4]>)>,
    /// The same as `ways` for the lamps on objects, and how far those with glares go (by their number in the notes; none: nobody knows).
    lamps: Vec<Goes<M4>>,
    glows: Vec<Option<V3>>,
    /// Where the points are that the HUD's signs hang on.
    signs: Vec<V3>,
    /// What the rows of its shapes that hang on none change by, and how far its texts go, in the menus' units.
    slides: Vec<Option<[f32; 16]>>,
    texts: Vec<Option<[f32; 2]>>,
}
impl Ahead {
    /// Where the next of the joints goes.
    fn put(&mut self, goes: Goes<M4>) {
        self.of.push(match goes {
            Goes::By(m) => {
                self.ways.push(m);
                Goes::By(self.ways.len() as u32 - 1)
            }
            Goes::Stands => Goes::Stands,
            Goes::Unknown => Goes::Unknown,
        });
    }
}
#[derive(Default)]
struct Between {
    frame: u64,
    /// Whether the scene was cut to this frame: how anything was in the one before says nothing about how it goes on.
    fresh: bool,
    view: Option<View>,
    pictures: Vec<Planned>,
    /// The camera the last pictures went towards, and of which frame it is to be.
    told: Option<(u64, View)>,
    /// The frame's camera and the one of the frame before, with their numbers.
    now: Option<(u64, View)>,
    stood: Option<(u64, View)>,
    past: [Option<Past>; MOST],
    remembered: Option<View>,
    parts: Vec<Mutex<Part>>,
    moving: Vec<Moving>,
    /// What was noted while the frame was made: its draws with what they hang on, people, lamps.
    notes: Notes,
    /// The joints its draws hang on, each once, and which of them each draw's is.
    joints: Vec<Joint>,
    whose: Vec<u32>,
    /// What is known of the next frame.
    ahead: Ahead,
    /// Joints that lamps hang on, as things, and those lamps: where their two entries are on the card, and in the lights' step's own lists; their place (its
    /// fourth number, and their reach) and a cone's way.
    carrying: Vec<Moving>,
    carried: Vec<([u64; 2], Option<[u64; 2]>, [[f32; 4]; 3])>,
    /// The joints a frame's lamps hung on, and where they were.
    lamps_on: (u64, QuickMap<(usize, u32), [f32; 16]>),
    /// Whether the lights' step has lists of its own, with places from the picture's eye.
    from_eye: bool,
    /// From a point of the picture that the lamps' planes are given for to the picture.
    points: M4,
    /// Things that move, in the maps they cast their shadows into: the thing's number, the light's matrix and the way back from it.
    casting: Vec<(u32, M4, M4)>,
    /// Lamps with glares, and the glares' records: of each the words as the frame has them and which lamp's it is.
    lamps: Vec<Lamp>,
    glares: Vec<(u64, Vec<([f32; 6], Option<u32>)>)>,
    /// Where the lamps were in a frame, in the world.
    lamps_were: (u64, Vec<V3>),
    bones: Vec<Bones>,
    /// The HUD's shapes that belong to signs: where the last row of each one's way to the picture is on the card, that row, the sign. Their letters: where those lie, their numbers, the sign.
    signs: Vec<(u64, [f32; 4], u32)>,
    written: Vec<(u64, Vec<f32>, u32)>,
    /// The others that go on: where a shape's whole way to the picture is on the card, that way, and what it changes by until the next frame; letters, and how far they go (in the menus' units).
    slides: Vec<(u64, [f32; 16], [f32; 16])>,
    sliding: Vec<(u64, Vec<f32>, [f32; 2])>,
    /// Where the letters' corners were carried along to (by where the game has them), each as often as it was.
    copies: Vec<(usize, usize)>,
    /// How far each of them went in the last step, by the joint or the text.
    slid: QuickMap<(usize, u32), f32>,
    /// People whose bones the frame doesn't say twice.
    others: Vec<Person>,
    grid: QuickMap<(i32, i32, i32), Vec<u32>>,
    room: Room,
    leaves: Leaves,
    /// How far each thing went in the last frame, by where it was then; and how far those that are known ahead were to go in this one (for `forecast`).
    went: QuickMap<(i32, i32, i32), [f32; 3]>,
    told_of: QuickMap<(i32, i32, i32), [f32; 3]>,
}

/// What of one list follows the camera, or may move.
fn gather(k: &'static Card, m: &Made, scene: &Scene, rules: &[Rule], p: &mut Part) {
    p.seen.clear();
    p.from.clear();
    if m.blurs {
        p.blurs.extend(m.ops.iter().filter_map(|o| if let gnm::record::Op::Blur { at: at @ 1.. } = o { k.address(*at) } else { None }));
    }
    // (Bytes carried along: where the game has them.)
    p.from.extend(m.carried.iter().map(|c| (c.1, c.0)));
    for s in &m.sets {
        let Some(program) = s.program else { continue };
        let Some(shader) = k.programs.translated(program) else { continue };
        let uniforms = &m.uniforms[s.uniforms.0 as usize..s.uniforms.1 as usize];
        if program.cut
            && let (Some(e), Some(u)) = (shader.record.iter().find(|e| e.kind == SlotKind::Plane), uniforms.first())
        {
            let at = u.piece.from + u.at as usize + e.at as usize * 4;
            // SAFETY: the draw's own record, which stays as it is until the frame's last picture is done.
            p.planes.push((u.piece.card(at), unsafe { *(at as *const [f32; 4]) }));
        }
        if program.name == LIGHTS
            && let Some(u) = uniforms.first()
        {
            for (e, list) in shader.record.iter().filter(|e| e.kind == SlotKind::Buffer).filter_map(|e| Some((e, LIGHTS_LAMPS.iter().position(|s| *s == e.slot)?))) {
                let at = u.piece.from + u.at as usize + e.at as usize * 4;
                // SAFETY: as above.
                p.lists.push((u.piece.card(at), list, unsafe { *(at as *const [u32; 4]) }));
            }
        }
        for (c, u) in shader.constants.iter().zip(uniforms.iter().skip(1)) {
            if u.piece.from == 0 || !rules.iter().any(|r| r.slot == c.slot && r.size == u.size) {
                continue;
            }
            let to = u.piece.from + u.at as usize;
            let mut mine = rules.iter().filter(|r| r.slot == c.slot && r.size == u.size && r.program.is_none_or(|p| p == program.name)).peekable();
            if mine.peek().is_none() || !p.seen.insert(to) {
                continue;
            }
            let at = p.from.get(&to).copied().unwrap_or(to);
            let card = u.piece.card(to);
            // SAFETY: the game's constants, which stay as they are until the frame's last picture is done.
            let words = unsafe { std::slice::from_raw_parts(at as *const f32, u.size as usize / 4) };
            if (c.slot, u.size) == LIT {
                let map: [f32; 16] = words[32..48].try_into().unwrap();
                if map[..12].iter().any(|x| *x != 0.0) && !p.maps.contains(&map) {
                    p.maps.push(map);
                }
            }
            for r in mine {
                if r.how == How::Lamp {
                    let way = m4(words);
                    let shape = mul(&way, &scene.back);
                    if affine(&shape) && way[3][3] > 1e-3 {
                        let at = [0.5 + 0.5 * way[3][0] / way[3][3], 0.5 - 0.5 * way[3][1] / way[3][3]];
                        p.lamps.push(Lamp { to: card, shape, at, glow: None, next: None, way: Way::Stands });
                    }
                    continue;
                }
                if r.how == How::Thing {
                    let w = &words[44..60];
                    if let Some(place) = placed(w, &scene.back) {
                        p.things.push(Thing { at, to: card, record: false, says: c.reads_any(16, 28) && words[16..28].iter().any(|x| *x != 0.0), place });
                    } else {
                        p.casts.push(Cast { at: at + 176, to: card + 176 });
                    }
                    continue;
                }
                let rows = match r.how {
                    How::View => 15,
                    How::Rays | How::Axes | How::Before { .. } | How::Back3 => 3,
                    How::Ahead | How::Blur => 1,
                    // (As many as there are: noughts follow.)
                    How::Directions(n) => (0..n).find(|d| words[r.at / 4 + 4 * d..][..3] == [0.0; 3]).unwrap_or(n),
                    _ => 4,
                };
                let was = &words[r.at / 4..r.at / 4 + 4 * rows];
                // (Rays don't tell whose they are; the way back in front of them does.)
                let whose = if r.how == How::Rays && r.at >= 64 { ours(&words[..16], How::Back, scene) } else { true };
                if whose && ours(was, r.how, scene) {
                    p.blocks.push(Block { to: card + r.at as u64, how: r.how, was: was.to_vec() });
                }
            }
        }
        instances(k, m, s, scene, p);
        bones(k, m, s, p);
        if program.name == GLARES {
            for b in m.buffers[s.buffers.0 as usize..s.buffers.1 as usize].iter().filter(|b| b.stride == 24 && !b.writes) {
                let Some(to) = k.space.host(b.from) else { continue };
                p.glares.push(Glare { at: p.from.get(&to).copied().unwrap_or(to), to: b.from, count: (b.to - b.from) as usize / 24 });
            }
        }
    }
}

/// Where a thing stands by its way to the picture: back from there nothing but turns, sizes and a place may be left of it (others are
/// mirrors', lamps' and maps').
#[inline]
fn placed(way: &[f32], back: &M4) -> Option<[[f32; 3]; 4]> {
    if way.iter().all(|x| *x == 0.0) || !way.iter().all(|x| x.is_finite() && x.abs() < 1e9) {
        return None;
    }
    let m = mul(&m4(way), back);
    affine(&m).then(|| std::array::from_fn(|r| std::array::from_fn(|c| m[r][c] as f32)))
}

/// Whether a block is the scene's camera's.
fn ours(was: &[f32], how: How, scene: &Scene) -> bool {
    let close = |a: f64, b: f64, of: f64| (a - b).abs() <= 2e-4 * of.max(1e-3);
    let same = |w: &[f32], m: &M4| (0..4).all(|r| [0, 1, 3].iter().all(|&c| close(w[4 * r + c] as f64, m[r][c], m[r].iter().fold(0.0, |a: f64, x| a.max(x.abs())))));
    match how {
        How::View => same(was, &scene.shifted) || same(was, &scene.absolute),
        How::Back | How::FromEye => {
            let l = mul(&m4(was), &scene.shifted);
            l[3][3].is_finite() && l[3][3].abs() > 1e-9 && close(l[3][3], 1.0, 1.0) && l[0][3].abs() < 1e-3 && l[0][1].abs() < 1e-3 * l[0][0].abs().max(1e-6)
        }
        How::Back3 => {
            let l: [f64; 4] = std::array::from_fn(|c| (0..4).map(|k| was[8 + k] as f64 * scene.shifted[k][c]).sum());
            close(l[3], 1.0, 1.0)
        }
        How::To => same(was, &scene.shifted) || affine(&mul(&m4(was), &scene.back)),
        _ => was.iter().any(|x| *x != 0.0) && was.iter().all(|x| x.is_finite()),
    }
}
/// A change `on` of a place in the scene, as it is behind the way `to` a map of shadows (`back` leads back from there).
fn within(on: &M4, to: &M4, back: &M4) -> M4 {
    mul(&mul(back, on), to)
}
/// Whether points stay points under it.
fn affine(m: &M4) -> bool {
    let size = (0..3).map(|r| (0..3).map(|c| m[r][c].abs()).fold(0.0, f64::max)).fold(1e-9, f64::max);
    (0..3).all(|r| m[r][3].abs() < 1e-3 * size) && (m[3][3] - 1.0).abs() < 1e-3
}

/// The records of things drawn many at once (0x1d3ea0; 212 bytes each: normals, at +0x24 the way to the picture, at +0x64 the place), and
/// theirs for maps of shadows (the way to the map first).
const RECORD: usize = 212;
const CAST: usize = 72;
/// The slot and size of the constants in which steps that use a map of shadows have the way to it (at +0x80).
const LIT: (u8, u64) = (6, 816);
fn instances(k: &'static Card, m: &Made, s: &Set, scene: &Scene, p: &mut Part) {
    for b in &m.buffers[s.buffers.0 as usize..s.buffers.1 as usize] {
        let size = b.stride as usize;
        if size != RECORD && size != CAST || b.writes {
            continue;
        }
        let Some(to) = k.space.host(b.from) else { continue };
        if !p.seen.insert(to) {
            continue;
        }
        let at = p.from.get(&to).copied().unwrap_or(to);
        if size == CAST {
            p.casts.extend((0..(b.to - b.from) as usize / CAST).map(|i| Cast { at: at + i * CAST, to: b.from + (i * CAST) as u64 }));
            continue;
        }
        for i in 0..(b.to - b.from) as usize / RECORD {
            let mut t = Thing { at: at + i * RECORD, to: b.from + (i * RECORD) as u64, record: true, says: false, place: Default::default() };
            if let Some(place) = placed(&t.words()[9..25], &scene.back) {
                t.place = place;
                p.things.push(t);
            }
        }
    }
}
/// Bones a set reads: the step that draws how far everything moved has them twice, now and as they were the frame before.
fn bones(k: &'static Card, m: &Made, s: &Set, p: &mut Part) {
    let mut found = [(0usize, 0usize); 3];
    let mut n = 0;
    for b in m.buffers[s.buffers.0 as usize..s.buffers.1 as usize].iter().filter(|b| b.stride == 48 && !b.writes) {
        let Some(from) = k.space.host(b.from).and_then(|to| p.from.get(&to).copied()) else { continue };
        if n < 3 {
            found[n] = (from, (b.to - b.from) as usize);
        }
        if p.lots.last() != Some(&from) {
            p.lots.push(from);
        }
        n += 1;
    }
    match found[..n.min(3)] {
        [(a, x), (b, y)] if x == y && a != b && !p.pairs.contains(&(a, b, x)) => p.pairs.push((a, b, x)),
        [(a, _)] if !p.singles.contains(&a) => p.singles.push(a),
        _ => {}
    }
}

impl Between {
    /// Holds the steps of this frame's things against the ones before them, as they were and `longer` times as long, and against what had been
    /// known ahead of them.
    fn compare(&mut self, longer: f64) {
        let bones = self.bones.iter().flat_map(|b| b.now.as_chunks::<3>().0.iter().zip(b.before.as_chunks::<3>().0).step_by(8)).map(|(n, w)| ([0, 1, 2].map(|r| n[r][3]), [0, 1, 2].map(|r| w[r][3])));
        let things = self.moving.iter().map(|m| ([0, 1, 2].map(|c| m.now[3][c] as f32), [0, 1, 2].map(|c| m.before[3][c] as f32)));
        let mut went = QuickMap::default();
        let mut sum = FORESEEN.lock().unwrap();
        for (now, was) in things.chain(bones) {
            let step: [f32; 3] = std::array::from_fn(|i| now[i] - was[i]);
            let far = |by: f64, s: &[f32; 3]| (0..3).map(|i| (step[i] as f64 - by * s[i] as f64).powi(2)).sum::<f64>().sqrt();
            let size = far(0.0, &step);
            if !(0.01..100.0).contains(&size) {
                continue;
            }
            if let Some(last) = self.went.get(&near(was)) {
                sum.steps += 1;
                sum.as_last += far(1.0, last);
                sum.by_clock += far(longer, last);
            }
            if let Some(told) = self.told_of.get(&near(was)) {
                sum.known += 1;
                sum.off += far(1.0, told);
            }
            went.insert(near(now), step);
        }
        self.went = went;
    }
    /// Where all that was drawn is in the next frame. False: nobody knows.
    ///
    /// Its camera is known, so the world has been updated, and the objects' joints are that frame's until it is handed over. From then on what was noted of it says it: everything its draws hang on,
    /// where it was while they were made. (Until 2026-12-27 nothing counted that was read later, and all went on as in its last step: beside other programs that was every third picture. Where
    /// frames don't come evenly that is too far, or not far enough.)
    fn look_ahead(&mut self, k: &'static Card, view: &View) -> bool {
        let (world, back) = (moved(view.origin), moved(view.origin.map(|x| -x)));
        let mut a = std::mem::take(&mut self.ahead);
        // (Each of the people once: they are noted with every piece of clothing.)
        let mut people: Vec<Person> = Vec::new();
        for p in self.notes.people.iter().chain(&self.others) {
            if !people.iter().any(|x| x.bones == p.bones) {
                people.push(*p);
            }
        }
        let is_on = || NEXT.lock().unwrap().handed == self.frame;
        let how = AHEAD.load(Relaxed);
        if how == 1 {
            // (To try it: until the next one is handed over.)
            let from = Instant::now();
            while is_on() && from.elapsed() < Duration::from_millis(100) {
                std::thread::sleep(Duration::from_micros(200));
            }
        }
        let mut known = is_on();
        if known {
            self.look_now(k, &world, &back, &people, &mut a);
            known = is_on();
        }
        if !known {
            FORESEEN.lock().unwrap().late += 1;
            let next = std::mem::take(&mut NEXT.lock().unwrap().known[(self.frame + 1) as usize % 4]);
            known = next.frame == self.frame + 1 && next.whole;
            if known {
                self.look_at(&next, &world, &back, &people, &mut a);
            } else {
                FORESEEN.lock().unwrap().blind += 1;
            }
            // (Its own pictures need it yet.)
            let l = &mut NEXT.lock().unwrap().known[(self.frame + 1) as usize % 4];
            if l.frame <= next.frame {
                *l = next;
            }
        }
        if how == 2 {
            a.of.fill(Goes::Unknown);
            a.lamps.fill(Goes::Unknown);
            a.bones.clear();
        }
        let hud = &self.notes.hud;
        let shapes = hud.slides.iter().zip(&a.slides).filter_map(|(s, d)| d.map(|d| (s.on.name(), d[12].abs().max(d[13].abs()))));
        let texts = hud.texts.iter().zip(&a.texts).filter_map(|(t, d)| d.map(|d| (t.2.name(), d[0].abs().max(d[1].abs()))));
        self.slid = shapes.chain(texts).collect();
        self.ahead = a;
        known
    }
    /// How far a shape or a text of the HUD may go until the next frame (`marks::far`).
    fn far(&self, name: (usize, u32)) -> f32 {
        crate::marks::far(self.slid.get(&name).copied().unwrap_or(0.0))
    }
    /// The same while the next frame is made.
    fn look_now(&self, k: &'static Card, world: &M4, back: &M4, people: &[Person], a: &mut Ahead) {
        const AT_ONCE: usize = 128;
        let (joints, notes) = (&self.joints, &self.notes);
        let runs = joints.len().div_ceil(AT_ONCE);
        let found: Vec<Mutex<Vec<Goes<M4>>>> = (0..runs).map(|_| Mutex::default()).collect();
        let bones: Vec<Mutex<Option<Vec<[f32; 4]>>>> = people.iter().map(|_| Mutex::default()).collect();
        let lamps: Mutex<Vec<Goes<M4>>> = Mutex::default();
        let glows: Mutex<Vec<Option<V3>>> = Mutex::default();
        k.together(runs + people.len() + 2, &|r| {
            if r < runs {
                *found[r].lock().unwrap() = joints[r * AT_ONCE..].iter().take(AT_ONCE).map(|j| j.goes(world, back)).collect();
            } else if let Some(p) = people.get(r - runs) {
                *bones[r - runs].lock().unwrap() = Some(p).filter(|p| p.of.is_there()).and_then(|p| p.bones(p.of.count as usize));
            } else if r - runs == people.len() {
                *lamps.lock().unwrap() = notes.lamps.iter().map(|l| l.of.goes(world, back)).collect();
            } else {
                *glows.lock().unwrap() = notes.glows.iter().map(|g| g.goes(&Glow::of(g.lamp)?)).collect();
            }
        });
        a.ways.clear();
        a.of.clear();
        for goes in found.into_iter().flat_map(|l| l.into_inner().unwrap()) {
            a.put(goes);
        }
        a.bones.clear();
        a.bones.extend(people.iter().zip(bones).filter_map(|(p, b)| Some((p.bones, b.into_inner().unwrap()?))));
        (a.lamps, a.glows) = (lamps.into_inner().unwrap(), glows.into_inner().unwrap());
        a.signs = notes.hud.signs.iter().map(|s| s.looked_at()).collect();
        a.slides = notes.hud.slides.iter().map(|s| s.on.looked_at().filter(|n| *n != s.on.now && s.on.is_there()).and_then(|n| s.goes(&n, self.far(s.on.name())))).collect();
        a.texts = notes.hud.texts.iter().map(|t| t.2.went(self.far(t.2.name()))).collect();
    }
    /// The same by what was noted of the next frame.
    fn look_at(&self, next: &Notes, world: &M4, back: &M4, people: &[Person], a: &mut Ahead) {
        let mut there: QuickMap<(usize, u32), &Joint> = Default::default();
        for j in next.drawn.iter().flatten().map(|d| &d.on).chain(next.lamps.iter().map(|l| &l.of)).chain(next.people.iter().map(|p| &p.of)) {
            there.entry((j.object, j.number)).or_insert(j);
        }
        let goes = |j: &Joint| there.get(&(j.object, j.number)).filter(|n| n.is(j)).map_or(Goes::Unknown, |n| j.goes_to(&n.now, world, back));
        a.ways.clear();
        a.of.clear();
        self.joints.iter().for_each(|j| a.put(goes(j)));
        a.lamps = self.notes.lamps.iter().map(|l| goes(&l.of)).collect();
        a.glows = self.notes.glows.iter().map(|g| g.goes(next.glows.iter().find(|x| x.lamp == g.lamp)?)).collect();
        a.signs = self.notes.hud.signs.iter().map(|s| next.hud.signs.iter().find_map(|n| s.goes_to(n)).unwrap_or(s.now)).collect();
        let slides: QuickMap<(usize, u32), &Joint> = next.hud.slides.iter().map(|s| (s.on.name(), &s.on)).collect();
        let slid = |s: &crate::marks::Slide| s.goes(&slides.get(&s.on.name()).filter(|n| n.is(&s.on))?.now, self.far(s.on.name()));
        a.slides = self.notes.hud.slides.iter().map(slid).collect();
        a.texts = self.notes.hud.texts.iter().map(|t| next.hud.texts.iter().find_map(|n| t.2.goes_to(&n.2, self.far(t.2.name())))).collect();
        a.bones.clear();
        // (Any joint of theirs says where the game has their bones. They stay as they are until the last picture of that frame is done.)
        let whose = |p: &Person| there.values().find(|j| j.object == p.of.object && j.joints == p.of.joints && j.owner == p.of.owner && j.count == p.of.count && j.bones != 0).map(|j| j.bones);
        // SAFETY: as above; so many the engine has for them (0x4b23d0).
        let read = |p: &Person, at: usize| unsafe { std::slice::from_raw_parts(at as *const [f32; 4], p.of.count as usize * 3) }.to_vec();
        a.bones.extend(people.iter().filter_map(|p| Some((p.bones, read(p, whose(p)?)))));
    }
    /// Keeps how far things are to go, for the next frame to say how far that was off (`compare`).
    fn tell(&mut self) {
        self.told_of.clear();
        for m in &self.moving {
            if let Some(s) = &m.next {
                self.told_of.insert(near([0, 1, 2].map(|c| m.now[3][c] as f32)), s.1.map(|x| x as f32));
            }
        }
        for b in &self.bones {
            for (n, x) in b.now.as_chunks::<3>().0.iter().zip(b.next.as_chunks::<3>().0).step_by(8) {
                self.told_of.insert(near([0, 1, 2].map(|r| n[r][3])), [0, 1, 2].map(|r| x[r][3] - n[r][3]));
            }
        }
    }

    /// Gathers what of the frame's constants follows the camera, and what moves by itself: that the frame itself says, by the places and
    /// bones of the frame before that it is given for the step which draws how far everything moved (0x4dafd0 and others).
    /// (While the game works on the next frame.)
    fn collect(&mut self, k: &'static Card, lists: &[Made], view: &View) {
        self.ahead = Ahead::default();
        let shifted = view.shifted();
        let Some(back) = inverse(&shifted) else { return };
        let scene = Scene { absolute: mul(&moved(view.origin.map(|x| -x)), &shifted), shifted, back };
        let tried = TRIED.lock().unwrap();
        let rules = tried.as_deref().unwrap_or(RULES);
        // (The lists in runs of about as many sets, more runs than threads, so that all of them end together.)
        const RUNS: usize = 12;
        self.parts.resize_with(RUNS, Default::default);
        let sets: usize = lists.iter().map(|m| m.sets.len()).sum();
        let mut runs = vec![0..0; RUNS];
        let (mut i, mut sum) = (0, 0);
        for (r, run) in runs.iter_mut().enumerate() {
            let from = i;
            while i < lists.len() && (sum * RUNS < sets * (r + 1) || r + 1 == RUNS) {
                sum += lists[i].sets.len();
                i += 1;
            }
            *run = from..i;
        }
        let parts = &self.parts;
        let drawn = &self.notes.drawn;
        let joints: Mutex<(Vec<Joint>, Vec<u32>)> = Mutex::new((std::mem::take(&mut self.joints), std::mem::take(&mut self.whose)));
        k.together(RUNS + 1, &|r| {
            if r == RUNS {
                // Each joint once.
                let mut l = joints.lock().unwrap();
                let (joints, whose) = &mut *l;
                (joints.clear(), whose.clear());
                let mut known: QuickMap<(usize, u32), u32> = Default::default();
                for d in drawn.iter().flatten() {
                    let n = *known.entry((d.on.object, d.on.number)).or_insert_with(|| {
                        joints.push(d.on);
                        joints.len() as u32 - 1
                    });
                    whose.push(n);
                }
                return;
            }
            let mut p = parts[r].lock().unwrap();
            p.clear();
            lists[runs[r].clone()].iter().for_each(|m| gather(k, m, &scene, rules, &mut p));
            // (Most things stand: their ways are laid out now, while the game works on the next frame. What turns out to move gets its own matrix then.)
            let p = &mut *p;
            for (n, t) in p.things.iter().enumerate() {
                let w = t.words();
                if t.record {
                    p.ways.add(t.to + 36, &four_rows(&w[9..25]), Some(0), false);
                } else {
                    p.ways.add(t.to + 176, &four_rows(&w[44..60]), Some(0), false);
                }
                if t.says {
                    p.say.push(n as u32);
                }
            }
        });
        drop(tried);
        (self.joints, self.whose) = joints.into_inner().unwrap();
        self.collect_bones(k, lists);
        // (What the card reads of the letters is mostly a copy that went along with the frame.)
        let mut at: Vec<(usize, usize)> = self.notes.hud.letters.iter().map(|l| (l.0, l.1)).chain(self.notes.hud.texts.iter().map(|t| (t.0, t.1))).collect();
        at.sort_unstable();
        self.copies.clear();
        for c in lists.iter().filter(|_| !at.is_empty()).flat_map(|m| &m.carried) {
            let first = at.partition_point(|a| a.0 < c.0);
            self.copies.extend(at[first..].iter().take_while(|a| a.0 < c.0 + c.2).filter(|a| a.0 + a.1 * 4 <= c.0 + c.2).map(|a| (a.0, c.1 + a.0 - c.0)));
        }
        self.copies.sort_unstable();
    }
    /// What moves by itself and where it goes, by what is known of the next frame or else by what the frame says of the one before; and all that hangs on it.
    fn follow(&mut self, k: &'static Card, view: &View, rows: &mut Rows, aside: &mut Rows) {
        let mut t = Instant::now();
        let mut took = |i: usize| {
            let now = Instant::now();
            FORESEEN.lock().unwrap().parts_of_it[i] += (now - std::mem::replace(&mut t, now)).as_micros() as u64;
        };
        self.follow_things(k, rows, &mut took);
        self.follow_bones();
        took(3);
        self.follow_lamps(view);
        took(4);
        self.follow_light(k, view, rows, aside);
        self.follow_signs(k);
        took(5);
        // (The lists go back to those who fill them.)
        let mut empty = EMPTY.lock().unwrap();
        for mut l in self.notes.drawn.drain(..).take(64_usize.saturating_sub(empty.len())) {
            l.clear();
            empty.push(l);
        }
    }

    /// What of the HUD belongs to signs in the world: its shapes are found among all that isn't drawn by the scene's camera, by their way to the picture.
    fn follow_signs(&mut self, k: &'static Card) {
        self.signs.clear();
        self.written.clear();
        self.slides.clear();
        self.sliding.clear();
        let hud = &self.notes.hud;
        if !crate::marks::ON.load(Relaxed) {
            return;
        }
        let wide = crate::display::wide() as f32;
        let goes: Vec<_> = hud.slides.iter().zip(&self.ahead.slides).filter_map(|(s, d)| Some((&s.rows, (*d)?))).collect();
        // (A page of a menu has some 500 shapes that go at once, and a frame 12,000 ways to be looked through: by where they lead to, in squares far larger than what two that are the same differ by.)
        let square = |x: f32, y: f32| [x, y].map(|v| (v * 256.0).floor() as i32);
        let mut by_place: QuickMap<(i32, i32), Vec<u32>> = Default::default();
        for (i, (r, _)) in goes.iter().enumerate() {
            let [x, y] = square(r[12] * 2.0 / wide, r[13] * 2.0 / 1080.0);
            by_place.entry((x, y)).or_default().push(i as u32);
        }
        let found = |m: &[f32; 16]| {
            let ([x, y], [a, b]) = (square(m[12] - 2e-4, m[13] - 2e-4), square(m[12] + 2e-4, m[13] + 2e-4));
            (x..=a).flat_map(|x| (y..=b).map(move |y| (x, y))).filter_map(|s| by_place.get(&s)).flatten().map(|i| &goes[*i as usize]).find(|s| crate::marks::is_drawn_as(s.0, m, wide))
        };
        for p in self.parts.iter().filter(|_| !hud.shapes.is_empty() || !goes.is_empty()).map(|p| p.lock().unwrap()) {
            for c in &p.casts {
                // SAFETY: the frame's own constants, which stay as they are until its last picture is done.
                let m = unsafe { &*(c.at as *const [f32; 16]) };
                if m[3] != 0.0 || m[7] != 0.0 || m[15] != 1.0 {
                    continue;
                }
                if let Some(s) = hud.shapes.iter().find(|s| crate::marks::is_drawn_as(&s.0, m, wide)) {
                    self.signs.push((c.to + 48, [m[12], m[13], m[14], m[15]], s.1));
                } else if let Some((_, d)) = found(m) {
                    self.slides.push((c.to, *m, std::array::from_fn(|i| d[i] * [2.0 / wide, 2.0 / 1080.0, 0.0, 0.0][i % 4])));
                }
            }
        }
        // SAFETY: corners the engine's writer, or ours, has written for this frame; that memory is written again only once the frame is done.
        let corners = |at: usize, n: usize| unsafe { std::slice::from_raw_parts(at as *const f32, n) }.to_vec();
        // (Their copies, or else where they are.)
        let copies = &self.copies;
        let there = |at: usize| {
            let l = &copies[copies.partition_point(|c| c.0 < at)..copies.partition_point(|c| c.0 <= at)];
            l.iter().map(|c| c.1).chain(l.is_empty().then_some(at)).filter_map(|at| k.address(at)).collect::<Vec<u64>>()
        };
        for &(at, n, s) in &hud.letters {
            self.written.extend(there(at).into_iter().map(|to| (to, corners(at, n), s)));
        }
        for ((at, n, _), d) in hud.texts.iter().zip(&self.ahead.texts) {
            if let Some(d) = *d {
                self.sliding.extend(there(*at).into_iter().map(|to| (to, corners(*at, *n), d)));
            }
        }
    }
    /// How far each sign is from where the frame has it, in a picture for the camera `to`, a part `f` of the way to the next frame: in shares of half the screen, to the right and up.
    fn signs_go(&self, view: &View, to: &View, f: f64) -> Vec<Option<[f32; 2]>> {
        let on = |v: &View, p: &V3| on_picture(&std::array::from_fn(|i| p[i] - v.origin[i]), &v.plain).map(|[x, y]| [2.0 * x - 1.0, 1.0 - 2.0 * y]);
        let way = |(n, s): (usize, &crate::marks::Sign)| {
            let next = self.ahead.signs.get(n).unwrap_or(&s.now);
            let (a, b) = (on(view, &s.now)?, on(to, &std::array::from_fn(|i| s.now[i] + f * (next[i] - s.now[i])))?);
            let d = [(b[0] - a[0]) as f32, (b[1] - a[1]) as f32];
            // (Further than a quarter of the screen: not in one frame.)
            d.iter().all(|x| x.abs() < 0.5).then_some(d)
        };
        self.notes.hud.signs.iter().enumerate().map(way).collect()
    }
    /// The light of the frame's lamps. By four planes each a lamp's tiles and points of the picture are chosen, and those are given in the picture's own
    /// points: another camera needs others (else a lamp lights what it doesn't reach, or doesn't light what it does, along the edges of its reach). What
    /// hangs on something that moves goes along with it.
    ///
    /// The step that lights everything solid works out the way to the eye, the depth and the tiles from places as if the eye were where they are given from.
    /// So it gets its places from the picture's eye (`How::FromEye`), and the lamps too: lists of its own, in the room behind the frame's lamps. (Its
    /// reflections' boxes, metres large, stay where they are.) Else highlights and mirrored light on wet ground lay a few points off in every picture between
    /// while the camera moved.
    ///
    /// The lights of particles are written by a program of the card's: the engine only keeps places for them (`Lit::own`). So everything here is brought from
    /// the card's lists by the card itself. (Until 2026-12-23, 22:40, it came from the game's memory, where those places hold lamps of other frames: some
    /// shone twice in the pictures between, and the real ones were missing.)
    fn follow_light(&mut self, k: &'static Card, view: &View, rows: &mut Rows, put_aside: &mut Rows) {
        self.carrying.clear();
        self.carried.clear();
        self.from_eye = false;
        let on = self.notes.lamps.iter().map(|l| ((l.of.object, l.of.number), l.of.now)).collect();
        let (of, were) = std::mem::replace(&mut self.lamps_on, (self.frame, on));
        let last = of + 1 == self.frame;
        let before = |l: &LampOf| -> [f32; 16] { were.get(&(l.of.object, l.of.number)).filter(|_| last).copied().unwrap_or(l.of.now) };
        let lit = self.notes.lit.clone();
        let [w, h] = lit.size.map(|x| x as f64);
        let (Some(shine), Some(place)) = (k.address(lit.lists[0]), k.address(lit.lists[1])) else { return };
        if lit.count == 0 || w < 1.0 || h < 1.0 {
            return;
        }
        if CHECK.load(Relaxed) {
            static BEFORE: Mutex<Vec<(usize, [Vec<u32>; 2])>> = Mutex::new(Vec::new());
            let mut b = BEFORE.lock().unwrap();
            b.extend(CHECKED.lock().unwrap().take());
            let now = |i: usize| unsafe { std::slice::from_raw_parts(lit.lists[i] as *const u32, (lit.count + 1) * LAMP[i] / 4) };
            let mut said = format!("lamps of frame {}: {} of {} at {:x} {:x}, on the card {shine:x} {place:x}", self.frame, lit.count, lit.room, lit.lists[0], lit.lists[1]);
            match b.iter().rev().find(|x| x.0 == lit.lists[0]) {
                Some((_, was)) => {
                    for i in 0..2 {
                        let n = LAMP[i] / 4;
                        let off: Vec<String> = was[i].chunks(n).zip(now(i).chunks(n)).enumerate().filter(|(_, (a, b))| a != b).take(6).map(|(k, (a, b))| {
                            let w: Vec<String> = a.iter().zip(b).enumerate().filter(|(_, (x, y))| x != y).take(6).map(|(w, (x, y))| format!("{w}: {} {}", f32::from_bits(*x), f32::from_bits(*y))).collect();
                            format!("#{k} [{}]", w.join(", "))
                        }).collect();
                        said += &format!("; list {i} {} differ {}", off.len(), off.join(" "));
                    }
                }
                None => said += "; not seen",
            }
            if b.len() > 8 {
                b.remove(0);
            }
            for l in &self.notes.lamps {
                let at = l.at.map(f32::from_bits);
                let (now, was) = (l.of.now, before(l));
                if now != was {
                    said += &format!("; moves {at:?} by {:?}", std::array::from_fn::<f32, 3, _>(|i| now[12 + i] - was[12 + i]));
                }
            }
            say!("{said}");
            say!("  the engine's own: {:?}", lit.own);
            for (i, l) in now(0).chunks(44).enumerate().take(lit.count + 1) {
                let f = |n: usize| f32::from_bits(l[n]);
                say!("  #{i}: at {:.1} {:.1} {:.1} {:.3}, {:.3} {:.3} {:.3} {:.3}, {:.3} {:.3} {:.3} kind {:x}, way {:.3} {:.3} {:.3} {:.3}, more {:x?}", f(0), f(1), f(2), f(3), f(4), f(5), f(6), f(7), f(8), f(9), f(10), l[11], f(12), f(13), f(14), f(15), &l[16..24]);
            }
            CHECK.store(!said.contains("list 0"), Relaxed);
        }
        // (As 0x190860 has it: from a point's number to the middle of that point.)
        self.points = [[2.0 / w, 0.0, 0.0, 0.0], [0.0, -2.0 / h, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [1.0 / w - 1.0, 1.0 - 1.0 / h, 0.0, 1.0]];
        let moves: QuickMap<[u32; 3], u32> = self.notes.lamps.iter().enumerate().map(|(n, l)| (l.at, n as u32)).collect();
        let back = moved(view.origin.map(|x| -x));
        let first = (1 + 4 * self.moving.len() + self.casting.len()) as u32;
        // (The lamp that shines nowhere stands behind the others, and programs take it where they have no other: it goes along.)
        let all = lit.count + 1;
        let lists: Vec<_> = self.parts.iter().flat_map(|p| p.lock().unwrap().lists.clone()).collect();
        // All of it lies on the card, where alone the lights of particles are. Behind the lamps first the lists the lights' step gets, then both as the frame
        // had them, put aside before the first picture changes their planes. (Without room for that the lamps stay as the frame has them.)
        let Some(new) = lit.room.checked_sub(2 * all).filter(|c| *c >= all) else { return };
        let aside = new + all;
        let to = |list: usize, n: usize| [shine, place][list] + (n * LAMP[list]) as u64;
        (0..2).for_each(|l| put_aside.bring(to(l, aside), to(l, 0), all * LAMP[l] / 16, None, false));
        let copy = !lists.is_empty() && NO_EYE.load(Relaxed) == 0;
        if copy {
            for (words, list, was) in &lists {
                let at = (was[0] as u64 | (was[1] as u64 & 0xffff) << 32) + (new * LAMP[*list]) as u64;
                rows.in_record(*words, [at as u32, was[1] & 0xffff_0000 | (at >> 32) as u32, was[2], was[3]].map(f32::from_bits));
            }
        }
        // (A lamp that goes along with something is one the engine wrote.)
        let movers = lit.own.iter().flat_map(|(from, n)| *from as usize..(*from + *n) as usize).filter(|i| *i < lit.count).filter_map(|i| {
            // SAFETY: the engine's lists, which it fills anew only after the next frame (it has two of each).
            let (s, p) = unsafe { (&*((lit.lists[0] + i * LAMP[0]) as *const [[f32; 4]; 11]), &*((lit.lists[1] + i * LAMP[1]) as *const [[f32; 4]; 5])) };
            let n = *moves.get(&[s[0][0], s[0][1], s[0][2]].map(f32::to_bits))?;
            let l = &self.notes.lamps[n as usize];
            // (One that the next frame doesn't have stays where it is.)
            let goes = match self.ahead.lamps.get(n as usize) {
                Some(Goes::By(m)) => Goes::By(m),
                _ => Goes::Stands,
            };
            let m = Moving::of(mul(&m4(&l.of.now), &back), mul(&m4(&before(l)), &back), goes)?;
            Some((i, m, [s[0], p[0], s[3]]))
        });
        let mut goes: Vec<Option<u32>> = vec![None; all];
        for (i, m, changes) in movers {
            goes[i] = Some(self.carrying.len() as u32);
            self.carrying.push(m);
            self.carried.push(([to(0, i), to(1, i)], copy.then(|| [to(0, new + i), to(1, new + i)]), changes));
        }
        for (i, goes) in goes.iter().enumerate() {
            let planes = Some(goes.map_or(first, |n| first + 2 + n));
            rows.bring(to(1, i) + 16, to(1, aside + i) + 16, 4, planes, false);
            if !copy {
                continue;
            }
            rows.bring(to(1, new + i) + 16, to(1, aside + i) + 16, 4, planes, false);
            // (Its places by the way from the frame's eye to the picture's. Of one that goes along they come with each picture, and which way it shines.)
            if goes.is_none() {
                rows.bring(to(0, new + i), to(0, aside + i), 1, Some(first + 1), true);
                rows.bring(to(1, new + i), to(1, aside + i), 1, Some(first + 1), true);
                rows.bring(to(0, new + i) + 16, to(0, aside + i) + 16, 10, None, false);
            } else {
                rows.bring(to(0, new + i) + 16, to(0, aside + i) + 16, 2, None, false);
                rows.bring(to(0, new + i) + 64, to(0, aside + i) + 64, 7, None, false);
            }
        }
        self.from_eye = copy;
        FORESEEN.lock().unwrap().lamps += self.carrying.len() as u64;
    }

    /// The lamps with glares: how each goes on, and which record is whose.
    fn follow_lamps(&mut self, view: &View) {
        let (mut lamps, mut glares): (Vec<Lamp>, Vec<Glare>) = Default::default();
        for p in &self.parts {
            let mut p = p.lock().unwrap();
            lamps.append(&mut p.lamps);
            glares.append(&mut p.glares);
        }
        // (From the frame's origin, as everything here.)
        let (of, were) = std::mem::take(&mut self.lamps_were);
        let before: Vec<V3> = if of + 1 == self.frame { were.iter().map(|p| std::array::from_fn(|i| p[i] - view.origin[i])).collect() } else { Vec::new() };
        let place = |l: &Lamp| -> V3 { [l.shape[3][0], l.shape[3][1], l.shape[3][2]] };
        // (A mirror's has the third axis the other way round, and stands as far below what mirrors it as the lamp above.)
        let mirrored = |l: &Lamp| l.shape[2][2] < 0.0;
        for l in lamps.iter_mut().filter(|l| !mirrored(l)) {
            l.way = way_of(&place(l), &before, &self.moving);
        }
        for i in (0..lamps.len()).filter(|&i| mirrored(&lamps[i])).collect::<Vec<_>>() {
            let p = place(&lamps[i]);
            let whose = lamps.iter().find(|l| !mirrored(l) && (place(l)[0] - p[0]).hypot(place(l)[1] - p[1]) < 0.5).map(|l| (l.way, place(l)));
            lamps[i].way = match whose {
                Some((Way::With(n, _), _)) => Way::With(n, true),
                Some((Way::Step(s), _)) => Way::Step([s[0], s[1], -s[2]]),
                _ => Way::Stands,
            };
        }
        // Whose they are. (A mirrored one goes with the one it mirrors.)
        let glows = &self.notes.glows;
        let glow = |p: &V3| {
            let far = |g: &Glow| apart(&std::array::from_fn(|i| g.at[i] as f64 - view.origin[i]), p);
            glows.iter().enumerate().map(|(n, g)| (n as u32, far(g))).filter(|x| x.1 < 0.5).min_by(|a, b| a.1.total_cmp(&b.1)).map(|x| x.0)
        };
        for l in lamps.iter_mut().filter(|l| !mirrored(l)) {
            l.glow = glow(&place(l)).map(|n| (n, false));
        }
        for i in (0..lamps.len()).filter(|&i| mirrored(&lamps[i])).collect::<Vec<_>>() {
            let p = place(&lamps[i]);
            lamps[i].glow = lamps.iter().find(|l| !mirrored(l) && l.glow.is_some() && (place(l)[0] - p[0]).hypot(place(l)[1] - p[1]) < 0.5).and_then(|l| l.glow).map(|g| (g.0, true));
        }
        for l in &mut lamps {
            l.next = l.glow.and_then(|(n, mirrored)| self.ahead.glows.get(n as usize).copied().flatten().map(|s| [s[0], s[1], if mirrored { -s[2] } else { s[2] }]));
        }
        self.lamps_were = (self.frame, lamps.iter().filter(|l| !mirrored(l)).map(|l| std::array::from_fn(|i| l.shape[3][i] + view.origin[i])).collect());
        self.glares.clear();
        for g in &glares {
            // SAFETY: the game's records, which stay as they are until the frame's last picture is done.
            let records = unsafe { std::slice::from_raw_parts(g.at as *const [f32; 6], g.count) };
            let whose = |r: &[f32; 6]| {
                let off = |l: &Lamp| (l.at[0] - r[0] as f64).hypot(l.at[1] - r[1] as f64);
                lamps.iter().enumerate().map(|(n, l)| (n as u32, off(l))).filter(|x| x.1 < 1e-3).min_by(|a, b| a.1.total_cmp(&b.1)).map(|x| x.0)
            };
            self.glares.push((g.to, records.iter().map(|r| (*r, whose(r))).collect()));
        }
        self.lamps = lamps;
    }
    /// Where a lamp is, `part` of the way to the next frame (where that way isn't known: so many shares of its last step further).
    fn lamp_at(&self, l: &Lamp, part: f64, shares: f64) -> V3 {
        let p: V3 = [l.shape[3][0], l.shape[3][1], l.shape[3][2]];
        if let Some(s) = &l.next {
            return std::array::from_fn(|i| p[i] + part * s[i]);
        }
        match l.way {
            Way::Stands => p,
            Way::Step(s) => std::array::from_fn(|i| p[i] + shares * s[i]),
            Way::With(n, false) => changed(&p, &self.moving[n as usize].further(part, shares)),
            // (Its own lamp's way, up and down the other way round: from what the thing's own place does, a turn aside.)
            Way::With(n, true) => {
                let s = self.moving[n as usize].gone(part, shares);
                [p[0] + s[0], p[1] + s[1], p[2] - s[2]]
            }
        }
    }

    fn follow_things(&mut self, k: &'static Card, rows: &mut Rows, took: &mut dyn FnMut(usize)) {
        self.moving.clear();
        self.casting.clear();
        self.grid.clear();
        let locked: Vec<_> = self.parts.iter().map(|p| p.lock().unwrap()).collect();
        let parts: Vec<&Part> = locked.iter().map(|p| &**p).collect();
        // Things are found by their place, by the cells of a grid of a tenth of a metre.
        let cell = |p: &[f32; 3], off: [f32; 3]| -> (i32, i32, i32) {
            let c: [i32; 3] = std::array::from_fn(|i| ((p[i] + off[i]) / 10.0).floor() as i32);
            (c[0], c[1], c[2])
        };
        let stands = |m: &Moving, place: &[[f32; 3]; 4]| {
            let size = m.now[..3].iter().flatten().fold(1e-3f64, |a, x| a.max(x.abs()));
            (0..3).all(|i| (m.now[3][i] - place[3][i] as f64).abs() < 0.05) && (0..3).all(|r| (0..3).all(|c| (m.now[r][c] - place[r][c] as f64).abs() < 1e-3 * size))
        };
        let near = |m: &Moving, t: &Thing| stands(m, &t.place);
        let mut unsaid = 0;
        let cells = |p: &[f32; 3]| -> Vec<(i32, i32, i32)> {
            let mut l: Vec<_> = (0..8).map(|c| cell(p, std::array::from_fn(|i| if c >> i & 1 == 0 { -0.05 } else { 0.05 }))).collect();
            l.sort_unstable();
            l.dedup();
            l
        };
        // The draws whose joints go on to somewhere, by their place (the same thing is drawn in several steps).
        let notes = std::mem::take(&mut self.notes);
        let mut going: QuickMap<(i32, i32, i32), Vec<(&[f32; 12], Goes<u32>)>> = Default::default();
        for (d, w) in notes.drawn.iter().flatten().zip(&self.whose) {
            let (way, at) = (self.ahead.of.get(*w as usize).copied().unwrap_or(Goes::Unknown), [d.place[9], d.place[10], d.place[11]]);
            if way == Goes::Stands || !at.iter().all(|x| x.abs() < 1e7) {
                continue;
            }
            let has = |l: &Vec<(&[f32; 12], Goes<u32>)>| l.iter().any(|x| x.1 == way && *x.0 == d.place);
            if !going.get(&cell(&at, [0.0; 3])).is_some_and(has) {
                cells(&at).into_iter().for_each(|c| going.entry(c).or_default().push((&d.place, way)));
            }
        }
        let ways = std::mem::take(&mut self.ahead.ways);
        let fresh = self.fresh;
        let way_from = |place: &[[f32; 3]; 4]| -> Goes<&M4> {
            let size = place[..3].iter().flatten().fold(1e-3f32, |a, x| a.max(x.abs()));
            let same = |p: &[f32; 12]| (0..3).all(|i| (p[9 + i] - place[3][i]).abs() < 0.05) && (0..9).all(|i| (p[i] - place[i / 3][i % 3]).abs() < 1e-3 * size);
            // (One the next frame says it of before one it doesn't: several things may lie in the same place.)
            let l = going.get(&cell(&place[3], [0.0; 3])).into_iter().flatten().filter(|x| same(x.0));
            match l.min_by_key(|x| x.1 == Goes::Unknown).map(|x| x.1) {
                Some(Goes::By(n)) => Goes::By(&ways[n as usize]),
                Some(Goes::Unknown) if !fresh => Goes::Unknown,
                _ => Goes::Stands,
            }
        };
        let four = |place: &[[f32; 3]; 4]| -> M4 { std::array::from_fn(|r| std::array::from_fn(|c| if c < 3 { place[r][c] as f64 } else { (r == 3) as u32 as f64 })) };
        // What the frame says moved, and what it doesn't: a car's glass, pillars that rise in a scene ... Those only the next frame shows to move.
        let unsays: Vec<Mutex<Vec<u32>>> = parts.iter().map(|_| Mutex::default()).collect();
        if !going.is_empty() {
            k.together(parts.len(), &|r| {
                *unsays[r].lock().unwrap() = parts[r].things.iter().enumerate().filter(|(_, t)| !t.says && going.contains_key(&cell(&t.place[3], [0.0; 3]))).map(|(n, _)| n as u32).collect();
            });
        }
        let said = parts.iter().flat_map(|p| p.say.iter().map(|n| &p.things[*n as usize]));
        let unsaid_ones: Vec<&Thing> = parts.iter().zip(unsays).flat_map(|(p, l)| l.into_inner().unwrap().into_iter().map(|n| &p.things[n as usize])).collect();
        for t in said.chain(unsaid_ones) {
            if self.grid.get(&cell(&t.place[3], [0.0; 3])).is_some_and(|l| l.iter().any(|&n| near(&self.moving[n as usize], t))) {
                continue;
            }
            let now = four(&t.place);
            let before = if t.says { m4(&t.words()[16..32]) } else { now };
            if let Some(m) = Moving::of(now, before, way_from(&t.place)) {
                let n = self.moving.len() as u32;
                cells(&t.place[3]).into_iter().for_each(|c| self.grid.entry(c).or_default().push(n));
                self.moving.push(m);
                unsaid += !t.says as u64;
            }
        }
        FORESEEN.lock().unwrap().parts += unsaid;
        drop(going);
        (self.notes, self.ahead.ways) = (notes, ways);
        took(0);
        // What moves, in the maps of shadows: a map's draws don't say whose it is, but only by the right light's matrix does a way into it
        // lead back to where something stands.
        let mut lights: Vec<(M4, M4)> = Vec::new();
        for m in parts.iter().flat_map(|p| &p.maps).filter(|_| !self.moving.is_empty()) {
            let Some(to) = inverse(&MAP).map(|x| mul(&m4(m), &x)) else { continue };
            if let Some(back) = inverse(&to).filter(|_| lights.len() < 16 && !lights.iter().any(|l| l.0 == to)) {
                lights.push((to, back));
            }
        }
        // Whose shadow a way into a map is: found by several threads, each for some of the lists.
        let (grid, moving) = (&self.grid, &self.moving);
        let whose: Vec<Mutex<Vec<(&Cast, u32, usize)>>> = parts.iter().map(|_| Mutex::default()).collect();
        if !lights.is_empty() {
            k.together(parts.len(), &|r| {
                let mut l = whose[r].lock().unwrap();
                for c in &parts[r].casts {
                    // SAFETY: the game's constants, which stay as they are until the frame's last picture is done.
                    let w = unsafe { std::slice::from_raw_parts(c.at as *const f32, 16) };
                    for (i, (_, back)) in lights.iter().enumerate() {
                        let at: [f64; 4] = std::array::from_fn(|c| (0..4).map(|k| w[12 + k] as f64 * back[k][c]).sum());
                        let at3 = [at[0] as f32, at[1] as f32, at[2] as f32];
                        if (at[3] - 1.0).abs() > 1e-3 || !at3.iter().all(|x| x.abs() < 1e7) {
                            continue;
                        }
                        let Some(near) = grid.get(&cell(&at3, [0.0; 3])) else { continue };
                        let m = mul(&m4(w), back);
                        let place = std::array::from_fn(|r| std::array::from_fn(|c| m[r][c] as f32));
                        if let Some(n) = near.iter().copied().find(|&n| stands(&moving[n as usize], &place)) {
                            l.push((c, n, i));
                            break;
                        }
                    }
                }
            });
        }
        let mut casting: Vec<(u32, M4, M4)> = Vec::new();
        for (c, n, light) in whose.into_iter().flat_map(|l| l.into_inner().unwrap()) {
            let (to, back) = &lights[light];
            let i = casting.iter().position(|x| x.0 == n && x.1 == *to).unwrap_or_else(|| {
                casting.push((n, *to, *back));
                casting.len() - 1
            });
            // SAFETY: as above.
            let w = unsafe { std::slice::from_raw_parts(c.at as *const f32, 16) };
            rows.add(c.to, w.as_chunks::<4>().0, Some((1 + 4 * moving.len() + i) as u32), false);
        }
        took(1);
        // Everything's way to the picture stands ready (`collect`): what moves gets its own, and its places and normals too. (The matrices: `change`.)
        let any = |w: &[f32]| w.iter().any(|x| *x != 0.0);
        let made: Vec<Mutex<(Vec<(u32, u32)>, Rows)>> = parts.iter().map(|_| Mutex::default()).collect();
        if !moving.is_empty() {
            k.together(parts.len(), &|r| {
                let (times, rows) = &mut *made[r].lock().unwrap();
                for (i, t) in parts[r].things.iter().enumerate() {
                    let Some(n) = grid.get(&cell(&t.place[3], [0.0; 3])).and_then(|l| l.iter().copied().find(|&n| near(&moving[n as usize], t))) else { continue };
                    let (w, first) = (t.words(), 1 + 4 * n);
                    times.push((i as u32, first));
                    if t.record {
                        rows.add(t.to + 100, &four_rows(&w[25..41]), Some(first + 1), false);
                        let normals: [[f32; 4]; 3] = std::array::from_fn(|r| [w[3 * r], w[3 * r + 1], w[3 * r + 2], 0.0]);
                        rows.add(t.to, &normals, Some(first + 2), true);
                        continue;
                    }
                    if any(&w[..12]) {
                        rows.add(t.to, &four_rows(&w[..16]), Some(first + 1), false);
                    }
                    if t.says {
                        rows.add(t.to + 64, &four_rows(&w[16..32]), Some(first + 3), false);
                    }
                    if any(&w[32..44]) {
                        rows.add(t.to + 128, &four_rows(&w[32..48])[..3], Some(first + 2), false);
                    }
                }
            });
        }
        let made: Vec<(Vec<(u32, u32)>, Rows)> = made.into_iter().map(|m| m.into_inner().unwrap()).collect();
        drop(parts);
        for (mut p, (times, more)) in locked.into_iter().zip(&made) {
            times.iter().for_each(|(i, by)| p.ways.times(*i as usize, *by));
            rows.append(&p.ways);
            rows.append(more);
        }
        self.casting = casting;
        took(2);
    }

    /// For development: every lot of bones the frame's draws read, and all things with bones that were noted.
    fn tell_people(&self, pairs: &[(usize, usize, usize)], lots: &std::collections::HashSet<usize>) {
        let class = |o: usize| look_word(o).map_or(0, |t| t.wrapping_sub(host::at(0)));
        let mut l: Vec<usize> = lots.iter().copied().collect();
        l.sort();
        say!("people of frame {}: {} lots of bones are read, {} pairs of them, {} people noted by the step that has both", self.frame, l.len(), pairs.len(), self.notes.people.len());
        for a in &l {
            let whose: Vec<String> = self.joints.iter().filter(|j| j.bones == *a).take(1).map(|j| format!("object {:x} of class {:x}, {} bones", j.object, class(j.object), j.count)).collect();
            let pair = pairs.iter().find(|p| p.0 == *a || p.1 == *a).map_or(String::new(), |p| format!(", with {:x} ({} bones)", if p.0 == *a { p.1 } else { p.0 }, p.2 / 48));
            say!("  bones at {a:x}{pair}: {}", if whose.is_empty() { "nobody's".into() } else { whose.join("; ") });
        }
        let mut seen = Vec::new();
        for j in self.joints.iter().filter(|j| j.count > 1) {
            if !seen.contains(&(j.object, j.bones)) {
                seen.push((j.object, j.bones));
                // SAFETY: an object that a draw of this frame was made of; for development.
                let more: Vec<String> = [0x0usize, 0x8, 0x10, 0x18, 0x20, 0x28, 0x38, 0x40].iter().map(|o| look_word(j.object + o).map_or("-".into(), |v| format!("{v:x}"))).collect();
                say!("  object {:x} of class {:x}: {} bones at {:x}{}; its words {}", j.object, class(j.object), j.count, j.bones, if lots.contains(&j.bones) { ", read" } else { ", not read by any draw" }, more.join(" "));
            }
        }
    }
    /// Characters: of two lots of bones a draw has, those now are the ones the rest of the frame is drawn with. (Before the next camera is there.)
    fn collect_bones(&mut self, k: &'static Card, lists: &[Made]) {
        self.bones.clear();
        let mut pairs: Vec<(usize, usize, usize)> = Vec::new();
        let (mut singles, mut lots): (std::collections::HashSet<usize>, std::collections::HashSet<usize>) = Default::default();
        for p in &self.parts {
            let p = p.lock().unwrap();
            p.pairs.iter().for_each(|x| if !pairs.contains(x) { pairs.push(*x) });
            singles.extend(&p.singles);
            lots.extend(&p.lots);
        }
        // The others: the step that has both lots is left out in some scenes, after cuts and while the card is slow (0x51c840), and has not everybody. They are
        // known by what they are drawn with; how they were the frame before nobody says, so they go on only where the next frame has them.
        if TELL_PEOPLE.load(Relaxed) > 0 {
            TELL_PEOPLE.fetch_sub(1, Relaxed);
            self.tell_people(&pairs, &lots);
        }
        self.others.clear();
        for j in self.joints.iter().filter(|j| j.count > 1 && lots.contains(&j.bones)) {
            if !pairs.iter().any(|p| p.0 == j.bones || p.1 == j.bones) && !self.others.iter().any(|p| p.bones.0 == j.bones) {
                self.others.push(Person { bones: (j.bones, 0), of: *j });
            }
        }
        if pairs.is_empty() && self.others.is_empty() {
            return;
        }
        let mut places: QuickMap<usize, Vec<(u64, usize)>> = Default::default();
        places.extend(pairs.iter().flat_map(|p| [p.0, p.1]).chain(self.others.iter().map(|p| p.bones.0)).map(|a| (a, Vec::new())));
        for c in lists.iter().flat_map(|m| &m.carried) {
            if let Some(l) = places.get_mut(&c.0) && let Some(to) = k.address(c.1) {
                l.push((to, c.2 / 16));
            }
        }
        if draw::again::ROWS_CHECKED.load(Relaxed) {
            self.tell_copies(lists, &pairs, &places);
        }
        for (a, b, n) in pairs {
            // (Which are those now: the person says it, or the rest of the frame, which is drawn with them alone.)
            let person = self.notes.people.iter().find(|p| p.bones == (a, b) || p.bones == (b, a)).map(|p| p.bones);
            let (now, before) = person.unwrap_or(if singles.contains(&b) && !singles.contains(&a) { (b, a) } else { (a, b) });
            // SAFETY: the game's bones, which stay as they are until the frame's last picture is done.
            let read = |at: usize| unsafe { std::slice::from_raw_parts(at as *const [f32; 4], n / 16) }.to_vec();
            let to = |at: usize, was: bool| places.get(&at).into_iter().flatten().map(move |t| (t.0, t.1, was));
            self.bones.push(Bones { now: read(now), before: read(before), next: Vec::new(), at: (now, before), to: to(now, false).chain(to(before, true)).collect() });
        }
        for p in &self.others {
            let to: Vec<(u64, usize, bool)> = places.get(&p.bones.0).into_iter().flatten().map(|t| (t.0, t.1, false)).collect();
            if !to.is_empty() {
                // SAFETY: as above; the engine has taken as much for them (0x4b23d0).
                let now = unsafe { std::slice::from_raw_parts(p.bones.0 as *const [f32; 4], p.of.count as usize * 3) }.to_vec();
                self.bones.push(Bones { before: now.clone(), now, next: Vec::new(), at: p.bones, to });
            }
        }
    }
    /// For development (`IFL_ROWS=check`): how many of the copies draws took along have fewer bones than their owner, and how many begin in the middle of somebody's bones, which no picture between
    /// would move.
    fn tell_copies(&self, lists: &[Made], pairs: &[(usize, usize, usize)], places: &QuickMap<usize, Vec<(u64, usize)>>) {
        static SEEN: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
        let mut whole: Vec<(usize, usize)> = pairs.iter().flat_map(|p| [(p.0, p.0 + p.2), (p.1, p.1 + p.2)]).chain(self.others.iter().map(|p| (p.bones.0, p.bones.0 + p.of.count as usize * 48))).collect();
        whole.sort_unstable();
        let short = whole.iter().map(|w| places.get(&w.0).map_or(0, |l| l.iter().filter(|t| t.1 * 16 < w.1 - w.0).count())).sum::<usize>();
        let of = |a: usize| whole.partition_point(|w| w.0 <= a).checked_sub(1).map(|i| whole[i]).filter(|w| a < w.1);
        let within: Vec<(usize, usize)> = lists.iter().flat_map(|m| &m.carried).filter_map(|c| of(c.0).filter(|w| w.0 != c.0).map(|w| (c.0 - w.0, c.2))).collect();
        let n = SEEN[0].fetch_add(1, Relaxed) + 1;
        SEEN[1].fetch_add(places.values().map(|l| l.len() as u64).sum(), Relaxed);
        let (was, was_within) = (SEEN[2].fetch_add(short as u64, Relaxed), SEEN[3].fetch_add(within.len() as u64, Relaxed));
        if was == 0 && short > 0 || was_within == 0 && !within.is_empty() || n.is_multiple_of(500) {
            let [_, all, short, within_all] = [0, 1, 2, 3].map(|i| SEEN[i].load(Relaxed));
            say!("bones for pictures between, {n} frames: {all} copies, {short} of them shorter than their owner's bones; {within_all} begin in the middle of somebody's {:?}", within.first());
        }
    }
    /// Where they go. Who stood and goes on standing needs nothing.
    fn follow_bones(&mut self) {
        let ahead = &self.ahead;
        {
            let mut f = FORESEEN.lock().unwrap();
            let once = self.bones.iter().filter(|b| b.at.1 == 0).count();
            f.people[0] += (self.bones.len() - once) as u64;
            f.people[1] += once as u64;
            f.people[2] += self.bones.iter().filter(|b| ahead.bones.iter().any(|x| x.0 == b.at)).count() as u64;
        }
        self.bones.retain_mut(|b| {
            if let Some((_, l)) = ahead.bones.iter().find(|x| x.0 == b.at).filter(|x| x.1.len() >= b.now.len()) {
                b.next = l[..b.now.len()].to_vec();
            } else if self.fresh {
                b.next.clone_from(&b.now);
            }
            b.now != b.before || !b.next.is_empty() && b.next != b.now
        });
    }
}

/// What makes of planes that are given for the points of the frame's picture (rows, the fourth number the other way round; 0x1909f0) those for another
/// picture's: `points` leads from a point's number to the picture, `back` from the new picture to the frame's.
fn planes(points: &M4, back: &M4) -> draw::again::Matrix {
    let Some(numbers) = inverse(points) else { return small(&ONE) };
    let m = mul(&mul(points, back), &numbers);
    let sign = |i: usize| if i == 3 { -1.0 } else { 1.0 };
    std::array::from_fn(|r| std::array::from_fn(|c| (m[c][r] * sign(r) * sign(c)) as f32))
}
/// The cell of an eighth of a centimetre that a place is in.
fn near(p: [f32; 3]) -> (i32, i32, i32) {
    let k = p.map(|x| (x * 8.0).round() as i32);
    (k[0], k[1], k[2])
}
/// Sixteen numbers as rows.
fn four_rows(w: &[f32]) -> [[f32; 4]; 4] {
    std::array::from_fn(|r| std::array::from_fn(|c| w[4 * r + c]))
}
fn small(m: &M4) -> draw::again::Matrix {
    m.map(|r| r.map(|x| x as f32))
}

impl Between {
    /// Which pictures come behind a frame.
    fn pictures_of(&mut self, k: &'static Card, lists: &[Made], f: &Frame, rows: &mut Rows, aside: &mut Rows) -> usize {
        let t = Instant::now();
        self.pictures.clear();
        (self.frame, self.view) = (f.number, View::read(&f.notes));
        {
            let mut n = NEXT.lock().unwrap();
            self.fresh = n.cut[f.number as usize % 4] == (f.number, true);
            self.notes = match &mut n.known[f.number as usize % 4] {
                n if n.frame == f.number => std::mem::take(n),
                _ => Default::default(),
            };
        }
        let n = match MODE.load(Relaxed) {
            // (None while something is loaded: the game's own frames are more than the limit allows then, and it goes on by them.)
            _ if crate::display::loads() => 0,
            AUTO => self.room.frame(k),
            // (`between 1` and the like of a test: so many whatever comes.)
            n if FIXED.load(Relaxed) => {
                self.room.frame(k);
                n as usize
            }
            n => {
                self.room.frame(k);
                self.leaves.frame(self.room.work, limit(), n as usize)
            }
        };
        let every = EVERY.load(Relaxed) as u64;
        let n = if every > 1 && f.number % every != 0 { 0 } else { n };
        self.stood = std::mem::replace(&mut self.now, self.view.map(|v| (f.number, v)));
        let Some(view) = self.view else { return 0 };
        if let Some((_, told)) = self.told.take().filter(|t| t.0 == f.number) {
            let far = (0..3).map(|i| (view.eye[i] - told.eye[i]).powi(2)).sum::<f64>().sqrt();
            let turned = part_of(&mul3(&turned(&told.axes), &view.axes));
            let mut o = OFF.lock().unwrap();
            *o = [o[0].max(far), o[1].max(turned.to_degrees())];
        }
        let mut test = {
            let mut l = ASKED.lock().unwrap();
            l.iter().position(|x| x.0 == f.number).map(|i| l.swap_remove(i).1).unwrap_or_default()
        };
        if test.keep.take().is_some() {
            self.remembered = Some(view);
            say!("between: frame {}'s camera is kept: {:?} {:?}", f.number, view.eye, view.axes[0]);
        }
        let planned = |to: View, name: String| Planned { to, part: 0.0, on: 0.0, name, test: true };
        if let Some(name) = test.same.take() {
            self.pictures.push(planned(view, format!("{name}-b")));
        }
        if let Some(name) = test.with.take()
            && let Some(r) = self.remembered
        {
            // (With the remembered frame's shift too. Twice: the second one's last picture is of the same camera.)
            let to = r.from(view.origin);
            self.pictures.push(planned(to, String::new()));
            self.pictures.push(planned(to, name));
        }
        if !self.pictures.is_empty() {
            self.collect(k, lists, &view);
            self.follow(k, &view, rows, aside);
            say!("between: frame {}: {} places follow the camera, {} things (in {} maps' places) and {} characters move, in {} us", f.number, rows.len(), self.moving.len(), self.casting.len(), self.bones.len(), t.elapsed().as_micros());
            return self.pictures.len();
        }
        if n == 0 || f.shown.is_none() || !self.notes.whole {
            return 0;
        }
        self.collect(k, lists, &view);
        COUNTS[5].fetch_add(t.elapsed().as_micros() as u64, Relaxed);
        let waited = Instant::now();
        let next = next_view(f.number, t + PATIENCE);
        COUNTS[4].fetch_add(waited.elapsed().as_micros() as u64, Relaxed);
        let Some(bytes) = next else {
            COUNTS[1].fetch_add(1, Relaxed);
            return 0;
        };
        let Some(next) = View::read(&bytes).map(|v| v.from(view.origin)) else { return 0 };
        self.told = Some((f.number + 1, next));
        let cut = i32::from_le_bytes(bytes[CUT..CUT + 4].try_into().unwrap()) != 0;
        // (Its step before this one, if the frame before was looked at too.)
        let last = self.stood.filter(|s| s.0 + 1 == f.number).map(|s| view.step(&s.1.from(view.origin)));
        let hand = Some(NEXT.lock().unwrap().hand[(f.number + 1) as usize % 4]).filter(|h| h.0 == f.number + 1).map_or(0.0, |h| h.1);
        if cut || !next.follows(&view, last, hand) {
            COUNTS[2].fetch_add(1, Relaxed);
            return 0;
        }
        let t = Instant::now();
        if !self.look_ahead(k, &view) {
            return 0;
        }
        let looked = t.elapsed();
        self.follow(k, &view, rows, aside);
        {
            let mut f = FORESEEN.lock().unwrap();
            f.lit = [f.lit[0] + self.notes.lit.count as u64, f.lit[1] + self.notes.lamps.len() as u64, f.lit[2] + self.notes.glows.len() as u64];
            f.draws += self.whose.len() as u64;
            f.joints += self.joints.len() as u64;
            f.looking += looked.as_micros() as u64;
            f.laying += (t.elapsed() - looked).as_micros() as u64;
        }
        if crate::watching::on() {
            self.compare(longer(f.number - 1));
            self.tell();
        }
        COUNTS[5].fetch_add(t.elapsed().as_micros() as u64, Relaxed);
        // (Nothing would be different in them.)
        let still = (0..3).all(|i| (next.eye[i] - view.eye[i]).abs() < 1e-3 && (0..3).all(|c| (next.axes[i][c] - view.axes[i][c]).abs() < 1e-6));
        if still && self.moving.is_empty() && self.bones.is_empty() && self.slides.is_empty() && self.sliding.is_empty() {
            COUNTS[3].fetch_add(1, Relaxed);
            return 0;
        }
        let longer = longer(f.number);
        for i in 0..n {
            let part = (i + 1) as f64 / (n + 1) as f64;
            let name = test.look.take().map_or(String::new(), |n| format!("{n}-b"));
            self.pictures.push(Planned { to: view.toward(&next, part), part, on: share_of_step(part, longer), name, test: false });
        }
        COUNTS[0].fetch_add(n as u64, Relaxed);
        n
    }
}

impl Follow for Between {
    fn frame(&mut self, k: &'static Card, lists: &[Made], f: &Frame, rows: &mut Rows, aside: &mut Rows) -> usize {
        let n = self.pictures_of(k, lists, f, rows, aside);
        // (Those that are really made: where a scene is cut, a film plays or nothing moves there are none, and the next frame needn't leave room for any. Until 2026-12-26 it did, and films and
        // menus came at half the display's rate with nothing between.)
        SHARE.store(1 + n as u32, Relaxed);
        n
    }

    fn change(&mut self, _k: &'static Card, i: usize, own: bool, out: &mut Changes) -> bool {
        let (Some(view), Some(p)) = (self.view, self.pictures.get(i)) else { return false };
        let (to, f, on) = (p.to, p.part, p.on);
        // What it follows: the picture in its place after the frame before, else the frame itself.
        let (before, past) = match &self.past[i] {
            _ if p.test => (to, 0.0),
            Some(x) if own && x.frame + 1 == self.frame => (x.view.from(view.origin), x.part),
            _ => (view, 1.0),
        };
        let blur = if p.test { 1.0 } else { spans(self.frame, past, f) };
        let (now, new) = (view.shifted(), to.shifted());
        let (Some(back), Some(new_back)) = (inverse(&now), inverse(&new)) else { return false };
        // To the picture: behind what a thing's way was. From the picture: before what led somewhere, behind what came from somewhere.
        let forth = mul(&back, &new);
        let behind = mul(&now, &new_back);
        let ahead = mul(&new_back, &now);
        let behind_plane = ahead;
        let place = mul(&mul(&PLACE, &ahead), &inverse(&PLACE).unwrap());
        // (The camera's axes turned: vectors of the world that hang on it. What it sees may be wider or narrower too.)
        let turn = mul3(&turned(&view.axes), &to.axes);
        let Some(rays) = view.rays(&to) else { return false };
        // The matrices of what was gathered (`follow_things`): the camera's, then each moving thing's: its way to the picture, its place,
        // its normals, its place before.
        (out.on, out.most) = (on as f32, FURTHEST);
        out.matrices.push(small(&forth));
        for t in &self.moving {
            let at = t.further(f, on);
            out.matrices.push(small(&mul(&mul(&back, &at), &new)));
            out.matrices.push(small(&at));
            out.matrices.push(small(&four(&t.turned(f, on))));
            out.matrices.push(small(&t.on(false, past)));
        }
        // (Then its way into each map it casts a shadow into.)
        for (n, to, back) in &self.casting {
            out.matrices.push(small(&within(&self.moving[*n as usize].further(f, on), to, back)));
        }
        // (Then the lamps' planes, `follow_light`: of all that stand, of each that goes along with something.)
        out.matrices.push(planes(&self.points, &ahead));
        // (Without room for lists of its own the step keeps the frame's eye, for its places as for the lamps.)
        let eye: V3 = std::array::from_fn(|i| if self.from_eye { to.eye[i] - view.eye[i] } else { 0.0 });
        out.matrices.push(small(&moved(eye.map(|x| -x))));
        for (m, (own, new_ones, [shine, place, way])) in self.carrying.iter().zip(&self.carried) {
            let by = m.further(f, on);
            out.matrices.push(planes(&self.points, &mul(&mul(&new_back, &inverse(&by).unwrap_or(ONE)), &now)));
            for (at, eye) in [(Some(own), [0.0; 3]), (new_ones.as_ref(), eye)] {
                let Some(at) = at else { continue };
                let put = |r: &[f32; 4], w: f64| -> [f32; 4] {
                    let m: [f64; 3] = std::array::from_fn(|c| (0..3).map(|k| r[k] as f64 * by[k][c]).sum::<f64>() + w * (by[3][c] - eye[c]));
                    [m[0] as f32, m[1] as f32, m[2] as f32, r[3]]
                };
                out.rows.add(at[0], &[put(shine, 1.0)], None, false);
                out.rows.add(at[0] + 48, &[put(way, 0.0)], None, false);
                out.rows.add(at[1], &[put(place, 1.0)], None, false);
            }
        }
        let parts: Vec<_> = self.parts.iter().map(|p| p.lock().unwrap()).collect();
        for at in parts.iter().flat_map(|p| &p.blurs) {
            let block = if p.test { crate::shutter::frames() } else { crate::shutter::between(&crate::shutter::Between { from: &to, part: f, before: &before, past }) };
            out.rows.add(*at, &block, None, false);
        }
        for b in parts.iter().flat_map(|p| &p.blocks) {
            let mut w = b.was.clone();
            let mut put = |at: usize, m: &M4, rows: usize| (0..rows).for_each(|r| (0..4).for_each(|c| w[at + 4 * r + c] = m[r][c] as f32));
            match b.how {
                How::View => {
                    put(0, &mul(&m4(&b.was), &forth), 4);
                    if b.was[16..32].iter().any(|x| *x != 0.0) {
                        put(16, &before.plain, 4);
                    }
                    // (Where the camera stands, given from the origin: nought where that is the camera's own place.)
                    let at: V3 = std::array::from_fn(|i| view.eye[i] - view.origin[i]);
                    if (0..3).all(|i| (b.was[32 + i] as f64 - at[i]).abs() < 1e-2) {
                        (0..3).for_each(|i| w[32 + i] = (to.eye[i] - to.origin[i]) as f32);
                    } else if (0..3).all(|i| (b.was[32 + i] as f64 - view.eye[i]).abs() < 1e-1) {
                        (0..3).for_each(|i| w[32 + i] = to.eye[i] as f32);
                    }
                }
                How::To => put(0, &mul(&m4(&b.was), &forth), 4),
                How::Back => put(0, &mul(&m4(&b.was), &behind), 4),
                How::FromEye => put(0, &mul(&mul(&m4(&b.was), &behind), &moved(eye.map(|x| -x))), 4),
                How::Back3 => {
                    for r in 0..3 {
                        (0..4).for_each(|c| w[4 * r + c] = (0..4).map(|k| b.was[4 * r + k] as f64 * behind[k][c]).sum::<f64>() as f32);
                    }
                }
                How::BackTo(false) => put(0, &mul(&ahead, &m4(&b.was)), 4),
                How::BackTo(true) => put(0, &mul(&place, &m4(&b.was)), 4),
                How::Rays => {
                    for r in 0..3 {
                        let v: V3 = std::array::from_fn(|c| b.was[4 * r + c] as f64);
                        (0..3).for_each(|c| w[4 * r + c] = (0..3).map(|k| v[k] * rays[k][c]).sum::<f64>() as f32);
                    }
                }
                How::Before { shifted } => {
                    let m = if shifted { mul(&new_back, &before.shifted()) } else { mul(&inverse(&to.plain).unwrap_or(ONE), &before.plain) };
                    let m = mul(&mul(&PLACE, &m), &inverse(&PLACE).unwrap());
                    for (r, c) in [0, 1, 3].into_iter().enumerate() {
                        (0..4).for_each(|i| w[4 * r + i] = m[i][c] as f32);
                    }
                }
                How::Axes => {
                    // (Rows: the world's axes. Turning the camera one way turns them the other.)
                    let t = turned(&turn);
                    for r in 0..3 {
                        (0..3).for_each(|c| w[4 * r + c] = (0..3).map(|k| t[k][r] * b.was[4 * k + c] as f64).sum::<f64>() as f32);
                    }
                }
                How::Blur => w[0] = (b.was[0] as f64 * blur) as f32,
                How::Ahead => {
                    let v: V3 = std::array::from_fn(|c| b.was[c] as f64);
                    (0..3).for_each(|c| w[c] = (0..3).map(|k| v[k] * turn[k][c]).sum::<f64>() as f32);
                }
                How::Directions(_) => {
                    for r in 0..b.was.len() / 4 {
                        let v: V3 = std::array::from_fn(|c| b.was[4 * r + c] as f64);
                        let new: V3 = std::array::from_fn(|c| (0..3).map(|k| v[k] * rays[k][c]).sum());
                        let long = |v: &V3| v.iter().map(|x| x * x).sum::<f64>().sqrt();
                        let by = long(&v) / long(&new).max(1e-12);
                        (0..3).for_each(|c| w[4 * r + c] = (new[c] * by) as f32);
                    }
                }
                // (Gathered: `Thing`, `Lamp`.)
                How::Thing | How::Lamp => continue,
            }
            if w.iter().any(|x| !x.is_finite()) {
                // (Never into the card's programs: the frame's own is nearer the truth.)
                static SAID: std::sync::Once = std::sync::Once::new();
                SAID.call_once(|| say!("between: {:?} gives no numbers", b.how));
                continue;
            }
            if w != b.was || i > 0 {
                out.rows.add(b.to, w.as_chunks::<4>().0, None, false);
            }
        }
        // The HUD's signs.
        if !self.signs.is_empty() || !self.written.is_empty() {
            let go = self.signs_go(&view, &to, f);
            let half = [crate::display::wide() as f32 * 0.5, 540.0];
            for (at, r, s) in &self.signs {
                if let Some([x, y]) = go[*s as usize] {
                    out.rows.add(*at, &[[r[0] + x, r[1] + y, r[2], r[3]]], None, false);
                }
            }
            for (at, l, s) in &self.written {
                if let Some([x, y]) = go[*s as usize] {
                    let mut l = l.clone();
                    l.chunks_exact_mut(7).for_each(|c| (c[0], c[1]) = (c[0] + x * half[0], c[1] + y * half[1]));
                    out.rows.add(*at, l.as_chunks::<4>().0, None, false);
                }
            }
        }
        // What else of it slides or grows.
        for (at, m, d) in &self.slides {
            let m: [f32; 16] = std::array::from_fn(|i| m[i] + f as f32 * d[i]);
            out.rows.add(*at, m.as_chunks::<4>().0, None, false);
        }
        for (at, l, d) in &self.sliding {
            let mut l = l.clone();
            l.chunks_exact_mut(7).for_each(|c| (c[0], c[1]) = (c[0] + f as f32 * d[0], c[1] + f as f32 * d[1]));
            out.rows.add(*at, l.as_chunks::<4>().0, None, false);
        }
        // Lamps and their glares.
        let places: Vec<V3> = self.lamps.iter().map(|l| self.lamp_at(l, f, on)).collect();
        for (l, p) in self.lamps.iter().zip(&places) {
            let mut m = l.shape;
            m[3][..3].copy_from_slice(p);
            out.rows.add(l.to, &small(&mul(&m, &new)), None, false);
        }
        for (at, records) in &self.glares {
            let rows: Vec<[f32; 4]> = records
                .iter()
                .flat_map(|(r, whose)| {
                    let mut r = *r;
                    if let Some(n) = *whose
                        && let Some([x, y]) = on_picture(&places[n as usize], &new)
                    {
                        // (As large as it is near.)
                        let (l, eye) = (&self.lamps[n as usize].shape[3], |v: &View| -> V3 { std::array::from_fn(|i| v.eye[i] - v.origin[i]) });
                        let nearer = apart(&[l[0], l[1], l[2]], &eye(&view)) / apart(&places[n as usize], &eye(&to)).max(1.0);
                        (r[0], r[1], r[2]) = (x as f32, y as f32, r[2] * nearer as f32);
                    }
                    [[r[0], r[1], r[2], 0.0], [r[3], r[4], r[5], 0.0]]
                })
                .collect();
            out.rows.add(*at, &rows, None, true);
        }
        if f != 0.0 {
            let mut l: Vec<[f32; 4]> = Vec::new();
            for b in &self.bones {
                // (From somewhere, a part of the way that leads from `a` to `b`.)
                // (Somebody at light speed goes more than a metre in a thirtieth of a second: all of them, so it goes by what a bone does beside the first one.)
                let way = |a: &[[f32; 4]], b: &[[f32; 4]]| -> V3 { std::array::from_fn(|r| (b[r][3] - a[r][3]) as f64) };
                let last = way(&b.before, &b.now);
                let mut further = |from: &[[f32; 4]], a: &[[f32; 4]], b: &[[f32; 4]], f: f32| {
                    l.clear();
                    let whole = way(a, b);
                    let put = elsewhere(whole, last);
                    for (bone, (a, b)) in from.as_chunks::<3>().0.iter().zip(a.as_chunks::<3>().0.iter().zip(b.as_chunks::<3>().0)) {
                        // (A bone that was put somewhere else stays where it is.)
                        let near = !put && (0..3).all(|r| ((b[r][3] - a[r][3]) as f64 - whole[r]).abs() < 100.0);
                        l.extend((0..3).map(|r| -> [f32; 4] { std::array::from_fn(|c| if near { bone[r][c] + f * (b[r][c] - a[r][c]) } else { bone[r][c] }) }));
                    }
                    l.clone()
                };
                let now = if b.next.is_empty() { further(&b.now, &b.before, &b.now, on as f32) } else { further(&b.now, &b.now, &b.next, f as f32) };
                let was = further(&b.before, &b.before, &b.now, past as f32);
                for &(to, rows, before) in &b.to {
                    let l = if before { &was } else { &now };
                    out.rows.add(to, &l[..rows.min(l.len())], None, false);
                }
            }
        }
        // (What a point has before the plane stays, the plane goes to the new picture: the way back times it.)
        for (to, plane) in parts.iter().flat_map(|p| &p.planes) {
            out.rows.in_record(*to, std::array::from_fn(|r| (0..4).map(|c| behind_plane[r][c] * plane[c] as f64).sum::<f64>() as f32));
        }
        drop(parts);
        self.past[i] = Some(Past { frame: self.frame, view: to, part: f });
        true
    }

    fn wanted(&mut self, i: usize, f: &Frame) -> Vec<Wanted> {
        let (Some(shown), Some(p)) = (f.shown, self.pictures.get(i)) else { return Vec::new() };
        if p.name.is_empty() {
            return if p.test { Vec::new() } else { crate::film::between(f.number, i, p.part, shown).into_iter().collect() };
        }
        images(&p.name, shown)
    }
    fn goes_on(&self, i: usize) -> bool {
        // (Only tests draw a frame twice for one camera.)
        i > 0 && self.pictures[i - 1].test
    }
    /// (From the frame's beginning: its part of the way to the next one's.)
    fn moment(&self, i: usize) -> Duration {
        let (from, to) = (crate::begins::began(self.frame), crate::begins::began(self.frame + 1));
        let each = from.zip(to).map_or(Duration::from_secs_f64(self.room.each.clamp(0.0, 200.0) / 1e3), |(a, b)| b.saturating_duration_since(a).min(Duration::from_millis(200)));
        self.pictures.get(i).filter(|p| !p.test).map_or(Duration::ZERO, |p| each.mul_f64(p.part.clamp(0.0, 1.0)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const ONE3: M3 = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

    #[test]
    fn a_lamp_goes_with_its_car() {
        // A car that turns a little on its way, its two lamps, and a street lamp beside it.
        let car = |a: f64, at: V3| -> M4 { [[a.cos(), a.sin(), 0.0, 0.0], [-a.sin(), a.cos(), 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [at[0], at[1], at[2], 1.0]] };
        let (was, now, next) = (car(0.10, [0.0, 0.0, 30.0]), car(0.12, [40.0, 5.0, 30.0]), car(0.14, [80.0, 10.0, 30.0]));
        let lamps: [V3; 2] = [[200.0, 70.0, 40.0], [200.0, -70.0, 40.0]];
        let moving = [Moving::new(now, was).unwrap()];
        let street = [300.0, 90.0, 400.0];
        let before: Vec<V3> = lamps.iter().map(|l| changed(l, &was)).chain([street]).collect();
        assert_eq!(way_of(&street, &before, &moving), Way::Stands);
        for l in &lamps {
            assert_eq!(way_of(&changed(l, &now), &before, &moving), Way::With(0, false));
            let there = changed(&changed(l, &now), &moving[0].on(true, 1.0));
            assert!(apart(&there, &changed(l, &next)) < 0.2, "{there:?}");
        }
        // One nobody knows of stands; one in a hand goes on as it went.
        assert_eq!(way_of(&[900.0, 0.0, 0.0], &before, &moving), Way::Stands);
        assert_eq!(way_of(&[1000.0, 3.0, 0.0], &[[1000.0, 0.0, 0.0]], &[]), Way::Step([0.0, 3.0, 0.0]));
        // On the picture: the middle, and right above it.
        let way = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 0.0, 1.0], [0.0; 4]];
        assert_eq!((on_picture(&[0.0, 0.0, 5.0], &way), on_picture(&[1.0, 2.5, 5.0], &way), on_picture(&[0.0, 0.0, -5.0], &way)), (Some([0.5, 0.5]), Some([0.6, 0.25]), None));
    }

    #[test]
    fn things_go_on_as_long_as_the_next_step() {
        {
            let mut n = NEXT.lock().unwrap();
            n.steps = [(8, 0.010, 0.010), (9, 0.020, 0.020), (6, 0.030, 0.030), (7, 0.0, 0.0)];
        }
        // Twice as long a step: twice as far. The step after a pause says nothing; into a pause nothing goes on.
        assert!((longer(8) - 2.0).abs() < 1e-6 && longer(7) == 1.0 && longer(6) == 0.0 && longer(9) == 1.0);
        assert_eq!((share_of_step(0.5, 1.0), share_of_step(0.5, 0.0), share_of_step(0.75, 8.0)), (0.5, 0.0, 1.5));
    }

    #[test]
    fn as_many_as_there_is_room_for() {
        // The busy city: 7.5 ms of the game's, the card has 1.3 ms to do for a frame and as much for each between.
        assert_eq!(room(0, 7.5, (1.3, 1.2), f64::MAX), 3);
        // The card is busy for more than half of the frame: one would hold the game up.
        assert_eq!(room(0, 7.5, (4.3, 4.2), f64::MAX), 0);
        // It would still be faster than anyone sees.
        assert_eq!(room(0, 2.0, (1.6, 1.4), f64::MAX), 1);
        // A limit of 60: the game's own frames fill it.
        assert_eq!(room(0, 7.5, (1.3, 1.2), 60.0), 0);
        // A 165 Hz display: 133 frames of the game's own are better than 82 and as many between them; 100 aren't.
        assert_eq!(room(0, 7.5, (1.3, 1.2), 165.0), 0);
        assert_eq!(room(0, 10.0, (1.3, 1.2), 165.0), 1);
        // On the way out nothing changes at once.
        assert_eq!(room(1, 7.5, (4.0, 3.9), f64::MAX), 1);
    }
    /// A game that works `game` milliseconds on a frame, beside the card's `card`, on a display that shows `rate` pictures a second and holds it: how many are put between after a while, begun with one.
    fn settles(game: f64, card: f64, between: f64, rate: f64) -> (usize, usize) {
        let (mut n, mut over, mut changes) = (1, 0.0, 0);
        for _ in 0..400 {
            // (By itself a frame takes a little longer than the longer of the two; one between holds the next frame up by the card's work on it.)
            let alone = game.max(card) * 1.2;
            let by_work = alone.max(card + n as f64 * between);
            let each = by_work.max((n + 1) as f64 * 1e3 / rate);
            let waits = [each - game, by_work - game].map(|w| w.max(0.0));
            let (own, o) = own_time(n == 0, over, each, waits, card);
            over = o;
            let right = room(n, own, (card, between), rate);
            changes += (right != n) as usize;
            n = right;
        }
        (n, changes)
    }
    #[test]
    fn a_game_that_is_fast_enough_by_itself_gets_none() {
        // (What the author saw on 2026-12-26: 83 frames a second and as many between them where the game makes 165.)
        assert_eq!(settles(4.5, 3.6, 3.0, 165.0), (0, 1));
        assert_eq!(settles(2.0, 1.5, 1.2, 165.0), (0, 1));
        assert_eq!(settles(5.0, 3.0, 2.5, 60.0), (0, 1));
        // One that makes 80 by itself keeps one, and stays with it; the card's own limit counts too.
        assert_eq!(settles(10.4, 4.0, 3.5, 165.0), (1, 0));
        assert_eq!(settles(6.0, 13.0, 3.0, 165.0).0, 1);
    }

    #[test]
    fn a_number_of_ones_own_leaves_the_game_thirty_frames() {
        // By the limit: 60 bears one between, 90 two, 120 all three, 59.94 is as good as 60, and 30 bears none.
        assert_eq!([60.0, 59.94, 90.0, 120.0, 165.0, 30.0, f64::MAX].map(|l| under(l, 3)), [1, 1, 2, 3, 3, 0, 3]);
        assert_eq!(under(240.0, 1), 1);
        // By the card: 17 ms for a frame and 11 for each between, one. A quick one keeps all; one that takes 40 has none; what fits comes back only with room to spare.
        assert_eq!([leaves(3, (17.0, 11.0), 3), leaves(1, (17.0, 11.0), 3), leaves(3, (3.0, 2.5), 3), leaves(2, (40.0, 30.0), 3)], [1, 1, 3, 0]);
        assert_eq!([leaves(0, (9.0, 8.0), 3), leaves(0, (16.0, 15.0), 3)], [2, 0]);
        let mut l = Leaves::default();
        assert_eq!((l.frame((0.0, 0.0), 60.0, 3), l.frame((2.0, 1.5), 60.0, 3), l.frame((2.0, 1.5), f64::MAX, 3)), (1, 1, 1));
    }

    #[test]
    fn a_flick_of_the_hand_is_no_cut() {
        // 40 degrees in a frame, round somebody 4.5 m ahead: by a hand it goes on, by itself it is a cut. A cut in the same frame as a small movement stays one.
        let round = |degrees: f64| ([900.0 * (degrees.to_radians() / 2.0).sin(), 0.0, 0.0], degrees);
        let goes = |step, hand: f64| goes_on(by_itself(step, hand.to_radians()), None);
        assert!(goes(round(40.0), 40.0) && !goes(round(40.0), 0.0) && !goes(([0.0, 900.0, 0.0], 60.0), 3.0) && goes(round(5.0), 0.0));
    }

    fn close(a: &M4, b: &M4, by: f64) {
        assert!((0..4).all(|r| (0..4).all(|c| (a[r][c] - b[r][c]).abs() < by)), "{a:?}\n{b:?}");
    }

    #[test]
    fn half_way_between_two_cameras() {
        let turn = |a: f64| -> M3 { [[a.cos(), a.sin(), 0.0], [-a.sin(), a.cos(), 0.0], [0.0, 0.0, 1.0]] };
        let lens: M4 = [[1.5, 0.0, 0.0, 0.0], [0.0, 2.7, 0.0, 0.0], [0.0, 0.0, 0.0, 1.0], [0.0, 0.0, 10.0, 0.0]];
        let view = |a: f64, eye: V3| {
            let v = View { axes: turn(a), eye, origin: eye, plain: ONE, shift: ONE };
            View { plain: mul(&four(&turned(&v.axes)), &lens), ..v }
        };
        let (a, b) = (view(0.3, [100.0, 200.0, 50.0]), view(0.34, [104.0, 201.0, 50.0]));
        let half = a.toward(&b.from(a.origin), 0.5);
        close(&half.lens(), &lens, 1e-9);
        close(&half.plain, &view(0.32, [102.0, 200.5, 50.0]).from(a.origin).plain, 1e-9);
        close(&a.toward(&b.from(a.origin), 1.0).plain, &b.from(a.origin).plain, 1e-9);
    }

    #[test]
    fn rays_lead_to_the_same_place_in_the_picture() {
        // (As the engine's: forward, to the side, up; the side to x, up to y, forward to w.)
        let lens = |f: f64| -> M4 { [[0.0, 0.0, 0.0, 1.0], [f, 0.0, 0.0, 0.0], [0.0, 1.8 * f, 0.0, 0.0], [0.0, 0.0, 10.0, 0.0]] };
        let view = |a: f64, f: f64| {
            let axes: M3 = [[a.cos(), a.sin(), 0.0], [a.sin(), -a.cos(), 0.0], [0.0, 0.0, 1.0]];
            View { axes, eye: [0.0; 3], origin: [0.0; 3], plain: mul(&four(&turned(&axes)), &lens(f)), shift: ONE }
        };
        let (a, b) = (view(0.5, 1.4), view(0.62, 1.9));
        let ray = [0.9, 0.2, 0.1];
        let seen = |v: &View, d: V3| -> [f64; 2] {
            let c: [f64; 4] = std::array::from_fn(|c| (0..3).map(|k| d[k] * v.plain[k][c]).sum());
            [c[0] / c[3], c[1] / c[3]]
        };
        for (x, y) in [(&a, &a), (&a, &b), (&b, &a)] {
            let m = x.rays(y).unwrap();
            let new: V3 = std::array::from_fn(|c| (0..3).map(|k| ray[k] * m[k][c]).sum());
            let (p, q) = (seen(x, ray), seen(y, new));
            assert!((p[0] - q[0]).abs() < 1e-9 && (p[1] - q[1]).abs() < 1e-9, "{p:?} {q:?}");
        }
        assert!(a.rays(&a).unwrap().iter().flatten().zip(ONE3.iter().flatten()).all(|(x, y)| (x - y).abs() < 1e-12));
    }

    #[test]
    fn a_number_that_does_not_hold_is_tried_less_often() {
        let (mut m, from) = (More::default(), Instant::now());
        let at = |s: f64| from + Duration::from_secs_f64(s);
        let mut t = 0.0;
        for wait in [0.5, 1.0, 2.0, 4.0, 8.0, 8.0] {
            assert_eq!(m.after().as_secs_f64(), wait);
            t += wait;
            m.changes(true, at(t));
            t += 0.3;
            m.changes(false, at(t));
        }
        // (It holds: then as at first.)
        m.changes(true, at(t));
        m.holds(at(t + 9.0));
        assert_eq!(m.after().as_secs_f64(), 8.0);
        m.holds(at(t + 10.0));
        m.changes(false, at(t + 20.0));
        assert_eq!(m.after().as_secs_f64(), 0.5);
    }
    #[test]
    fn what_was_noted_of_the_next_frame_says_where_things_are_in_it() {
        let joint = |object: usize, number: u32, x: f32| Joint { object, number, now: [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, x, 0.0, 0.0, 1.0], joints: 1, owner: 2, count: 1, bones: 0 };
        let drawn = |on: Joint| Drawn { place: [0.0; 12], on };
        // One goes on, one stands, one isn't drawn in the next frame, and in the place of the last lies another by then.
        let b = Between { frame: 7, joints: vec![joint(16, 0, 5.0), joint(16, 1, 5.0), joint(32, 0, 5.0), joint(48, 0, 5.0)], ..Default::default() };
        let next = Notes { frame: 8, whole: true, drawn: vec![vec![drawn(joint(16, 0, 8.0)), drawn(joint(16, 1, 5.0))], vec![drawn(Joint { owner: 3, ..joint(48, 0, 9.0) })]], ..Default::default() };
        let mut a = Ahead::default();
        // (Given from an origin that lies 100 to the side.)
        b.look_at(&next, &moved([100.0, 0.0, 0.0]), &moved([-100.0, 0.0, 0.0]), &[], &mut a);
        assert_eq!(a.of, [Goes::By(0), Goes::Stands, Goes::Unknown, Goes::Unknown]);
        close(&a.ways[0], &moved([3.0, 0.0, 0.0]), 1e-9);
        assert!(a.ways.len() == 1 && a.bones.is_empty() && a.lamps.is_empty());
    }
    #[test]
    fn a_thing_goes_to_where_its_object_is_in_the_next_frame() {
        let at = |a: f64, x: f64| -> M4 { [[a.cos(), a.sin(), 0.0, 0.0], [-a.sin(), a.cos(), 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [x, 20.0, -3.0, 1.0]] };
        // It went 10 cm and turned a little; to the next frame it goes back by 4 and turns the other way.
        let mut m = Moving::new(at(0.3, 1010.0), at(0.2, 1000.0)).unwrap();
        close(&mul(&m.now, &m.further(0.5, 0.75)), &at(0.375, 1017.5), 1e-9);
        m.next = step_to(&m.now, &at(0.1, 1006.0), [0.0; 3]);
        close(&mul(&m.now, &m.further(1.0, 0.75)), &at(0.1, 1006.0), 1e-9);
        close(&mul(&m.now, &m.further(0.5, 0.75)), &at(0.2, 1008.0), 1e-9);
        assert_eq!(m.gone(0.25, 9.0).map(f64::round), [-1.0, 0.0, 0.0]);
        // (Where it came from stays what it was.)
        close(&mul(&m.before, &m.on(false, 1.0)), &m.now, 1e-9);
        // Something that stood and rises now; that stops now; that nobody knows more of; that stands all the time; that is put somewhere else.
        let by = moved([0.0, 0.0, 30.0]);
        let (a, b) = (at(0.2, 1000.0), at(0.3, 1010.0));
        let m = Moving::of(a, a, Goes::By(&by)).unwrap();
        close(&mul(&m.now, &m.further(0.5, 9.0)), &mul(&a, &moved([0.0, 0.0, 15.0])), 1e-9);
        close(&m.on(false, 0.5), &ONE, 1e-12);
        close(&Moving::of(b, a, Goes::Stands).unwrap().further(0.5, 9.0), &ONE, 1e-12);
        close(&mul(&b, &Moving::of(b, a, Goes::Unknown).unwrap().further(0.5, 1.0)), &at(0.4, 1020.0), 1e-9);
        assert!(Moving::of(a, a, Goes::Stands).is_none() && Moving::of(a, a, Goes::Unknown).is_none());
        close(&Moving::of(b, a, Goes::By(&moved([900.0, 0.0, 0.0]))).unwrap().further(0.5, 9.0), &ONE, 1e-12);
        // Put somewhere else, or larger: no step.
        assert!(step_to(&m.now, &at(0.3, 2000.0), [0.0; 3]).is_none());
        let mut large = at(0.3, 1010.0);
        large[..3].iter_mut().flatten().for_each(|x| *x *= 1.5);
        assert!(step_to(&m.now, &large, [0.0; 3]).is_none());
        // Its joint's way in the world moves what hangs on it from the frame's origin.
        let (origin, joint, next) = ([500.0, 100.0, 0.0], at(0.3, 1500.0), at(0.5, 1520.0));
        let hangs = [[2.0, 0.0, 0.0, 0.0], [0.0, 2.0, 0.0, 0.0], [0.0, 0.0, 2.0, 0.0], [7.0, -5.0, 1.0, 1.0]];
        let seen = |j: &M4| mul(&mul(&hangs, j), &moved(origin.map(|x: f64| -x)));
        let by = mul(&mul(&mul(&moved(origin), &inverse(&joint).unwrap()), &next), &moved(origin.map(|x| -x)));
        close(&mul(&seen(&joint), &by), &seen(&next), 1e-9);
    }

    #[test]
    fn a_lamps_planes_go_with_the_camera_and_the_lamp() {
        let ahead: M3 = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        // Looking along the first axis: the picture's right is the second one, turned, its height the third; near 10.
        let lens: M4 = [[0.0, 0.0, 0.0, 1.0], [-1.2, 0.0, 0.0, 0.0], [0.0, 2.0, 0.0, 0.0], [0.0, 0.0, 10.0, 0.0]];
        let view = View { axes: ahead, eye: [0.0; 3], origin: [0.0; 3], plain: lens, shift: ONE };
        let (s, c) = 0.2f64.sin_cos();
        let to = view.at(&[[c, s, 0.0], [-s, c, 0.0], [0.0, 0.0, 1.0]], [30.0, -5.0, 2.0]);
        let (w, h) = (1920.0, 1080.0);
        let points: M4 = [[2.0 / w, 0.0, 0.0, 0.0], [0.0, -2.0 / h, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [1.0 / w - 1.0, 1.0 - 1.0 / h, 0.0, 1.0]];
        // The engine's own way (0x1909f0): a plane of the world times the way back from the picture's points, its fourth number the other way round.
        let engines = |v: &View, p: [f64; 4]| -> [f64; 4] {
            let b = mul(&points, &inverse(&v.shifted()).unwrap());
            let q: [f64; 4] = std::array::from_fn(|i| (0..4).map(|j| b[i][j] * p[j]).sum());
            [q[0], q[1], q[2], -q[3]]
        };
        let times = |p: [f64; 4], m: &draw::again::Matrix| -> [f64; 4] { std::array::from_fn(|c| (0..4).map(|r| p[r] * m[r][c] as f64).sum()) };
        let same = |a: [f64; 4], b: [f64; 4]| (0..4).for_each(|i| assert!((a[i] - b[i]).abs() < 1e-4 * (1.0 + b[i].abs()), "{a:?} {b:?}"));
        let (now, new_back) = (view.shifted(), inverse(&to.shifted()).unwrap());
        let plane = [0.6, 0.0, 0.8, -500.0];
        same(times(engines(&view, plane), &planes(&points, &mul(&new_back, &now))), engines(&to, plane));
        // A lamp that goes 40 along the first axis takes its plane along: 0.6 times 40 further out.
        let by = moved([40.0, 0.0, 0.0]);
        let back = mul(&mul(&new_back, &inverse(&by).unwrap()), &now);
        same(times(engines(&view, plane), &planes(&points, &back)), engines(&to, [0.6, 0.0, 0.8, -524.0]));
    }

    #[test]
    fn a_bone_for_the_card() {
        // Back to the joint at rest (three rows, the last number of each its place), then as the joint is: a point of the bone lands where both say.
        let back = [1.0f32, 0.0, 0.0, -10.0, 0.0, 1.0, 0.0, -20.0, 0.0, 0.0, 1.0, -30.0];
        let joint = [0.0f32, 1.0, 0.0, 0.0, -1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 100.0, 200.0, 300.0, 1.0];
        let bone = card_bone(&back, &joint);
        let p = [11.0f32, 20.0, 30.0, 1.0];
        assert_eq!(bone.map(|r| (0..4).map(|k| r[k] * p[k]).sum::<f32>()), [100.0, 201.0, 300.0]);
    }

    #[test]
    fn a_cut_is_told_by_the_step_before() {
        // A quick turn with the mouse at 30 frames a second, begun from rest and gone on with.
        assert!(goes_on(([5.0, 0.0, 0.0], 18.0), None));
        assert!(goes_on(([5.0, 0.0, 0.0], 40.0), Some(([5.0, 0.0, 0.0], 18.0))));
        assert!(!goes_on(([5.0, 0.0, 0.0], 60.0), Some(([5.0, 0.0, 0.0], 3.0))));
        // A camera that flies, and one that is put somewhere else.
        assert!(goes_on(([400.0, 10.0, 0.0], 1.0), Some(([390.0, 0.0, 0.0], 1.0))));
        assert!(!goes_on(([400.0, 0.0, 0.0], 1.0), Some(([20.0, 0.0, 0.0], 1.0))));
        // Things: what flies on, what goes back as far as it came, what isn't a number.
        assert!(!elsewhere([200.0, 0.0, 0.0], [190.0, 10.0, 0.0]));
        assert!(elsewhere([-300.0, 0.0, 0.0], [300.0, 0.0, 0.0]));
        assert!(elsewhere([f64::NAN, 0.0, 0.0], [0.0; 3]));
    }
    #[test]
    fn as_much_blur_as_a_frame_of_that_length_has() {
        let close = |a: f64, b: f64| assert!((a - b).abs() < 1e-9, "{a} {b}");
        // Even frames, long ones and short ones: the frame's own.
        close(blurs(0.033, 0.033, 0.5, 0.5), 1.0);
        close(blurs(0.004, 0.004, 0.5, 0.5), 1.0);
        // A long frame behind a short one, and the other way round.
        close(blurs(0.024, 0.066, 0.5, 0.5), 24.0 / 45.0);
        close(blurs(0.066, 0.024, 0.5, 0.5), 66.0 / 45.0);
        // The first picture behind a cut follows the frame itself: half the way, and never less than a sixtieth.
        close(blurs(0.05, 0.05, 1.0, 0.5), 2.0);
        close(blurs(0.02, 0.02, 1.0, 0.5), 2.0);
    }
    #[test]
    fn a_moving_thing_goes_on() {
        let at = |a: f64, x: f64| -> M4 { [[a.cos(), a.sin(), 0.0, 0.0], [-a.sin(), a.cos(), 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [x, 30.0, 5.0, 1.0]] };
        let m = Moving::new(at(0.2, 1000.0), at(0.1, 990.0)).unwrap();
        close(&mul(&m.now, &m.on(true, 1.0)), &at(0.3, 1010.0), 1e-9);
        close(&mul(&m.now, &m.on(true, 0.5)), &at(0.25, 1005.0), 1e-9);
        close(&mul(&m.before, &m.on(false, 1.0)), &m.now, 1e-9);
        assert!(Moving::new(at(0.2, 1000.0), at(0.2, 1000.0)).is_none());
        // Its shadow goes with it: what a map has is its place times the light's way, and nothing else is known of it there.
        let light: M4 = [[0.0006, -0.0001, 0.0004, 0.0], [0.0, 0.0011, 0.0, 0.0], [-0.0009, 0.0, 0.0003, 0.0], [-0.47, 0.63, 0.12, 1.0]];
        let back = inverse(&light).unwrap();
        close(&mul(&mul(&m.now, &light), &within(&m.on(true, 0.5), &light, &back)), &mul(&at(0.25, 1005.0), &light), 1e-9);
    }
}
