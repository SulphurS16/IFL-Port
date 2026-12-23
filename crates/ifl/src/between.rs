//! Pictures between the game's frames: what of a frame's constants follows the camera and what moves by itself, worked out anew for a
//! moment between the frame and the next (`draw::again` runs the frame's commands again with it).
//!
//! **Where the camera goes on to is known**: the game works out a frame's camera right after the world's update (0x649df0 in its main loop),
//! before it makes anything to draw, while the card is still at the frame before. So the pictures after a frame lie exactly on the way from
//! its camera to the next one's; nothing is guessed, and no frame of the game's comes later for it. What moves by itself goes on as it
//! went from the frame before to this one, that part of the way further: things and characters by the places the frame gives for its motion
//! blur, particles by what their programs note (`draw::Moves`).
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
    /// A part `f` of the way from here to `next`, its places still given from this one's origin.
    fn toward(&self, next: &View, f: f64) -> View {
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
    /// Whether the camera went on from `before` to here, and wasn't put somewhere else.
    fn follows(&self, before: &View) -> bool {
        let far = (0..3).map(|i| (self.eye[i] - before.eye[i]).powi(2)).sum::<f64>().sqrt();
        let cos = (0..3).map(|i| (0..3).map(|k| self.axes[i][k] * before.axes[i][k]).sum::<f64>()).sum::<f64>();
        far < 150.0 && (cos - 1.0) / 2.0 > 0.94
    }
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
    all(12, 128, 80, How::Back3),
    // The light of the frame in tiles.
    of("0f91cbadbd07d886", 0, 5584, 0, How::Ahead),
    of("0f91cbadbd07d886", 0, 5584, 32, How::Back),
    of("0f91cbadbd07d886", 0, 5584, 304, How::Directions(330)),
    // Lamps, for how much of them is seen (0x233df0).
    of("8b673dd9373b4d62", 12, 64, 0, How::Lamp),
    // The fog against its last picture, the motion of all that stands still.
    of("da16a211298f5122", 12, 96, 0, How::Before { shifted: true }),
    of("23f973f6b4ea90b1", 12, 112, 0, How::Before { shifted: false }),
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
/// Something that moves by itself: its place in the frame and in the frame before (from the frame's origin both), and the turn from one to
/// the other.
struct Moving {
    now: M4,
    before: M4,
    turn: M3,
}
impl Moving {
    /// None: it stood still, or was put somewhere else, or changed its size.
    fn new(now: M4, before: M4) -> Option<Moving> {
        let way: V3 = std::array::from_fn(|i| now[3][i] - before[3][i]);
        let far = way.iter().map(|x| x * x).sum::<f64>().sqrt();
        let three = |m: &M4| -> M3 { std::array::from_fn(|r| std::array::from_fn(|c| m[r][c])) };
        let (n, b) = (three(&now), three(&before));
        let size = n.iter().flatten().fold(0.0f64, |a, x| a.max(x.abs()));
        let turned_by = n.iter().flatten().zip(b.iter().flatten()).fold(0.0f64, |a, (x, y)| a.max((x - y).abs())) / size.max(1e-9);
        if !far.is_finite() || far > 150.0 || far < 2e-3 && turned_by < 2e-5 {
            return None;
        }
        // (A row of a place turned: `before` times the turn.)
        let back = inverse(&four(&b))?;
        let t = mul(&back, &four(&n));
        let turn: M3 = std::array::from_fn(|r| std::array::from_fn(|c| t[r][c]));
        let even = (0..3).all(|r| (0..3).all(|c| ((0..3).map(|k| turn[r][k] * turn[c][k]).sum::<f64>() - (r == c) as u32 as f64).abs() < 0.02));
        if !even {
            return None;
        }
        Some(Moving { now, before, turn })
    }
    /// What takes it from where it is in the frame (`now`; else from where it was the frame before) a part `f` of its step further.
    fn on(&self, now: bool, f: f64) -> M4 {
        let turn = part(&self.turn, f);
        let at = if now { &self.now[3] } else { &self.before[3] };
        let mut o = four(&turn);
        // (Turned about its own place, then on its way.)
        for c in 0..3 {
            let turned: f64 = (0..3).map(|k| at[k] * turn[k][c]).sum();
            o[3][c] = at[c] - turned + f * (self.now[3][c] - self.before[3][c]);
        }
        o
    }
}
/// Bones (three rows of four numbers each, places in the world) as the frame has them and as the frame before had them.
struct Bones {
    now: Vec<[f32; 4]>,
    before: Vec<[f32; 4]>,
    /// Where the card reads those now, and those before.
    to: Vec<(u64, bool)>,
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
    casts: Vec<Cast>,
    /// The ways from the scene to places on maps of shadows, as the steps that use the maps have them.
    maps: Vec<[f32; 16]>,
    /// Two lots of bones one draw reads (from where in the game's memory, how many bytes); one that a draw reads alone.
    pairs: Vec<(usize, usize, usize)>,
    singles: Vec<usize>,
    lamps: Vec<Lamp>,
    glares: Vec<Glare>,
    /// The plane that cuts a draw's triangles, in the picture's space, and where the card reads it.
    planes: Vec<(u64, [f32; 4])>,
    seen: std::collections::HashSet<usize, std::hash::BuildHasherDefault<draw::quick::Quick>>,
    /// Bytes carried along: from where in the game's memory, by where they went.
    from: QuickMap<usize, usize>,
}
impl Part {
    fn clear(&mut self) {
        self.blocks.clear();
        self.things.clear();
        self.casts.clear();
        self.maps.clear();
        self.pairs.clear();
        self.singles.clear();
        self.lamps.clear();
        self.glares.clear();
        self.planes.clear();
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

fn on() -> bool {
    draw::card().is_some_and(|k| k.between_on.load(Relaxed))
}

// --- The next frame's camera ----------------------------------------------------------------------------------------------------

struct Next {
    /// The last frame that was handed over, and the frame `view` is of.
    handed: u64,
    of: u64,
    view: Vec<u8>,
    /// The last frames, and by how much the game's clock went on to each of them (seconds; slow motion is in it).
    steps: [(u64, f32); 4],
}
static NEXT: Mutex<Next> = Mutex::new(Next { handed: 0, of: 0, view: Vec::new(), steps: [(0, 0.0); 4] });
static CAME: Condvar = Condvar::new();
/// This long after a frame its pictures are given up when the next frame's camera hasn't come (or the next frame comes without one).
const PATIENCE: Duration = Duration::from_millis(200);

host::ours! {
    cameras(also): 0x649df0, fn(usize), cameras_;
}
host::for_game! {
    /// The world has been updated: every camera gets its place, the scene's view with it.
    fn cameras_(o: usize) {
        own::cameras()(o);
        if on() {
            let view = scene_view();
            let mut n = NEXT.lock().unwrap();
            *WIDER.lock().unwrap() = if share() > 1 { wider(&n.view, &view) } else { [0.0; 2] };
            (n.of, n.view) = (n.handed + 1, view);
            // SAFETY: a number of the program's own data: clock 0's step (`docs/ENGINE.md`, Time).
            let step = unsafe { *((host::at(0xf297a0) + 8) as *const f32) };
            let of = n.of;
            n.steps[of as usize % 4] = (of, step);
            drop(n);
            CAME.notify_all();
        }
    }
}
/// How much further to each side the engine looks for what a frame shows (parts of half the picture), so that nothing is missing along the
/// edge that the pictures after it turn to: the next camera isn't known yet, so it is taken to go on as it went, somewhat faster.
static WIDER: Mutex<[f32; 2]> = Mutex::new([0.0; 2]);
fn wider(last: &[u8], now: &[u8]) -> [f32; 2] {
    let (Some(l), Some(n)) = (View::read(last), View::read(now)) else { return [0.0; 2] };
    if !n.follows(&l) {
        return [0.0; 2];
    }
    let far = (0..3).map(|i| (n.eye[i] - l.eye[i]).powi(2)).sum::<f64>().sqrt();
    let cos = ((0..3).map(|i| (0..3).map(|k| n.axes[i][k] * l.axes[i][k]).sum::<f64>()).sum::<f64>() - 1.0) / 2.0;
    // (Something two metres away goes by at the side as fast as the way says.)
    let more = 0.3f64.to_radians() + 1.25 * cos.clamp(-1.0, 1.0).acos() + (far / 200.0).atan();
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
/// The share of its last step that a thing goes on in a picture `part` of the way to the next frame. (Not so far that a limb which turns would come out
/// longer than it is.)
fn share_of_step(part: f64, longer: f64) -> f64 {
    (part * longer).min(1.5)
}
/// Since this was last asked: how many steps of things were compared with the ones before them, and how far off those were as a forecast, as they are and as
/// long as the clock says (centimetres, summed). Test runs only.
static FORECAST: Mutex<(u64, f64, f64)> = Mutex::new((0, 0.0, 0.0));
pub fn forecast() -> (u64, f64, f64) {
    std::mem::take(&mut *FORECAST.lock().unwrap())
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

/// What goes with a frame that is handed over: the scene's camera, and the pictures tests want of the frame itself (`shown`: where the
/// picture to be shown lies).
pub fn noted(frame: u64, shown: usize) -> (Vec<u8>, Vec<Wanted>) {
    if !on() {
        // (An upscaler wants to know the camera, and so does the watch over the pictures.)
        return if crate::upscaler::on() || crate::watching::on() { (scene_view(), Vec::new()) } else { Default::default() };
    }
    NEXT.lock().unwrap().handed = frame;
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
/// Pictures shown from one of the game's frames to the next, that one among them (1: none between).
static SHARE: AtomicU32 = AtomicU32::new(1);
pub fn share() -> u32 {
    SHARE.load(Relaxed)
}
/// Since this was last asked: pictures between frames made, frames without because the next camera didn't come, because the camera was put
/// somewhere else, because nothing moved; microseconds waited for cameras, and gathering what changes.
static COUNTS: [AtomicU64; 6] = [const { AtomicU64::new(0) }; 6];
pub fn counted() -> [u64; 6] {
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
    /// (nanoseconds), how many of these there were.
    past: VecDeque<(Instant, u64, u64, u64)>,
    /// So many now, and since when another number would have been right.
    number: usize,
    other: Option<Instant>,
    /// Milliseconds the game takes for a frame where the card doesn't hold it up; what the card takes for a frame, and for a picture between.
    own: f64,
    work: (f64, f64),
    /// From one frame to the next.
    each: f64,
}
/// Frames looked back over.
const PAST: usize = 24;
impl Room {
    /// A frame was handed over: how many pictures after it.
    fn frame(&mut self, k: &Card) -> usize {
        let c = |i: usize| k.worked[i].load(Relaxed);
        let now = (Instant::now(), c(0), c(1), c(3));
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
        let busy = card + ms(now.2 - old.2) / PAST as f64;
        self.work = (card, more);
        self.own = own_time(self.own, busy, self.each);
        let right = room(self.number, self.own, self.work, limit());
        // (Soon fewer, more only after a while: the number is to stay the same while the player looks about.)
        if right == self.number {
            self.other = None;
        } else if self.other.get_or_insert(now.0).elapsed().as_millis() >= if right > self.number { 500 } else { 150 } {
            (self.number, self.other) = (right, None);
        }
        self.number
    }
}
/// What the game takes for a frame by itself, from what was held for it so far: a frame came every `each` milliseconds with the card at work
/// for `busy` of them. Told only while the card has room to spare: near its limit it is what holds the frames up, and the pictures between
/// with it.
fn own_time(own: f64, busy: f64, each: f64) -> f64 {
    if own == 0.0 {
        each
    } else if busy < 0.7 * each {
        own * 0.9 + each * 0.1
    } else {
        own.min(each)
    }
}
/// The most pictures a second: the limit that is set, and the display's own rate where frames wait for it.
fn limit() -> f64 {
    let set = match crate::display::LIMIT.load(Relaxed) {
        0 => f64::MAX,
        n => n as f64 / 1e3,
    };
    set.min(crate::window::rate().unwrap_or(f64::MAX))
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
        ["off"] => {
            MODE.store(0, Relaxed);
            SHARE.store(1, Relaxed);
            on(false);
        }
        ["same", name] => t.same = Some(name.to_string()),
        ["keep", name] => t.keep = Some(name.to_string()),
        ["with", name] => t.with = Some(name.to_string()),
        ["look", name] => t.look = Some(name.to_string()),
        ["rules", file] => {
            let text = std::fs::read_to_string(file).map_err(|e| format!("{file}: {e}"))?;
            *TRIED.lock().unwrap() = Some(read_rules(&text)?);
        }
        // (With none: the frames are made so that they can be run again, and nothing more.)
        [n] if n.parse::<u8>().is_ok_and(|n| n as usize <= MOST) => {
            MODE.store(n.parse().unwrap(), Relaxed);
            on(true);
        }
        _ => return Err("between auto | off | 0 to 3 | same <name> | keep <name> | with <name> | look <name>".into()),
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

#[derive(Default)]
struct Between {
    frame: u64,
    view: Option<View>,
    pictures: Vec<Planned>,
    /// The camera the last pictures went towards, and of which frame it is to be.
    told: Option<(u64, View)>,
    past: [Option<Past>; MOST],
    remembered: Option<View>,
    parts: Vec<Mutex<Part>>,
    moving: Vec<Moving>,
    /// Things that move, in the maps they cast their shadows into: the thing's number, the light's matrix and the way back from it.
    casting: Vec<(u32, M4, M4)>,
    /// Lamps with glares, and the glares' records: of each the words as the frame has them and which lamp's it is.
    lamps: Vec<Lamp>,
    glares: Vec<(u64, Vec<([f32; 6], Option<u32>)>)>,
    /// Where the lamps were in a frame, in the world.
    lamps_were: (u64, Vec<V3>),
    bones: Vec<Bones>,
    grid: QuickMap<(i32, i32, i32), Vec<u32>>,
    room: Room,
    /// How far each thing went in the last frame, by where it was then (for `forecast`).
    went: QuickMap<(i32, i32, i32), [f32; 3]>,
}

/// What of one list follows the camera, or may move.
fn gather(k: &'static Card, m: &Made, scene: &Scene, rules: &[Rule], p: &mut Part) {
    p.seen.clear();
    p.from.clear();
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
                        p.lamps.push(Lamp { to: card, shape, at, way: Way::Stands });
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
                    How::Ahead => 1,
                    How::Directions(n) => n,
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
        How::Back => {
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
        n += 1;
    }
    match found[..n.min(3)] {
        [(a, x), (b, y)] if x == y && a != b && !p.pairs.contains(&(a, b, x)) => p.pairs.push((a, b, x)),
        [(a, _)] if !p.singles.contains(&a) => p.singles.push(a),
        _ => {}
    }
}

impl Between {
    /// Holds the steps of this frame's things against the ones before them, as they were and `longer` times as long.
    fn compare(&mut self, longer: f64) {
        let near = |p: [f32; 3]| -> (i32, i32, i32) { let k = p.map(|x| (x * 8.0).round() as i32); (k[0], k[1], k[2]) };
        let bones = self.bones.iter().flat_map(|b| b.now.as_chunks::<3>().0.iter().zip(b.before.as_chunks::<3>().0).step_by(8)).map(|(n, w)| ([0, 1, 2].map(|r| n[r][3]), [0, 1, 2].map(|r| w[r][3])));
        let things = self.moving.iter().map(|m| ([0, 1, 2].map(|c| m.now[3][c] as f32), [0, 1, 2].map(|c| m.before[3][c] as f32)));
        let (mut went, mut sum) = (QuickMap::default(), (0u64, 0.0, 0.0));
        for (now, was) in things.chain(bones) {
            let step: [f32; 3] = std::array::from_fn(|i| now[i] - was[i]);
            let far = |by: f64, s: &[f32; 3]| (0..3).map(|i| (step[i] as f64 - by * s[i] as f64).powi(2)).sum::<f64>().sqrt();
            let size = far(0.0, &step);
            if !(0.01..100.0).contains(&size) {
                continue;
            }
            if let Some(last) = self.went.get(&near(was)) {
                sum = (sum.0 + 1, sum.1 + far(1.0, last), sum.2 + far(longer, last));
            }
            went.insert(near(now), step);
        }
        self.went = went;
        let mut f = FORECAST.lock().unwrap();
        *f = (f.0 + sum.0, f.1 + sum.1, f.2 + sum.2);
    }

    /// Gathers what of the frame's constants follows the camera, and what moves by itself: that the frame itself says, by the places and
    /// bones of the frame before that it is given for the step which draws how far everything moved (0x4dafd0 and others).
    fn gather(&mut self, k: &'static Card, lists: &[Made], view: &View, rows: &mut Rows) {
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
        k.together(RUNS, &|r| {
            let mut p = parts[r].lock().unwrap();
            p.clear();
            lists[runs[r].clone()].iter().for_each(|m| gather(k, m, &scene, rules, &mut p));
        });
        drop(tried);
        self.follow_things(rows);
        self.follow_bones(k, lists);
        self.follow_lamps(view);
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
    /// Where a lamp is, a part `on` of its step further.
    fn lamp_at(&self, l: &Lamp, on: f64) -> V3 {
        let p: V3 = [l.shape[3][0], l.shape[3][1], l.shape[3][2]];
        match l.way {
            Way::Stands => p,
            Way::Step(s) => std::array::from_fn(|i| p[i] + on * s[i]),
            Way::With(n, false) => changed(&p, &self.moving[n as usize].on(true, on)),
            // (Its own lamp's way, up and down the other way round: from what the thing's own place does, a turn aside.)
            Way::With(n, true) => {
                let m = &self.moving[n as usize];
                let s: V3 = std::array::from_fn(|i| m.now[3][i] - m.before[3][i]);
                [p[0] + on * s[0], p[1] + on * s[1], p[2] - on * s[2]]
            }
        }
    }

    fn follow_things(&mut self, rows: &mut Rows) {
        self.moving.clear();
        self.casting.clear();
        self.grid.clear();
        let parts: Vec<_> = self.parts.iter().map(|p| p.lock().unwrap()).collect();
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
        for t in parts.iter().flat_map(|p| &p.things).filter(|t| t.says) {
            if self.grid.get(&cell(&t.place[3], [0.0; 3])).is_some_and(|l| l.iter().any(|&n| near(&self.moving[n as usize], t))) {
                continue;
            }
            let now: M4 = std::array::from_fn(|r| std::array::from_fn(|c| if c < 3 { t.place[r][c] as f64 } else { (r == 3) as u32 as f64 }));
            if let Some(m) = Moving::new(now, m4(&t.words()[16..32])) {
                let n = self.moving.len() as u32;
                let mut cells: Vec<(i32, i32, i32)> = (0..8).map(|c| cell(&t.place[3], std::array::from_fn(|i| if c >> i & 1 == 0 { -0.05 } else { 0.05 }))).collect();
                cells.sort_unstable();
                cells.dedup();
                cells.into_iter().for_each(|c| self.grid.entry(c).or_default().push(n));
                self.moving.push(m);
            }
        }
        // What moves, in the maps of shadows: a map's draws don't say whose it is, but only by the right light's matrix does a way into it
        // lead back to where something stands.
        let mut lights: Vec<(M4, M4)> = Vec::new();
        for m in parts.iter().flat_map(|p| &p.maps).filter(|_| !self.moving.is_empty()) {
            let Some(to) = inverse(&MAP).map(|x| mul(&m4(m), &x)) else { continue };
            if let Some(back) = inverse(&to).filter(|_| lights.len() < 16 && !lights.iter().any(|l| l.0 == to)) {
                lights.push((to, back));
            }
        }
        for c in parts.iter().flat_map(|p| &p.casts).filter(|_| !lights.is_empty()) {
            // SAFETY: the game's constants, which stay as they are until the frame's last picture is done.
            let w = unsafe { std::slice::from_raw_parts(c.at as *const f32, 16) };
            for (to, back) in &lights {
                let at: [f64; 4] = std::array::from_fn(|c| (0..4).map(|k| w[12 + k] as f64 * back[k][c]).sum());
                let at3 = [at[0] as f32, at[1] as f32, at[2] as f32];
                if (at[3] - 1.0).abs() > 1e-3 || !at3.iter().all(|x| x.abs() < 1e7) {
                    continue;
                }
                let Some(n) = self.grid.get(&cell(&at3, [0.0; 3])).and_then(|near| {
                    let m = mul(&m4(w), back);
                    let place = std::array::from_fn(|r| std::array::from_fn(|c| m[r][c] as f32));
                    near.iter().copied().find(|&n| stands(&self.moving[n as usize], &place))
                }) else { continue };
                let i = self.casting.iter().position(|x| x.0 == n && x.1 == *to).unwrap_or_else(|| {
                    self.casting.push((n, *to, *back));
                    self.casting.len() - 1
                });
                rows.add(c.to, w.as_chunks::<4>().0, Some((1 + 4 * self.moving.len() + i) as u32), false);
                break;
            }
        }
        // Everything's way to the picture; of what moves its places and normals too. (The matrices: `matrices`.)
        let any = |w: &[f32]| w.iter().any(|x| *x != 0.0);
        let four_rows = |w: &[f32]| -> [[f32; 4]; 4] { std::array::from_fn(|r| std::array::from_fn(|c| w[4 * r + c])) };
        for t in parts.iter().flat_map(|p| &p.things) {
            let w = t.words();
            let by = if self.moving.is_empty() { None } else { self.grid.get(&cell(&t.place[3], [0.0; 3])).and_then(|l| l.iter().copied().find(|&n| near(&self.moving[n as usize], t))) };
            let first = by.map(|n| 1 + 4 * n);
            if t.record {
                rows.add(t.to + 36, &four_rows(&w[9..25]), Some(first.unwrap_or(0)), false);
                if let Some(first) = first {
                    rows.add(t.to + 100, &four_rows(&w[25..41]), Some(first + 1), false);
                    let normals: [[f32; 4]; 3] = std::array::from_fn(|r| [w[3 * r], w[3 * r + 1], w[3 * r + 2], 0.0]);
                    rows.add(t.to, &normals, Some(first + 2), true);
                }
                continue;
            }
            rows.add(t.to + 176, &four_rows(&w[44..60]), Some(first.unwrap_or(0)), false);
            if let Some(first) = first {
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
        }
    }

    /// Characters: of two lots of bones a draw has, those now are the ones the rest of the frame is drawn with.
    fn follow_bones(&mut self, k: &'static Card, lists: &[Made]) {
        self.bones.clear();
        let mut pairs: Vec<(usize, usize, usize)> = Vec::new();
        let mut singles: std::collections::HashSet<usize> = Default::default();
        for p in &self.parts {
            let p = p.lock().unwrap();
            p.pairs.iter().for_each(|x| if !pairs.contains(x) { pairs.push(*x) });
            singles.extend(&p.singles);
        }
        if pairs.is_empty() {
            return;
        }
        let mut places: QuickMap<usize, Vec<u64>> = Default::default();
        places.extend(pairs.iter().flat_map(|p| [p.0, p.1]).map(|a| (a, Vec::new())));
        for c in lists.iter().flat_map(|m| &m.carried) {
            if let Some(l) = places.get_mut(&c.0) && let Some(to) = k.address(c.1) {
                l.push(to);
            }
        }
        for (a, b, n) in pairs {
            let (now, before) = if singles.contains(&b) && !singles.contains(&a) { (b, a) } else { (a, b) };
            // SAFETY: the game's bones, which stay as they are until the frame's last picture is done.
            let read = |at: usize| unsafe { std::slice::from_raw_parts(at as *const [f32; 4], n / 16) }.to_vec();
            let (x, y) = (read(now), read(before));
            if x == y {
                continue;
            }
            let to = |at: usize, was: bool| places.get(&at).into_iter().flatten().map(move |t| (*t, was));
            self.bones.push(Bones { now: x, before: y, to: to(now, false).chain(to(before, true)).collect() });
        }
    }
}

fn small(m: &M4) -> draw::again::Matrix {
    m.map(|r| r.map(|x| x as f32))
}

impl Follow for Between {
    fn frame(&mut self, k: &'static Card, lists: &[Made], f: &Frame, rows: &mut Rows) -> usize {
        let t = Instant::now();
        self.pictures.clear();
        (self.frame, self.view) = (f.number, View::read(&f.notes));
        let n = match MODE.load(Relaxed) {
            AUTO => self.room.frame(k),
            n => {
                self.room.frame(k);
                n as usize
            }
        };
        SHARE.store(1 + n as u32, Relaxed);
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
            self.gather(k, lists, &view, rows);
            say!("between: frame {}: {} places follow the camera, {} things (in {} maps' places) and {} characters move, in {} us", f.number, rows.len(), self.moving.len(), self.casting.len(), self.bones.len(), t.elapsed().as_micros());
            return self.pictures.len();
        }
        if n == 0 || f.shown.is_none() {
            return 0;
        }
        self.gather(k, lists, &view, rows);
        COUNTS[5].fetch_add(t.elapsed().as_micros() as u64, Relaxed);
        if crate::watching::on() {
            self.compare(longer(f.number - 1));
        }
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
        if cut || !next.follows(&view) {
            COUNTS[2].fetch_add(1, Relaxed);
            return 0;
        }
        // (Nothing would be different in them.)
        let still = (0..3).all(|i| (next.eye[i] - view.eye[i]).abs() < 1e-3 && (0..3).all(|c| (next.axes[i][c] - view.axes[i][c]).abs() < 1e-6));
        if still && self.moving.is_empty() && self.bones.is_empty() {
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

    fn change(&mut self, _k: &'static Card, i: usize, own: bool, out: &mut Changes) -> bool {
        let (Some(view), Some(p)) = (self.view, self.pictures.get(i)) else { return false };
        let (to, f, on) = (p.to, p.part, p.on);
        // What it follows: the picture in its place after the frame before, else the frame itself.
        let (before, past) = match &self.past[i] {
            _ if p.test => (to, 0.0),
            Some(x) if own && x.frame + 1 == self.frame => (x.view.from(view.origin), x.part),
            _ => (view, 1.0),
        };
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
            let at = t.on(true, on);
            out.matrices.push(small(&mul(&mul(&back, &at), &new)));
            out.matrices.push(small(&at));
            out.matrices.push(small(&four(&part(&t.turn, on))));
            out.matrices.push(small(&t.on(false, past)));
        }
        // (Then its way into each map it casts a shadow into.)
        for (n, to, back) in &self.casting {
            out.matrices.push(small(&within(&self.moving[*n as usize].on(true, on), to, back)));
        }
        let parts: Vec<_> = self.parts.iter().map(|p| p.lock().unwrap()).collect();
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
                How::Ahead => {
                    let v: V3 = std::array::from_fn(|c| b.was[c] as f64);
                    (0..3).for_each(|c| w[c] = (0..3).map(|k| v[k] * turn[k][c]).sum::<f64>() as f32);
                }
                How::Directions(n) => {
                    for r in 0..n {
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
        // Lamps and their glares.
        let places: Vec<V3> = self.lamps.iter().map(|l| self.lamp_at(l, on)).collect();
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
                let mut further = |from: &[[f32; 4]], f: f32| {
                    l.clear();
                    for (bone, (n, w)) in from.as_chunks::<3>().0.iter().zip(b.now.as_chunks::<3>().0.iter().zip(b.before.as_chunks::<3>().0)) {
                        // (A bone that was put somewhere else stays where it is.)
                        let near = (0..3).all(|r| (n[r][3] - w[r][3]).abs() < 100.0);
                        l.extend((0..3).map(|r| -> [f32; 4] { std::array::from_fn(|c| if near { bone[r][c] + f * (n[r][c] - w[r][c]) } else { bone[r][c] }) }));
                    }
                    l.clone()
                };
                let (now, was) = (further(&b.now, on as f32), further(&b.before, past as f32));
                b.to.iter().for_each(|(to, before)| out.rows.add(*to, if *before { &was } else { &now }, None, false));
            }
        }
        // (What a point has before the plane stays, the plane goes to the new picture: the way back times it.)
        for (to, plane) in parts.iter().flat_map(|p| &p.planes) {
            out.rows.add(*to, &[std::array::from_fn(|r| (0..4).map(|c| behind_plane[r][c] * plane[c] as f64).sum::<f64>() as f32)], None, false);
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
    fn moment(&self, i: usize) -> Duration {
        // (The frame is seen when the card has drawn it, which was given to it only just before.)
        self.pictures.get(i).filter(|p| !p.test).map_or(Duration::ZERO, |p| Duration::from_secs_f64((self.room.work.0 + p.part * self.room.each).clamp(0.0, 200.0) / 1e3))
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
            n.steps = [(8, 0.010), (9, 0.020), (6, 0.030), (7, 0.0)];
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
