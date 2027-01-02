//! Controllers, as the engine asks for them. There is always one: on a PC the keyboard and mouse are there even when no controller is.

use crate::say;
use host::for_game;
use keys::{Bound, Held, Look};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering::*};
use std::sync::{Arc, Mutex, RwLock};

/// How a controller stands.
#[derive(Clone, Copy, Debug)]
pub struct Stand {
    pub buttons: u32,
    /// Left x and y, right x and y: 0 to 255, 128 in the middle, down is more.
    pub sticks: [u8; 4],
    pub triggers: [u8; 2],
    /// Fingers on its touchpad, in the touchpad's own steps.
    pub fingers: [Option<(u16, u16)>; 2],
    /// Radians a second round its axes; times the earth's pull along them.
    pub turning: [f32; 3],
    pub pushed: [f32; 3],
}
impl Stand {
    pub const REST: Stand = Stand { buttons: 0, sticks: [128; 4], triggers: [0; 2], fingers: [None; 2], turning: [0.0; 3], pushed: [0.0, 1.0, 0.0] };
}
/// The console's names for its buttons.
pub mod button {
    pub const L3: u32 = 0x2;
    pub const R3: u32 = 0x4;
    pub const OPTIONS: u32 = 0x8;
    pub const L2: u32 = 0x100;
    pub const R2: u32 = 0x200;
    pub const L1: u32 = 0x400;
    pub const R1: u32 = 0x800;
    pub const SQUARE: u32 = 0x8000;
    pub const TOUCH: u32 = 0x10_0000;
    pub const UP: u32 = 0x10;
    pub const RIGHT: u32 = 0x20;
    pub const DOWN: u32 = 0x40;
    pub const LEFT: u32 = 0x80;
    pub const TRIANGLE: u32 = 0x1000;
    pub const CIRCLE: u32 = 0x2000;
    pub const CROSS: u32 = 0x4000;
}
/// The engine's own numbers for these: its bit for each of the console's (0xa872e0). It has more of its own: 0x10000 a finger on the touchpad, 0x20000 its button with two on it, 0x80000 the one that
/// confirms and 0x100000 the one that goes back.
const ENGINES: [(u32, u32); 16] = [
    (button::L3, 0x4000), (button::R3, 0x8000), (button::OPTIONS, 0x1000), (button::L2, 0x200), (button::R2, 0x800), (button::L1, 0x100), (button::R1, 0x400), (button::TRIANGLE, 0x10),
    (button::CIRCLE, 0x80), (button::CROSS, 0x20), (button::SQUARE, 0x40), (button::UP, 0x1), (button::RIGHT, 0x8), (button::DOWN, 0x2), (button::LEFT, 0x4), (button::TOUCH, 0x40000),
];
/// Which of the console's buttons one of the engine's is.
pub fn from_engine(bit: u32) -> u32 {
    match bit {
        0x10000 | 0x20000 => button::TOUCH,
        0x80000 => confirm(),
        0x100000 => back(),
        _ => ENGINES.iter().find(|e| e.1 == bit).map_or(0, |e| e.0),
    }
}
/// What a list of steps does (`script`): then that counts, and nothing else.
pub static NOW: Mutex<Stand> = Mutex::new(Stand::REST);
pub static BY_SCRIPT: AtomicBool = AtomicBool::new(false);
/// How wide and high the touchpad is, in its steps.
pub const TOUCH: [u16; 2] = [1920, 942];

/// A controller's buttons as SDL has them (`sdl::Stand`), in the order `keys::PAD` names them; behind them come the triggers.
const BUTTONS: usize = 21;
/// The controllers that are there. The one used last plays.
struct Pads {
    all: Vec<sdl::Pad>,
    /// Which one that is.
    last: u32,
    /// Buttons that went down since the game last looked: which controller, which bit.
    new: Vec<(u32, u8)>,
    /// What the game told the controller: motors, light.
    motors: [u8; 2],
    light: Option<[u8; 3]>,
}
static PADS: RwLock<Pads> = RwLock::new(Pads { all: Vec::new(), last: 0, new: Vec::new(), motors: [0; 2], light: None });

/// A controller came or went.
pub fn device(e: sdl::Event) {
    match e {
        sdl::Event::PadCame(id) => match sdl::Pad::open(id) {
            Ok(p) => {
                say!("controller {id}: {} ({:?})", p.name, p.kind);
                let mut l = PADS.write().unwrap();
                if let Some(c) = l.light {
                    p.light(c);
                }
                l.last = id;
                l.all.push(p);
            }
            Err(e) => say!("controller {id} can't be used: {e}"),
        },
        sdl::Event::PadWent(id) => {
            say!("controller {id} is gone");
            let mut l = PADS.write().unwrap();
            l.all.retain(|p| p.id != id);
            l.new.retain(|n| n.0 != id);
        }
        sdl::Event::PadButton { button, .. } if waited(true, || keys::PAD.get(button as usize).map(|n| n.to_string())) => {}
        sdl::Event::PadButton { pad, button } if button < 21 => PADS.write().unwrap().new.push((pad, button)),
        _ => {}
    }
}
pub use config::controls::{CONTROLS, Does};
/// In a menu these do the same whatever is set, so that nobody can lock themselves out: Enter, Space and the left mouse button confirm, Escape, Backspace and
/// the right one go back, the arrows and the wheel go about, Q and E go to the pages beside, F1 and R do what triangle and square do.
const IN_MENUS: [(keys::Input, u32); 17] = {
    use button::*;
    use keys::Input::{Key, Mouse, Wheel};
    [
        (Key(40), CROSS), (Key(88), CROSS), (Key(44), CROSS), (Mouse(1), CROSS), (Key(41), CIRCLE), (Key(42), CIRCLE), (Mouse(2), CIRCLE), (Key(82), UP), (Key(81), DOWN), (Key(80), LEFT),
        (Key(79), RIGHT), (Wheel(true), UP), (Wheel(false), DOWN), (Key(20), L2), (Key(8), R2), (Key(58), TRIANGLE), (Key(21), SQUARE),
    ]
};
/// Whether the circle confirms in this copy's menus and the cross goes back, as in Japan. The copy's own card says it (`ATTRIBUTE` of its `param.sfo`: with 2 it is the cross), and the game
/// has it out of its `playgo.pgm` (0x181870). All its menus go by that word, and two of the signs in its texts. (Found in another port of the author's, `crates/iss/src/pads.rs` there, a1a634c.)
fn circle_confirms() -> bool {
    const CARD: u32 = 0xf2d4f8;
    // SAFETY: the engine's word for it, once there is an engine. (Before it has read the card there is no menu.)
    host::base() != 0 && unsafe { *(host::at(CARD) as *const u32) } & 2 == 0
}
/// The button that confirms in menus, and the one that goes back.
pub fn confirm() -> u32 {
    if circle_confirms() { button::CIRCLE } else { button::CROSS }
}
pub fn back() -> u32 {
    if circle_confirms() { button::CROSS } else { button::CIRCLE }
}
/// The keys of menus and what they press in this copy's.
fn in_menus() -> impl Iterator<Item = (keys::Input, u32)> {
    let as_here = |b| match b {
        button::CROSS => confirm(),
        button::CIRCLE => back(),
        b => b,
    };
    IN_MENUS.iter().map(move |(k, b)| (*k, as_here(*b)))
}
/// What the player had in hand last.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Hand {
    Keys,
    PlayStation,
    Xbox,
}
static HAND: AtomicU32 = AtomicU32::new(0);
pub fn hand() -> Hand {
    match HAND.load(Relaxed) {
        1 => Hand::Keys,
        2 => Hand::Xbox,
        // (Lists of steps press the console's own buttons.)
        _ => Hand::PlayStation,
    }
}
/// Buttons of the console's that count as pressed for one look each, one after another, with a look between them where nothing is (a click on their sign; the
/// way to a row). Only the last one is heard.
static TAPS: Mutex<(VecDeque<u32>, bool)> = Mutex::new((VecDeque::new(), false));
pub fn tap(buttons: &[u32]) {
    TAPS.lock().unwrap().0.extend(buttons);
}
/// Whether some are still to come.
pub fn taps() -> bool {
    !TAPS.lock().unwrap().0.is_empty()
}
fn and_taps(mut s: Stand) -> Stand {
    if s.buttons & (button::UP | button::DOWN) != 0 || (s.sticks[1] as i32 - 128).abs() > 70 {
        crate::pointer::let_go();
    }
    let mut t = TAPS.lock().unwrap();
    let b = if t.1 { None } else { t.0.pop_front() };
    if b.is_some() || t.1 {
        crate::sounds::QUIET.store(!t.0.is_empty(), Relaxed);
    }
    t.1 = b.is_some();
    let b = b.unwrap_or(0);
    s.buttons |= b;
    // (The game reads how far the triggers are in, menus too.)
    for (i, bit) in [button::L2, button::R2].into_iter().enumerate() {
        if b & bit != 0 {
            s.triggers[i] = 255;
        }
    }
    s
}
/// Whose signs are shown: what is in hand, or what the player wants always.
static SIGNS: AtomicU32 = AtomicU32::new(0);
pub fn show_always(whose: &str) {
    SIGNS.store(match whose { "keyboard" => 1, "xbox" => 2, "playstation" => 3, _ => 0 }, Relaxed);
    name_buttons();
}
/// The controller used last: 4 and 5 for the PS4's and the PS5's, else 0.
static KIND: AtomicU8 = AtomicU8::new(0);
/// On the page of the controls its buttons have the names of those whose signs are shown.
fn name_buttons() {
    let kind = KIND.load(Relaxed);
    config::caps::CONTROLLER.store(match SIGNS.load(Relaxed) { 2 => 0, 3 if kind == 0 => 5, _ => kind }, Relaxed);
}
pub fn shown() -> Hand {
    match SIGNS.load(Relaxed) {
        1 => Hand::Keys,
        2 => Hand::Xbox,
        3 => Hand::PlayStation,
        _ => hand(),
    }
}
/// The key that presses one of the console's buttons, as it is written on its cap: in menus theirs, else the first of the player's own.
pub fn key_for(b: u32, menu: bool) -> Option<String> {
    if menu && let Some(m) = in_menus().find(|m| m.1 == b) {
        return Some(config::caps::cap(&keys::Bound { with: 0, input: m.0 }));
    }
    let l = layout();
    let n = CONTROLS.iter().position(|c| c.does == Does::Button(b))?;
    Some(l.keys[n].first().map_or("-".into(), config::caps::cap))
}
/// The four keys for moving, on one cap.
pub fn moving() -> String {
    let l = layout();
    let one = |n: usize| l.keys[n].first().map(config::caps::cap).unwrap_or_default();
    // (Forward, left, back, right: as they lie under the hand.)
    let four = [0, 2, 1, 3].map(one);
    if four.iter().all(|k| k.chars().count() == 1) { four.concat() } else { config::texts::say("Move").into() }
}
/// A page of the settings waits for a key, or for a controller's button: the next one is its, and nobody else hears it.
#[derive(Clone, PartialEq, Debug)]
enum Catch {
    Off,
    Key,
    Pad,
    /// Its name, as the settings have it; nothing: Escape, which sets nothing.
    Got(String),
}
static CATCH: Mutex<Catch> = Mutex::new(Catch::Off);
/// Waits for one (`pad`: a controller's), or no longer.
pub fn catch(pad: Option<bool>) {
    *CATCH.lock().unwrap() = match pad {
        None => Catch::Off,
        Some(false) => Catch::Key,
        Some(true) => Catch::Pad,
    };
}
/// Whether one is waited for.
pub fn waits() -> bool {
    matches!(*CATCH.lock().unwrap(), Catch::Key | Catch::Pad)
}
/// What was pressed, once.
pub fn caught() -> Option<String> {
    let mut c = CATCH.lock().unwrap();
    match std::mem::replace(&mut *c, Catch::Off) {
        Catch::Got(n) => Some(n),
        other => {
            *c = other;
            None
        }
    }
}
/// One was pressed: whether somebody waited for it.
fn waited(pad: bool, name: impl FnOnce() -> Option<String>) -> bool {
    let mut c = CATCH.lock().unwrap();
    if *c != if pad { Catch::Pad } else { Catch::Key } {
        return false;
    }
    if let Some(n) = name() {
        *c = Catch::Got(n);
    }
    true
}

/// The settings of all this, as they are now.
struct Layout {
    keys: Vec<Vec<Bound>>,
    /// What each of a controller's buttons does (by its number in `keys::PAD`): the console's buttons it presses.
    pad: [u32; keys::PAD.len()],
}
static LAYOUT: RwLock<Option<(u32, Arc<Layout>)>> = RwLock::new(None);
fn layout() -> Arc<Layout> {
    let s = crate::settings::get();
    let changes = s.changes();
    if let Some((of, l)) = LAYOUT.read().unwrap().as_ref()
        && *of == changes
    {
        return l.clone();
    }
    let keys = CONTROLS.iter().map(|c| keys::bound(&s.get(&format!("keys.{}", c.name))).unwrap_or_default()).collect();
    let mut pad = [0; keys::PAD.len()];
    for c in &CONTROLS {
        if let Does::Button(bit) = c.does {
            keys::pad(&s.get(&format!("controller.{}", c.name))).unwrap_or_default().into_iter().for_each(|b| pad[b as usize] |= bit);
        }
    }
    let l = Arc::new(Layout { keys, pad });
    *LAYOUT.write().unwrap() = Some((changes, l.clone()));
    l
}

/// Keyboard and mouse as the window tells them; never in test runs (their lists press keys by `key`, the same way).
static HELD: Mutex<Held> = Mutex::new(Held::NOTHING);
/// Whether a menu was open at the last look, and the keys held when that changed: they count again once they have been let go. (Escape, which opened
/// a menu, is not to close it at once.)
static MENU: Mutex<(bool, Vec<u16>)> = Mutex::new((false, Vec::new()));
/// A key went down or up, by its place (USB's number, as SDL tells it).
pub fn key(place: u32, down: bool) {
    let name = || match place {
        41 => Some(String::new()),
        225 | 229 => Some("Shift".into()),
        224 | 228 => Some("Ctrl".into()),
        226 | 230 => Some("Alt".into()),
        _ => keys::key_name(place as u16),
    };
    if down {
        HAND.store(1, Relaxed);
        // (Escape sets nothing, also where a controller's button is waited for.)
        if waited(false, name) || place == 41 && waited(true, || Some(String::new())) {
            return;
        }
    }
    HELD.lock().unwrap().key(place as u16, down);
}
/// A button of the mouse went down or up, as SDL numbers them (1 left, 2 middle, 3 right, 4 and 5 at the side).
pub fn mouse_button(number: u8, down: bool) {
    let number = match number { 2 => 3, 3 => 2, n => n };
    if down {
        HAND.store(1, Relaxed);
        if waited(false, || Some(format!("Mouse{number}"))) {
            return;
        }
    }
    HELD.lock().unwrap().button(number, down);
}
/// The wheel was turned.
pub fn wheel(up: bool) {
    HAND.store(1, Relaxed);
    if !waited(false, || Some(if up { "WheelUp" } else { "WheelDown" }.into())) {
        HELD.lock().unwrap().wheel(up);
    }
}
/// The window lost the keyboard: nothing stays held.
pub fn let_all_go() {
    *HELD.lock().unwrap() = Held::NOTHING;
}
/// The keyboard and the mouse's buttons, added to a controller's stand (or to none).
fn with_keyboard(mut s: Stand, look: &Look, layout: &Layout, menu: bool) -> Stand {
    let pressed = look.pressed(&layout.keys);
    let (mut x, mut y) = (0i8, 0i8);
    for (n, c) in CONTROLS.iter().enumerate().filter(|(n, _)| pressed >> n & 1 != 0) {
        // (In a menu its own keys go first: Escape is back there, not another pause.)
        if menu && layout.keys[n].iter().any(|b| IN_MENUS.iter().any(|m| m.0 == b.input) && look.has(b.input)) {
            continue;
        }
        match c.does {
            Does::Button(bit) => s.buttons |= bit,
            Does::Stick(a, b) => (x, y) = (x + a, y + b),
        }
    }
    if menu {
        in_menus().filter(|(k, _)| look.has(*k)).for_each(|(_, bit)| s.buttons |= bit);
    }
    // (The triggers go all the way with their buttons: the game reads how far they are in.)
    for (i, bit) in [0x100, 0x200].into_iter().enumerate() {
        if s.buttons & bit != 0 {
            s.triggers[i] = s.triggers[i].max(255);
        }
    }
    let (x, y) = (x.signum(), y.signum());
    if x != 0 || y != 0 {
        // (Diagonals as far as the stick goes in one direction, as a controller's stick reaches its rim.)
        let n = if x != 0 && y != 0 { std::f32::consts::FRAC_1_SQRT_2 } else { 1.0 };
        let to = |v: i8| (128.0 + v as f32 * n * 127.5).clamp(0.0, 255.0) as u8;
        (s.sticks[0], s.sticks[1]) = (to(x), to(y));
    }
    s
}
/// The same for what is held now.
fn and_keyboard(s: Stand) -> Stand {
    let mut look = HELD.lock().unwrap().look();
    let menu = crate::menus::at_hand();
    {
        let mut m = MENU.lock().unwrap();
        if m.0 != menu {
            *m = (menu, IN_MENUS.iter().filter_map(|k| if let keys::Input::Key(n) = k.0 { Some(n) } else { None }).filter(|k| look.has(keys::Input::Key(*k))).collect());
        }
        m.1.retain(|k| look.has(keys::Input::Key(*k)));
        m.1.iter().for_each(|k| look.without(*k));
    }
    with_keyboard(s, &look, &layout(), menu)
}
/// The stand of the controller the player has in hand, with the keyboard and mouse.
fn devices() -> Stand {
    and_keyboard(controller())
}
/// The stand of the controller the player has in hand.
fn controller() -> Stand {
    sdl::read_pads();
    let mut l = PADS.write().unwrap();
    let new = std::mem::take(&mut l.new);
    let stands: Vec<(u32, sdl::Stand)> = l
        .all
        .iter()
        .map(|p| {
            let mut s = p.stand();
            // (Pressed and let go since the last look: held for this one.)
            new.iter().filter(|n| n.0 == p.id).for_each(|n| s.buttons |= 1 << n.1);
            (p.id, s)
        })
        .collect();
    let used = |s: &sdl::Stand| s.buttons != 0 || s.fingers[0].is_some() || s.axes.iter().any(|a| (*a as i32).abs() > 12_000);
    if let Some((id, _)) = stands.iter().find(|(id, s)| *id != l.last && used(s)).filter(|_| !stands.iter().any(|(id, s)| *id == l.last && used(s))) {
        l.last = *id;
    }
    if stands.iter().any(|(_, s)| used(s)) {
        let kind = l.all.iter().find(|p| p.id == l.last).map(|p| p.kind);
        let whose = match kind { Some(sdl::Kind::Ps4) => 4, Some(sdl::Kind::Ps5) => 5, _ => 0 };
        HAND.store(if whose != 0 { 0 } else { 2 }, Relaxed);
        if KIND.swap(whose, Relaxed) != whose {
            name_buttons();
        }
    }
    // (A trigger far in counts as pressed for whoever waits for a button.)
    if let Some(n) = stands.iter().find_map(|(_, s)| [4, 5].into_iter().find(|a| s.axes[*a] > 20_000)) {
        waited(true, || Some(keys::PAD[BUTTONS + n - 4].into()));
    }
    let Some((_, s)) = stands.iter().find(|s| s.0 == l.last).or(stands.first()) else { return Stand::REST };
    from_sdl(s, &layout())
}
/// How far each stick has to go before it counts, left and right, in hundredths of its way: the player's choice. (From another port of the author's, a965ec4, whose engine takes both sticks the same way.)
static DEAD: [AtomicU8; 2] = [AtomicU8::new(OWN[0].0), AtomicU8::new(OWN[1].0)];
/// The game's own, as the player reads it and as it is. What goes by the left one begins at the 13 of 127 that the PS4's controller says (0x2a4f50; `scePadGetControllerInformation`). The camera takes the right
/// one past that (0x2a9bb0) and has a place of its own to begin at, 0.13 of the way both sideways and up (+0x228 and +0x238 of its rig, which 0x171410 is given; read in play 2027-01-02).
const OWN: [(u8, f32); 2] = [(10, 13.0 / 127.0), (13, 0.13)];
/// Off is this much: what a stick at rest says is 128, half a step beside the middle.
const REST: f32 = 0.01;
/// The player's choice, in hundredths.
pub fn dead_zones(hundredths: [u32; 2]) {
    (0..2).for_each(|i| DEAD[i].store(hundredths[i].min(90) as u8, Relaxed));
}
/// A stick (0 the left, 1 the right) from the edge of what counts for nothing on: how far past it, of 1.
fn past(far: f32, which: usize) -> Option<f32> {
    let dead = (DEAD[which].load(Relaxed) as f32 / 100.0).max(REST);
    (far > dead).then(|| (far - dead) / (1.0 - dead))
}
/// A stick as the game is told it. It keeps its own dead zones, and the stick's way is laid out anew around them: where the player's ends, the game's does. With the game's own nothing is touched.
fn told(x: f32, y: f32, which: usize) -> [f32; 2] {
    let ((own, begins), far) = (OWN[which], x.hypot(y));
    if DEAD[which].load(Relaxed) == own {
        return [x, y];
    }
    past(far, which).map_or([0.0; 2], |p| [x, y].map(|v| v / far * (begins + p * (1.0 - begins))))
}
/// A controller's two sticks as the game's bytes.
fn sticks(axes: [i16; 4]) -> [u8; 4] {
    let one = |which: usize| {
        let [x, y] = [0, 1].map(|i| axes[which * 2 + i]);
        if DEAD[which].load(Relaxed) == OWN[which].0 { [x, y] } else { told(x as f32 / 32767.0, y as f32 / 32767.0, which).map(|v| (v * 32767.0).round() as i16) }
    };
    let ([a, b], [c, d]) = (one(0), one(1));
    [a, b, c, d].map(|v| ((v as i32 + 32768) >> 8) as u8)
}
fn from_sdl(s: &sdl::Stand, layout: &Layout) -> Stand {
    let mut buttons = (0..BUTTONS).filter(|b| s.buttons >> b & 1 != 0).fold(0, |a, b| a | layout.pad[b]);
    let trigger = |v: i16| (v.max(0) >> 7) as u8;
    // (A trigger clicks a little way in. The game's triggers are read by how far they are in: a trigger that does what one of those does hands that on, a
    // button that does presses it all the way.)
    let mut triggers = [0u8; 2];
    for (i, bit) in [0x100, 0x200].into_iter().enumerate() {
        if buttons & bit != 0 {
            triggers[i] = 255;
        }
    }
    for (n, far) in [trigger(s.axes[4]), trigger(s.axes[5])].into_iter().enumerate() {
        let does = layout.pad[BUTTONS + n];
        for (i, bit) in [0x100, 0x200].into_iter().enumerate() {
            if does & bit != 0 {
                triggers[i] = triggers[i].max(far);
            }
        }
        if far > 30 {
            buttons |= does;
        }
    }
    let finger = |f: Option<(f32, f32)>| f.map(|(x, y)| ((x.clamp(0.0, 1.0) * (TOUCH[0] - 1) as f32) as u16, (y.clamp(0.0, 1.0) * (TOUCH[1] - 1) as f32) as u16));
    Stand {
        buttons,
        sticks: sticks(std::array::from_fn(|i| s.axes[i])),
        triggers,
        fingers: s.fingers.map(finger),
        turning: s.turning.unwrap_or_default(),
        pushed: s.pushed.map_or(Stand::REST.pushed, |p| p.map(|v| v / 9.806_65)),
    }
}

/// How a controller is held in space: its axes (right, up from its face, towards the player) in the room's, as x, y, z, w. The console's library works that out
/// from how fast it turns, about its own axes, and from where the earth pulls: which way is up is right in the long run, the heading is only what it turned.
#[derive(Clone, Copy)]
struct Held3 {
    q: [f32; 4],
    last: Option<std::time::Instant>,
}
static IN_SPACE: Mutex<Held3> = Mutex::new(Held3 { q: [0.0, 0.0, 0.0, 1.0], last: None });
/// Both turns, the second one first.
fn and(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    [
        a[3] * b[0] + a[0] * b[3] + a[1] * b[2] - a[2] * b[1],
        a[3] * b[1] - a[0] * b[2] + a[1] * b[3] + a[2] * b[0],
        a[3] * b[2] + a[0] * b[1] - a[1] * b[0] + a[2] * b[3],
        a[3] * b[3] - a[0] * b[0] - a[1] * b[1] - a[2] * b[2],
    ]
}
/// A turn about an axis, by its length in radians.
fn about(v: [f32; 3]) -> [f32; 4] {
    let l = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    let k = if l > 1e-9 { (l * 0.5).sin() / l } else { 0.5 };
    [v[0] * k, v[1] * k, v[2] * k, (l * 0.5).cos()]
}
fn turned(q: [f32; 4], v: [f32; 3]) -> [f32; 3] {
    let r = and(and(q, [v[0], v[1], v[2], 0.0]), [-q[0], -q[1], -q[2], q[3]]);
    [r[0], r[1], r[2]]
}
/// So many seconds on: `turning` in radians a second about its own axes, `pushed` in times the earth's pull along them.
fn held_after(q: [f32; 4], turning: [f32; 3], pushed: [f32; 3], seconds: f32) -> [f32; 4] {
    let mut q = and(q, about(turning.map(|x| x * seconds)));
    // (Only while the hand doesn't push it about much itself; half of what is wrong goes in half a second.)
    let g = pushed.iter().map(|x| x * x).sum::<f32>().sqrt();
    if (0.8..1.2).contains(&g) {
        let up = turned(q, pushed.map(|x| x / g));
        // (What turns that up to the room's: about up x (0, 1, 0). Held upside down there is no such axis: any one level.)
        let axis = [-up[2], 0.0, up[0]];
        let l = axis[0].hypot(axis[2]);
        let (axis, angle) = if l > 1e-6 { (axis.map(|x| x / l), l.atan2(up[1])) } else { ([1.0, 0.0, 0.0], if up[1] > 0.0 { 0.0 } else { std::f32::consts::PI }) };
        let part = 1.0 - (-seconds / 0.7).exp();
        q = and(about(axis.map(|x| x * angle * part)), q);
    }
    let l = q.iter().map(|x| x * x).sum::<f32>().sqrt();
    q.map(|x| x / l)
}
/// The same for the controller that plays, at each look the game takes.
fn in_space(n: &Stand) -> [f32; 4] {
    let mut h = IN_SPACE.lock().unwrap();
    let now = std::time::Instant::now();
    // (One without such sensors, and the keyboard: `held.rs`. Keys and mouse in hand count, whatever lies beside them: until 2026-12-26 the mouse couldn't aim a graffiti while a controller with
    // sensors was connected. Found by another port of the author's.)
    if hand() == Hand::Keys || n.turning == Stand::REST.turning && n.pushed == Stand::REST.pushed {
        *h = Held3 { q: [0.0, 0.0, 0.0, 1.0], last: None };
        return crate::held::stands(n.sticks);
    }
    if let Some(l) = h.last.replace(now) {
        h.q = held_after(h.q, n.turning, n.pushed, (now - l).as_secs_f32().min(0.1));
    }
    h.q
}

/// The console's record of a controller's state.
#[repr(C)]
struct State {
    buttons: u32,
    sticks: [u8; 4],
    triggers: [u8; 2],
    _a: [u8; 2],
    turned: [f32; 4],
    pushed: [f32; 3],
    turning: [f32; 3],
    touches: [u32; 6],
    connected: u8,
    _b: [u8; 3],
    time: u64,
    _more: [u8; 16],
    count: u8,
    _c: [u8; 15],
}
const _: () = assert!(std::mem::offset_of!(State, touches) == 0x34 && std::mem::offset_of!(State, connected) == 0x4c && std::mem::offset_of!(State, count) == 0x68 && std::mem::size_of::<State>() == 0x78);
/// And of what it is.
#[repr(C)]
struct About {
    dots: f32,
    touch: [u16; 2],
    dead: [u8; 2],
    connection: u8,
    count: u8,
    connected: u8,
    _a: [u8; 3],
    class: i32,
    _b: [u8; 8],
}

// SAFETY, for all of these: the engine's own records.
for_game! {
    fn scePadOpen(_user: i32, _kind: i32, _number: i32, _more: usize) -> i32 {
        1
    }
    fn scePadReadState(_pad: i32, to: *mut State) -> i32 {
        let n = if BY_SCRIPT.load(Relaxed) || crate::window::TEST.load(Relaxed) { and_keyboard(*NOW.lock().unwrap()) } else { devices() };
        let mut n = and_taps(n);
        crate::hand::thumb(&mut n);
        let n = crate::pages::hands(n);
        let time = clib::time::running().as_micros() as u64;
        unsafe {
            let touch = |i: usize| n.fingers[i].map_or([0; 2], |(x, y)| [x as u32 | (y as u32) << 16, i as u32 + 1]);
            let touches = [n.fingers.iter().flatten().count() as u32, 0, touch(0)[0], touch(0)[1], touch(1)[0], touch(1)[1]];
            to.write_unaligned(State { buttons: n.buttons, sticks: n.sticks, triggers: n.triggers, _a: [0; 2], turned: in_space(&n), pushed: n.pushed, turning: n.turning, touches, connected: 1, _b: [0; 3], time, _more: [0; 16], count: 1, _c: [0; 15] });
        }
        0
    }
    fn scePadGetControllerInformation(_pad: i32, to: *mut About) -> i32 {
        unsafe { to.write_unaligned(About { dots: 44.86, touch: TOUCH, dead: [13, 13], connection: 0, count: 1, connected: 1, _a: [0; 3], class: 0, _b: [0; 8] }) };
        0
    }
    /// The large motor and the small one.
    fn scePadSetVibration(_pad: i32, how: *const [u8; 2]) -> i32 {
        let how = unsafe { *how };
        let mut l = PADS.write().unwrap();
        // (The game says it again and again; the motors go on for a while by themselves.)
        if how != [0; 2] || l.motors != [0; 2] {
            l.motors = how;
            if let Some(p) = l.all.iter().find(|p| p.id == l.last) {
                p.rumble(how[0], how[1]);
            }
        }
        0
    }
    fn scePadSetLightBar(_pad: i32, color: *const [u8; 4]) -> i32 {
        let [r, g, b, _] = unsafe { *color };
        let mut l = PADS.write().unwrap();
        if l.light != Some([r, g, b]) {
            l.light = Some([r, g, b]);
            l.all.iter().for_each(|p| p.light([r, g, b]));
        }
        0
    }
    fn fine() -> i32 {
        0
    }
}
crate::system! {
    scePadOpen, scePadReadState, scePadGetControllerInformation, scePadSetVibration, scePadSetLightBar,
    scePadInit = fine as *const () as usize,
    scePadClose = fine as *const () as usize,
}

#[cfg(test)]
mod tests {
    use super::*;
    fn as_it_comes() -> Layout {
        let keys = CONTROLS.iter().map(|c| keys::bound(c.keys).unwrap()).collect();
        let mut pad = [0; keys::PAD.len()];
        for c in &CONTROLS {
            if let Does::Button(bit) = c.does {
                keys::pad(c.pad).unwrap().into_iter().for_each(|b| pad[b as usize] |= bit);
            }
        }
        Layout { keys, pad }
    }
    fn look(keys: &[u16], mouse: &[u8]) -> Look {
        let mut h = Held::NOTHING;
        keys.iter().for_each(|k| h.key(*k, true));
        mouse.iter().for_each(|b| h.button(*b, true));
        h.look()
    }
    #[test]
    fn a_controller_in_space() {
        let level = [0.0, 0.0, 0.0, 1.0];
        let near = |a: [f32; 4], b: [f32; 4]| (a.iter().zip(b).map(|(x, y)| x * y).sum::<f32>().abs() - 1.0).abs() < 1e-3;
        // Turned to the left for a quarter of a turn, level: the pull stays along its own up, and nothing is put right.
        let quarter = std::f32::consts::FRAC_PI_2;
        let mut q = level;
        for _ in 0..100 {
            q = held_after(q, [0.0, quarter, 0.0], [0.0, 1.0, 0.0], 0.01);
        }
        assert!(near(q, about([0.0, quarter, 0.0])), "{q:?}");
        // Its far edge lifted by half a radian, within half a second, with the pull going along: right at once.
        let mut q = level;
        for i in 0..50 {
            let a = (i + 1) as f32 * 0.01;
            q = held_after(q, [1.0, 0.0, 0.0], [0.0, a.cos(), -a.sin()], 0.01);
        }
        assert!(near(q, about([0.5, 0.0, 0.0])), "{q:?}");
        // Picked up tilted: after a few seconds it is known.
        let mut q = level;
        for _ in 0..500 {
            q = held_after(q, [0.0; 3], [0.0, 0.6f32.cos(), -0.6f32.sin()], 0.01);
        }
        assert!(near(q, about([0.6, 0.0, 0.0])), "{q:?}");
        // Upside down is held so too.
        let mut q = level;
        for _ in 0..1000 {
            q = held_after(q, [0.0; 3], [0.0, -1.0, 0.0], 0.01);
        }
        assert!(turned(q, [0.0, -1.0, 0.0])[1] > 0.999, "{q:?}");
    }
    #[test]
    fn a_stick_that_hardly_moves_counts_for_nothing() {
        // (As the game has it: handed on as it is.)
        for (x, y) in [(0.03, 0.0), (0.2, -0.5), (1.0, 1.0)] {
            assert_eq!([told(x, y, 0), told(x, y, 1)], [[x, y]; 2]);
        }
        assert_eq!(sticks([0, -32768, 900, 32767]), [128, 0, 131, 255]);
        dead_zones([20, 30]);
        assert_eq!([told(0.14, 0.14, 0), told(0.2, -0.2, 1)], [[0.0; 2]; 2]);
        assert_eq!(sticks([4000, -4000, 6000, 6000]), [128; 4]);
        assert_eq!(sticks([-32768, 0, 0, 32767]), [0, 128, 128, 255]);
        // (Where the player's ends the game's does, and all the way is all the way.)
        for (which, dead) in [(0, 0.2), (1, 0.3)] {
            let (begins, [x, y]) = (OWN[which].1, told(dead + 0.001, 0.0, which));
            assert!(x > begins && x < begins + 0.002 && y == 0.0);
            assert!((told(0.0, -1.0, which)[1] + 1.0).abs() < 1e-6);
        }
        // (Off: what a stick at rest says still counts for nothing, the lightest push begins where the game does.)
        dead_zones([0, 0]);
        for which in 0..2 {
            assert_eq!([told(0.5 / 127.5, -0.5 / 127.5, which), told(0.0, 0.0, which)], [[0.0; 2]; 2]);
            assert!(told(0.02, 0.0, which)[0] > OWN[which].1);
        }
        dead_zones(OWN.map(|o| o.0 as u32));
    }
    #[test]
    fn keys_and_mouse_buttons_press_the_controllers_buttons() {
        let l = as_it_comes();
        let s = with_keyboard(Stand::REST, &look(&[44, 26, 7], &[2]), &l, false);
        assert_eq!(s.buttons, 0x4000 | 0x100);
        assert_eq!(s.triggers, [255, 0]);
        // (W and D: up and right, as far as the stick reaches its rim.)
        assert_eq!((s.sticks[0], s.sticks[1]), (218, 37));
        let s = with_keyboard(Stand::REST, &look(&[22], &[1]), &l, false);
        assert_eq!((s.buttons, s.triggers), (0x200, [0, 255]));
        assert_eq!((s.sticks[0], s.sticks[1]), (128, 255));
        let s = with_keyboard(Stand::REST, &look(&[], &[]), &l, false);
        assert_eq!((s.buttons, s.sticks), (0, [128; 4]));
        // Running and shooting with the left hand's Shift held.
        assert_eq!(with_keyboard(Stand::REST, &look(&[225, 26], &[1]), &l, false).buttons, 0x2000 | 0x200);
    }
    #[test]
    fn menus_have_keys_of_their_own() {
        let l = as_it_comes();
        let press = |k: u16, menu: bool| with_keyboard(Stand::REST, &look(&[k], &[]), &l, menu).buttons;
        // Enter confirms, Escape goes back; in play Escape pauses and Enter does nothing.
        assert_eq!((press(40, true), press(41, true), press(42, true)), (0x4000, 0x2000, 0x2000));
        assert_eq!((press(40, false), press(41, false), press(42, false)), (0, 0x8, 0));
        assert_eq!((press(82, true), press(81, true), press(44, true)), (0x10, 0x40, 0x4000));
        // The mouse: left confirms, right goes back, whatever they do in play; the pages beside with Q and E.
        let click = |b: u8, menu: bool| with_keyboard(Stand::REST, &look(&[], &[b]), &l, menu).buttons;
        assert_eq!((click(1, true), click(2, true), click(1, false), click(2, false)), (0x4000, 0x2000, 0x200, 0x100));
        assert_eq!((press(20, true), press(8, true), press(58, true)), (0x100, 0x200, 0x1000));
    }
    #[test]
    fn a_controllers_buttons_do_what_they_did() {
        // (In SDL's order: the console's own buttons at the same places, the touchpad also on Back.)
        let was = [0x4000, 0x2000, 0x8000, 0x1000, 0x10_0000, 0, 0x8, 0x2, 0x4, 0x400, 0x800, 0x10, 0x40, 0x80, 0x20, 0, 0, 0, 0, 0, 0x10_0000, 0x100, 0x200];
        assert_eq!(as_it_comes().pad, was);
        assert_eq!(CONTROLS.iter().filter(|c| CONTROLS.iter().filter(|o| o.name == c.name).count() > 1).count(), 0);
        // The left button as a trigger: all the way in; a trigger as a button: a little way in is enough.
        let mut l = as_it_comes();
        (l.pad[9], l.pad[21]) = (0x100, 0x400);
        let mut s = sdl::Stand { buttons: 1 << 9, axes: [0; 6], ..Default::default() };
        let r = from_sdl(&s, &l);
        assert_eq!((r.buttons, r.triggers), (0x100, [255, 0]));
        (s.buttons, s.axes[4], s.axes[5]) = (0, 8000, 32767);
        let r = from_sdl(&s, &l);
        assert_eq!((r.buttons, r.triggers), (0x400 | 0x200, [0, 255]));
    }
}
