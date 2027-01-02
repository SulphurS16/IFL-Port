//! The HUD's signs that hang on something in the world, and whatever else of it slides or grows, in the pictures between two frames.
//!
//! "Drain" over a sign of neon, what stands over an enemy who gives up, a mission's star: once a frame the engine works out where such a thing stands on the screen, from a point on an
//! object and the camera (0x6415b0). Left where the frame had it, it hopped against the world behind it in every picture between as soon as the camera turned. Both are known for such
//! a picture: where the object goes to (the world has been updated by then) and the picture's own camera. So the sign's way over the screen is worked out as the engine would, and
//! the shapes and letters that hang on it go along.
//!
//! (That such signs have to go along: another port of the author's, `graphics/marks.rs`, and his another port.)
//!
//! **All else of the HUD**, boxes, bars and their letters (2027-01-02), stood still in the pictures between and then went on: a list that slides in did so in steps of the game's own rate. A shape is drawn from a joint
//! like everything in the world, so where the next frame has it is known as early (`Slide`). Letters are written corner by corner, and go as far as the box their text stands in: its place is put together only as it is
//! drawn (0x68d7f0), from its own place and the joint of what it hangs on, and the text in it can be shifted (`Text`). (Texts after another port of the author's, 17206aa; the boxes are laid out alike here but for what
//! says that they stand in space.)

use crate::between::Joint;
use host::{for_game, ours};
use std::sync::Mutex;

/// Of a sign: what it hangs on and the point there, and a second one with a point of its own, which counts while this says 2; whether it is worked out at all. Of any thing of the menus:
/// what it hangs on. Of an object in the world: its kind (a function of its class), the matrix that leads from it into the world. Of a shape and of a text: whose it is.
mod at {
    pub const ON: usize = 0x5e0;
    pub const POINT: usize = 0x5f0;
    pub const OTHER: usize = 0x600;
    pub const OTHERS_POINT: usize = 0x610;
    pub const WHICH: usize = 0x640;
    pub const STANDS: usize = 0x504;
    pub const PARENT: usize = 0x38;
    pub const KIND_OF: usize = 0x28;
    pub const WORLD: usize = 0x160;
    pub const OWNER: usize = 0x88;
    /// What is drawn by a step: the HUD's signs, and the menus and the rest of the HUD, on the screen.
    pub const STEP: usize = 0x118;
    pub const ON_SCREEN: [i32; 2] = [0x22, 0x23];
}
/// A sign, and what it hangs on: the object, the point on it, and where that is in the world.
#[derive(Clone, Copy)]
pub struct Sign {
    thing: usize,
    on: usize,
    point: [f32; 3],
    pub now: [f64; 3],
}
/// What of them a frame draws. By the sign's number: its shapes, as their four rows; its letters, as where their corners lie and how many numbers that are. Then the shapes that hang on none, and the same of letters.
#[derive(Default)]
pub struct Drawn {
    pub signs: Vec<Sign>,
    pub shapes: Vec<([f32; 16], u32)>,
    pub letters: Vec<(usize, usize, u32)>,
    pub slides: Vec<Slide>,
    pub texts: Vec<(usize, usize, Text)>,
}
/// A shape on the screen: its four rows, and the joint they come from.
pub struct Slide {
    pub rows: [f32; 16],
    pub on: Joint,
}
/// Further than this from one frame to the next (in the menus' units, 1080 to the screen's height) something was put somewhere else. `last`: how far it went in the step before, as what slides goes by much the same again: at 30
/// frames a second a page of the pause menu does 450 a frame.
pub fn far(last: f32) -> f32 {
    (last * 2.5 + 100.0).max(300.0)
}
/// A text's box, and what where its letters stand goes by: what it is (its class, its text's number, what it hangs on); where it stands on the screen; how far its text is shifted in it, and the two rows that turn such
/// a shift into one on the screen.
#[derive(Clone)]
pub struct Text {
    at: usize,
    shifted: [usize; 2],
    is: [u64; 3],
    place: [f32; 2],
    shift: [f32; 2],
    rows: [[f32; 2]; 2],
}
/// How far a text is shifted in its box, across and down: where the box says it to each of the two ways it is drawn (0x608be0, 0x609480).
pub const SHIFTED: [[usize; 2]; 2] = [[0x1f0, 0x1f4], [0x214, 0x220]];
/// A text's box: the text's number, how it stands (1: in space, 2: flat on the screen, 0: like what it hangs on), and of that whether it stands in space.
const NUMBER: usize = 0x1a0;
const STANDS_HOW: usize = 0x24c;
const IN_SPACE: usize = 0x596;
/// Of anything that hangs on something: its place on that, by which of its joints it hangs (if by one: a byte), and where the joints of that lie (four rows each, the first behind another one).
const HERE: usize = 0x120;
const JOINT: usize = 0xec;
const BY_JOINT: usize = 0xf0;
const JOINTS: usize = 0x288;
impl Text {
    /// The box at `at` as it is now. (Asked of the system: once its frame is over it may have gone, and its memory with it.)
    fn of(at: usize, shifted: [usize; 2]) -> Option<Text> {
        fn bytes<const N: usize>(at: usize) -> Option<[u8; N]> {
            let mut b = [0; N];
            sys::memory::peek(at, &mut b).then_some(b)
        }
        let word = |b: &[u8], at: usize| u64::from_le_bytes(b[at..at + 8].try_into().unwrap());
        let floats = |b: &[u8], at: [usize; 2]| at.map(|a| f32::from_le_bytes(b[a..a + 4].try_into().unwrap()));
        let b: [u8; SHIFTED[1][1] + 4] = bytes(at)?;
        let (on, here) = (word(&b, at::PARENT), floats(&b, [HERE, HERE + 4]));
        let place = if on != 0 && b[BY_JOINT] != 0 {
            let joints = u64::from_le_bytes(bytes(on as usize + JOINTS)?) as usize;
            // (-1: the first of all, which is its own place. The texts of the map's box hang there.)
            let j: [u8; 0x40] = bytes(joints + ((word(&b, JOINT) as u32 as i32).max(-1) + 1) as usize * 0x40)?;
            let (across, down, own) = (floats(&j, [0, 4]), floats(&j, [0x10, 0x14]), floats(&j, [0x30, 0x34]));
            [0, 1].map(|k| here[0] * across[k] + here[1] * down[k] + own[k])
        } else {
            here
        };
        Some(Text { at, shifted, is: [word(&b, 0), word(&b, NUMBER), on], place, shift: floats(&b, shifted), rows: [[0.0; 2]; 2] })
    }
    /// The one that is being written with this matrix, if it stands flat on the screen.
    fn flat(at: usize, shifted: [usize; 2], matrix: usize) -> Option<Text> {
        let flat = match (get::<i32>(at + STANDS_HOW), get::<usize>(at + at::PARENT)) {
            (0, on) => on == 0 || get::<u8>(on + IN_SPACE) == 0,
            (how, _) => how == 2,
        };
        // (Four rows the engine has made for that.)
        let m: [f32; 8] = get(matrix);
        flat.then(|| Some(Text { rows: [[m[0], m[1]], [m[4], m[5]]], ..Text::of(at, shifted)? })).flatten()
    }
    /// How far it has gone by now.
    pub fn went(&self, far: f32) -> Option<[f32; 2]> {
        self.goes_to(&Text::of(self.at, self.shifted)?, far)
    }
    /// What tells it from others.
    pub fn name(&self) -> (usize, u32) {
        (self.at, u32::MAX)
    }
    /// How far it goes to where the next frame has it, if that is the same text and no further than `far`.
    pub fn goes_to(&self, next: &Text, far: f32) -> Option<[f32; 2]> {
        if (next.at, next.is) != (self.at, self.is) {
            return None;
        }
        let shift = [0, 1].map(|k| next.shift[k] - self.shift[k]);
        let d = [0, 1].map(|k| next.place[k] + shift[0] * self.rows[0][k] + shift[1] * self.rows[1][k] - self.place[k]);
        (d.iter().all(|x| x.abs() < far) && d != [0.0; 2]).then_some(d)
    }
}
impl Slide {
    /// What its rows change by until the next frame, which has its joint at `next`, in the menus' units. None: it stays, or was put somewhere else (further than `far`).
    ///
    /// (In the plane alone: such a joint often has no third axis, so there is no way back from it as a whole.)
    pub fn goes(&self, next: &[f32; 16], far: f32) -> Option<[f32; 16]> {
        let (now, r) = (&self.on.now, &self.rows);
        if now == next {
            return None;
        }
        let det = now[0] * now[5] - now[1] * now[4];
        // From the joint's axes as they are to those it will have: by how much each goes into each.
        let turn = if det.abs() > 1e-8 {
            let back = [[now[5] / det, -now[1] / det], [-now[4] / det, now[0] / det]];
            [0, 1].map(|i| [0, 1].map(|k| back[i][0] * next[k] + back[i][1] * next[4 + k]))
        } else {
            [[1.0, 0.0], [0.0, 1.0]]
        };
        let mut d = [0.0; 16];
        for i in 0..4 {
            let (w, at) = (r[4 * i + 3], [r[4 * i], r[4 * i + 1]]);
            let from = [at[0] - w * now[12], at[1] - w * now[13]];
            for k in 0..2 {
                d[4 * i + k] = from[0] * turn[0][k] + from[1] * turn[1][k] + w * next[12 + k] - at[k];
            }
        }
        (d.iter().all(|x| x.is_finite()) && d[12].abs() < far && d[13].abs() < far && d.iter().any(|x| x.abs() > 1e-4)).then_some(d)
    }
}
/// Whether they go along (`between signs on|off` in a list of steps, to compare).
pub static ON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
static DRAWN: Mutex<Drawn> = Mutex::new(Drawn { signs: Vec::new(), shapes: Vec::new(), letters: Vec::new(), slides: Vec::new(), texts: Vec::new() });
fn get<T: Copy>(at: usize) -> T {
    // SAFETY: a field of an object of the engine's, on a thread that works with it.
    unsafe { (at as *const T).read_unaligned() }
}
fn into_the_world(p: &[f32; 3], m: &[f32; 16]) -> [f64; 3] {
    std::array::from_fn(|c| (0..3).map(|k| p[k] as f64 * m[4 * k + c] as f64).sum::<f64>() + m[12 + c] as f64)
}
/// Everything of the frame that is handed over now.
pub fn of_this() -> Drawn {
    std::mem::take(&mut *DRAWN.lock().unwrap())
}
/// The sign that a thing of the HUD is, or hangs on.
fn sign_of(d: &Drawn, mut thing: usize) -> Option<u32> {
    for _ in 0..8 {
        if thing == 0 || d.signs.is_empty() {
            return None;
        }
        if let Some(n) = d.signs.iter().position(|s| s.thing == thing) {
            return Some(n as u32);
        }
        // (A text can also belong to something in the world, a screen or a wall. What stands in such a one at the same place is no other thing: followed all the same, the author's
        // another port stopped in one mission.)
        if !crate::menus::is_a_thing(thing) {
            return None;
        }
        thing = get(thing + at::PARENT);
    }
    None
}
/// Shapes of a view's list are drawn (what 0x636e70 gets: the step, and in `part` the context, the view and from where to where in its list).
pub fn shapes(step: usize, part: [usize; 4]) {
    if !crate::between::noting() || !at::ON_SCREEN.contains(&get::<i32>(step + at::STEP)) {
        return;
    }
    let mut d = DRAWN.lock().unwrap();
    let [_, view, _, range] = part;
    let (order, list): (usize, usize) = (get(view + 0x5028), get(view + 0x5020));
    for i in range as u32 as i32..(range >> 32) as i32 {
        let entry = list + get::<u16>(order + i as usize * 8) as usize * 0x80;
        let (object, piece): (usize, usize) = (get(entry + 0x10), get(entry + 0x18));
        if let Some(n) = sign_of(&d, get(object + at::OWNER)) {
            d.shapes.push((get(entry + 0x40), n));
        } else if d.slides.len() < 4000 && !crate::menus::is_stretched(entry) {
            // SAFETY: an entry of the engine's list, which is drawn now, with its object and the piece of it.
            let on = unsafe { Joint::of(object, piece) };
            d.slides.push(Slide { rows: get(entry + 0x40), on });
        }
    }
}
/// Letters of a text (0x20f1d0 gets the part of it that begins at +0x140) were written: `n` of them, from `from` on, by a matrix. `way`: in which of the two ways a box is drawn just now (`SHIFTED`), if that one is.
pub fn letters(text: usize, from: usize, n: usize, way: Option<usize>, matrix: usize) {
    if n == 0 || !crate::between::noting() {
        return;
    }
    let text = text - 0x140;
    if !letters_of(get(text + at::OWNER), from, n)
        && let Some(t) = way.and_then(|w| Text::flat(text, SHIFTED[w], matrix))
    {
        let mut d = DRAWN.lock().unwrap();
        if d.texts.len() < 2000 {
            d.texts.push((from, n * 28, t));
        }
    }
}
/// The same for a thing of the HUD: whether it hangs on a sign.
pub fn letters_of(thing: usize, from: usize, n: usize) -> bool {
    if n == 0 || !crate::between::noting() {
        return false;
    }
    let mut d = DRAWN.lock().unwrap();
    let s = sign_of(&d, thing);
    d.letters.extend(s.map(|s| (from, n * 28, s)));
    s.is_some()
}
impl Sign {
    /// Where its point is in the next frame, which has this sign; none if that is another one, or hangs on something else.
    pub fn goes_to(&self, next: &Sign) -> Option<[f64; 3]> {
        (next.thing == self.thing && next.on == self.on).then(|| if (0..3).all(|c| (next.now[c] - self.now[c]).abs() < 200.0) { next.now } else { self.now })
    }
    /// Where its point is by now, wherever that is: read with care, the object may be gone. (It stays where it is when that is too far to have gone there.)
    pub fn looked_at(&self) -> [f64; 3] {
        let mut b = [0u8; 64];
        if !sys::memory::peek(self.on + at::WORLD, &mut b) {
            return self.now;
        }
        let m: [f32; 16] = std::array::from_fn(|i| f32::from_le_bytes([0, 1, 2, 3].map(|k| b[4 * i + k])));
        let p = into_the_world(&self.point, &m);
        if (0..3).all(|c| (p[c] - self.now[c]).abs() < 200.0) { p } else { self.now }
    }
}
/// For test runs: each kind of sign the first time it hangs on something, so that it can be found again and looked at.
fn seen(o: usize, on: usize, kind: i32) {
    static SEEN: Mutex<Vec<(u64, i32)>> = Mutex::new(Vec::new());
    let what = (crate::menus::name_of(o), kind);
    let mut l = SEEN.lock().unwrap();
    if l.len() < 60 && !l.contains(&what) {
        l.push(what);
        let class = get::<usize>(on).wrapping_sub(host::at(0));
        crate::say!("a sign {:016x} (of {:016x}) hangs on something of class {class:x}, kind {kind}, in frame {}", what.0, crate::menus::name_of(get(o + at::PARENT)), crate::display::frames());
    }
}
for_game! {
    /// A sign is brought to where it stands on the screen.
    fn sign(o: usize) -> u64 {
        let r = own::sign()(o);
        if crate::between::noting() {
            let (first, other) = (get::<usize>(o + at::ON), get::<usize>(o + at::OTHER));
            let on = if get::<i32>(o + at::WHICH) == 2 && other != 0 { other } else { first };
            if on != 0 && get::<u8>(o + at::STANDS) & 0x10 != 0 {
                // SAFETY: the engine's own object; the function of its class that says what kind it is.
                let kind = unsafe { std::mem::transmute::<usize, host::game_fn!(fn(usize) -> i32)>(get(get::<usize>(on) + at::KIND_OF))(on) };
                // (Others work out their matrix when they are asked: none that a sign hangs on was seen.)
                if (4..0x78).contains(&kind) {
                    let point: [f32; 3] = get(o + if on == first { at::POINT } else { at::OTHERS_POINT });
                    if crate::window::TEST.load(std::sync::atomic::Ordering::Relaxed) {
                        seen(o, on, kind);
                    }
                    let mut d = DRAWN.lock().unwrap();
                    if d.signs.len() > 200 {
                        *d = Drawn::default();
                    }
                    d.signs.retain(|s| s.thing != o);
                    d.signs.push(Sign { thing: o, on, point, now: into_the_world(&point, &get(on + at::WORLD)) });
                }
            }
        }
        r
    }
}
ours! {
    sign (also): 0x6415b0, fn(usize) -> u64, sign;
}

/// Whether a shape's way to the picture is this one, of a screen that is `wide` units wide (and 1080 high).
pub fn is_drawn_as(rows: &[f32; 16], way: &[f32], wide: f32) -> bool {
    let to = [2.0 / wide, 2.0 / 1080.0];
    (0..4).all(|r| (0..2).all(|c| (rows[4 * r + c] * to[c] - way[4 * r + c]).abs() < 1e-4))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_shape_is_known_by_its_way_to_the_picture() {
        let rows = [30.0, 0.0, 0.0, 0.0, 0.0, 20.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 300.0, -120.0, 0.0, 1.0];
        let way: Vec<f32> = rows.iter().enumerate().map(|(i, v)| v * [2.0 / 1920.0, 2.0 / 1080.0, 1.0, 1.0][i % 4]).collect();
        assert!(is_drawn_as(&rows, &way, 1920.0));
        assert!(!is_drawn_as(&rows, &way, 2520.0));
        let mut other = rows;
        other[12] = 301.0;
        assert!(!is_drawn_as(&other, &way, 1920.0));
    }
    #[test]
    fn a_point_on_an_object_that_is_turned() {
        // A quarter turn about the third axis, at (100, 200, 30).
        let m = [0.0, 1.0, 0.0, 0.0, -1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 100.0, 200.0, 30.0, 1.0];
        assert_eq!(into_the_world(&[10.0, 5.0, 2.0], &m), [95.0, 210.0, 32.0]);
    }
    #[test]
    fn a_shape_goes_with_its_joint() {
        let joint = |size: f32, x: f32| [size, 0.0, 0.0, 0.0, 0.0, size, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, x, 50.0, 0.0, 1.0];
        // A box of 30 by 20 that stands 10 to the right of its joint; the joint goes 200 to the left.
        let rows = [30.0, 0.0, 0.0, 0.0, 0.0, 20.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 110.0, 50.0, 0.0, 1.0];
        let s = Slide { rows, on: Joint::at(joint(1.0, 100.0)) };
        let d = s.goes(&joint(1.0, -100.0), far(0.0)).unwrap();
        assert_eq!(d, [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, -200.0, 0.0, 0.0, 0.0]);
        // It grows to twice its size where it is: the box too, and what it stands off.
        let d = s.goes(&joint(2.0, 100.0), far(0.0)).unwrap();
        assert_eq!([d[0], d[5], d[12], d[13]], [30.0, 20.0, 10.0, 0.0]);
        assert_eq!(s.goes(&joint(1.0, 100.0), far(0.0)), None);
        // (Much further than that it was put somewhere else, unless it was as fast before.)
        assert_eq!(s.goes(&joint(1.0, 600.0), far(0.0)), None);
        assert_eq!(s.goes(&joint(1.0, 600.0), far(400.0)).unwrap()[12], 500.0);
    }
}
