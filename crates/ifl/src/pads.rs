//! Controllers, as the engine asks for them. There is always one: on a PC the keyboard and mouse are there even when no controller is.

use host::for_game;
use std::sync::Mutex;

/// How a controller stands.
#[derive(Clone, Copy, Debug)]
pub struct Stand {
    pub buttons: u32,
    /// Left x and y, right x and y: 0 to 255, 128 in the middle, down is more.
    pub sticks: [u8; 4],
    pub triggers: [u8; 2],
}
impl Stand {
    pub const REST: Stand = Stand { buttons: 0, sticks: [128; 4], triggers: [0; 2] };
}
/// What the first player's controller does now. Whoever reads devices (or plays a test) writes it.
pub static NOW: Mutex<Stand> = Mutex::new(Stand::REST);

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
        let n = *NOW.lock().unwrap();
        let time = clib::time::running().as_micros() as u64;
        unsafe {
            to.write_unaligned(State { buttons: n.buttons, sticks: n.sticks, triggers: n.triggers, _a: [0; 2], turned: [0.0, 0.0, 0.0, 1.0], pushed: [0.0; 3], turning: [0.0; 3], touches: [0; 6], connected: 1, _b: [0; 3], time, _more: [0; 16], count: 1, _c: [0; 15] });
        }
        0
    }
    fn scePadGetControllerInformation(_pad: i32, to: *mut About) -> i32 {
        unsafe { to.write_unaligned(About { dots: 44.86, touch: [1920, 942], dead: [13, 13], connection: 0, count: 1, connected: 1, _a: [0; 3], class: 0, _b: [0; 8] }) };
        0
    }
    fn fine() -> i32 {
        0
    }
}
crate::system! {
    scePadOpen, scePadReadState, scePadGetControllerInformation,
    scePadInit = fine as *const () as usize,
    scePadClose = fine as *const () as usize,
    scePadSetLightBar = fine as *const () as usize,
    scePadSetVibration = fine as *const () as usize,
}
