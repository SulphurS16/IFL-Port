//! The menus and the HUD on screens of another shape than the PS4's.
//!
//! The engine lays them out in units of which 1080 go to the screen's height, from its middle. What is pegged to an edge stays at that edge
//! whatever the screen's shape; all else was placed for a screen of 1920 by 1080, and four things count on that:
//! - parts of a menu that wait beside the screen, as the pause menu's other pages (2420 units from its middle): a wide screen would show them;
//! - what covers the screen from edge to edge, as that menu's bars and its shade (2400 units wide): it would stop short of a wide screen's;
//! - the map's own picture, whose size the engine reckons as a share of 1920 instead of the screen's width: on a wide screen it came out too
//!   small, with its edges drawn out, on the pause menu's page and in the HUD;
//! - the title's scene, whose city is one flat picture as wide as the PS4's screen: there a wide screen shows as much from side to side as
//!   that one, and less above and below, instead of more at the sides as everywhere else.

use host::{for_game, ours, theirs};
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

/// Half the PS4's width in the menus' units.
const PS4: f32 = 960.0;

mod at {
    /// The screen's width and height in the menus' units (display.rs).
    pub const SCREEN: u32 = 0x1f272c0;
    /// Of a thing of the menus: what it hangs on; its joints (64 bytes each, the first its own place) and how many; how it is pegged; whether
    /// it stands in the world.
    pub const ON: usize = 0x38;
    pub const JOINTS: usize = 0x288;
    pub const COUNT: usize = 0x290;
    pub const PEGS: usize = 0x504;
    pub const IN_WORLD: usize = 0x596;
    /// The name of the world that is on (the engine's kind of text: how many hold it, two bytes, then the text itself).
    pub const WORLD: u32 = 0x81a41a0;
    /// The menu on top of their stack (nought: none is open).
    pub const TOP: u32 = 0x1f5e708;
    /// Of a camera: the picture's width by its height.
    pub const SHAPE: usize = 0x59c;
    /// Of the map: its size in units, which share of the screen's width it is shown as.
    pub const MAP_SIZE: usize = 0x5fc;
    pub const MAP_SHARE: usize = 0x604;
}
fn get<T: Copy>(at: usize) -> T {
    // SAFETY: a field of an object of the engine's, or a word of its data.
    unsafe { (at as *const T).read_unaligned() }
}
fn put<T>(at: usize, v: T) {
    // SAFETY: as above.
    unsafe { (at as *mut T).write_unaligned(v) }
}
/// The screen's width in the menus' units.
fn width() -> f32 {
    get::<i32>(host::at(at::SCREEN)) as f32
}
/// Whether an object is one of the menus' and the HUD's: their classes, and only they, are placed by the engine's function for pegs.
fn is_theirs(o: usize) -> bool {
    get::<usize>(get::<usize>(o) + 0x100) == host::at(0x63a3f0)
}

/// How much farther out something has to be that lies `x` from the middle: what waits beside the PS4's screen keeps its distance from the
/// screen's edge. What is seen on the PS4 stays where it is, and what slides in comes the longer way in the same time.
fn farther(x: f32, half: f32) -> f32 {
    ((x.abs() - PS4) / PS4).clamp(0.0, 1.0) * (half - PS4).max(0.0) * x.signum()
}
/// By how much something that reaches from `left` to `right` is made wider: what covers the PS4's screen from edge to edge covers this one.
fn wider(left: f32, right: f32, half: f32) -> f32 {
    if left <= 1.0 - PS4 && right >= PS4 - 1.0 { (half / right.min(-left)).max(1.0) } else { 1.0 }
}
/// The size of the map's picture (both a multiple of 8, at most the screen's) for a map of so many units, shown as such a share of the width.
fn map_picture([w, h]: [i32; 2], share: f32, width: f32) -> [i32; 2] {
    let shown = share * width;
    let round = |x: f32, most: f32| ((x as i32 + 7) & !7).clamp(8, (most as i32 + 7) & !7);
    [round(shown, width), round(h as f32 * shown / w as f32, 1080.0)]
}

/// Where the joints were left that `joints` has moved, by where they stand.
static LEFT: LazyLock<Mutex<HashMap<usize, Vec<u32>>>> = LazyLock::new(Default::default);

/// Whether the title is on, with its words after "new game" and until the city's scene begins. (The kind of world, 0x5cba40, doesn't tell: the city's is 3
/// too.)
/// Whether a menu is open: there is one on top of their stack.
pub fn open() -> bool {
    get::<usize>(host::at(at::TOP)) != 0
}
/// Names of the engine's menus and things of them (its hashes): the pause menu, its page of options, the title's menu.
pub const PAUSE: u64 = 0x0db7_e58f_9dc7_b9e7;
pub const OPTIONS: u64 = 0xbc27_aa6a_2e13_1849;
pub const TITLE: u64 = 0x002c_f6fa_4d5b_ea5b;
fn name_of(o: usize) -> u64 {
    let about: usize = if o == 0 { 0 } else { get(o + 0x28) };
    if about == 0 { 0 } else { get(about + 0x18) }
}
/// The menu on top of their stack: its name (nought: none is open).
pub fn top_name() -> u64 {
    name_of(get(host::at(at::TOP)))
}
/// The things of the menus' plainest class (0x2a) with a name. For the game's main thread.
pub fn things(name: u64) -> Vec<usize> {
    // (The engine's lists by class: a word each, the next object at +0x88.)
    let mut o: usize = get(host::at(0x8187ec0) + 0x18178 + 0x2a * 16);
    let mut l = Vec::new();
    for _ in 0..20_000 {
        if o == 0 {
            break;
        }
        if name_of(o) == name {
            l.push(o);
        }
        o = get(o + 0x88);
    }
    l
}
pub fn thing(name: u64) -> Option<usize> {
    things(name).first().copied()
}
/// How strong a thing is drawn, with all that hangs on it (its own share, 0 to 1).
pub fn strength(o: usize) -> f32 {
    get(o + 0x50c)
}
pub fn set_strength(o: usize, to: f32) {
    if strength(o) != to {
        put(o + 0x50c, to);
    }
}
fn at_title() -> bool {
    let name: usize = get(host::at(at::WORLD));
    // SAFETY: a text of the engine's, with its end.
    name != 0 && unsafe { std::ffi::CStr::from_ptr((name + 2) as *const std::ffi::c_char) }.to_bytes().eq_ignore_ascii_case(b"world_title")
}
/// The angle from top to bottom at which a picture `shape` times as wide as high shows as much from side to side as the PS4's does at `angle`.
fn as_wide(angle: f32, shape: f32) -> f32 {
    if shape <= 1.78 { angle } else { 2.0 * ((angle * 0.5).tan() * (16.0 / 9.0 / shape)).atan() }
}

for_game! {
    /// A camera gets its angle of view, from top to bottom (0x65af10: all of them get it here).
    fn angle(a: f32, camera: usize) {
        own::angle()(if at_title() { as_wide(a, get(camera + at::SHAPE)) } else { a }, camera)
    }
    /// The end of an object's update for a frame (0x526cf0): its joints are in their places in the world, or on the screen. Its animation's
    /// job has put them there, or this function does if only the object itself has moved. What hangs on a joint of a menu goes with it: the
    /// pause menu's pages do.
    fn joints(o: usize) {
        own::joints()(o);
        let half = width() * 0.5;
        if half <= PS4 || !is_theirs(o) || get::<u8>(o + at::IN_WORLD) != 0 || get::<u32>(o + at::PEGS) & 0x3f != 0 {
            return;
        }
        // (What hangs on another of them has gone with that one.)
        let on: usize = get(o + at::ON);
        if on != 0 && is_theirs(on) {
            return;
        }
        let (first, count) = (get::<usize>(o + at::JOINTS), get::<i32>(o + at::COUNT).max(1) as usize);
        let mut left = LEFT.lock().unwrap();
        let left = left.entry(first).or_default();
        left.resize(count, f32::NAN.to_bits());
        for i in 1..count {
            // (One that still is where it was left hasn't been worked out anew.)
            let x: f32 = get(first + i * 64 + 48);
            if x.to_bits() != left[i] {
                let to = x + farther(x, half);
                put(first + i * 64 + 48, to);
                left[i] = to.to_bits();
            }
        }
    }
    /// Shapes of the menus are drawn (0x636e70): a part of the view's list, 0x80 bytes for each, with the shape and where it goes.
    fn shapes(material: usize, part: *const [usize; 4]) {
        let half = width() * 0.5;
        if half > PS4 {
            // SAFETY: the engine's own: the context, the view, and from where to where in the view's list.
            let [_, view, _, range] = unsafe { *part };
            let (order, list): (usize, usize) = (get(view + 0x5028), get(view + 0x5020));
            for i in range as u32 as i32..(range >> 32) as i32 {
                stretch(list + get::<u16>(order + i as usize * 8) as usize * 0x80, half);
            }
        }
        own::shapes()(material, part)
    }
    /// The map's picture is made ready for this frame (0x6877e0).
    fn map_begins(o: usize) {
        let map: usize = get(o + 0x1f68);
        let size = if map != 0 { map_picture(get(map + at::MAP_SIZE), get(map + at::MAP_SHARE), width()) } else { [1920, 1080] };
        put(o + 0x2724, size);
        let (wishes, others) = ([0x11u32, 0x0500_0012], [host::at(0xf84f08)]);
        theirs::free_targets()(o + 0x1f98);
        theirs::make_targets()(o + 0x1f98, size[0], size[1], 2, wishes.as_ptr(), 0x2f, others.as_ptr(), host::at(0xf84f54) + get::<i32>(host::at(0xf85664)) as usize * 0xd0, 1, 1);
    }
}
/// Makes a shape as wide as the screen that was made for the PS4's whole width: its box (+0x20 and +0x2c, about +0x38, times +0x44) through
/// its matrix (+0x40 of its place in the list). Doing it again changes nothing.
fn stretch(entry: usize, half: f32) {
    let owner: usize = get(get::<usize>(entry + 0x10) + 0x88);
    if owner == 0 || !is_theirs(owner) || get::<u8>(owner + at::IN_WORLD) != 0 {
        return;
    }
    let shape: usize = get(get::<usize>(entry + 0x18));
    let ([low, high], middle, scale): ([[f32; 3]; 2], [f32; 3], f32) = (get(shape + 0x20), get(shape + 0x38), get(shape + 0x44));
    let m: [f32; 16] = get(entry + 0x40);
    let (mut left, mut right) = (m[12], m[12]);
    for k in 0..3 {
        let (a, b) = ((middle[k] + low[k] * scale) * m[k * 4], (middle[k] + high[k] * scale) * m[k * 4]);
        left += a.min(b);
        right += a.max(b);
    }
    let by = wider(left, right, half);
    if by > 1.0 {
        (0..4).for_each(|k| put(entry + 0x40 + k * 16, m[k * 4] * by));
    }
}
theirs! {
    free_targets: 0x381710, fn(usize);
    make_targets: 0x3817d0, fn(usize, i32, i32, i32, *const u32, u32, *const usize, usize, u32, u32);
}
ours! {
    joints (also): 0x526cf0, fn(usize), joints;
    shapes (also): 0x636e70, fn(usize, *const [usize; 4]), shapes;
    map_begins: 0x6877e0, fn(usize), map_begins;
    angle (also): 0x65af10, fn(f32, usize), angle;
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pages_wait_outside() {
        // On the PS4's shape, or a narrower one, nothing moves.
        for x in [0.0, 500.0, 1200.0, -2420.0] {
            assert_eq!(farther(x, 960.0), 0.0);
            assert_eq!(farther(x, 864.0), 0.0);
        }
        // At 32:9 a page that waits at 2420 (as wide as the PS4's screen at most) is out of sight, to both sides.
        for s in [1.0, -1.0] {
            assert!((2420.0 * s + farther(2420.0 * s, 1920.0)).abs() - PS4 >= 1920.0);
            assert_eq!(farther(900.0 * s, 1920.0), 0.0);
        }
    }
    #[test]
    fn the_title_is_as_wide_as_on_the_ps4() {
        let a = 0.75f32;
        assert_eq!((as_wide(a, 1.6), as_wide(a, 16.0 / 9.0)), (a, a));
        let half = |a: f32, shape: f32| (a * 0.5).tan() * shape;
        assert!((half(as_wide(a, 32.0 / 9.0), 32.0 / 9.0) - half(a, 16.0 / 9.0)).abs() < 1e-5);
    }
    #[test]
    fn whole_widths_only() {
        assert_eq!(wider(-1200.0, 1200.0, 1920.0), 1.6);
        assert_eq!(wider(-960.0, 960.0, 1290.0), 1290.0 / 960.0);
        assert_eq!(wider(-1200.0, 1200.0, 960.0), 1.0);
        assert_eq!(wider(-900.0, 1200.0, 1920.0), 1.0);
        assert_eq!(wider(-1920.0, 1920.0, 1920.0), 1.0);
    }
    #[test]
    fn the_map_is_as_large_as_it_is_shown() {
        // The PS4's own (1888 by 1080), and the same map at 32:9.
        assert_eq!(map_picture([1393, 798], 0.981_907_9, 1920.0), [1888, 1080]);
        assert_eq!(map_picture([1393, 798], 0.490_953_95, 3840.0), [1888, 1080]);
        assert_eq!(map_picture([1, 1], 0.0, 1920.0), [8, 8]);
    }
}
