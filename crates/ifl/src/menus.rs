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
use pages::Rect;
use std::collections::HashMap;
use crate::say;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::{LazyLock, Mutex};

/// Half the PS4's width in the menus' units, and half its height.
const PS4: f32 = 960.0;
const HIGH: f32 = 540.0;

pub mod at {
    /// The screen's width and height in the menus' units (display.rs).
    pub const SCREEN: u32 = 0x1f272c0;
    /// Of a thing of the menus: what it hangs on; its joints (64 bytes each, the first its own place) and how many; how it is pegged; whether
    /// it stands in the world.
    pub const ON: usize = 0x38;
    pub const JOINTS: usize = 0x288;
    pub const COUNT: usize = 0x290;
    pub const PEGS: usize = 0x504;
    pub const IN_WORLD: usize = 0x596;
    /// Of what draws shapes or letters: the pass it is for.
    pub const PASS: usize = 0x118;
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
pub fn is_theirs(o: usize) -> bool {
    get::<usize>(get::<usize>(o) + 0x100) == host::at(0x63a3f0)
}

/// How large the player has the menus, in hundredths of the game's own size. They are made smaller about the screen's middle, where the engine itself does it for
/// a screen that is too narrow for them (0x63a3f0, `hud.rs`), and all that hangs on them goes with them.
static SIZE: AtomicU32 = AtomicU32::new(100);
pub fn set_size(hundredths: u32) {
    if SIZE.swap(hundredths, Relaxed) != hundredths {
        crate::hud::again();
    }
}
pub fn size() -> f32 {
    SIZE.load(Relaxed) as f32 / 100.0
}
/// Whether a thing is one of the menus this counts for: the pause menu, the question it asks, the plain one in scenes.
pub fn sized(o: usize) -> bool {
    [PAUSE, 0x64a7_a2fd_2199_a967, 0xab44_89d4_c5bb_1324].contains(&name_of(o))
}
/// How large the menu is that a thing hangs on. (The HUD, and the title's menu, keep the game's.)
pub fn size_of(o: usize) -> f32 {
    let size = size();
    if size == 1.0 {
        return size;
    }
    let up = |o: &usize| Some(get::<usize>(o + at::ON)).filter(|p| *p != 0 && is_theirs(*p));
    if std::iter::successors(Some(o), up).take(12).last().is_some_and(sized) { size } else { 1.0 }
}

/// How much farther out something has to be that lies `x` from the middle, in a menu of such a size: what waits beside the PS4's screen keeps its distance from
/// the screen's edge. What is seen on the PS4 stays where it is, and what slides in comes the longer way in the same time.
fn farther(x: f32, half: f32, size: f32) -> f32 {
    ((x.abs() / size - PS4) / PS4).clamp(0.0, 1.0) * (half - PS4 * size).max(0.0) * x.signum()
}
/// By how much something that reaches from `low` to `high`, in a menu of such a size, is made larger: what covers the PS4's screen from edge to edge (`ps4` from
/// the middle) covers this one (`half`), as it does with the menu at the game's own size. (What seems to reach many times as far doesn't: the picture of the
/// console's controller has a box of 260,000 units.)
fn wider(low: f32, high: f32, ps4: f32, half: f32, size: f32) -> f32 {
    let least = high.min(-low) / size;
    if (ps4 - 1.0..ps4 * 4.0).contains(&least) { (half / least).max(1.0) / size } else { 1.0 }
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
/// Whether keys work menus now: the game's, or a page or question of the port's, in play too. (Until 2026-12-26 only the game's counted, so that Enter and Escape did nothing in a question that came in play.
/// Found by another port of the author's, ae802fd.)
pub fn at_hand() -> bool {
    open() || crate::pages::open()
}
/// Whether a menu is open: there is one on top of their stack.
pub fn open() -> bool {
    get::<usize>(host::at(at::TOP)) != 0
}
/// Names of the engine's menus and things of them (its hashes): the pause menu, its page of options, the title's menu.
pub const PAUSE: u64 = 0x0db7_e58f_9dc7_b9e7;
pub const OPTIONS: u64 = 0xbc27_aa6a_2e13_1849;
pub const TITLE: u64 = 0x002c_f6fa_4d5b_ea5b;
pub fn name_of(o: usize) -> u64 {
    let about: usize = if o == 0 { 0 } else { get(o + 0x28) };
    if about == 0 { 0 } else { get(about + 0x18) }
}
/// The menu on top of their stack (nought: none is open), and its name.
pub fn top() -> usize {
    get(host::at(at::TOP))
}
pub fn top_name() -> u64 {
    name_of(top())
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
/// The texts on a thing. (Its parts from +0x2f8 on, the next at +0x40; a text by the function that says its class, 0x8f.)
pub fn texts_of(o: usize) -> Vec<usize> {
    let mut l = Vec::new();
    let mut part: usize = get(o + 0x2f8);
    while part != 0 && l.len() < 500 {
        if get::<usize>(get::<usize>(part) + 0x28) == host::at(0x34f080) {
            l.push(part);
        }
        part = get(part + 0x40);
    }
    l
}
/// Every text on the things of the menus and the HUD (all classes made from the menus' plainest one), with its thing. For the game's main thread.
pub fn each_text(mut f: impl FnMut(usize, usize)) {
    each(|o| texts_of(o).into_iter().for_each(|t| f(o, t)));
}
/// The classes of these: the menus' plainest one and all made from it, by the engine's own table of classes (0xdd9a68, 0x80 bytes each: its number, the last of those made from it).
const CLASSES: std::ops::Range<i32> = 0x2a..0x3c;
/// Whether an object is one of them at all: a function of its class says which that is.
pub fn is_a_thing(o: usize) -> bool {
    // SAFETY: the engine's own object.
    CLASSES.contains(&unsafe { std::mem::transmute::<usize, host::game_fn!(fn(usize) -> i32)>(get(get::<usize>(o) + 0x28))(o) })
}
/// Every thing of the menus and the HUD. For the game's main thread.
pub fn each(mut f: impl FnMut(usize)) {
    for class in CLASSES.map(|c| c as usize) {
        let mut o: usize = get(host::at(0x8187ec0) + 0x18178 + class * 16);
        for _ in 0..20_000 {
            if o == 0 {
                break;
            }
            f(o);
            o = get(o + 0x88);
        }
    }
}
/// Every one of them is measured anew when it is drawn next. (A text says at +0x249 that it changed.)
pub fn measure_again() {
    each_text(|_, t| put(t + 0x249, 1u8));
}
/// The words of a text by its number, in the player's language.
fn by_number(number: u64) -> Option<String> {
    let e = if number == u64::MAX { 0 } else { theirs::look_up()(host::at(0x81f7430), number, 0) };
    // SAFETY: the engine's own texts, with their ends. (Of an entry, at 8 its name and, behind that one's end, the words.)
    (e != 0).then(|| unsafe {
        let text = |p: usize| std::ffi::CStr::from_ptr(p as *const std::ffi::c_char);
        let name: usize = get(e + 8);
        text(name + text(name).to_bytes().len() + 1).to_string_lossy().into_owned()
    })
}
/// The words of one of the game's texts by its name.
pub fn named(name: &str) -> Option<String> {
    by_number(crate::probe::number(name)).filter(|t| !t.is_empty())
}
/// What a text says: by its number, or in words of its own.
pub fn words(text: usize) -> String {
    let (number, own): (u64, usize) = (get(text + 0x1a0), get(text + 0x1a8));
    // SAFETY: as above.
    by_number(number).unwrap_or_else(|| if own != 0 { unsafe { std::ffi::CStr::from_ptr((own + 2) as *const std::ffi::c_char) }.to_string_lossy().into_owned() } else { String::new() })
}
/// The same with the numbers and names that are put into it (0x605b80, from what the text has at +0x228). For the game's main thread.
pub fn whole_words(text: usize) -> String {
    let number: u64 = get(text + 0x1a0);
    if number == u64::MAX {
        return words(text);
    }
    let mut s = 0usize;
    theirs::with_values()(&mut s, host::at(0x81f7430), number, 0, get(text + 0x228), get(text + 0x234));
    // SAFETY: the engine's kind of text: how many hold it (nought: nobody counts), two bytes, then the text itself. One hold of it is ours.
    let t = unsafe { std::ffi::CStr::from_ptr((s + 2) as *const std::ffi::c_char) }.to_string_lossy().into_owned();
    match get::<u16>(s) {
        0 => {}
        1 => {
            put(s, 0u16);
            theirs::let_text_go()(s);
        }
        n => put(s, n - 1),
    }
    t
}
/// How strong a thing is drawn, with all that hangs on it (its own share, 0 to 1).
pub fn strength(o: usize) -> f32 {
    get(o + 0x50c)
}
/// The same with all it hangs on: how much of it is seen.
pub fn seen(o: usize) -> f32 {
    theirs::strong()(o, 0)
}
/// The same for a text on it.
pub fn text_seen(o: usize, text: usize) -> f32 {
    theirs::strong()(o, get(text + 0xec))
}
pub fn set_strength(o: usize, to: f32) {
    if strength(o) != to {
        put(o + 0x50c, to);
    }
}
fn world(is: impl Fn(&[u8]) -> bool) -> bool {
    let name: usize = get(host::at(at::WORLD));
    // SAFETY: a text of the engine's, with its end.
    name != 0 && is(unsafe { std::ffi::CStr::from_ptr((name + 2) as *const std::ffi::c_char) }.to_bytes())
}
fn at_title() -> bool {
    world(|n| n.eq_ignore_ascii_case(b"world_title"))
}
/// Whether any world is on yet, the title's counted.
pub fn in_a_world() -> bool {
    world(|n| !n.is_empty())
}
/// The angle from top to bottom at which a picture `shape` times as wide as high shows as much from side to side as the PS4's does at `angle`.
fn as_wide(angle: f32, shape: f32) -> f32 {
    if shape <= 1.78 { angle } else { 2.0 * ((angle * 0.5).tan() * (16.0 / 9.0 / shape)).atan() }
}
/// The angle a camera gets (`lens.rs`): on the title the one that shows no more from side to side than there is.
pub fn title_angle(angle: f32, camera: usize) -> f32 {
    if at_title() { as_wide(angle, get(camera + at::SHAPE)) } else { angle }
}

for_game! {
    /// The end of an object's update for a frame (0x526cf0): its joints are in their places in the world, or on the screen. Its animation's
    /// job has put them there, or this function does if only the object itself has moved. What hangs on a joint of a menu goes with it: the
    /// pause menu's pages do.
    fn joints(o: usize) {
        own::joints()(o);
        if top_name() == PAUSE && is_theirs(o) {
            crate::pointer::placed(o);
        }
        let half = width() * 0.5;
        if (half <= PS4 && size() == 1.0) || !is_theirs(o) || get::<u8>(o + at::IN_WORLD) != 0 || get::<u32>(o + at::PEGS) & 0x3f != 0 {
            return;
        }
        // (What hangs on another of them has gone with that one.)
        let on: usize = get(o + at::ON);
        if on != 0 && is_theirs(on) {
            return;
        }
        let size = size_of(o);
        let (first, count) = (get::<usize>(o + at::JOINTS), get::<i32>(o + at::COUNT).max(1) as usize);
        let mut left = LEFT.lock().unwrap();
        let left = left.entry(first).or_default();
        left.resize(count, f32::NAN.to_bits());
        for i in 1..count {
            // (One that still is where it was left hasn't been worked out anew.)
            let x: f32 = get(first + i * 64 + 48);
            if x.to_bits() != left[i] {
                let to = x + farther(x, half, size);
                put(first + i * 64 + 48, to);
                left[i] = to.to_bits();
            }
        }
    }
    /// The menu on top is worked, once a frame (0x2e89d0).
    fn work(menu: usize) {
        if !crate::pages::open() {
            crate::pointer::look(menu);
        }
        own::work()(menu);
    }
    /// A script says in which part of the screen a thing may be seen: left, bottom, right, top (0x63a070). They reckon it from where things are, so it is right in a
    /// menu of any size; but the cut-out over the page of options' chosen row is always 44 units high.
    fn seen_in(o: usize, left: f32, bottom: f32, right: f32, top: f32) {
        let by = if name_of(o) == crate::pointer::MARKED { size_of(o) } else { 1.0 };
        let (middle, half) = ((bottom + top) * 0.5, (top - bottom) * 0.5);
        own::seen_in()(o, left, middle - half * by, right, middle + half * by);
    }
    /// Shapes of the menus are drawn (0x636e70): a part of the view's list, 0x80 bytes for each, with the shape and where it goes.
    fn shapes(material: usize, part: *const [usize; 4]) {
        let half = width() * 0.5;
        if half > PS4 || size() != 1.0 {
            // SAFETY: the engine's own: the context, the view, and from where to where in the view's list.
            let [_, view, _, range] = unsafe { *part };
            let (order, list): (usize, usize) = (get(view + 0x5028), get(view + 0x5020));
            for i in range as u32 as i32..(range >> 32) as i32 {
                stretch(list + get::<u16>(order + i as usize * 8) as usize * 0x80, half);
            }
        }
        if TELL.load(Relaxed) {
            // SAFETY: as above.
            note(get(material + at::PASS), unsafe { *part });
        }
        // SAFETY: as above.
        prompts(unsafe { *part });
        // SAFETY: as above.
        crate::marks::shapes(material, unsafe { *part });
        // (What stands in the world can't be made small: where one is left out the engine draws what lies before it, then what lies behind.)
        // SAFETY: as above.
        let mut p = unsafe { *part };
        for i in world_signs(get(material + at::PASS), p) {
            if i > p[3] as u32 as usize {
                own::shapes()(material, &[p[0], p[1], p[2], p[3] as u32 as usize | i << 32]);
            }
            p[3] = i + 1 | p[3] >> 32 << 32;
        }
        if (p[3] as u32 as usize) < p[3] >> 32 {
            own::shapes()(material, &p)
        }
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
/// For tests: the shapes of the menus and the HUD that a frame draws are written down.
pub static TELL: AtomicBool = AtomicBool::new(false);
static TOLD: Mutex<Vec<String>> = Mutex::new(Vec::new());
/// What the next frames draw (`shapes <name>` in a list of steps): of which thing, and the rectangle it takes on the screen, in the menus' units.
pub fn tell(name: &str) {
    TOLD.lock().unwrap().clear();
    TELL.store(true, Relaxed);
    std::thread::sleep(std::time::Duration::from_millis(150));
    TELL.store(false, Relaxed);
    let mut l = std::mem::take(&mut *TOLD.lock().unwrap());
    l.sort();
    l.dedup();
    say!("shapes {name}: {}", l.len());
    let _ = std::fs::write(crate::places::own().join(format!("shapes-{name}.txt")), l.join("\n"));
}
fn note(pass: i32, [_, view, _, range]: [usize; 4]) {
    let (order, list): (usize, usize) = (get(view + 0x5028), get(view + 0x5020));
    let mut l = TOLD.lock().unwrap();
    for i in range as u32 as i32..(range >> 32) as i32 {
        let entry = list + get::<u16>(order + i as usize * 8) as usize * 0x80;
        let owner: usize = get(get::<usize>(entry + 0x10) + 0x88);
        // (What stands in the world: everything of that pass, whose ever it is, with its size and where it is, less the camera's origin.)
        if pass == 0x21 {
            let shape: usize = get(get::<usize>(entry + 0x18));
            let class = if owner == 0 { 0 } else { get::<usize>(owner).wrapping_sub(host::at(0)) };
            let on: usize = if owner == 0 { 0 } else { get(owner + at::ON) };
            let m: [f32; 16] = get(entry + 0x40);
            l.push(format!(
                "in the world: {:016x} on {:016x}, class {class:x}, half {:.1?} of {:.2}, about {:.1?}, at {:.0?}, strong {:.2}, axes {:.2?} {:.2?}, shown for {:?}", name_of(owner), name_of(on), get::<[f32; 3]>(shape + 0x2c),
                get::<f32>(shape + 0x44), get::<[f32; 3]>(shape + 0x38), &m[12..15], if owner == 0 || !is_a_thing(owner) { -1.0 } else { theirs::strong()(owner, get(get::<usize>(entry + 0x10) + 0xec)) }, &m[0..3], &m[4..7],
                crate::pads::shown()
            ));
            continue;
        }
        if owner == 0 || !is_theirs(owner) {
            continue;
        }
        let r = takes(entry);
        let on: usize = get(owner + at::ON);
        l.push(format!("{:016x} on {:016x}, pass {pass}, world {}: {:.0} {:.0} to {:.0} {:.0}", name_of(owner), name_of(on), get::<u8>(owner + at::IN_WORLD), r.left, r.bottom, r.right, r.top));
    }
}
/// The rectangle a shape in the view's list takes, in the menus' units.
fn takes(entry: usize) -> Rect {
    let shape: usize = get(get::<usize>(entry + 0x18));
    let ([low, high], middle, scale): ([[f32; 3]; 2], [f32; 3], f32) = (get(shape + 0x20), get(shape + 0x38), get(shape + 0x44));
    let m: [f32; 16] = get(entry + 0x40);
    let side = |axis: usize| {
        let (mut a, mut b) = (m[12 + axis], m[12 + axis]);
        for k in 0..3 {
            let (x, y) = ((middle[k] + low[k] * scale) * m[k * 4 + axis], (middle[k] + high[k] * scale) * m[k * 4 + axis]);
            a += x.min(y);
            b += x.max(y);
        }
        (a, b)
    };
    let (x, y) = (side(0), side(1));
    Rect::new(x.0, y.0, x.1, y.1)
}
/// The prompt of the HUD that says what a button does here ("Drain Neon"): a picture of the button, moving, over a label.
const PROMPT: u64 = 0x9c32_3e2f_0e40_22c4;
/// It has an entry of 16 bytes for each of the engine's buttons (by its bit): the number of what the button does here, -1 where it does nothing (0x6401a0; until 2026-12-26 a word was read
/// that says it of another kind of prompt, and every one of these had the touchpad's key).
const FOR_BUTTONS: usize = 0x758;
/// The one at the places where missions, races, drones and graffiti start: the directional buttons with the upper one lit, over what starts there.
const STARTS: u64 = 0x7270_bfe9_5bda_495f;
/// The one that wants a finger drawn over the touchpad ("OPEN DOOR", "PULL LEVER"): its label, and on it the arrow. (Found in another port of the author's.)
const STROKE: u64 = 0xa5a2_ce95_74dd_af62;
const ARROW: u64 = 0x002c_f6f9_f0df_904b;
/// The same from further away: it stands in the world itself, on what is to be opened: the touchpad on a square, so wide from its middle, and before it a finger that goes over it.
const FAR_STROKE: u64 = 0xb134_c038_7118_421b;
const FAR_SQUARE: f32 = 256.0;
/// What can be done to somebody who is down ("Subdue"): one or two lines that stand in the world, each with its button painted on a square before it, half as wide as this. Of each line the
/// engine's control (`button_of` makes the button of it), then its text's number.
const DEEDS: u64 = 0x033b_c57c_c3f2_2a42;
const SQUARE: f32 = 20.0;
const LINES: [usize; 2] = [0x5c8, 0x5d8];
/// The one of the story's last fight ("PUNISH", "END HIM"). Where a trigger is wanted its words hold the sign themselves. Where the touchpad's button is to be held, a touchpad with a thumb on it stands over
/// this label. (Until 2026-12-31 that thumb was all a player without a touchpad saw there, at the very end of the story.)
const PUNISH: u64 = 0xc304_748b_e65a_9fb3;
const PUNISH_LABEL: u64 = 0x41f0_16e3_7a16_249f;
/// The picture of the console's controller being turned about, beside the words that say how graffiti is aimed.
const TURNED: u64 = 0xaea9_5333_da4c_3ae1;
/// The prompt that was drawn in this frame: where its text begins, how strong the picture is drawn, and which sign belongs there.
static PROMPTED: Mutex<Option<([f32; 2], f32, u32)>> = Mutex::new(None);
/// The thing it is.
static PROMPTS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
pub fn prompts_thing() -> usize {
    PROMPTS.load(Relaxed)
}
/// Tells what the prompts want of the touchpad (`hand`). With another thing in hand than the console's controller the button's picture isn't drawn (its shapes are made as small as a point), and
/// `prompt` puts the player's own key there.
fn prompts([_, view, _, range]: [usize; 4]) {
    let as_theirs = crate::pads::shown() == crate::pads::Hand::PlayStation;
    let (order, list): (usize, usize) = (get(view + 0x5028), get(view + 0x5020));
    for i in range as u32 as i32..(range >> 32) as i32 {
        let entry = list + get::<u16>(order + i as usize * 8) as usize * 0x80;
        let owner: usize = get(get::<usize>(entry + 0x10) + 0x88);
        if owner == 0 || !is_theirs(owner) || get::<u8>(owner + at::IN_WORLD) != 0 {
            continue;
        }
        // (An Xbox controller has the directional buttons as well.)
        let name = name_of(owner);
        if name == TURNED && !as_theirs {
            (0..3).for_each(|k| put(entry + 0x40 + k * 16, [0f32; 4]));
        }
        let starts = name == STARTS && crate::pads::shown() == crate::pads::Hand::Keys;
        let stroke = name == STROKE || name == ARROW;
        let punish = name == PUNISH;
        if name != PROMPT && !starts && !stroke && !punish {
            continue;
        }
        let strong = theirs::strong()(owner, get(get::<usize>(entry + 0x10) + 0xec));
        // (While it fades away it stands for no button any more: then the last one still.)
        static LAST: AtomicU32 = AtomicU32::new(0x40000);
        // (By the engine's own bits: up is its first.)
        let button = if starts {
            1
        } else if stroke {
            0
        } else if punish {
            0x40000
        } else {
            (0..32).find(|b| get::<u64>(owner + FOR_BUTTONS + 16 * b) != u64::MAX).map_or(LAST.load(Relaxed), |b| 1 << b)
        };
        if name == PROMPT {
            LAST.store(button, Relaxed);
        }
        if strong > 0.3 {
            match button {
                _ if stroke => crate::hand::prompted(crate::hand::Wants::Stroke),
                0x20000 => crate::hand::prompted(crate::hand::Wants::BothThumbs),
                0x10000 | 0x40000 => crate::hand::prompted(crate::hand::Wants::Press),
                _ => {}
            }
            crate::hand::asks_for(if stroke { crate::pads::button::TOUCH } else { crate::pads::from_engine(button) });
        }
        if TELL.load(Relaxed) && stroke {
            TOLD.lock().unwrap().push(format!("a stroke's: {name:016x} {:?} strong {strong}", get::<[f32; 16]>(entry + 0x40)));
        }
        if as_theirs {
            continue;
        }
        // (The arrow goes with the prompt it is on. The label is the wide one.)
        let owner = if name == ARROW { get(owner + at::ON) } else { owner };
        let r = takes(entry);
        if owner == 0 || (name != ARROW && r.right - r.left > (r.top - r.bottom) * 2.5) {
            continue;
        }
        let Some(text) = texts_of(owner).into_iter().find(|t| get::<i32>(t + 0x170) > 0 && (!punish || get::<u64>(t + 0x1a0) == PUNISH_LABEL)) else { continue };
        let mut m = [[0f32; 4]; 4];
        theirs::stands()(&mut m, text);
        let left = match get::<i32>(text + 0x1cc) {
            0 => get::<f32>(text + 0x214),
            1 => (get::<f32>(text + 0x214) + get::<f32>(text + 0x21c) - get::<f32>(text + 0x188)) * 0.5,
            _ => get::<f32>(text + 0x21c) - get::<f32>(text + 0x188),
        };
        // (Nothing stands for the touchpad among the signs the engine gives buttons: a blank key does.)
        let sign = match if starts { 0xf092 } else if stroke { 0 } else { theirs::sign_of()(button) as u32 & 0xffff } {
            0 => 0xf098,
            s => s,
        };
        PROMPTS.store(owner, Relaxed);
        let mut p = PROMPTED.lock().unwrap();
        *p = Some(([m[3][0] + left * m[0][0], m[3][1]], p.map_or(0.0, |x| x.1).max(strong), sign));
        (0..3).for_each(|k| put(entry + 0x40 + k * 16, [0f32; 4]));
    }
}
/// With another thing in hand than the console's controller: what of its buttons stands in the world isn't drawn, and the player's own key is written there (`paper::there`). Which of the shapes
/// are left out so, by their places in the order.
fn world_signs(pass: i32, [_, view, _, range]: [usize; 4]) -> Vec<usize> {
    let mut out = Vec::new();
    // (0x22 and 0x23 are the map's and the screen's.)
    if matches!(pass, 0x22 | 0x23) || crate::pads::shown() == crate::pads::Hand::PlayStation {
        return out;
    }
    let (order, list): (usize, usize) = (get(view + 0x5028), get(view + 0x5020));
    let (mut from, mut bare) = (None, Vec::new());
    for i in range as u32 as i32..(range >> 32) as i32 {
        let entry = list + get::<u16>(order + i as usize * 8) as usize * 0x80;
        let part: usize = get(entry + 0x10);
        let owner: usize = get(part + 0x88);
        let name = if owner == 0 { 0 } else { name_of(owner) };
        if name != FAR_STROKE && name != DEEDS {
            continue;
        }
        let shape: usize = get(get::<usize>(entry + 0x18));
        let (half, middle): ([f32; 2], [f32; 3]) = (get(shape + 0x2c), get(shape + 0x38));
        let is = |size: [f32; 2]| half.iter().zip(size).all(|(a, b)| (a - b).abs() < 0.5);
        let m: [[f32; 4]; 4] = get(entry + 0x40);
        let from = *from.get_or_insert_with(|| crate::between::origin().unwrap_or_default());
        let sign = if name == FAR_STROKE {
            // (Both go, and the key stands in the square's middle, half as high as that.)
            out.push(i as usize);
            if !is([FAR_SQUARE; 2]) {
                continue;
            }
            0xf098
        } else {
            // (The other shape is what lies behind the words.) Its line: the text beside it.
            if !is([SQUARE; 2]) {
                continue;
            }
            let high = |t: usize| {
                let mut w = [[0f32; 4]; 4];
                theirs::stands()(&mut w, t);
                (w[3][2] - m[3][2] - from[2] as f32).abs()
            };
            let line = texts_of(owner).into_iter().filter(|t| get::<i32>(t + 0x170) > 0).min_by(|a, b| high(*a).total_cmp(&high(*b)));
            let number = line.map(|t| get::<u64>(t + 0x1a0));
            // (From further off the words aren't there, only the squares, one for each line.)
            let l = if line.is_some() { LINES.iter().find(|l| Some(get::<u64>(owner + *l + 8)) == number) } else { LINES.get(bare.iter().filter(|o| **o == owner).count()) };
            bare.push(owner);
            let Some(l) = l else { continue };
            let sign = theirs::sign_of()(theirs::button_of()(get(owner + l))) & 0xffff;
            if sign == 0 {
                continue;
            }
            out.push(i as usize);
            sign
        };
        if crate::window::TEST.load(Relaxed) && name == FAR_STROKE {
            let at: [f32; 3] = std::array::from_fn(|c| m[3][c] + from[c] as f32);
            // (Which way it faces: to where it is seen from, which is where its place is given from, or near.)
            let n: [f32; 2] = [m[0][1], -m[0][0]];
            let l = n[0].hypot(n[1]).max(1e-6) * if n[0] * m[3][0] + n[1] * m[3][1] > 0.0 { -1.0 } else { 1.0 };
            let mut s = SIGN.lock().unwrap();
            if s.is_none_or(|s| (0..2).any(|c| (s.0[c] - at[c]).abs() > 30.0)) {
                say!("a stroke is wanted at {:.0},{:.0},{:.0}, facing {:.2} {:.2} (pass {pass})", at[0], at[1], at[2], n[0] / l, n[1] / l);
            }
            *s = Some((at, [n[0] / l, n[1] / l], std::time::Instant::now()));
        }
        let mut way = m;
        // (Shapes are given from the camera's origin, letters in the world from the world's.)
        way[3] = std::array::from_fn(|c| m[3][c] + (0..3).map(|k| middle[k] * m[k][c]).sum::<f32>() + from.get(c).map_or(0.0, |x| *x as f32));
        crate::paper::there(sign, theirs::strong()(owner, get(part + 0xec)), if name == DEEDS { 2.0 * SQUARE } else { FAR_SQUARE }, way, view, pass);
    }
    out
}
/// For the test player: where such a sign stood last, and the way it faces.
static SIGN: Mutex<Option<([f32; 3], [f32; 2], std::time::Instant)>> = Mutex::new(None);
pub fn sign_there() -> Option<([f32; 3], [f32; 2])> {
    SIGN.lock().unwrap().filter(|s| s.2.elapsed().as_secs_f32() < 20.0).map(|s| (s.0, s.1))
}
/// What stands there instead: above the text, from where that begins.
pub fn prompt() -> Vec<pages::Draw> {
    let Some(([x, y], strong, sign)) = PROMPTED.lock().unwrap().take() else { return Vec::new() };
    let Some(sign) = char::from_u32(sign).filter(|_| strong > 0.004) else { return Vec::new() };
    let all = Rect::new(-4000.0, -540.0, 4000.0, 540.0);
    vec![pages::Draw::Text { x: x - 4.0, y: y + 62.0, style: pages::Style { font: 1, size: 76.0 }, colour: [1.0, 1.0, 1.0, strong], text: sign.to_string(), clip: all }]
}
/// Makes a shape as wide as the screen that was made for the PS4's whole width, and one that covers all of it as high: its box (+0x20 and +0x2c, about +0x38,
/// times +0x44) through its matrix (+0x40 of its place in the list). Doing it again changes nothing.
fn stretch(entry: usize, half: f32) {
    let owner: usize = get(get::<usize>(entry + 0x10) + 0x88);
    if owner == 0 || !is_theirs(owner) || get::<u8>(owner + at::IN_WORLD) != 0 {
        return;
    }
    let r = takes(entry);
    let size = size_of(owner);
    let by = wider(r.left, r.right, PS4, half, size);
    if by <= 1.0 {
        return;
    }
    let up = wider(r.bottom, r.top, HIGH, HIGH, size);
    let mut m: [f32; 16] = get(entry + 0x40);
    let mut left = STRETCHED.lock().unwrap();
    // (One that still is as it was left hasn't been worked out anew.)
    if left.get(&entry).is_some_and(|l| l.map(f32::to_bits) == m.map(f32::to_bits)) {
        return;
    }
    for row in m.chunks_exact_mut(4) {
        (row[0], row[1]) = (row[0] * by, row[1] * up);
    }
    put(entry + 0x40, m);
    left.insert(entry, m);
}
/// Whether an entry of a view's list is as `stretch` has left it.
pub fn is_stretched(entry: usize) -> bool {
    let l = STRETCHED.lock().unwrap();
    !l.is_empty() && l.get(&entry).is_some_and(|l| l.map(f32::to_bits) == get::<[f32; 16]>(entry + 0x40).map(f32::to_bits))
}
/// The matrices `stretch` has left, by where they stand.
static STRETCHED: LazyLock<Mutex<HashMap<usize, [f32; 16]>>> = LazyLock::new(Default::default);
// (`button_of`: the button of one of the engine's controls; `sign_of`: a button's letter.)
theirs! {
    stands: 0x68d7f0, fn(*mut [[f32; 4]; 4], usize) -> usize;
    strong: 0x637f50, fn(usize, i32) -> f32;
    button_of: 0x182f40, fn(i32) -> u32;
    sign_of: 0x20b3a0, fn(u32) -> u32;
    look_up: 0x6057d0, fn(usize, u64, usize) -> usize;
    with_values: 0x605b80, fn(*mut usize, usize, u64, usize, usize, u32) -> usize;
    let_text_go: 0x69dce0, fn(usize);
    free_targets: 0x381710, fn(usize);
    make_targets: 0x3817d0, fn(usize, i32, i32, i32, *const u32, u32, *const usize, usize, u32, u32);
}
ours! {
    joints (also): 0x526cf0, fn(usize), joints;
    work (also): 0x2e89d0, fn(usize), work;
    seen_in (also): 0x63a070, fn(usize, f32, f32, f32, f32), seen_in;
    shapes (also): 0x636e70, fn(usize, *const [usize; 4]), shapes;
    map_begins: 0x6877e0, fn(usize), map_begins;
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pages_wait_outside() {
        // On the PS4's shape, or a narrower one, nothing moves.
        for x in [0.0, 500.0, 1200.0, -2420.0] {
            assert_eq!(farther(x, 960.0, 1.0), 0.0);
            assert_eq!(farther(x, 864.0, 1.0), 0.0);
        }
        // At 32:9 a page that waits at 2420 (as wide as the PS4's screen at most) is out of sight, to both sides.
        for s in [1.0, -1.0] {
            assert!((2420.0 * s + farther(2420.0 * s, 1920.0, 1.0)).abs() - PS4 >= 1920.0);
            assert_eq!(farther(900.0 * s, 1920.0, 1.0), 0.0);
            // In a menu of seven tenths of its size too, on every shape: as far beyond the edge as it was, seven tenths of that.
            for half in [864.0f32, 960.0, 1920.0] {
                let x = 2420.0 * 0.7 * s;
                let beyond = (x + farther(x, half, 0.7)).abs() - PS4 * 0.7 - half;
                assert!((beyond - 500.0 * 0.7).abs() < 0.1, "{beyond}");
            }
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
        let whole = |low, high, half| wider(low, high, PS4, half, 1.0);
        assert_eq!(whole(-1200.0, 1200.0, 1920.0), 1.6);
        assert_eq!(whole(-960.0, 960.0, 1290.0), 1290.0 / 960.0);
        assert_eq!(whole(-1200.0, 1200.0, 960.0), 1.0);
        assert_eq!(whole(-900.0, 1200.0, 1920.0), 1.0);
        assert_eq!(whole(-1920.0, 1920.0, 1920.0), 1.0);
        // In a smaller menu: as far as in one of the game's own size, to the sides and in height; what never covered the screen stays small.
        assert_eq!(1200.0 * 0.8 * wider(-1200.0 * 0.8, 1200.0 * 0.8, PS4, 960.0, 0.8), 1200.0);
        assert_eq!(1200.0 * 0.8 * wider(-1200.0 * 0.8, 1200.0 * 0.8, PS4, 1920.0, 0.8), 1920.0);
        assert!((675.0 * 0.7 * wider(-675.0 * 0.7, 675.0 * 0.7, HIGH, HIGH, 0.7) - 675.0).abs() < 0.01);
        assert_eq!(wider(-914.0 * 0.8, 914.0 * 0.8, PS4, 960.0, 0.8), 1.0);
        assert_eq!(wider(-264_260.0, 260_054.0, PS4, 960.0, 0.8), 1.0);
    }
    #[test]
    fn the_map_is_as_large_as_it_is_shown() {
        // The PS4's own (1888 by 1080), and the same map at 32:9.
        assert_eq!(map_picture([1393, 798], 0.981_907_9, 1920.0), [1888, 1080]);
        assert_eq!(map_picture([1393, 798], 0.490_953_95, 3840.0), [1888, 1080]);
        assert_eq!(map_picture([1, 1], 0.0, 1920.0), [8, 8]);
    }
}
