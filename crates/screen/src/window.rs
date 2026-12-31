//! The window's images, a picture's way onto the next of them, and when it is shown: a thread of its own hands each picture to the display
//! at its moment, so whoever draws never waits for that. The device never waits for the window at all: an image is drawn on once the window
//! has given it back, which the processor looks at, for a moment at most. When the display takes no pictures (it sleeps, the PC is
//! locked), the game goes on and none are shown until it does again.

use crate::line::{Line, Place};
use crate::{Hdr, Look, Screen, place};
use gpu::{Access, Gpu, Image, LagStep, Late, Mark, Present, Refusal, Surface, Swapchain, View};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::*};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// For tests: as if the display took no pictures.
pub static ASLEEP: AtomicBool = AtomicBool::new(false);
/// (To compare, `switch finished off`: whether a picture is handed over only once the card has finished it, `Shared::run`.)
pub static FINISHED: AtomicBool = AtomicBool::new(true);

pub struct Window {
    g: &'static Gpu,
    shared: Arc<Shared>,
    screen: Screen,
    /// The size the window has now, in pixels.
    size: fn() -> (u32, u32),
    mode: Present,
    hdr: bool,
    takes_hdr: bool,
    /// The driver has HDR for the display, whether pictures go to it so or not.
    offers_hdr: bool,
    /// When it was last asked for that.
    asked_hdr: Instant,
    more: u32,
    alone: bool,
    /// The images are of another size than the window, or wrong otherwise.
    stale: bool,
    /// The display took no picture for so long that nobody waits for it any more.
    rests: bool,
    trouble: Trouble,
    /// Makes another surface for the window.
    surface: Box<dyn Fn() -> Result<Surface, String> + Send>,
}
/// The driver refuses the window's pictures, one after the other: how many so far, how often the images were made again for it, when the next try may be.
/// (In another port of the author's a player's driver said so for 24 seconds while the card worked on, and the game went on behind a picture that stood still.)
#[derive(Default)]
struct Trouble {
    row: u32,
    tries: u32,
    next: Option<Instant>,
}
/// So many refused in a row are no chance any more.
const ROW: u32 = 3;
/// So long a frame waits for one of the window's images: longer than any display takes for a picture.
const PATIENCE: Duration = Duration::from_millis(150);

/// What the thread that shows shares with who draws.
struct Shared {
    g: &'static Gpu,
    images: Mutex<Swapchain>,
    /// Pictures drawn, in their order: the images' version, which of them, its moment, its place among all, the submission that draws it, and what its frame was told of a limit from outside.
    drawn: Mutex<VecDeque<(u64, usize, Instant, Place, u64, i64)>>,
    more: Condvar,
    stale: AtomicBool,
    /// The driver has lost the window's surface; the system has the display set to HDR.
    lost: AtomicBool,
    hdr_there: AtomicBool,
    /// Pictures refused as they were handed over, since one was taken.
    refused: AtomicU32,
    /// Pictures shown (the frames, those between), those between that came late (their moment had passed by a millisecond when they were
    /// drawn, or the next frame was there already), and microseconds between one picture and the next: the sum of how far each step was from
    /// the one before it.
    counts: [AtomicU64; 4],
    last: Mutex<(Option<Instant>, f64)>,
    /// The pictures in line for the display, with V-Sync, where the device tells when one is on the screen; its step in nanoseconds.
    line: (Mutex<Line>, Condvar),
    step: AtomicU64,
    /// With V-Sync the display took a picture: when, in microseconds since `began`. (0: it doesn't pace anything now.)
    took: AtomicU64,
    began: Instant,
    /// Pictures really wait for the display's steps: a driver may not have the way asked for (AMD's on Windows has no "newest picture at each step").
    waits: AtomicBool,
    /// So many pictures may wait for their moments at a time.
    wait: AtomicU32,
    /// NVIDIA's Reflex is told where frames are; AMD's Anti-Lag, up to which picture (0: not at all).
    marks: AtomicBool,
    lag: AtomicU64,
}
/// The number a picture is handed over with: higher for each that comes after another.
pub fn number_of((frame, between): Place) -> u64 {
    frame * 16 + between as u64
}
/// For tests, which show their window behind all others, where the system takes few of its pictures (`SCREEN_PRETENDS=<rate>`): with V-Sync a display that isn't there takes one at each of its steps,
/// in line as a real one would, while the window itself waits for nothing.
static PRETENDS: std::sync::LazyLock<Option<f64>> = std::sync::LazyLock::new(|| std::env::var("SCREEN_PRETENDS").ok()?.parse().ok().filter(|r| *r > 1.0));
/// So long nobody hears of a picture on its way before the display counts as taking none.
const SILENCE: Duration = Duration::from_millis(250);

/// What is shown: an image of a frame, its number in the device's table, its size.
pub struct Shown<'a> {
    pub image: &'a Image,
    pub number: u32,
    pub size: (u32, u32),
    /// It is worth waiting for one of the window's images. (Not while something is loaded: the game goes on by its frames, and whoever waits there loads longer.)
    pub waits: bool,
}

impl Shared {
    /// The window's images, while nobody hands one over (that may wait for the display); until then at most.
    fn images(&self, until: Instant) -> Option<MutexGuard<'_, Swapchain>> {
        loop {
            match self.images.try_lock() {
                Ok(g) => return Some(g),
                Err(_) if Instant::now() >= until => return None,
                Err(_) => std::thread::sleep(Duration::from_micros(100)),
            }
        }
    }
    /// The pretended display: at each of its steps the first picture in line comes onto it.
    fn pretend(&self, rate: f64) {
        let step = Duration::from_secs_f64(1.0 / rate);
        let mut next = Instant::now();
        loop {
            next = (next + step).max(Instant::now() - step);
            while let Some(left) = next.checked_duration_since(Instant::now()).filter(|l| !l.is_zero()) {
                if left > Duration::from_micros(1500) { std::thread::sleep(left - Duration::from_millis(1)) } else { std::thread::yield_now() }
            }
            let mut l = self.line.0.lock().unwrap();
            l.came(next, step);
            drop(l);
            self.line.1.notify_all();
        }
    }
    /// Asks for each picture on its way whether it is on the screen, one after the other. (One thread alone: the driver tells a second one only at the next
    /// picture. And while nothing else is done with the images.)
    fn ask(&self) {
        loop {
            let (number, since) = {
                let mut l = self.line.0.lock().unwrap();
                loop {
                    match l.on_the_way.front() {
                        Some(x) => break (x.0, x.2),
                        None => l = self.line.1.wait(l).unwrap(),
                    }
                }
            };
            let there = self.images.lock().unwrap().on_screen(number);
            let mut l = self.line.0.lock().unwrap();
            // (Another window's images since, or none on the way any more.)
            if l.on_the_way.front().is_none_or(|x| x.0 != number) {
                continue;
            }
            match there {
                Some(true) => l.came(Instant::now(), Duration::from_nanos(self.step.load(Relaxed))),
                Some(false) if since.elapsed() < SILENCE => {
                    drop(l);
                    std::thread::sleep(Duration::from_micros(200));
                    continue;
                }
                _ => l.given_up(),
            }
            self.line.1.notify_all();
        }
    }
    /// Hands the pictures over, each at its moment. (One whose moment is still to come goes at once when more wait than may, `wait`.)
    fn run(&self) {
        let mut number = 0;
        loop {
            let (version, i, when, of, drawn, told) = {
                let mut q = self.drawn.lock().unwrap();
                loop {
                    let Some(&(_, _, when, ..)) = q.front() else {
                        q = self.more.wait(q).unwrap();
                        continue;
                    };
                    // (Behind a limit from outside each goes as soon as it is ready: that one lets them go evenly by itself.)
                    let left = if crate::outside::rate().is_some() { Duration::ZERO } else { when.saturating_duration_since(Instant::now()) };
                    // (Not for longer than there are images for others: with pictures between two frames these and the next frame wait at the same time.)
                    if left.is_zero() || q.len() > self.wait.load(Relaxed) as usize {
                        break q.pop_front().unwrap();
                    }
                    // (The system's sleep is good to half a millisecond or so; the rest is waited for awake.)
                    drop(q);
                    if left > Duration::from_micros(1500) {
                        std::thread::sleep((left - Duration::from_millis(1)).min(Duration::from_millis(1)));
                    } else {
                        std::thread::yield_now();
                    }
                    q = self.drawn.lock().unwrap();
                }
            };
            // (**Finished first**, where the display has a queue of its own: what other programs draw on the picture as it is handed over, RivaTuner's overlay for one, would come under it else
            // (`Swapchain::present`). NVIDIA's Reflex and AMD's Anti-Lag count on pictures going out at once: there they go behind what draws them, on the same queue, as in most games. The wait is
            // another port's, `crates/iss/src/graphics/screen.rs`, whose pictures have it for their even steps.)
            let first = FINISHED.load(Relaxed) && self.g.shows_beside();
            let makers = first && (self.marks.load(Relaxed) || self.lag.load(Relaxed) != 0);
            if first && !makers {
                self.g.wait(drawn);
            }
            let now = Instant::now();
            let between = of.1 != 0;
            {
                let mut images = self.images.lock().unwrap();
                // (Drawn for a window that has changed since: that image is gone.)
                if images.version != version {
                    continue;
                }
                number = number_of(of).max(number + 1);
                let marks = self.marks.load(Relaxed);
                if marks {
                    images.reflex_mark(number, Mark::PresentBegin);
                }
                // (One whose beginning Anti-Lag wasn't told of isn't told either.)
                if number <= self.lag.load(Relaxed) && !between {
                    self.g.anti_lag(Some((LagStep::Present, number)));
                }
                // (How long the window takes for it tells of a limit from outside: `outside`.)
                let began = Instant::now();
                crate::outside::hold();
                let r = images.present(i, number, makers);
                if r.is_ok() {
                    crate::outside::handed(began, Instant::now(), (images.mode == Present::Wait).then(|| Duration::from_nanos(self.step.load(Relaxed))).filter(|s| !s.is_zero()), told);
                }
                if marks {
                    images.reflex_mark(number, Mark::PresentEnd);
                }
                if r.is_ok() {
                    self.refused.store(0, Relaxed);
                }
                match r {
                    Ok(()) if images.mode == Present::Wait => {
                        self.took.store(self.began.elapsed().as_micros() as u64, Relaxed);
                        if images.tells() {
                            self.line.0.lock().unwrap().on_the_way.push_back((number, of, Instant::now()));
                            self.line.1.notify_all();
                        }
                    }
                    Ok(()) => self.took.store(0, Relaxed),
                    Err(Refusal::Changed) => self.stale.store(true, Relaxed),
                    Err(Refusal::Lost) => {
                        self.lost.store(true, Relaxed);
                        self.stale.store(true, Relaxed);
                    }
                    Err(Refusal::Other(e)) => {
                        if self.refused.fetch_add(1, Relaxed) < ROW {
                            gpu::say(1, &format!("the window: {e}"));
                        }
                    }
                }
            }
            self.counts[between as usize].fetch_add(1, Relaxed);
            if between && now.saturating_duration_since(when) > Duration::from_millis(1) {
                self.counts[2].fetch_add(1, Relaxed);
            }
            let mut l = self.last.lock().unwrap();
            if let Some(t) = l.0 {
                let step = (now - t).as_secs_f64() * 1e6;
                self.counts[3].fetch_add((step - l.1).abs() as u64, Relaxed);
                l.1 = step;
            }
            l.0 = Some(now);
        }
    }
}

/// When pictures are on the screen (`Window::shows`).
#[derive(Clone)]
pub struct Shows(Arc<Shared>);
impl Shows {
    /// With V-Sync the display takes a picture at each of its steps now: frames need no other limit as high as its rate.
    pub fn paces(&self) -> bool {
        let took = self.0.took.load(Relaxed);
        took != 0 && self.0.began.elapsed().as_micros() as u64 <= took + 100_000
    }
    /// `frame` is about to begin: with V-Sync this waits until no more pictures than need to stand in line for the display (`line`), where the device
    /// tells that. `pictures`: shown from one frame to the next; `rate`: the display's.
    pub fn begin(&self, frame: u64, pictures: u32, rate: f64) {
        let step = Duration::from_secs_f64(1.0 / rate.clamp(20.0, 1000.0));
        self.0.step.store(step.as_nanos() as u64, Relaxed);
        if !self.paces() {
            return;
        }
        // (Longer than it can take: then none comes, as while something is loaded without a picture, and nobody waits until one does.)
        let until = Instant::now() + step * 3 + Duration::from_millis(5);
        let mut l = self.0.line.0.lock().unwrap();
        let before = l.before(frame, pictures);
        while !l.quiet && (l.seen < before || l.is_full()) {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                l.quiet = true;
                return;
            }
            l = self.0.line.1.wait_timeout(l, left).unwrap().0;
        }
    }
    /// What NVIDIA's driver is to do for frames that begin late, for the window's images now and later.
    pub fn reflex(&self, how: Late) {
        self.0.marks.store(how.says, Relaxed);
        self.0.images.lock().unwrap().reflex(how);
    }
    /// Tells Reflex where a frame of the game's is.
    pub fn mark(&self, frame: u64, at: Mark) {
        self.0.images.lock().unwrap().reflex_mark(number_of((frame, 0)), at);
    }
    /// Until Reflex says that the next frame may begin, so long at most.
    pub fn reflex_waits(&self, most: Duration) {
        let asked = self.0.images.lock().unwrap().reflex_asks();
        // (The images are free again while it waits.)
        if let Some(n) = asked {
            self.0.g.reflex_waits(n, most);
        }
    }
    /// A frame reads the controls next: AMD's Anti-Lag 2 holds it up as long as it has to. None: from now on not.
    pub fn anti_lag(&self, frame: Option<u64>) {
        let n = frame.map(|f| number_of((f, 0)));
        self.0.g.anti_lag(n.map(|n| (LagStep::Input, n)));
        self.0.lag.store(n.unwrap_or(0), Relaxed);
    }
    /// How many pictures a second the display really takes from this window, where that is what holds them up (`Line::takes`).
    pub fn takes(&self) -> Option<f64> {
        if self.paces() { self.0.line.0.lock().unwrap().takes() } else { None }
    }
    /// Since this was last asked, with V-Sync: pictures that came onto the screen, those that came late, the longest time between two in microseconds.
    pub fn told(&self) -> (u32, u32, u32) {
        std::mem::take(&mut self.0.line.0.lock().unwrap().told)
    }
    /// The game's own frames that came onto the screen since this was last asked, and when.
    pub fn came(&self) -> Vec<(u64, Instant)> {
        std::mem::take(&mut self.0.line.0.lock().unwrap().came)
    }
}

impl Window {
    /// `surface` makes one for the window, now and again whenever the driver has lost it.
    pub fn new(g: &'static Gpu, surface: Box<dyn Fn() -> Result<Surface, String> + Send>, size: fn() -> (u32, u32), mode: Present, hdr: bool) -> Result<Window, String> {
        let s = surface()?;
        let images = g.swapchain(s, size(), mode, hdr)?;
        let shared = Arc::new(Shared { g, waits: AtomicBool::new(images.mode == Present::Wait), wait: AtomicU32::new(3), marks: AtomicBool::new(false), lag: AtomicU64::new(0), images: Mutex::new(images), drawn: Mutex::default(), more: Condvar::new(), stale: AtomicBool::new(false), lost: AtomicBool::new(false), hdr_there: AtomicBool::new(false), refused: AtomicU32::new(0), counts: Default::default(), line: (Mutex::new(Line::new()), Condvar::new()), step: AtomicU64::new(16_666_667), took: AtomicU64::new(0), began: Instant::now(), last: Mutex::default() });
        let to = shared.clone();
        std::thread::Builder::new().name("shows".into()).spawn(move || to.run()).map_err(|e| e.to_string())?;
        if g.caps.present_wait {
            let of = shared.clone();
            std::thread::Builder::new().name("on the screen".into()).spawn(move || match *PRETENDS { Some(rate) => of.pretend(rate), None => of.ask() }).map_err(|e| e.to_string())?;
        }
        let offers_hdr = shared.images.lock().unwrap().offers_hdr();
        Ok(Window { g, shared, screen: Screen::new(g)?, size, mode, hdr, takes_hdr: false, offers_hdr, asked_hdr: Instant::now(), more: 0, alone: false, stale: false, rests: false, trouble: Trouble::default(), surface })
    }
    /// Whether pictures wait for the display's steps, whatever was asked for.
    pub fn waits(&self) -> bool {
        self.shared.waits.load(Relaxed)
    }
    /// Whether the last picture went to a display that is set to HDR.
    pub fn takes_hdr(&self) -> bool {
        self.takes_hdr
    }
    /// Whether the driver has HDR for the display (looked at every two seconds).
    pub fn offers_hdr(&self) -> bool {
        self.offers_hdr
    }
    /// How frames wait for the display from now on, whether an HDR display gets HDR, how many pictures between two frames there may be.
    /// `alone`: the player wants the screen for the game alone. `hdr_there`: the system has the display set to HDR.
    pub fn set(&mut self, mode: Present, hdr: bool, more: u32, alone: bool, hdr_there: bool) {
        self.stale |= (mode, hdr, more, alone) != (self.mode, self.hdr, self.more, self.alone);
        (self.mode, self.hdr, self.more, self.alone) = (mode, hdr, more, alone);
        self.shared.hdr_there.store(hdr_there, Relaxed);
        self.shared.wait.store((more + 1).max(3), Relaxed);
    }
    /// When pictures are on the screen, for whoever begins the frames.
    pub fn shows(&self) -> Shows {
        Shows(self.shared.clone())
    }
    /// Pictures shown since this was last asked: frames, pictures between them, how many of these came late; and how uneven the steps from
    /// one to the next were, in microseconds.
    pub fn shown(&self) -> (u64, u64, u64, u64) {
        let [a, b, c, d] = std::array::from_fn(|i| self.shared.counts[i].swap(0, Relaxed));
        (a, b, c, d / (a + b).max(1))
    }
    /// Pictures are refused, `row` in a row by now: the images are made again, later for a new surface, at longer and longer intervals.
    fn refused(&mut self, row: u32) {
        let t = &mut self.trouble;
        t.row = row;
        if row < ROW || t.next.is_some_and(|n| Instant::now() < n) {
            return;
        }
        t.tries += 1;
        t.next = Some(Instant::now() + Duration::from_secs(1 << t.tries.min(5)).min(Duration::from_secs(30)));
        gpu::say(1, &format!("the window takes no pictures, {row} in a row were refused: made again (try {})", t.tries));
        if t.tries > 1 {
            match (self.surface)() {
                Ok(s) => self.shared.images.lock().unwrap().resurface(s),
                Err(e) => gpu::say(1, &format!("no new surface for the window: {e}")),
            }
        }
        self.stale = true;
    }
    /// Shows a picture (`show_now`), and sees to it that a window whose pictures are refused gets others.
    pub fn show(&mut self, p: &Shown, look: &Look, when: Instant, of: Place) -> Result<bool, String> {
        let r = self.show_now(p, look, when, of);
        let handed = self.shared.refused.load(Relaxed);
        let row = if r.is_err() { self.trouble.row.max(handed) + 1 } else { handed };
        if row > 0 {
            self.refused(row);
        } else if r == Ok(true) && self.trouble.row > 0 {
            gpu::say(0, &format!("the window takes pictures again, after {} refused", self.trouble.row));
            self.trouble = Trouble::default();
        }
        // (Told in the log as it is dealt with.)
        if r.is_err() && row >= ROW { Ok(false) } else { r }
    }
    /// Shows a picture that was drawn by what the device already has to do, at a moment. `of`: its place among all pictures (one between two
    /// frames is left out where no image comes free in time). False: there is nothing to show it on (minimized, or the display takes nothing).
    fn show_now(&mut self, p: &Shown, look: &Look, when: Instant, of: Place) -> Result<bool, String> {
        let between = of.1 != 0;
        let size = (self.size)();
        if size.0 == 0 || size.1 == 0 {
            return Ok(false);
        }
        self.stale |= self.shared.stale.swap(false, Relaxed);
        let mut lost = self.shared.lost.swap(false, Relaxed);
        // (One between two frames is worth waiting for until a step of the display's behind its moment: the thread that shows holds the images for as long as the display takes to accept one. Until
        // 2026-12-26 it was left out at once, and three of four were made for nothing.)
        let step = Duration::from_nanos(self.shared.step.load(Relaxed));
        let until = if self.rests || !p.waits { Instant::now() } else if between { when.max(Instant::now()) + step } else { Instant::now() + PATIENCE };
        let shared = self.shared.clone();
        let (images, next) = loop {
            let Some(mut images) = shared.images(until) else { return self.nothing(between || !p.waits) };
            self.stale |= size != (images.width, images.height);
            // (HDR is wished for, but the display wasn't set to it, or isn't any more: looked at again every two seconds, but only while the system says that the display is set to HDR. A driver may take
            // its time over the answer, up to 10 s where it hangs, and the picture waits: found by another port of the author's, f8526f1.)
            if self.shared.hdr_there.load(Relaxed) != self.offers_hdr && self.asked_hdr.elapsed() > Duration::from_secs(2) {
                self.asked_hdr = Instant::now();
                self.offers_hdr = images.offers_hdr();
                self.offers_hdr &= self.shared.hdr_there.load(Relaxed);
                self.stale |= self.hdr && self.offers_hdr != images.hdr.is_some();
            }
            // (The driver has lost its surface, as when another program takes the screen for itself or the driver starts anew: another one at once. Two seconds went by until 2026-12-26.)
            if std::mem::take(&mut lost) {
                gpu::say(1, "the window's surface is lost: another one is made");
                images.resurface((self.surface)()?);
            }
            if self.stale {
                // (What was drawn into the old images goes with them.)
                shared.drawn.lock().unwrap().clear();
                shared.line.0.lock().unwrap().given_up();
                (images.more, images.alone) = (self.more, self.alone);
                if !images.resize(size, self.mode, self.hdr)? {
                    return Ok(false);
                }
                shared.waits.store(images.mode == Present::Wait, Relaxed);
                self.stale = false;
            }
            // (A pretended display has no more room than a real one: its line and what is drawn for it take the images.)
            let full = PRETENDS.is_some() && images.mode == Present::Wait && shared.line.0.lock().unwrap().on_the_way.len() + shared.drawn.lock().unwrap().len() + 2 > images.images.len();
            match if ASLEEP.load(Relaxed) || full { Ok(None) } else { images.take() } {
                Ok(Some(i)) => break (images, i),
                Ok(None) => {}
                Err(Refusal::Changed) => self.stale = true,
                Err(Refusal::Lost) => (lost, self.stale) = (true, true),
                Err(Refusal::Other(e)) => return Err(e),
            }
            let late = Instant::now() >= until;
            // (Where none ever came the way they are asked for there is another: Intel's.)
            if late && !between && p.waits && !ASLEEP.load(Relaxed) && images.another_way() {
                self.stale = true;
                return Ok(false);
            }
            // (The thread that shows needs them meanwhile: it is what gives images back.)
            drop(images);
            if late {
                return self.nothing(between || !p.waits);
            }
            std::thread::sleep(Duration::from_micros(200));
        };
        if std::mem::take(&mut self.rests) {
            gpu::say(0, "the display takes pictures again");
        }
        let (to, view): (&Image, &View) = (&images.images[next.index], &images.views[next.index]);
        let window = (images.width, images.height);
        let mut c = self.g.commands()?;
        c.image(p.image, Access::All, Access::Read);
        c.taken(to);
        c.barriers();
        // (What the display takes is known here.)
        let usual = Hdr { linear: false, paper: 200.0, peak: 200.0 };
        let look = Look { hdr: images.hdr.map(|linear| Hdr { linear, ..look.hdr.unwrap_or(usual) }), ..*look };
        self.takes_hdr = images.hdr.is_some();
        self.screen.draw(&mut c, p.number, p.size, view, window, place(p.size, window, true), &look)?;
        c.image(to, Access::Color, Access::Present);
        c.barriers();
        let drawn = self.g.submit(vec![c.finish()], next.wait.as_slice(), Some(images.signal(next.index)))?;
        let mut images = images;
        next.wait.into_iter().for_each(|s| images.waits(s, drawn));
        let version = images.version;
        drop(images);
        shared.drawn.lock().unwrap().push_back((version, next.index, when, of, drawn, crate::outside::told()));
        shared.more.notify_one();
        Ok(true)
    }
    /// No image came: a picture between two frames is left out, and so is one that isn't worth waiting for; for a frame that waited, the display takes nothing now.
    fn nothing(&mut self, left_out: bool) -> Result<bool, String> {
        if !left_out && !std::mem::replace(&mut self.rests, true) {
            gpu::say(1, "the display takes no pictures now: the game goes on without showing any");
        }
        Ok(false)
    }
}
