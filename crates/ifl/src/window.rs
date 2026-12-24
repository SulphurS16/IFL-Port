//! The port's window: what is shown in it, and what the player does with it. Its events are the program's first thread's work.

use crate::{pads, say};
use draw::images::Held;
use draw::{Card, Show};
use gpu::{IDENTITY, Present, Slots, View, ViewDesc, ViewKind, usage};
use screen::window::Shown;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::*};
use std::time::{Duration, Instant};

/// For tests: behind all other windows, without a sound, and no device of the player's is looked at.
pub static TEST: AtomicBool = AtomicBool::new(false);
/// No window at all.
pub static NONE: AtomicBool = AtomicBool::new(false);
/// The window has the keyboard.
pub static IN_FRONT: AtomicBool = AtomicBool::new(false);
static WINDOW: OnceLock<sdl::Window> = OnceLock::new();
/// The game stands still while another program is in front (a setting).
pub static HOLD_BEHIND: AtomicBool = AtomicBool::new(false);
/// For tests, whose window is always behind and must not count so: 1 as if it were in front, 2 behind (`front` in a list of steps).
pub static ACTS: AtomicU32 = AtomicU32::new(0);
/// Whether the player has turned to another program.
pub fn behind() -> bool {
    match ACTS.load(Relaxed) {
        1 => false,
        2 => true,
        _ => !TEST.load(Relaxed) && WINDOW.get().is_some() && !IN_FRONT.load(Relaxed),
    }
}
/// Whether the game is to stand still because of that.
pub fn held() -> bool {
    HOLD_BEHIND.load(Relaxed) && behind()
}

/// Pictures a second of the display the window is on, in thousandths (0: not known).
static RATE: AtomicU32 = AtomicU32::new(0);
/// Pictures a second of the display, in thousandths (0: not known yet).
pub fn display_rate() -> u32 {
    RATE.load(Relaxed)
}
/// The most pictures a second the window can show, where frames wait for the display.
pub fn rate() -> Option<f64> {
    WINDOW.get().filter(|_| *MODE.lock().unwrap() == Present::Wait)?;
    Some(RATE.load(Relaxed)).filter(|r| *r > 0).map(|r| r as f64 / 1e3)
}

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
    let sound = if test && !crate::audio::UNHEARD.load(Relaxed) { 0 } else { sdl::SOUND };
    sdl::start("inFAMOUS First Light", if none { 0 } else { sdl::VIDEO } | sound | if test { 0 } else { sdl::PADS })?;
    say!("SDL {version}");
    if none {
        return Ok(());
    }
    let w = sdl::Window::new("inFAMOUS First Light", 1920, 1080, test)?;
    let _ = WINDOW.set(w);
    let Some(k) = draw::card() else { return Ok(()) };
    let surface = k.g.surface(w.surface(k.g.instance())?)?;
    let window = screen::Window::new(k.g, surface, size, Present::Wait, false)?;
    let _ = SHOWS.set(window.shows());
    *k.window.lock() = Some(Box::new(Frames { window, seen: Vec::new(), told: false, last: Instant::now() }));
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
    /// When the last frame was drawn.
    last: Instant,
}
/// When pictures are on the screen. None: there is no window.
pub static SHOWS: std::sync::OnceLock<screen::Shows> = std::sync::OnceLock::new();
/// How frames wait for the display (`shows` in a list of steps, to compare).
pub static MODE: std::sync::Mutex<Present> = std::sync::Mutex::new(Present::Wait);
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
    fn show(&mut self, k: &'static Card, h: &'static Held, of: (u64, u32), after: Duration) {
        let d = h.image.desc;
        self.window.set(*MODE.lock().unwrap(), false, if k.between_on.load(Relaxed) { draw::again::MOST as u32 + 1 } else { 0 });
        // (A picture between two frames has its moment after the frame's.)
        if of.1 == 0 {
            self.last = Instant::now();
        }
        let when = self.last + after;
        let r = self.number(k, h).and_then(|number| self.window.show(&Shown { image: h.image, number, size: (d.width, d.height) }, &screen::Look::default(), when, of));
        if let Err(e) = r && !std::mem::replace(&mut self.told, true) {
            say!("the window: {e}");
        }
    }
    fn shown(&self) -> (u64, u64, u64, u64) {
        self.window.shown()
    }
}

/// The first screen's size, as the desktop has it (nought: not known).
static SCREEN: AtomicU64 = AtomicU64::new(0);
pub fn screen_size() -> Option<[u32; 2]> {
    let s = SCREEN.load(Relaxed);
    (s != 0).then_some([(s >> 32) as u32, s as u32])
}
/// In menus the mouse is a pointer, in play it looks round.
fn points() -> bool {
    crate::pages::open() || crate::menus::open()
}
/// Where the pointer is, in the menus' units: 1080 to the picture's height, from its middle, up is up.
fn pointed((x, y): (f32, f32)) -> [f32; 2] {
    let (picture, _) = crate::display::sizes();
    let r = screen::place(picture, size(), true);
    let part = |v: f32, from: i32, long: u32| (v - from as f32) / long.max(1) as f32 - 0.5;
    [part(x, r.x, r.width) * 1080.0 * picture.0 as f32 / picture.1.max(1) as f32, -part(y, r.y, r.height) * 1080.0]
}
/// The player wants to end the game (a page of the settings).
static QUIT: AtomicBool = AtomicBool::new(false);
pub fn quit() {
    say!("the player quits");
    QUIT.store(true, Relaxed);
}

/// The window's events, until `until` says it is over or the player closes it.
pub fn run(until: impl Fn() -> bool) {
    let Some(w) = WINDOW.get().copied() else {
        // (Controllers come and go without a window too.)
        while !until() && !QUIT.load(Relaxed) {
            crate::settings::look();
            if TEST.load(Relaxed) {
                std::thread::sleep(Duration::from_millis(50));
            } else if let Some(e) = sdl::next(50) {
                pads::device(e);
            }
        }
        return;
    };
    let test = TEST.load(Relaxed);
    if let Some([x, y]) = sdl::desktop() {
        SCREEN.store((x as u64) << 32 | y as u64, Relaxed);
    }
    let mut full = false;
    let mut looks = false;
    let (mut moved, mut shows) = (Instant::now(), true);
    let mut asked: Option<Instant> = None;
    while !until() && !QUIT.load(Relaxed) {
        let e = sdl::next(50);
        // (The window may go to another display, and that to another rate.)
        if asked.is_none_or(|t| t.elapsed() > Duration::from_secs(1)) {
            asked = Some(Instant::now());
            let now = (w.rate() * 1e3) as u32;
            if RATE.swap(now, Relaxed) != now {
                say!("the display shows {:.2} pictures a second", now as f64 / 1e3);
                crate::settings::limit();
            }
            crate::settings::look();
        }
        match e {
            Some(sdl::Event::Quit) => {
                say!("the window is closed");
                return;
            }
            Some(sdl::Event::Focus(on)) => {
                IN_FRONT.store(on, Relaxed);
                say!("the window is {}", if on { "in front" } else { "not in front any more" });
                if !test && !on {
                    pads::let_all_go();
                }
            }
            // Alt and Enter, or F11. (USB's numbers for keys.)
            Some(sdl::Event::Key { code, mods, down: true, again: false }) if !test && (code == 68 || code == 40 && mods & 0x300 != 0) => {
                full = !full;
                w.fullscreen(full);
            }
            Some(sdl::Event::Mouse { at, by }) => {
                moved = Instant::now();
                if !test && IN_FRONT.load(Relaxed) {
                    if looks {
                        crate::mouse::moved(by.0 as f64, by.1 as f64);
                    } else {
                        crate::pages::point(Some(pointed(at)));
                    }
                }
            }
            // (In menus the left button is the pointer's, on pages with a list the wheel too, unless the page waits for one to be pressed.)
            Some(sdl::Event::Button { number: 1, down }) if !test && !looks && points() && !pads::waits() => {
                moved = Instant::now();
                crate::pages::click(down);
            }
            Some(sdl::Event::Wheel { y, .. }) if !test && (crate::pages::open() || crate::menus::open() && crate::pointer::scrolls()) && !pads::waits() => crate::pages::wheel(y),
            Some(sdl::Event::Button { number, down }) => {
                moved = Instant::now();
                if !test {
                    pads::mouse_button(number, down);
                }
            }
            Some(sdl::Event::Wheel { y, .. }) if !test && y != 0.0 => pads::wheel(y > 0.0),
            // (The keyboard plays as a controller's buttons: `pads.rs`.)
            Some(sdl::Event::Key { code, down, again: false, .. }) if !test => pads::key(code, down),
            _ => {}
        }
        if let Some(e) = e.filter(|_| !test) {
            pads::device(e);
        }
        // While in front, the mouse turns the game's camera (`mouse.rs`), and in menus it points. Test runs never take it.
        let now = !test && IN_FRONT.load(Relaxed) && !points();
        if now != looks {
            looks = now;
            w.relative_mouse(looks);
            if looks {
                crate::pages::point(None);
            } else if IN_FRONT.load(Relaxed) {
                // (A menu came: the pointer begins in the middle.)
                w.mouse_to_the_middle();
            }
        }
        // The pointer goes when it rests (and while the mouse looks round, SDL keeps it hidden itself).
        let show = moved.elapsed() < Duration::from_secs(3) && !looks;
        if show != shows && !test {
            shows = show;
            sdl::cursor(show);
        }
    }
}
