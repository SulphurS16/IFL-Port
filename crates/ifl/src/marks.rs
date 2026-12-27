//! The HUD's signs that hang on something in the world, in the pictures between two frames.
//!
//! "Drain" over a sign of neon, what stands over an enemy who gives up, a mission's star: once a frame the engine works out where such a thing stands on the screen, from a point on an
//! object and the camera (0x6415b0). Left where the frame had it, it hopped against the world behind it in every picture between as soon as the camera turned. Both are known for such
//! a picture: where the object goes to (the world has been updated by then) and the picture's own camera. So the sign's way over the screen is worked out as the engine would, and
//! the shapes and letters that hang on it go along.
//!
//! (That such signs have to go along: another port of the author's, `graphics/marks.rs`, and his another port.)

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
    /// What is drawn by a step: the menus and the HUD on the screen.
    pub const STEP: usize = 0x118;
    pub const ON_SCREEN: i32 = 0x22;
}
/// A sign, and what it hangs on: the object, the point on it, and where that is in the world.
#[derive(Clone, Copy)]
pub struct Sign {
    thing: usize,
    on: usize,
    point: [f32; 3],
    pub now: [f64; 3],
}
/// What of them a frame draws. By the sign's number: its shapes, as their four rows; its letters, as where their corners lie and how many numbers that are.
#[derive(Default)]
pub struct Drawn {
    pub signs: Vec<Sign>,
    pub shapes: Vec<([f32; 16], u32)>,
    pub letters: Vec<(usize, usize, u32)>,
}
/// Whether they go along (`between signs on|off` in a list of steps, to compare).
pub static ON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
static DRAWN: Mutex<Drawn> = Mutex::new(Drawn { signs: Vec::new(), shapes: Vec::new(), letters: Vec::new() });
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
    if !crate::between::noting() || get::<i32>(step + at::STEP) != at::ON_SCREEN {
        return;
    }
    let mut d = DRAWN.lock().unwrap();
    if d.signs.is_empty() {
        return;
    }
    let [_, view, _, range] = part;
    let (order, list): (usize, usize) = (get(view + 0x5028), get(view + 0x5020));
    for i in range as u32 as i32..(range >> 32) as i32 {
        let entry = list + get::<u16>(order + i as usize * 8) as usize * 0x80;
        if let Some(n) = sign_of(&d, get(get::<usize>(entry + 0x10) + at::OWNER)) {
            d.shapes.push((get(entry + 0x40), n));
        }
    }
}
/// Letters of a text (0x20f1d0 gets the part of it that begins at +0x140) were written: `n` of them, from `from` on.
pub fn letters(text: usize, from: usize, n: usize) {
    if n > 0 && crate::between::noting() {
        letters_of(get(text - 0x140 + at::OWNER), from, n);
    }
}
/// The same for a thing of the HUD.
pub fn letters_of(thing: usize, from: usize, n: usize) {
    if n > 0 && crate::between::noting() {
        let mut d = DRAWN.lock().unwrap();
        if let Some(s) = sign_of(&d, thing) {
            d.letters.push((from, n * 28, s));
        }
    }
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
}
