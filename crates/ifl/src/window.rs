//! The port's window: what is shown in it, and what the player does with it. Its events are the program's first thread's work.

use crate::{pads, say};
use draw::images::Held;
use draw::{Card, Show};
use gpu::{IDENTITY, Present, Slots, View, ViewDesc, ViewKind, usage};
use screen::window::Shown;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering::*};
use std::time::{Duration, Instant};

/// For tests: behind all other windows, without a sound, and no device of the player's is looked at.
pub static TEST: AtomicBool = AtomicBool::new(false);
/// No window at all.
pub static NONE: AtomicBool = AtomicBool::new(false);
/// The window has the keyboard.
pub static IN_FRONT: AtomicBool = AtomicBool::new(false);
static WINDOW: OnceLock<sdl::Window> = OnceLock::new();

fn size() -> (u32, u32) {
    WINDOW.get().map_or((0, 0), |w| w.size())
}

/// Loads SDL and opens the window, still hidden. After the card, by the program's first thread.
pub fn open() -> Result<(), String> {
    let (test, none) = (TEST.load(Relaxed), NONE.load(Relaxed));
    if test && none {
        return Ok(());
    }
    let here = std::env::current_exe().ok().and_then(|p| p.parent().map(|p| p.to_path_buf()));
    let version = sdl::load(&here.into_iter().collect::<Vec<_>>())?;
    if test {
        sdl::hint("SDL_WINDOW_ACTIVATE_WHEN_SHOWN", "0");
        sdl::hint("SDL_VIDEO_ALLOW_SCREENSAVER", "1");
    }
    // (What the controller says while another program is in front is for that one.)
    sdl::hint("SDL_JOYSTICK_ALLOW_BACKGROUND_EVENTS", "0");
    sdl::start("inFAMOUS First Light", if none { 0 } else { sdl::VIDEO } | if test { 0 } else { sdl::SOUND | sdl::PADS })?;
    say!("SDL {version}");
    if none {
        return Ok(());
    }
    let w = sdl::Window::new("inFAMOUS First Light", 1920, 1080, test)?;
    let _ = WINDOW.set(w);
    let Some(k) = draw::card() else { return Ok(()) };
    let surface = k.g.surface(w.surface(k.g.instance())?)?;
    let window = screen::Window::new(k.g, surface, size, Present::Wait, false)?;
    *k.window.lock() = Some(Box::new(Frames { window, seen: Vec::new(), told: false }));
    if test {
        sys::window_behind(w.handle());
    }
    w.show();
    if test {
        sys::window_behind(w.handle());
    }
    Ok(())
}

/// Brings finished frames to the window.
struct Frames {
    window: screen::Window,
    /// The game's pictures that are shown, each as the window's program reads it.
    seen: Vec<(u32, Slots, View)>,
    told: bool,
}
impl Frames {
    fn number(&mut self, k: &'static Card, h: &'static Held) -> Result<u32, String> {
        if let Some(s) = self.seen.iter().find(|s| s.0 == h.number) {
            return Ok(s.1.first);
        }
        let d = h.image.desc;
        let v = k.g.view(h.image, &ViewDesc { kind: ViewKind::D2, format: d.format, mip: 0, mips: 1, layer: 0, layers: 1, stencil: false, swizzle: IDENTITY, usage: usage::SAMPLED })?;
        let s = k.g.slots(1)?;
        k.g.put(&[(s.first, &v, false)]);
        // (There are two, shown in turn; another one comes only when the game makes its targets anew.)
        if self.seen.len() >= 4 {
            self.seen.remove(0);
        }
        self.seen.push((h.number, s, v));
        Ok(self.seen.last().unwrap().1.first)
    }
}
impl Show for Frames {
    fn show(&mut self, k: &'static Card, h: &'static Held) {
        let d = h.image.desc;
        let r = self.number(k, h).and_then(|number| self.window.show(&Shown { image: h.image, number, size: (d.width, d.height) }, &screen::Look::default()));
        if let Err(e) = r && !std::mem::replace(&mut self.told, true) {
            say!("the window: {e}");
        }
    }
}

/// The window's events, until `until` says it is over or the player closes it.
pub fn run(until: impl Fn() -> bool) {
    let Some(w) = WINDOW.get().copied() else {
        // (Controllers come and go without a window too.)
        while !until() {
            if TEST.load(Relaxed) {
                std::thread::sleep(Duration::from_millis(50));
            } else if let Some(e) = sdl::next(50) {
                pads::device(e);
            }
        }
        return;
    };
    let test = TEST.load(Relaxed);
    let mut full = false;
    let (mut moved, mut shows) = (Instant::now(), true);
    while !until() {
        let e = sdl::next(50);
        match e {
            Some(sdl::Event::Quit) => {
                say!("the window is closed");
                return;
            }
            Some(sdl::Event::Focus(on)) => {
                IN_FRONT.store(on, Relaxed);
                say!("the window is {}", if on { "in front" } else { "not in front any more" });
                // (While in front, the mouse turns the game's camera: `mouse.rs`. Test runs never take it.)
                if !test {
                    w.relative_mouse(on);
                    if !on {
                        pads::let_all_go();
                    }
                }
            }
            // Alt and Enter, or F11. (USB's numbers for keys.)
            Some(sdl::Event::Key { code, mods, down: true, again: false }) if !test && (code == 68 || code == 40 && mods & 0x300 != 0) => {
                full = !full;
                w.fullscreen(full);
            }
            Some(sdl::Event::Mouse { by, .. }) => {
                moved = Instant::now();
                if !test && IN_FRONT.load(Relaxed) {
                    crate::mouse::moved(by.0 as f64, by.1 as f64);
                }
            }
            Some(sdl::Event::Button { number, down }) => {
                moved = Instant::now();
                if !test {
                    pads::mouse_button(number, down);
                }
            }
            // (The keyboard plays as a controller's buttons: `pads.rs`.)
            Some(sdl::Event::Key { code, down, again: false, .. }) if !test => pads::key(code, down),
            _ => {}
        }
        if let Some(e) = e.filter(|_| !test) {
            pads::device(e);
        }
        // The pointer goes when it rests (and while the mouse looks round, SDL keeps it hidden itself).
        let show = moved.elapsed() < Duration::from_secs(2) && !IN_FRONT.load(Relaxed);
        if show != shows && !test {
            shows = show;
            sdl::cursor(show);
        }
    }
}
