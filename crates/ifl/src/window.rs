//! The port's window: what is shown in it, and what the player does with it. Its events are the program's first thread's work.

use screen::moments::{Evenly, Moments, Rate};
use crate::{pads, say};
use draw::images::Held;
use draw::{Card, Show};
use gpu::{IDENTITY, Present, Slots, View, ViewDesc, ViewKind, usage};
use screen::window::Shown;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::*};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// For tests: behind all other windows, without a sound, and no device of the player's is looked at.
pub static TEST: AtomicBool = AtomicBool::new(false);
/// No window at all.
pub static NONE: AtomicBool = AtomicBool::new(false);
/// The system has the display the window is on set to HDR.
static HDR_ON: AtomicBool = AtomicBool::new(false);
/// The system has said whether.
static HDR_KNOWN: AtomicBool = AtomicBool::new(false);
/// Whether the screen the window is on is set to HDR, for the page (none: not known yet). A test takes the author's screen as an ordinary one, unless it asks.
pub fn screen_in_hdr() -> Option<bool> {
    use crate::display::{HDR_AS_IF, HDR_ASKED};
    HDR_KNOWN.load(Relaxed).then(|| HDR_AS_IF.load(Relaxed) || HDR_ON.load(Relaxed) && (!TEST.load(Relaxed) || HDR_ASKED.load(Relaxed)))
}
/// The screen is the game's alone (exclusive fullscreen).
static ALONE: AtomicBool = AtomicBool::new(false);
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
    WINDOW.get().filter(|_| WAITS.load(Relaxed))?;
    Some(RATE.load(Relaxed)).filter(|r| *r > 0).map(|r| r as f64 / 1e3)
}

/// What stands on each key of the player's keyboard, by its place: asked by the window's thread, when the window comes and whenever another keyboard is chosen.
static ON_KEYS: Mutex<Vec<Option<String>>> = Mutex::new(Vec::new());
fn read_keys() {
    let l = match TEST.load(Relaxed) {
        false => (0..256).map(sdl::sign).collect(),
        // (Tests have an American one, or the signs they name by their places: `IFL_KEYS=26z,4q`.)
        true => {
            let named = std::env::var("IFL_KEYS").unwrap_or_default();
            let one = |t: &str| t.trim_start_matches(|c: char| c.is_ascii_digit()).to_string();
            (0..256).map(|p| named.split(',').find(|t| t.strip_suffix(&one(t)).and_then(|n| n.parse().ok()) == Some(p)).map(one)).collect()
        }
    };
    *ON_KEYS.lock().unwrap() = l;
}
/// The sign on a key; none where the game's fonts can't write it.
fn on_key(place: u16) -> Option<String> {
    ON_KEYS.lock().unwrap().get(place as usize)?.clone().filter(|s| crate::paper::shows(&s.to_uppercase()))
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
    look_at_screens();
    read_keys();
    let _ = config::caps::SIGN.set(on_key);
    let w = sdl::Window::new("inFAMOUS First Light", 1920, 1080, test)?;
    let _ = WINDOW.set(w);
    let Some(k) = draw::card() else { return Ok(()) };
    let window = screen::Window::new(k.g, Box::new(move || k.g.surface(w.surface(k.g.instance())?)), size, Present::Wait, false)?;
    let _ = SHOWS.set(window.shows());
    *k.window.lock() = Some(Box::new(Frames { window, seen: Vec::new(), told: false, last: Instant::now(), even: Default::default(), moments: Moments::new(), rate: Rate::new(), before: None, evenly: Evenly::new(), due: None }));
    if test {
        sys::window_behind(w.handle());
    } else {
        place(w);
    }
    w.show();
    if test {
        sys::window_behind(w.handle());
    } else {
        w.front();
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
    even: screen::even::Even,
    /// With pictures between: when each is shown (`screen::moments`), how many go out a second, the moment the last one showed, how evenly they come.
    moments: Moments,
    rate: Rate,
    before: Option<Instant>,
    evenly: Evenly,
    /// When the next of the frames that come while something is loaded is to be seen (`due`).
    due: Option<Instant>,
}
/// Whether one of the frames that come while something is loaded is to be seen now, one every `step` by the limit: they come as fast as they can then, and the others are drawn but never go to the window, which would hold
/// them up as well. On a line of even steps, so that as many come as the limit allows whatever the game's own pace is: one that came late has the next come sooner, but no more is made up for.
/// (After two other ports of the author's. Until 2026-12-31 all of them were shown: 300 and more a second under a limit of 60.)
fn due(next: &mut Option<Instant>, now: Instant, step: Duration) -> bool {
    let is = next.is_none_or(|d| now >= d);
    if is {
        *next = Some((next.unwrap_or(now) + step).max(now));
    }
    is
}
/// How evenly pictures came since the log last said so: how many, how far off in the mean (ms), how many by more than 2.5 ms.
static UNEVEN: Mutex<Option<(u64, f64, u64)>> = Mutex::new(None);
pub fn uneven() -> Option<(u64, f64, u64)> {
    UNEVEN.lock().unwrap().take()
}
/// (To compare, `switch even_shown on|off` in a list of steps: whether frames are shown the same time after their beginning where there is a limit.)
pub static EVENLY: AtomicBool = AtomicBool::new(true);
/// The picture goes out as the console's video output sends it, in the coding of televisions (`screen::Look`). (To compare, `switch television off`: as it is drawn, which looked right by itself until it was
/// held against recordings of a PS4 on 2026-12-29: the dark parts were up to 1.4 times as light, as on every PC that shows what the game draws as if that were for a computer's display.)
pub static TELEVISION: AtomicBool = AtomicBool::new(true);
/// (To compare, `switch turns off`: whether each picture between two frames may wait as long as from one of the game's frames to the next, or no longer than one step.)
pub static TURNS: AtomicBool = AtomicBool::new(true);
/// When pictures are on the screen. None: there is no window.
pub static SHOWS: OnceLock<screen::Shows> = OnceLock::new();
/// Pictures handed to the window so far.
pub static SHOWN: AtomicU64 = AtomicU64::new(0);
/// How frames wait for the display (`shows` in a list of steps, to compare).
pub static MODE: Mutex<Present> = Mutex::new(Present::Wait);
/// Whether they really do: a driver may not have the way asked for.
static WAITS: AtomicBool = AtomicBool::new(true);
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
        let loads = crate::display::loads();
        screen::outside::LOADS.store(loads, Relaxed);
        let most = crate::display::LIMIT.load(Relaxed);
        if loads && most > 0 && !due(&mut self.due, Instant::now(), Duration::from_secs_f64(1e3 / most as f64)) {
            return;
        }
        let d = h.image.desc;
        self.window.set(*MODE.lock().unwrap(), crate::display::HDR_WANTED.load(Relaxed), if k.between_on.load(Relaxed) { draw::again::MOST as u32 + 1 } else { 0 }, ALONE.load(Relaxed), HDR_ON.load(Relaxed));
        // (With pictures between, every one is shown the same time after the moment it shows, or at once where the display's own steps pace them.)
        // (Between them are none where the game is quick enough by itself: then a frame is shown as soon as it is there.)
        let with = k.between_on.load(Relaxed) && (of.1 != 0 || crate::between::share() > 1) && !crate::packages::HOLDS.load(Relaxed);
        if of.1 == 0 && !with {
            // (With a limit each frame is shown the same time after it began: `screen::even`.)
            if EVENLY.load(Relaxed) && !crate::packages::HOLDS.load(Relaxed) && let Some(step) = crate::display::step_of() && let Some(began) = crate::begins::began(of.0) {
                sys::time::sleep_until(began + self.even.turn(began.elapsed(), step));
            }
            self.last = Instant::now();
        }
        let when = match crate::begins::began(of.0).filter(|_| with) {
            None => self.last + after,
            Some(began) => {
                let (now, moment) = (Instant::now(), began + after);
                let step = Duration::from_secs_f64(1.0 / rate().unwrap_or(60.0).max(20.0));
                self.rate.picture(now);
                let paced = WAITS.load(Relaxed) && self.rate.fills(step);
                // (It was only just given to the card, which needs so long for it.)
                let needed = now.saturating_duration_since(moment) + crate::between::takes(of.1 != 0);
                let apart = self.before.replace(moment).map_or(Duration::ZERO, |b| moment.saturating_duration_since(b));
                let turn = self.moments.turn(needed, apart, if TURNS.load(Relaxed) { crate::between::share() } else { 1 });
                let when = if paced { now } else { moment + turn };
                self.evenly.picture(moment, when.max(now));
                if of.1 == 0 && of.0.is_multiple_of(60) {
                    *UNEVEN.lock().unwrap() = self.evenly.told();
                }
                when
            }
        };
        crate::meter::picture(when);
        SHOWN.fetch_add(1, Relaxed);
        crate::hitches::picture(when.max(Instant::now()), of.1);
        // (Ten bits a colour: the game's HDR, in HDR10's terms.)
        let coded = d.format.family().0 == 23;
        let look = screen::Look { coded, light: crate::display::light(coded), television: !coded && TELEVISION.load(Relaxed), ..Default::default() };
        let r = self.number(k, h).and_then(|number| self.window.show(&Shown { image: h.image, number, size: (d.width, d.height), waits: !loads }, &look, when, of));
        crate::display::HDR_TAKEN.store(self.window.takes_hdr(), Relaxed);
        WAITS.store(self.window.waits(), Relaxed);
        // (The driver has to offer it, and the system to have the display set to it: else it would be HDR's terms on an ordinary desktop, about half as bright as it
        // should be. Tests take the author's display as an ordinary one however it is set just then, unless they ask.)
        let on = self.window.offers_hdr() && HDR_ON.load(Relaxed);
        crate::display::HDR_THERE.store(on && (!TEST.load(Relaxed) || crate::display::HDR_ASKED.load(Relaxed)), Relaxed);
        if let Err(e) = r && !std::mem::replace(&mut self.told, true) {
            say!("the window: {e}");
        }
    }
    fn shown(&self) -> (u64, u64, u64, u64) {
        self.window.shown()
    }
}

// --- Where the window lies ------------------------------------------------------------------------------------------------------

/// The screens there are, each with what it can be set to, the system's main one first. (Only the first thread may ask: it looks once a second.)
static SCREENS: Mutex<Vec<(sdl::Screen, Vec<sdl::Mode>)>> = Mutex::new(Vec::new());
/// The window is to lie as the settings have it now.
pub static PLACE: AtomicBool = AtomicBool::new(false);
fn look_at_screens() {
    let now = sdl::screens();
    let mut l = SCREENS.lock().unwrap();
    if !now.iter().eq(l.iter().map(|s| &s.0)) {
        *l = now.into_iter().map(|s| (s.modes(), s)).map(|(m, s)| (s, m)).collect();
        for ((s, modes), name) in l.iter().zip(names(&l)) {
            let d = s.desktop;
            say!("a screen: {name}, {}x{} at {:.2}{}, {} modes", d.size[0], d.size[1], d.rate, if s.first { ", the main one" } else { "" }, modes.len());
        }
        // (One came or went: the window may have to go to another.)
        PLACE.store(true, Relaxed);
    }
}
/// What they are called, each otherwise.
fn names(l: &[(sdl::Screen, Vec<sdl::Mode>)]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for (i, (s, _)) in l.iter().enumerate() {
        let name = if s.name.is_empty() { format!("{}", i + 1) } else { s.name.clone() };
        let same = l[..i].iter().filter(|o| o.0.name == s.name).count();
        out.push(if same > 0 { format!("{name} ({})", same + 1) } else { name });
    }
    out
}
/// Which of them a name means, or a part of one; the main one if none.
fn chosen(names: &[String], wanted: &str) -> usize {
    let w = wanted.trim().to_lowercase();
    let by = |f: &dyn Fn(&str) -> bool| names.iter().position(|n| f(&n.to_lowercase()));
    if w.is_empty() { 0 } else { by(&|n| n == w).or_else(|| by(&|n| n.contains(&w))).unwrap_or(0) }
}
/// The screen the settings choose.
fn screen() -> Option<(sdl::Screen, Vec<sdl::Mode>)> {
    let l = SCREENS.lock().unwrap();
    if l.is_empty() {
        return None;
    }
    l.get(chosen(&names(&l), &crate::settings::get().get("display.monitor"))).cloned()
}
/// Whether the window has a frame of the system's round it.
pub fn framed() -> bool {
    crate::settings::get().get("display.window") == "windowed"
}
/// How large the picture is where the player leaves it to the port: as the screen, or as the window in its frame.
pub fn own_size() -> Option<[u32; 2]> {
    let s = screen()?.0.desktop.size;
    let w = WINDOW.get().filter(|_| framed() && !TEST.load(Relaxed)).map(|w| w.size()).filter(|w| w.0 >= 320 && w.1 >= 200);
    Some(w.map_or(s, |w| [w.0 / 2 * 2, w.1 / 2 * 2]))
}
/// For the settings' page: the screens by name, and the sizes and rates the chosen one can be set to.
pub fn screen_names() -> Vec<String> {
    names(&SCREENS.lock().unwrap())
}
pub fn screen_sizes() -> Vec<[u32; 2]> {
    let mut l: Vec<_> = screen().map_or(Vec::new(), |s| s.1.iter().map(|m| m.size).collect());
    l.sort_by_key(|s| (s[0] * s[1], s[0]));
    l.dedup();
    l
}
pub fn screen_rates() -> Vec<u32> {
    let mut l: Vec<_> = screen().map_or(Vec::new(), |s| s.1.iter().map(|m| m.rate.round() as u32).collect());
    l.sort();
    l.dedup();
    l
}
/// How the window is to lie. A screen of its own gets the picture's size if it can show that, else keeps the desktop's; at the rate that is wished for, or the
/// desktop's, or in another size the quickest.
fn way(how: &str, size: [u32; 2], rate: Option<u32>, desktop: sdl::Mode, modes: &[sdl::Mode]) -> sdl::How {
    match how {
        "windowed" => sdl::How::Framed(size),
        "exclusive" => {
            let size = if modes.iter().any(|m| m.size == size) { size } else { desktop.size };
            let there = modes.iter().filter(|m| m.size == size);
            let near = |to: f32| move |a: &&sdl::Mode, b: &&sdl::Mode| (a.rate - to).abs().total_cmp(&(b.rate - to).abs());
            let m = match rate {
                Some(r) => there.min_by(near(r as f32)),
                None if size == desktop.size => there.min_by(near(desktop.rate)),
                None => there.max_by(|a, b| a.rate.total_cmp(&b.rate)),
            };
            m.map_or(sdl::How::Over, |m| sdl::How::Alone(*m))
        }
        _ => sdl::How::Over,
    }
}
/// Puts it there. (Never in a test run, which says where it would lie.)
fn place(w: sdl::Window) {
    PLACE.store(false, Relaxed);
    let Some((s, modes)) = screen() else { return };
    let set = crate::settings::get();
    crate::settings::sizes_again();
    let how = way(&set.get("display.window"), crate::settings::sizes(Some(s.desktop.size)).0, set.number("display.refresh_rate").map(|n| n as u32), s.desktop, &modes);
    static LAST: Mutex<Option<(sdl::Screen, sdl::How)>> = Mutex::new(None);
    let mut last = LAST.lock().unwrap();
    if last.as_ref().is_some_and(|l| l.0 == s && l.1 == how) {
        return;
    }
    let test = TEST.load(Relaxed);
    let r = if test { Ok(()) } else { w.put(&s, how) };
    say!("the window{}: {how:?} on {}{}", if test { " would lie" } else { "" }, s.name, r.as_ref().err().map_or(String::new(), |e| format!(" can't be: {e}")));
    if r.is_err() && how != sdl::How::Over && !test {
        let _ = w.put(&s, sdl::How::Over);
    }
    ALONE.store(!test && r.is_ok() && matches!(how, sdl::How::Alone(_)), Relaxed);
    *last = Some((s, how));
}
/// Alt and Enter, F11: out of the whole screen, and back to it the way it was.
fn full_or_framed() {
    static FULL: Mutex<Option<String>> = Mutex::new(None);
    let now = crate::settings::get().get("display.window");
    let to = if now == "windowed" { FULL.lock().unwrap().clone().unwrap_or("borderless".into()) } else { "windowed".into() };
    if now != "windowed" {
        *FULL.lock().unwrap() = Some(now);
    }
    if let Err(e) = crate::settings::set("display.window", &to) {
        say!("the window: {e}");
    }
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
    let mut looks = false;
    // (The window's size, while it is being pulled: the picture follows when it rests.)
    let mut pulled: Option<Instant> = None;
    let (mut moved, mut shows) = (Instant::now(), true);
    let mut asked: Option<Instant> = None;
    while !until() && !QUIT.load(Relaxed) {
        let e = sdl::next(50);
        // (The window may go to another display, and that to another rate.)
        if asked.is_none_or(|t| t.elapsed() > Duration::from_secs(1)) {
            asked = Some(Instant::now());
            // (Asleep it says 60, awake 165: tests have the latter always, so that one can be held against another. IFL_RATE for any other.)
            let now = if test { std::env::var("IFL_RATE").ok().and_then(|v| v.parse().ok()).unwrap_or(165.08) } else { w.rate() };
            let now = (now * 1e3) as u32;
            if RATE.swap(now, Relaxed) != now {
                say!("the display shows {:.2} pictures a second", now as f64 / 1e3);
                crate::settings::limit();
            }
            let (on, light) = (w.hdr(), w.light());
            HDR_KNOWN.store(true, Relaxed);
            if (HDR_ON.swap(on, Relaxed), std::mem::replace(&mut *crate::display::HDR_LIGHT.lock().unwrap(), light)) != (on, light) {
                say!("the screen is {}, ordinary white at {:.0} nits, its brightest {:.0}", if on { "set to HDR" } else { "an ordinary one" }, light.0, light.1);
            }
            crate::settings::look();
            look_at_screens();
        }
        if PLACE.load(Relaxed) {
            place(w);
        }
        if e == Some(sdl::Event::Size) {
            pulled = Some(Instant::now());
        } else if pulled.is_some_and(|t| t.elapsed() > Duration::from_millis(300)) {
            pulled = None;
            crate::settings::sizes_again();
        }
        match e {
            Some(sdl::Event::Quit) => {
                say!("the window is closed");
                return;
            }
            Some(sdl::Event::Keyboard) => read_keys(),
            Some(sdl::Event::Focus(on)) => {
                IN_FRONT.store(on, Relaxed);
                say!("the window is {}", if on { "in front" } else { "not in front any more" });
                if !test && !on {
                    pads::let_all_go();
                }
            }
            // Alt and Enter, or F11. (USB's numbers for keys.)
            Some(sdl::Event::Key { code, mods, down: true, again: false }) if !test && (code == 68 || code == 40 && mods & 0x300 != 0) => {
                full_or_framed();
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
            Some(sdl::Event::Wheel { y, .. }) if !test && crate::pointer::takes_wheel() => crate::pages::wheel(y),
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

#[cfg(test)]
mod tests {
    use super::*;
    use sdl::{How, Mode};
    const fn mode(w: u32, h: u32, rate: f32) -> Mode {
        Mode { size: [w, h], rate }
    }
    const DESKTOP: Mode = mode(2560, 1440, 164.96);
    const MODES: [Mode; 6] = [DESKTOP, mode(2560, 1440, 120.0), mode(2560, 1440, 59.95), mode(1920, 1080, 119.88), mode(1920, 1080, 60.0), mode(1920, 1080, 59.94)];
    #[test]
    fn a_window_lies_as_it_is_wished() {
        let way = |how, size, rate| way(how, size, rate, DESKTOP, &MODES);
        assert_eq!(way("windowed", [1920, 1080], None), How::Framed([1920, 1080]));
        assert_eq!(way("borderless", [1920, 1080], Some(60)), How::Over);
        // The desktop's own size: its rate. Another one: the quickest. A rate: the nearest there is.
        assert_eq!(way("exclusive", [2560, 1440], None), How::Alone(DESKTOP));
        assert_eq!(way("exclusive", [1920, 1080], None), How::Alone(MODES[3]));
        assert_eq!(way("exclusive", [1920, 1080], Some(60)), How::Alone(MODES[4]));
        assert_eq!(way("exclusive", [2560, 1440], Some(144)), How::Alone(DESKTOP));
        // A size the screen hasn't got keeps the desktop's.
        assert_eq!(way("exclusive", [3840, 1600], Some(120)), How::Alone(MODES[1]));
        assert_eq!(super::way("exclusive", [1920, 1080], None, DESKTOP, &[]), How::Over);
    }
    #[test]
    fn a_loading_screen_shows_as_many_as_the_limit_and_no_more() {
        // How many of the frames that come every `each` seconds are seen in two seconds at a limit of 60, and the most of them within any one second.
        let seen = |each: f64| {
            let (from, mut next, mut l) = (Instant::now(), None, Vec::new());
            for t in (0..(2.0 / each) as usize).map(|k| k as f64 * each) {
                if due(&mut next, from + Duration::from_secs_f64(t), Duration::from_secs_f64(1.0 / 60.0)) {
                    l.push(t);
                }
            }
            (l.len(), l.iter().map(|a| l.iter().filter(|b| (*a..*a + 1.0).contains(*b)).count()).max().unwrap_or(0))
        };
        for each in [0.0011, 0.0043, 0.0077, 0.0109, 0.0151] {
            let (all, most) = seen(each);
            assert!((118..=121).contains(&all) && most <= 61, "{each}: {all}, {most} in a second");
        }
        // (Slower than the limit: every one of them.)
        assert_eq!(seen(0.02).0, 100);
    }
    #[test]
    fn a_screen_is_found_by_its_name() {
        let n = ["DELL S2721DGF", "LG TV", "LG TV (2)"].map(String::from);
        assert_eq!([chosen(&n, ""), chosen(&n, "lg tv"), chosen(&n, "LG TV (2)"), chosen(&n, "dell"), chosen(&n, "gone")], [0, 1, 2, 0, 0]);
    }
}
