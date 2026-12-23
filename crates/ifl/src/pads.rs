//! Controllers, as the engine asks for them. There is always one: on a PC the keyboard and mouse are there even when no controller is.

use crate::say;
use host::for_game;
use std::sync::atomic::{AtomicBool, Ordering::*};
use std::sync::{Mutex, RwLock};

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
/// What a list of steps does (`script`): then that counts, and nothing else.
pub static NOW: Mutex<Stand> = Mutex::new(Stand::REST);
pub static BY_SCRIPT: AtomicBool = AtomicBool::new(false);
/// How wide and high the touchpad is, in its steps.
const TOUCH: [u16; 2] = [1920, 942];

/// Button bits of the PS4's controller, in the order SDL has them (`sdl::Stand`).
const BITS: [u32; 21] = [0x4000, 0x2000, 0x8000, 0x1000, 0x10_0000, 0, 0x8, 0x2, 0x4, 0x400, 0x800, 0x10, 0x40, 0x80, 0x20, 0, 0, 0, 0, 0, 0x10_0000];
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
        sdl::Event::PadButton { pad, button } if button < 21 => PADS.write().unwrap().new.push((pad, button)),
        _ => {}
    }
}
/// Keys, by their place (USB's numbers, as SDL tells them), and the mouse's buttons (bit n for button n), as the window tells them; never
/// in test runs: those held, and those that went down since the game last looked. It looks once a frame, and a quick click can be over by
/// then: it counts as held for that one look.
#[derive(Clone, Default)]
struct Held {
    keys: Vec<u32>,
    mouse: u8,
    new_keys: Vec<u32>,
    new_mouse: u8,
}
static HELD: Mutex<Held> = Mutex::new(Held { keys: Vec::new(), mouse: 0, new_keys: Vec::new(), new_mouse: 0 });
impl Held {
    fn key(&mut self, code: u32, down: bool) {
        self.keys.retain(|k| *k != code);
        if down {
            self.keys.push(code);
            self.new_keys.push(code);
        }
    }
    fn button(&mut self, number: u8, down: bool) {
        match (number, down) {
            (8.., _) => {}
            (n, true) => (self.mouse, self.new_mouse) = (self.mouse | 1 << n, self.new_mouse | 1 << n),
            (n, false) => self.mouse &= !(1 << n),
        }
    }
    /// What is to count for the look the game takes now.
    fn look(&mut self) -> (Vec<u32>, u8) {
        let mut keys = std::mem::take(&mut self.new_keys);
        keys.extend(&self.keys);
        (keys, self.mouse | std::mem::take(&mut self.new_mouse))
    }
}
/// A key went down or up.
pub fn key(code: u32, down: bool) {
    HELD.lock().unwrap().key(code, down);
}
/// A button of the mouse went down or up (1 left, 2 middle, 3 right).
pub fn mouse_button(number: u8, down: bool) {
    HELD.lock().unwrap().button(number, down);
}
/// The window lost the keyboard: nothing stays held.
pub fn let_all_go() {
    *HELD.lock().unwrap() = Held::default();
}
/// The keyboard's buttons in the usual layout of PC games of this kind (to become changeable in the game's options): Space jumps,
/// Shift is circle (light speed), F melee, T triangle, Q L1 (the stasis blast), R R1 (the heavy attack), E the touchpad (draining), Escape
/// the options, the arrows the directional buttons, and in menus Enter confirms (cross) and Backspace goes back (circle). W, A, S and D
/// are the left stick; the mouse's right button aims (L2), its left is the main attack (R2), its middle one the heavy one, and the mouse
/// itself turns the camera (`mouse.rs`).
const KEYS: [(u32, u32); 14] = [
    (40, 0x4000),
    (42, 0x2000),
    (44, 0x4000),
    (225, 0x2000),
    (9, 0x8000),
    (23, 0x1000),
    (20, 0x400),
    (21, 0x800),
    (8, 0x10_0000),
    (41, 0x8),
    (82, 0x10),
    (79, 0x20),
    (81, 0x40),
    (80, 0x80),
];
/// The keyboard and the mouse's buttons, added to a controller's stand (or to none).
fn with_keyboard(mut s: Stand, keys: &[u32], mouse: u8) -> Stand {
    for (code, bit) in KEYS {
        if keys.contains(&code) {
            s.buttons |= bit;
        }
    }
    if mouse & 1 << 3 != 0 {
        s.buttons |= 0x100;
    }
    if mouse & 1 << 1 != 0 {
        s.buttons |= 0x200;
    }
    if mouse & 1 << 2 != 0 {
        s.buttons |= 0x800;
    }
    // (The triggers go all the way with their buttons: the game reads how far they are in.)
    for (i, bit) in [0x100, 0x200].into_iter().enumerate() {
        if s.buttons & bit != 0 {
            s.triggers[i] = s.triggers[i].max(255);
        }
    }
    let held = |c: u32| keys.contains(&c) as i32;
    let (x, y) = (held(7) - held(4), held(22) - held(26));
    if x != 0 || y != 0 {
        // (Diagonals as far as the stick goes in one direction, as a controller's stick reaches its rim.)
        let n = if x != 0 && y != 0 { std::f32::consts::FRAC_1_SQRT_2 } else { 1.0 };
        let to = |v: i32| (128.0 + v as f32 * n * 127.5).clamp(0.0, 255.0) as u8;
        (s.sticks[0], s.sticks[1]) = (to(x), to(y));
    }
    s
}
/// The stand of the controller the player has in hand, with the keyboard and mouse.
fn devices() -> Stand {
    let (keys, mouse) = HELD.lock().unwrap().look();
    with_keyboard(controller(), &keys, mouse)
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
    let Some((_, s)) = stands.iter().find(|s| s.0 == l.last).or(stands.first()) else { return Stand::REST };
    from_sdl(s)
}
fn from_sdl(s: &sdl::Stand) -> Stand {
    let mut buttons = (0..21).filter(|b| s.buttons >> b & 1 != 0).fold(0, |a, b| a | BITS[b]);
    let stick = |v: i16| ((v as i32 + 32768) >> 8) as u8;
    let trigger = |v: i16| (v.max(0) >> 7) as u8;
    let triggers = [trigger(s.axes[4]), trigger(s.axes[5])];
    // (The controller's own buttons for them click a little way in.)
    buttons |= if triggers[0] > 30 { 0x100 } else { 0 } | if triggers[1] > 30 { 0x200 } else { 0 };
    let finger = |f: Option<(f32, f32)>| f.map(|(x, y)| ((x.clamp(0.0, 1.0) * (TOUCH[0] - 1) as f32) as u16, (y.clamp(0.0, 1.0) * (TOUCH[1] - 1) as f32) as u16));
    Stand {
        buttons,
        sticks: std::array::from_fn(|i| stick(s.axes[i])),
        triggers,
        fingers: s.fingers.map(finger),
        turning: s.turning.unwrap_or_default(),
        pushed: s.pushed.map_or(Stand::REST.pushed, |p| p.map(|v| v / 9.806_65)),
    }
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
        let n = if BY_SCRIPT.load(Relaxed) || crate::window::TEST.load(Relaxed) { *NOW.lock().unwrap() } else { devices() };
        let time = clib::time::running().as_micros() as u64;
        unsafe {
            let touch = |i: usize| n.fingers[i].map_or([0; 2], |(x, y)| [x as u32 | (y as u32) << 16, i as u32 + 1]);
            let touches = [n.fingers.iter().flatten().count() as u32, 0, touch(0)[0], touch(0)[1], touch(1)[0], touch(1)[1]];
            to.write_unaligned(State { buttons: n.buttons, sticks: n.sticks, triggers: n.triggers, _a: [0; 2], turned: [0.0, 0.0, 0.0, 1.0], pushed: n.pushed, turning: n.turning, touches, connected: 1, _b: [0; 3], time, _more: [0; 16], count: 1, _c: [0; 15] });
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
    #[test]
    fn keys_and_mouse_buttons_press_the_controllers_buttons() {
        let s = with_keyboard(Stand::REST, &[44, 26, 7], 1 << 3);
        assert_eq!(s.buttons, 0x4000 | 0x100);
        assert_eq!(s.triggers, [255, 0]);
        // (W and D: up and right, as far as the stick reaches its rim.)
        assert_eq!((s.sticks[0], s.sticks[1]), (218, 37));
        let s = with_keyboard(Stand::REST, &[22], 1 << 1);
        assert_eq!((s.buttons, s.triggers), (0x200, [0, 255]));
        assert_eq!((s.sticks[0], s.sticks[1]), (128, 255));
        let s = with_keyboard(Stand::REST, &[], 0);
        assert_eq!((s.buttons, s.sticks), (0, [128; 4]));
    }
    #[test]
    fn a_quick_click_is_seen_once() {
        let mut h = Held::default();
        h.key(44, true);
        h.key(44, false);
        h.button(1, true);
        h.button(1, false);
        h.button(3, true);
        assert_eq!(h.look(), (vec![44], 1 << 1 | 1 << 3));
        assert_eq!(h.look(), (vec![], 1 << 3));
        h.button(3, false);
        assert_eq!(h.look(), (vec![], 0));
    }
}
