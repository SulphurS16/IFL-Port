//! NVIDIA's DLSS, AMD's FSR and Intel's XeSS in the place of the game's own anti-aliasing (`draw::instead`, `upscale`).
//!
//! The game smooths edges in the finished picture (SMAA, with the frame before; six steps). An upscaler takes the same picture from before
//! them, with how far each point moved and the scene's depth, which the game has as it needs them: motion in parts of the picture, now
//! less before, exact for all that stands still and all that moves; depth reversed, with an endless far plane.
//!
//! **Where within a point the picture is drawn** changes from frame to frame: the game's own two places a quarter of a point apart become a longer row of
//! places all over it, set where the game sets its own (0x51c840), so everything the game works out from the camera has it.
//!
//! The pictures between the game's frames (`between.rs`) get theirs from instances of their own, each of which sees one picture a frame, as the
//! game's own does.
//!
//! **One that can't be had never keeps the game from starting** (since 2026-12-31, after two other ports of the author's). NVIDIA's driver says no now
//! and then to a device with what DLSS asks for, and yes a moment later: it is asked up to three times. A device that can't be made with what they ask for is made with less, on the same card: without DLSS
//! first, then without XeSS; AMD's asks for nothing and always stays. Where the driver ended the program in that call, the next start goes without DLSS (`config::trials`). In the place of one that can't be had
//! AMD's makes the picture, else the game's own smoothing, and the player is told. It stays in the lists, and chosen again it is tried again at the next start.

use crate::between::{self, CUT, View};
use config::trials::{DLSS, Trials};
use crate::display::sizes;
use crate::say;
use draw::flat::Flat;
use draw::instead::{Found, Instead, Places};
use draw::{Card, Frame};
use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::*};
use std::time::Instant;
use upscale::Method;
use upscale::step::{Ask, Step};

/// An upscaler is at work: the pictures are shifted for it.
static ON: AtomicBool = AtomicBool::new(false);
pub fn on() -> bool {
    ON.load(Relaxed)
}
/// How many places within a point there are before they begin again.
static PHASES: AtomicU32 = AtomicU32::new(8);
static FRAME: AtomicU32 = AtomicU32::new(0);
/// The one chosen last (a slow start of one before mustn't come after it).
static CHOSEN: Mutex<(u32, Method)> = Mutex::new((0, Method::Off));
/// The one at work: that, or what stands in for it.
static WORKS: Mutex<Method> = Mutex::new(Method::Off);

/// What makes the picture from what was drawn now, with its mode.
pub fn name() -> String {
    let (out, render) = sizes();
    let by = if on() { WORKS.lock().unwrap().name_for(render, out) } else { "the game's own".into() };
    match CRISPER.load(Relaxed) {
        0 => by,
        n => format!("{by} sharpened {n} %"),
    }
}

/// Where the libraries lie: beside the program, among the player's things (NVIDIA's file for DLSS, which every later version of the port finds there; the folder may come while the game runs), or in
/// development in this folder.
pub fn folders(made: &std::path::Path) -> Vec<std::path::PathBuf> {
    let beside = std::env::current_exe().ok().and_then(|p| p.parent().map(|p| p.join("upscalers")));
    let there = |p: std::path::PathBuf| Some(p).filter(|p| p.is_dir()).and_then(|p| p.canonicalize().ok()).map(plain);
    beside.and_then(there).into_iter().chain([plain(std::path::absolute(made.join("upscalers")).unwrap_or(made.join("upscalers")))]).chain(there("local/upscalers".into())).collect()
}
/// What the upscalers' libraries want of the device from its start, and where they are; None: there are none. (Everybody who opens the card asks for the same: what is
/// kept of programs goes by what the device was opened with.)
pub fn extras(made: &std::path::Path) -> Option<&'static dyn gpu::Extras> {
    let libraries = folders(made);
    let there = libraries.iter().any(|d| d.is_dir());
    upscale::set_folders(libraries, made.join("ngx"));
    if !there {
        return None;
    }
    let kept = &*Box::leak(Box::new(Kept(Trials::at(made))));
    kept.0.lacks(DLSS, None);
    if let Some(driver) = upscale::dlss::driver()
        && let Some(step) = kept.0.ended(DLSS, &format!("{driver} {}", config::VERSION), sys::runs)
    {
        let why = format!("the last start with it ended in NVIDIA's driver ({step})");
        upscale::refuse(Method::Dlss, &why);
        upscale::Notes::left_out(kept, Method::Dlss, &why);
    }
    Some(Box::leak(Box::new(upscale::Wishes(kept))))
}
/// The notes about them, on the disk.
struct Kept(Trials);
impl upscale::Notes for Kept {
    fn begins(&self) {
        self.0.begin(DLSS, "the graphics device made with what DLSS asks for");
    }
    fn over(&self) {
        self.0.over(DLSS);
    }
    fn left_out(&self, m: Method, why: &str) {
        if m == Method::Dlss {
            self.0.lacks(DLSS, Some(why));
        }
    }
}
/// The player has the next start try one again as if nothing had been. Until then another goes on in its place.
static NEXT: AtomicU32 = AtomicU32::new(0);
pub fn next_time(m: Method) {
    NEXT.fetch_or(1 << m as u32, Relaxed);
    if m == Method::Dlss {
        Trials::at(crate::places::made()).again(DLSS);
    }
}
/// The one a setting's word names, where the device was made without it and the player hasn't said yet what is to be done about it.
pub fn left_out(word: &str) -> Option<Method> {
    Method::parse(word).filter(|m| upscale::lack(*m) == Some(upscale::Lack::Start) && NEXT.load(Relaxed) & 1 << *m as u32 == 0)
}
/// Another one works in the place of the one that was chosen, or none: the player is told once.
fn told(chosen: Method, works: Method) {
    static LAST: Mutex<Option<(Method, Method)>> = Mutex::new(None);
    let now = (works != chosen).then_some((chosen, works));
    if std::mem::replace(&mut *LAST.lock().unwrap(), now) == now || now.is_none() || NEXT.load(Relaxed) & 1 << chosen as u32 != 0 {
        return;
    }
    let of = |t: &str, m: Method| config::texts::fill(t, &[m.vendor_name()]);
    let instead = if works == Method::Off { config::texts::say("It stays off for now.").to_string() } else { of("{} is used instead.", works) };
    crate::notice::say(vec![of("{} can't be used here.", chosen), instead]);
}
/// (Windows' long form of a path isn't taken by every library.)
fn plain(p: std::path::PathBuf) -> std::path::PathBuf {
    p.to_str().and_then(|s| s.strip_prefix(r"\\?\")).map(Into::into).unwrap_or(p)
}

/// How much crisper the picture is made behind all that, before the interface is drawn over it: in hundredths.
static CRISPER: AtomicU32 = AtomicU32::new(0);
/// Whether a step of the port's stands behind or in the place of the game's smoothing.
static STANDS: AtomicBool = AtomicBool::new(false);
pub fn sharpen(hundredths: u32) -> Result<(), String> {
    CRISPER.store(hundredths.min(100), Relaxed);
    // (With the game's own smoothing at the size shown there is no step yet that could do it.)
    if hundredths == 0 || STANDS.load(Relaxed) {
        return Ok(());
    }
    let now = CHOSEN.lock().unwrap().1;
    choose(["off", "dlss", "fsr", "xess"][now as usize])
}
/// A step (none: the game's own smoothing stays, as it is), and the sharpening behind it.
struct Crisper {
    step: Option<Box<dyn Instead>>,
    sharpen: Option<upscale::sharpen::Sharpen>,
}
impl Crisper {
    /// None: there is nothing to do.
    fn behind(k: &'static Card, step: Option<Box<dyn Instead>>) -> Option<Box<dyn Instead>> {
        if step.is_none() && CRISPER.load(Relaxed) == 0 {
            return None;
        }
        let sharpen = upscale::sharpen::Sharpen::new(k.g).map_err(|e| say!("the picture can't be sharpened: {e}")).ok();
        Some(Box::new(Crisper { step, sharpen }))
    }
}
impl Instead for Crisper {
    fn record(&mut self, k: &'static Card, c: &mut gpu::Commands, s: &Found, place: usize, f: &Frame) -> Result<(), String> {
        if let Some(step) = &mut self.step {
            step.record(k, c, s, place, f)?;
        }
        let by = CRISPER.load(Relaxed);
        match &mut self.sharpen {
            Some(x) if by > 0 => x.over(c, s.to.image, by as f32 / 100.0),
            _ => Ok(()),
        }
    }
}

/// Chooses one by its name: `off`, `dlss`, `fsr`, `xess`. It is made on a thread of its own; until then the picture stays the game's.
pub fn choose(name: &str) -> Result<(), String> {
    let method = Method::parse(name).ok_or_else(|| format!("{name}? (off, dlss, fsr, xess)"))?;
    let k = draw::card().ok_or("there is no card")?;
    let turn = {
        let mut c = CHOSEN.lock().unwrap();
        *c = (c.0 + 1, method);
        c.0
    };
    let make = move || {
        // (One after another, each until the one before it is gone too: the makers' libraries aren't made for two threads at once. Intel's takes more than a
        // second to begin; whoever goes through the choices faster than that had it fault. What is no longer wished for by then isn't made.)
        static ONE: Mutex<()> = Mutex::new(());
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        if CHOSEN.lock().unwrap().0 != turn {
            return;
        }
        // (Before the engine has opened its display there are no sizes.)
        while sizes().0.0 == 0 {
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        // (Sizes that change now make this one void, `leaves`, and are followed by another choice, `sized`.)
        let t = Instant::now();
        let (out, render) = sizes();
        // (The one that was chosen, or AMD's, which every card can do.)
        let made = |m: Method| Step::new(k.g, m, render, out, 1 + draw::again::MOST, 0).and_then(|s| Ok((s, Arc::new(Flat::new(k.g, render, 1 + draw::again::MOST)?)))).map_err(|e| say!("{}: {e}", m.vendor_name())).ok();
        let step = match method {
            Method::Off => None,
            Method::Fsr => made(method),
            m => made(m).or_else(|| made(Method::Fsr)),
        };
        let works = step.as_ref().map_or(Method::Off, |s| s.0.method);
        if CHOSEN.lock().unwrap().0 == turn {
            told(method, works);
        }
        if works == Method::Off && method != Method::Off {
            return;
        }
        let shifts = step.is_some();
        let (at, own) = match step {
            Some((step, flat)) => (places(false, Some(flat), true), Crisper::behind(k, Some(Box::new(InPlace { step, last: None, dt: 16.7, said: false })))),
            None => (places(true, None, false), Crisper::behind(k, Plain::new(k))),
        };
        // (With the turn held: the targets it was made for are let go of as soon as the sizes change, and that makes the turn another one first. Until 2026-12-29 one that was still being made then could
        // come behind the new one and draw into what was no longer there, above all "off", which nothing followed.)
        let wish = {
            let now = CHOSEN.lock().unwrap();
            // (Another wish since, or another size: its turn comes after this one.)
            if now.0 != turn {
                return;
            }
            let ratio = out.0 as f32 / render.0.max(1) as f32;
            PHASES.store((8.0 * ratio * ratio).ceil() as u32, Relaxed);
            // (Its frames are drawn a little off and say where their camera is: from before its first to after its last.)
            if shifts {
                ON.store(true, Relaxed);
            }
            STANDS.store(own.is_some(), Relaxed);
            *WORKS.lock().unwrap() = works;
            k.wish_instead(at, own)
        };
        if shifts {
            say!("{} for pictures of {}x{} from {}x{}, ready after {} ms{}", works.name_for(render, out), out.0, out.1, render.0, render.1, t.elapsed().as_millis(), if works == method { String::new() } else { format!(", in the place of {}", method.vendor_name()) });
        }
        let old = k.instead_came(wish);
        if !shifts {
            let now = CHOSEN.lock().unwrap();
            if now.0 == turn {
                ON.store(false, Relaxed);
            }
        }
        // (What it was may still be at work on the card.)
        if old.is_some() {
            k.g.wait(k.g.next_submission() - 1);
        }
    };
    std::thread::Builder::new().name("upscaler".into()).spawn(make).map(drop).map_err(|e| e.to_string())
}

/// The game's steps by their programs: edges found and weighed (SMAA), blended, put together with the frame before. (`kept`: all of them are made, and
/// what comes in is behind them.)
/// `shifts`: the frames are drawn a little off, each a little differently.
fn places(kept: bool, flat: Option<Arc<Flat>>, shifts: bool) -> Places {
    let out = if kept { Vec::new() } else { vec!["3ddf85b3b5b529b7", "e6b8894ecd195846", "0a1257b1a0d96422"] };
    Places { out, at: "5ec50125440a821e", kept, color: ("0a1257b1a0d96422", 0), motion: ("0a1257b1a0d96422", 1), depth: "3ddf85b3b5b529b7", larger: crate::display::larger(), flat, glow: glow(shifts) }
}
/// The game takes the bright parts its glow is made of right out of the picture the scene is drawn as. Where that is drawn a little off its place in every frame, or isn't four times as large as what they go
/// into, they jump from frame to frame, and the glow with them: they are steadied (`draw::steady`). In the game's own picture, unscaled and with its own smoothing, they stay as the game has them.
fn glow(shifts: bool) -> Option<draw::instead::Glow> {
    let (out, render) = sizes();
    if !shifts && out == render {
        return None;
    }
    let steady = draw::steady::Steady::new(draw::card()?.g).map(Arc::new).map_err(|e| say!("the glow can't be steadied: {e}")).ok()?;
    let cut = |notes: &[u8]| notes.get(CUT..CUT + 4).is_some_and(|b| b != [0; 4]);
    Some(draw::instead::Glow { at: "17fffe18c212b0ad", steady, cut })
}

/// The pictures are about to get another size, and all frames before are through: what was made for the size before goes at once.
pub fn leaves() {
    // (Whatever is being made for the size before is not put in any more.)
    CHOSEN.lock().unwrap().0 += 1;
    if let Some(k) = draw::card() {
        drop(k.put_instead_now(places(true, None, false), None));
        (ON.store(false, Relaxed), STANDS.store(false, Relaxed));
    }
}
/// They have it: what was chosen is made for it, and until that is ready the scene is brought to the size shown plainly.
pub fn sized() {
    let Some(k) = draw::card() else { return };
    let own = Crisper::behind(k, Plain::new(k));
    STANDS.store(own.is_some(), Relaxed);
    drop(k.put_instead_now(places(true, None, false), own));
    let now = CHOSEN.lock().unwrap().1;
    if now != Method::Off
        && let Err(e) = choose(["off", "dlss", "fsr", "xess"][now as usize])
    {
        say!("{e}");
    }
}
/// The scene is drawn in another size than what is shown: until an upscaler is chosen, the finished picture is scaled plainly.
pub fn scaled() {
    if let Some(k) = draw::card() {
        let own = Crisper::behind(k, Plain::new(k));
        STANDS.store(own.is_some(), Relaxed);
        k.put_instead(places(true, None, false), own);
    }
}

/// The game's own finished picture, brought to the size that is shown.
struct Plain {
    screen: screen::Screen,
    to: draw::instead::Larger,
    /// The picture as the program reads it.
    seen: Option<(u32, gpu::Slots, gpu::View)>,
}
impl Plain {
    fn new(k: &'static Card) -> Option<Box<dyn Instead>> {
        let to = crate::display::larger()?;
        match screen::Screen::new(k.g) {
            Ok(screen) => Some(Box::new(Plain { screen, to, seen: None })),
            Err(e) => {
                say!("the picture can't be scaled: {e}");
                None
            }
        }
    }
}
impl Instead for Plain {
    fn record(&mut self, k: &'static Card, c: &mut gpu::Commands, s: &Found, _place: usize, _f: &Frame) -> Result<(), String> {
        let d = s.was.image.desc;
        if self.seen.as_ref().is_none_or(|x| x.0 != s.was.number) {
            let v = k.g.view(s.was.image, &gpu::ViewDesc { kind: gpu::ViewKind::D2, format: d.format, mip: 0, mips: 1, layer: 0, layers: 1, stencil: false, swizzle: gpu::IDENTITY, usage: gpu::usage::SAMPLED })?;
            let slots = k.g.slots(1)?;
            k.g.put(&[(slots.first, &v, false)]);
            self.seen = Some((s.was.number, slots, v));
        }
        let size = (self.to.color.width, self.to.color.height);
        let look = screen::Look { bicubic: true, ..Default::default() };
        self.screen.draw(c, self.seen.as_ref().unwrap().1.first, (d.width, d.height), &self.to.color.view, size, screen::place((d.width, d.height), size, false), &look)
    }
}

host::ours! {
    shift(also): 0x51c840, fn(usize), shift_;
    card_time(also): 0x1c5e80, fn(usize) -> f32, card_time_;
}
thread_local! {
    /// The engine settles whether it smooths with the frame before.
    static SETTLES: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}
host::theirs! {
    view_part: 0x65c250, fn(usize, *const [f32; 4]);
}
host::for_game! {
    /// How long the card took for its last frame, in thousandths of a thirtieth of a second. Once that is nearly all of it, the engine leaves its smoothing out, for the PS4 to keep its 30
    /// frames, and takes it up again when there is room: on a slow card, or with much set high, edges would go to and fro between smooth and jagged. Here the smoothing is the player's
    /// choice. (The particles, the only others that ask, still get fewer then.)
    fn card_time_(o: usize) -> f32 {
        if SETTLES.get() { 0.0 } else { own::card_time()(o) }
    }
    /// Where within a point the frame is drawn: the game's choice, or the upscaler's next place.
    fn shift_(o: usize) {
        SETTLES.set(true);
        own::shift()(o);
        SETTLES.set(false);
        // SAFETY: as the game's own function does it: that it smooths with the frame before (in some scenes it doesn't: here it always does, for
        // the motion the upscaler needs), and the part of the picture its view shows.
        unsafe {
            let view = *(host::at(0x81a41f8) as *const usize);
            if view == 0 || !on() && !between::looks_wider() {
                return;
            }
            let mut part = ((view + 0x5ac) as *const [f32; 4]).read_unaligned();
            if on() {
                let (_, render) = sizes();
                let (x, y) = place(FRAME.fetch_add(1, Relaxed) % PHASES.load(Relaxed).max(1));
                let (dx, dy) = (-2.0 * x / render.0 as f32, 2.0 * y / render.1 as f32);
                *(host::at(0xe9c829) as *mut u8) = 1;
                *((o + 0x1d4a0) as *mut u32) = 0;
                part = [-1.0 + dx, -1.0 + dy, 1.0 + dx, 1.0 + dy];
            }
            between::looking_wider(view, || theirs::view_part()(view, &part));
        }
    }
}
/// Place `i` within a point, from its middle, to the right and down: spread evenly however many are used (Halton's row of 2 and 3).
fn place(i: u32) -> (f32, f32) {
    let row = |b: u32| {
        let (mut f, mut r, mut n) = (1.0, 0.0, i + 1);
        while n > 0 {
            f /= b as f32;
            r += f * (n % b) as f32;
            n /= b;
        }
        r - 0.5
    };
    (row(2), row(3))
}

struct InPlace {
    step: Step,
    last: Option<Instant>,
    dt: f32,
    said: bool,
}
impl Instead for InPlace {
    fn record(&mut self, _k: &'static Card, c: &mut gpu::Commands, s: &Found, place: usize, f: &Frame) -> Result<(), String> {
        let view = View::read(&f.notes).ok_or("the frame says nothing of its camera")?;
        let word = |at: usize| f.notes[at..at + 4].try_into().map(f32::from_le_bytes).unwrap();
        let (size, to) = (s.color.image.desc, s.to.image.desc);
        if (size.width, size.height) != self.step.key.render || (to.width, to.height) != self.step.key.output {
            // (The picture got another size while this one was being made: the one for that is on its way.)
            return Err("made for a picture of another size".into());
        }
        if place == 0 {
            let now = Instant::now();
            self.dt = self.last.map_or(16.7, |l| (now - l).as_secs_f32() * 1e3).clamp(0.1, 200.0);
            self.last = Some(now);
        }
        // (Rain, smoke and fire stand in no picture of how things moved: where they change, the present picture counts.)
        let (flat, any) = s.flat.as_ref().ok_or("nobody says where the particles are")?;
        let cut = i32::from_le_bytes(f.notes[CUT..CUT + 4].try_into().unwrap()) != 0;
        flat.weigh(c, *any, s.motion.image, place, cut);
        // (The game has centimetres. Its motion is where a point is less where it was, in parts of the picture.)
        let (x, y) = view.shifted_by();
        let ask = Ask {
            color: s.color.image,
            motion: s.motion.image,
            mv_scale: (-(size.width as f32), -(size.height as f32)),
            depth: s.depth.image,
            mask: flat.mask(),
            to: s.to.image,
            place,
            frame: f.number,
            jitter: ((x * size.width as f64 / 2.0) as f32, (-y * size.height as f64 / 2.0) as f32),
            cut,
            dt_ms: self.dt,
            near: word(0x584) / 100.0,
            far: word(0x588) / 100.0,
            fov_y: 2.0 * word(0x5a4).atan(),
        };
        if !std::mem::replace(&mut self.said, true) {
            say!("{} makes the picture: near {} m, {:.1} degrees high, drawn {:.3} {:.3} points off", self.step.method.name_for(self.step.key.render, self.step.key.output), ask.near, ask.fov_y.to_degrees(), ask.jitter.0, ask.jitter.1);
        }
        self.step.record(c, &ask)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn places_within_a_point_are_spread_and_even() {
        let l: Vec<_> = (0..8).map(super::place).collect();
        assert!(l.iter().all(|p| p.0.abs() < 0.5 && p.1.abs() < 0.5));
        let mean = l.iter().fold((0.0, 0.0), |a, p| (a.0 + p.0 / 8.0, a.1 + p.1 / 8.0));
        assert!(mean.0.abs() < 0.07 && mean.1.abs() < 0.07, "{mean:?}");
        // (No two in the same eighth from left to right.)
        let mut e: Vec<i32> = l.iter().map(|p| ((p.0 + 0.5) * 8.0) as i32).collect();
        e.sort_unstable();
        e.dedup();
        assert!(e.len() >= 7, "{e:?}");
    }
}
