//! A test run's watch over its own pictures (the author's wish, 2026-12-23): every picture that is shown, the game's own and those between, is
//! put against those around it on the card (`watch`), and what flashes, flickers, changes its shade, stays behind, comes twice or pops is
//! kept with its place and the settings it was made with. Of all other pictures nothing is left.
//!
//! On in every test run (`--test`), off with `--no-watch` (for measuring speed: it takes about a millisecond of an RTX 4090 a picture at
//! 2560x1440) and always off for players. `watch on|off` in a list of steps.
//!
//! Into the run's folder under `watch`: `found.txt`, a line an event and one for each stretch of the same settings, and for each of the
//! `MOST` strongest events of a kind in each part of the run a picture: the one before, itself and the one after, whole with the place framed, and close up.
//! `tools/watched.py` sums them up at a run's end (`tools/play.sh`).
//!
//! `crates/watch` and the way this is built are another port's (`render/watching.rs` there), made to fit this one.

use crate::{between, display, film, files, movies, say, upscaler};
use draw::images::Held;
use draw::picture::{self, Picture};
use draw::{Card, Eye, Frame};
use gpu::Access;
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::*};
use std::sync::{Mutex, mpsc};
use std::time::{Duration, Instant};
use watch::judge::{Event, Found, Judge, Kind, Seen};

static ON: AtomicBool = AtomicBool::new(false);
/// Events of each kind whose pictures are kept, the strongest, for each part of a run (`part`), and how many files in all.
const MOST: usize = 10;
const MOST_FILES: usize = 1000;
/// Which part of the run this is.
static PART: AtomicU64 = AtomicU64::new(0);
/// A new part begins (a list of steps says so by a `say` that begins with `==`: another mission, say): what it shows isn't weighed against what the ones
/// before did.
pub fn part() {
    PART.fetch_add(1, Relaxed);
}
/// Events that are said in the log too, at most.
const SAID: u64 = 60;
/// Pictures of which it is remembered where they were made.
const TOLD: usize = 256;

/// Where and how a picture was made.
#[derive(Clone, Debug, Default)]
struct Told {
    number: u64,
    frame: u64,
    /// How far on from its frame it lies, in milliseconds (none: the game's own).
    after: Option<f64>,
    seconds: f64,
    clock: i32,
    /// Where the scene's camera stood (centimetres) and looked; none: no scene was drawn.
    camera: Option<([f64; 3], [f64; 3])>,
    /// A movie played: its pictures come as often as it wants.
    movie: bool,
    world: String,
}
impl Told {
    fn way(&self) -> String {
        match self.after {
            Some(ms) => format!("{ms:.1} ms after frame {}", self.frame),
            None => format!("frame {}", self.frame),
        }
    }
    fn place(&self) -> String {
        let at = match self.camera {
            Some((p, d)) => format!("camera at {:.0} {:.0} {:.0} looking {:.2} {:.2} {:.2}", p[0], p[1], p[2], d[0], d[1], d[2]),
            None => "no scene".into(),
        };
        format!("{:.1} s, clock {}, {}{}, {at}", self.seconds, self.clock, if self.world.is_empty() { "no world" } else { &self.world }, if self.movie { ", a movie plays" } else { "" })
    }
}

/// The scene's camera of the game's last frames, for what no picture tells: that it stood or looked somewhere else for a single frame.
static CAMERAS: Mutex<Vec<Told>> = Mutex::new(Vec::new());
/// How far the middle one of three frames is off the way from the first to the last: centimetres and degrees, if that is a jump there and
/// back and not a movement.
fn jumped(l: &[Told]) -> Option<(f64, f64)> {
    let [Some(a), Some(b), Some(c)] = [l.first()?.camera, l.get(1)?.camera, l.get(2)?.camera] else { return None };
    let far = |a: [f64; 3], b: [f64; 3]| (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f64>().sqrt();
    let middle = |a: [f64; 3], c: [f64; 3]| -> [f64; 3] { std::array::from_fn(|i| (a[i] + c[i]) / 2.0) };
    let (off, on) = (far(b.0, middle(a.0, c.0)), far(a.0, c.0));
    // (Of directions that far apart as good as the angle, in degrees.)
    let (turned, on_turned) = (far(b.1, middle(a.1, c.1)).to_degrees(), far(a.1, c.1).to_degrees());
    (off > 15.0 && off > 1.5 * on || turned > 3.0 && turned > 1.5 * on_turned).then_some((off, turned))
}

/// Pictures of an event that are wanted: the one it was found in, and those it was put between.
struct Want {
    found: Found,
    file: PathBuf,
}

/// What stays with the renderer.
struct Now {
    watch: watch::Watch,
    number: u64,
    /// The card's words on their way, with the submission they come with; copies of pictures for files, the same.
    looks: VecDeque<(u64, watch::Look)>,
    copies: VecDeque<(u64, Want, Vec<watch::Copy>)>,
    wants: Vec<Want>,
}
static NOW: Mutex<Option<Now>> = Mutex::new(None);
static MADE: Mutex<VecDeque<Told>> = Mutex::new(VecDeque::new());

enum Job {
    /// Pictures of another size from now on: theirs and their grid's.
    Anew((u32, u32), (u32, u32)),
    Look(watch::Look),
    End(mpsc::Sender<()>),
}
static TO: Mutex<Option<mpsc::Sender<Job>>> = Mutex::new(None);
/// Pictures taken, those that couldn't be, looks read, events, pictures of them written, the camera's jumps.
static COUNTS: [AtomicU64; 6] = [const { AtomicU64::new(0) }; 6];
/// Files being written.
static WRITING: AtomicU64 = AtomicU64::new(0);

pub fn on() -> bool {
    ON.load(Relaxed)
}
/// The watch begins (`on`) or rests.
pub fn set(on: bool) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    if on {
        ONCE.call_once(|| {
            if let Some(k) = draw::card() {
                *k.eye.lock() = Some(Box::new(Sees));
            }
        });
    }
    if ON.swap(on, Relaxed) != on {
        say!("the watch over the pictures: {}", if on { "on" } else { "off" });
    }
}

struct Sees;
impl Eye for Sees {
    fn see(&mut self, k: &'static Card, h: &'static Held, f: &Frame, after: Option<Duration>) {
        if !ON.load(Relaxed) {
            return;
        }
        let mut now = NOW.lock().unwrap();
        if let Err(e) = take(&mut now, k, h, f, after) {
            if COUNTS[1].fetch_add(1, Relaxed).wrapping_add(1).is_power_of_two() {
                say!("the watch: frame {} goes unwatched: {e}", f.number);
            }
        }
    }
}

fn send(j: Job) {
    let mut to = TO.lock().unwrap();
    let to = to.get_or_insert_with(|| {
        let (to, from) = mpsc::channel();
        let _ = std::thread::Builder::new().name("watch".into()).spawn(move || {
            sys::thread::set_rank(sys::thread::Rank::Behind);
            sys::cores::mine(sys::cores::Side::Away);
            judging(from)
        });
        to
    });
    let _ = to.send(j);
}

fn told(f: &Frame, number: u64, after: Option<Duration>) -> Told {
    Told {
        number,
        frame: f.number,
        after: after.map(|d| d.as_secs_f64() * 1e3),
        seconds: crate::log::seconds(),
        clock: film::clock(),
        camera: between::View::read(&f.notes).map(|v| v.looks()),
        movie: movies::playing(),
        world: files::world(),
    }
}

/// A picture that all of the card's work for is handed over: into the watch's, behind it.
fn take(now: &mut Option<Now>, k: &'static Card, h: &'static Held, f: &Frame, after: Option<Duration>) -> Result<(), String> {
    let d = h.image.desc;
    let (size, format) = ((d.width, d.height), d.format.srgb_pair().map_or(d.format, |p| p.0));
    // (The game's pictures are an ordinary display's; for HDR this has to be told.)
    let linear = false;
    if now.as_ref().is_none_or(|n| !n.watch.fits(size, format, linear)) {
        let from = now.as_ref().map_or(0, |n| n.number);
        // (What the card still has to do for the old one keeps what it uses: the device layer lets go of it only then.)
        *now = None;
        let w = watch::Watch::new(k.g, size, format, linear)?;
        say!("the watch: pictures of {}x{} ({}) from frame {} on, {} MiB of the card's memory", size.0, size.1, format.name(), f.number, w.bytes() >> 20);
        send(Job::Anew(size, w.grid()));
        *now = Some(Now { watch: w, number: from + 1000, looks: VecDeque::new(), copies: VecDeque::new(), wants: Vec::new() });
    }
    let n = now.as_mut().unwrap();
    done(n, k.g.finished());
    n.number += 1;
    let number = n.number;
    let of = told(f, number, after);
    if after.is_none() {
        let mut l = CAMERAS.lock().unwrap();
        l.push(of.clone());
        if l.len() > 3 {
            l.remove(0);
        }
        if l.len() == 3
            && l[0].frame + 2 == l[2].frame
            && let Some((cm, degrees)) = jumped(&l)
            && COUNTS[5].fetch_add(1, Relaxed) < SAID
        {
            say!("the watch: the camera jumped for one frame, {cm:.0} cm and {degrees:.1} degrees off its way, in frame {}: {}", l[1].frame, l[1].place());
        }
    }
    {
        let mut m = MADE.lock().unwrap();
        m.push_back(of);
        if m.len() > TOLD {
            m.pop_front();
        }
    }
    let mut c = k.g.commands()?;
    c.image(h.image, Access::All, Access::CopyFrom);
    c.barriers();
    // (Those wanted first: this picture takes the place of the oldest.)
    let mut copies = Vec::new();
    for w in std::mem::take(&mut n.wants) {
        let (m, s) = (w.found.number, w.found.span);
        let l: Vec<_> = [m.saturating_sub(s), m, m + s].iter().filter_map(|&x| n.watch.keep(&mut c, x).ok().flatten()).collect();
        if l.len() == 3 {
            copies.push((w, l));
        }
    }
    let looks = n.watch.take(&mut c, h.image, number)?;
    c.buffers(Access::All, Access::Host);
    c.image(h.image, Access::CopyFrom, Access::All);
    c.barriers();
    let at = k.g.submit(vec![c.finish()], &[], None)?;
    n.looks.extend(looks.into_iter().map(|l| (at, l)));
    n.copies.extend(copies.into_iter().map(|(w, l)| (at, w, l)));
    COUNTS[0].fetch_add(1, Relaxed);
    Ok(())
}

/// The card has done its work up to submission `at`.
fn done(n: &mut Now, at: u64) {
    while n.looks.front().is_some_and(|l| l.0 <= at) {
        let (_, l) = n.looks.pop_front().unwrap();
        send(Job::Look(l));
    }
    while n.copies.front().is_some_and(|l| l.0 <= at) {
        let (_, w, l) = n.copies.pop_front().unwrap();
        WRITING.fetch_add(1, Relaxed);
        let write = move || {
            sys::cores::mine(sys::cores::Side::Away);
            let (px, pw, ph) = sheet(&w.found, l);
            match picture::png(&w.file, pw, ph, &px) {
                Ok(()) => drop(COUNTS[4].fetch_add(1, Relaxed)),
                Err(e) => say!("the watch: {}: {e}", w.file.display()),
            }
            WRITING.fetch_sub(1, Relaxed);
        };
        if std::thread::Builder::new().name("watch writes".into()).spawn(write).is_err() {
            WRITING.fetch_sub(1, Relaxed);
        }
    }
}

/// A part of a picture (from x, y; so wide, so high) as `to` points: each the mean of those it stands for.
fn smaller(px: &[u8], width: u32, part: [u32; 4], to: (u32, u32)) -> Vec<u8> {
    let [x0, y0, w, h] = part.map(|v| v as usize);
    let (tw, th) = (to.0 as usize, to.1 as usize);
    let mut out = Vec::with_capacity(tw * th * 3);
    for y in 0..th {
        let (a, b) = (y0 + y * h / th, (y0 + (y + 1) * h / th).max(y0 + y * h / th + 1));
        for x in 0..tw {
            let (l, r) = (x0 + x * w / tw, (x0 + (x + 1) * w / tw).max(x0 + x * w / tw + 1));
            for c in 0..3 {
                let sum: usize = (a..b).flat_map(|v| (l..r).map(move |u| (v * width as usize + u) * 3 + c)).map(|i| px[i] as usize).sum();
                out.push((sum / ((b - a) * (r - l))) as u8);
            }
        }
    }
    out
}

/// Before, itself, after: whole, 640 wide, with what was found framed; below, the place close up.
fn sheet(f: &Found, l: Vec<watch::Copy>) -> (Vec<u8>, u32, u32) {
    const W: u32 = 640;
    let (w, h) = l[0].size;
    let low = (h * W / w).max(1);
    // The part close up: as the picture is, or all that was found and some around it, in 16:9.
    let (cx, cy) = ((f.at[0] + f.at[2]) / 2, (f.at[1] + f.at[3]) / 2);
    let wide = W.max((f.at[2] - f.at[0]) * 5 / 4).max((f.at[3] - f.at[1]) * 5 / 4 * 16 / 9).min(w).min(h * 16 / 9);
    let high = (wide * 9 / 16).min(h);
    let (x, y) = (cx.saturating_sub(wide / 2).min(w - wide), cy.saturating_sub(high / 2).min(h - high));
    let near = W * 9 / 16;
    let (tw, th) = (3 * W, low + near);
    let mut out = vec![255u8; (tw * th * 3) as usize];
    for (k, c) in l.into_iter().enumerate() {
        let px = Picture::of(c.buffer, w, h, c.format).pixels(1.0);
        let mut lay = |from: &[u8], high: u32, top: u32| {
            for r in 0..high {
                let to = (((top + r) * tw + k as u32 * W) * 3) as usize;
                out[to..to + (W * 3) as usize].copy_from_slice(&from[(r * W * 3) as usize..((r + 1) * W * 3) as usize]);
            }
        };
        lay(&smaller(&px, w, [0, 0, w, h], (W, low)), low, 0);
        lay(&smaller(&px, w, [x, y, wide, high], (W, near)), near, low);
        // The frame.
        let s = |v: u32, of: u32, to: u32| (v * to / of).min(to - 1);
        let (x0, y0, x1, y1) = (s(f.at[0], w, W), s(f.at[1], h, low), s(f.at[2], w, W), s(f.at[3], h, low));
        let mut dot = |x: u32, y: u32| {
            let i = ((y * tw + k as u32 * W + x) * 3) as usize;
            out[i..i + 3].copy_from_slice(&[255, 40, 40]);
        };
        for x in x0..=x1 {
            dot(x, y0);
            dot(x, y1);
        }
        for y in y0..=y1 {
            dot(x0, y);
            dot(x1, y);
        }
    }
    (out, tw, th)
}

/// What makes the pictures now.
fn settings() -> String {
    let (out, render) = display::sizes();
    let limit = display::LIMIT.load(Relaxed) as f64 / 1e3;
    format!("{}x{} from {}x{} by {}, {} shown for each of the game's, limit {limit}", out.0, out.1, render.0, render.1, upscaler::name(), between::share())
}

/// How much more than its least an event's strength is.
fn worth(f: &Found) -> f32 {
    f.by / match f.kind {
        Kind::Flash => 30.0,
        Kind::Shade => 60.0,
        Kind::Behind => 6.0,
        Kind::Uneven => 20.0,
        Kind::Back | Kind::Twice => 2.0,
        Kind::Pop => 45.0,
        Kind::Flicker => 2.0,
        Kind::Double => 10.0,
        Kind::Unlike => 3.0,
    }
}

fn line(e: &Event, told: &str) -> String {
    let f = &e.worst;
    let span = if f.span > 1 { ", against those four before and after" } else { "" };
    let told = if f.kind == Kind::Unlike {
        format!("{told}; pictures between are always {:.1} of 255 {} there than the game's own", f.often.abs(), if f.often > 0.0 { "brighter" } else { "darker" })
    } else if f.often > 0.0 { format!("{told}; it changes in up to {:.0} % of the pictures", 100.0 * f.often) } else { told.to_string() };
    format!("#{} {} of {:.0} ({:.1} times what counts) in {} of the pictures {} to {}, the worst {}, at {} {} to {} {}{span}; {told}", e.id, f.kind.name(), f.by, worth(f), e.times, e.first, e.last, f.number, e.at[0], e.at[1], e.at[2], e.at[3])
}

fn made(number: u64) -> Option<Told> {
    MADE.lock().unwrap().iter().find(|t| t.number == number).cloned()
}

/// What a stretch of pictures under the same settings was like.
fn stretch(s: &Seen, set: &str) -> String {
    let (still, moving) = (s.still.max(1) as f64, s.moving.max(1) as f64);
    let between = if s.between > 0 { format!("; {} between while moving, on average {:.3} of the way", s.between, s.on_the_way / s.between as f64) } else { String::new() };
    let part = |k: usize| s.double[k].map(|n| format!("{:.1}", 100.0 * n as f64 / s.parts[k].max(1) as f64)).join(", ");
    let double = if s.parts[0] + s.parts[1] > 0 { format!("; of {} parts that move in the game's pictures {} % show 0.2, 0.4, 0.6, 0.8 of the one before too, of {} in those between {} %", s.parts[1], part(1), s.parts[0], part(0)) } else { String::new() };
    format!("{} pictures: {} standing (detail {:.2}, {:.3} from one to the next), {} moving (detail {:.2}){between}{double}; {set}", s.pictures, s.still, s.detail[0] / still, s.restless / still, s.moving, s.detail[1] / moving)
}

/// What the thread that reads the card's words has: the judge, what was said of each event, the files kept.
struct Desk {
    judge: Judge,
    told: HashMap<u32, String>,
    /// (Events are counted through the whole run, a change of size included.)
    before: u32,
    set: String,
    looked: u64,
    /// The files kept: their events, how much each is worth, their kinds and parts of the run.
    kept: Vec<(u32, f32, PathBuf, (Kind, u64))>,
    folder: PathBuf,
    movie: Stays,
}

/// For how many shown pictures each of a movie's stayed: even is right (two each at 60, five or six at 165). Those that stand longer than
/// `stays` can say are still ones.
#[derive(Default, Debug, PartialEq)]
struct Stays {
    now: usize,
    stays: [u64; 24],
}
impl Stays {
    fn next(&mut self, same: bool) {
        self.now += 1;
        if !same {
            if let Some(n) = self.stays.get_mut(self.now) {
                *n += 1;
            }
            self.now = 0;
        }
    }
    fn told(&mut self) -> Option<String> {
        let l: Vec<String> = self.stays.iter().enumerate().filter(|x| *x.1 > 0).map(|(n, x)| format!("{x} for {n}")).collect();
        *self = Stays::default();
        (!l.is_empty()).then(|| l.join(", "))
    }
}

/// How much stronger something has to be to count while the camera goes so far between the picture before and the one after: things right before it pass within a picture. (From the
/// other ports of the author's, by way of his another port: 123 finds became 17 there.)
fn ease(metres: f64, degrees: f64) -> f32 {
    (1.0 + ((metres - 0.03).max(0.0) / 0.03).powi(2) + ((degrees - 1.5).max(0.0) / 1.5).powi(2)) as f32
}
/// The same for picture `number`, put between those `span` before and after it.
fn eased(number: u64, span: u64) -> f32 {
    let of = |n: u64| made(n).and_then(|t| t.camera);
    let (Some((a, to_a)), Some((b, to_b))) = (of(number.saturating_sub(span)), of(number + span)) else { return 1.0 };
    let way = (0..3).map(|k| (b[k] - a[k]).powi(2)).sum::<f64>().sqrt() / 100.0;
    let turn = (0..3).map(|k| to_a[k] * to_b[k]).sum::<f64>().clamp(-1.0, 1.0).acos().to_degrees();
    // (Four pictures further off everything has gone further: by what it goes in two.)
    ease(way / span as f64, turn / span as f64)
}

impl Desk {
    fn say(&self, text: &str) {
        use std::io::Write;
        let _ = std::fs::create_dir_all(&self.folder);
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(self.folder.join("found.txt")) {
            let _ = writeln!(f, "{text}");
        }
    }
    /// Events that are over by picture `number`.
    fn over(&mut self, number: u64) {
        for mut e in self.judge.over(number) {
            let t = self.told.remove(&e.id).unwrap_or_default();
            e.id += self.before;
            self.say(&line(&e, &t));
        }
    }
    fn stretch(&mut self) {
        let s = std::mem::take(&mut self.judge.seen);
        if s.pictures > 0 {
            self.say(&stretch(&s, &self.set));
        }
        if let Some(l) = self.movie.told() {
            self.say(&format!("a movie's pictures stayed for so many shown: {l}; {}", self.set));
        }
    }
    fn look(&mut self, l: watch::Look) {
        let (number, span) = (l.number, l.span);
        let of = made(number).unwrap_or_default();
        let cells = l.cells();
        let mut found = self.judge.look(number, span, &cells, of.after.is_some(), eased(number, span));
        if let Some(n) = NOW.lock().unwrap().as_mut() {
            n.watch.read(l);
        }
        // (A movie's pictures stay for two of these at least, and move as they like: only one that is unlike both its neighbours, or goes
        // back, is the player's fault.)
        if of.movie && span == 1 {
            self.movie.next(cells.iter().all(|c| c.apart == 0));
        }
        if of.movie {
            found.retain(|f| f.span == 1 && matches!(f.kind, Kind::Flash | Kind::Shade | Kind::Back));
        }
        COUNTS[2].fetch_add(1, Relaxed);
        self.looked += 1;
        if self.looked % 64 == 0 {
            let now = settings();
            if now != self.set {
                self.stretch();
                self.set = now;
            }
        }
        for f in found {
            self.put(f);
        }
        self.over(number);
    }
    fn put(&mut self, f: Found) {
        let (e, keep) = self.judge.put(f);
        let of = made(f.number).unwrap_or_default();
        let id = self.before + e.id;
        if e.times == 1 && !self.told.contains_key(&e.id) {
            let way = |n: u64| made(n).map_or_else(|| "?".into(), |t| t.way());
            self.told.insert(e.id, format!("{}; {}; {} (before it {}, after it {})", of.place(), settings(), of.way(), way(f.number - 1), way(f.number + 1)));
            if COUNTS[3].fetch_add(1, Relaxed) < SAID {
                say!("the watch: #{id} {} of {:.0} in {} at {:?}", f.kind.name(), f.by, of.way(), f.at);
            }
        }
        if !keep {
            return;
        }
        if e.times > 1 && let Some(t) = self.told.get_mut(&e.id) {
            *t += &format!("; worse {:.1} s in {}", of.seconds, of.way());
        }
        // (The first of an event, and in another file its worst: what it looks like as a rule may be another thing.)
        let file = self.folder.join(format!("{id:03}-{}{}.png", f.kind.name(), if e.times > 1 { "-worst" } else { "" }));
        let w = worth(&f);
        if let Some(k) = self.kept.iter_mut().find(|k| k.0 == id && k.2 == file) {
            k.1 = w;
        } else {
            // (By kind: a power that bursts is stronger than any fault, and takes no fault's place.)
            let of = (f.kind, PART.load(Relaxed));
            let same: Vec<usize> = (0..self.kept.len()).filter(|&i| self.kept[i].3 == of).collect();
            if same.len() < MOST && self.kept.len() < MOST_FILES {
                self.kept.push((id, w, file.clone(), of));
            } else {
                let Some(i) = same.into_iter().min_by(|&a, &b| self.kept[a].1.total_cmp(&self.kept[b].1)) else { return };
                if self.kept[i].1 >= w {
                    return;
                }
                let _ = std::fs::remove_file(&self.kept[i].2);
                self.kept[i] = (id, w, file.clone(), of);
            }
        }
        let _ = std::fs::create_dir_all(&self.folder);
        if let Some(n) = NOW.lock().unwrap().as_mut() {
            n.wants.push(Want { found: f, file });
        }
    }
}

/// The thread that reads the card's words.
fn judging(from: mpsc::Receiver<Job>) {
    let folder = crate::places::own().join("watch");
    let mut desk: Option<Desk> = None;
    while let Ok(job) = from.recv() {
        match (job, &mut desk) {
            (Job::Anew(size, grid), Some(d)) => {
                d.over(u64::MAX);
                d.stretch();
                d.before += d.judge.ids();
                d.judge = Judge::new(size, grid);
                d.set = settings();
            }
            (Job::Anew(size, grid), None) => {
                desk = Some(Desk { judge: Judge::new(size, grid), told: HashMap::new(), before: 0, set: settings(), looked: 0, kept: Vec::new(), folder: folder.clone(), movie: Stays::default() });
            }
            (Job::Look(l), Some(d)) => d.look(l),
            (Job::Look(_), None) => {}
            (Job::End(done), d) => {
                if let Some(d) = d {
                    d.over(u64::MAX);
                    d.stretch();
                    // (Weaker than what came later, and written after it was let go.)
                    for f in std::fs::read_dir(&d.folder).into_iter().flatten().flatten().map(|f| f.path()) {
                        if f.extension().is_some_and(|e| e == "png") && !d.kept.iter().any(|k| k.2 == f) {
                            let _ = std::fs::remove_file(f);
                        }
                    }
                }
                let _ = done.send(());
            }
        }
    }
}

/// The run ends, no more pictures come and the card has done all: what is still open is judged and written.
pub fn finish() {
    if TO.lock().unwrap().is_none() {
        return;
    }
    ON.store(false, Relaxed);
    if let Ok(mut n) = NOW.try_lock()
        && let Some(n) = n.as_mut()
    {
        done(n, u64::MAX);
    }
    let (t, long) = (Instant::now(), Duration::from_secs(8));
    while WRITING.load(Relaxed) > 0 && t.elapsed() < long {
        std::thread::sleep(Duration::from_millis(20));
    }
    let (done, wait) = mpsc::channel();
    send(Job::End(done));
    let _ = wait.recv_timeout(long);
    let n = |k: usize| COUNTS[k].load(Relaxed);
    say!("the watch: {} pictures watched, {} unwatched, {} looks read; {} found, {} times pictures of them kept; the camera jumped {} times", n(0), n(1), n(2), n(3), n(4), n(5));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_made_smaller_keeps_its_mean() {
        // 4 x 2, black on the left, white on the right; to 2 x 1.
        let px: Vec<u8> = (0..8).flat_map(|i| [if i % 4 < 2 { 0 } else { 255 }; 3]).collect();
        assert_eq!(smaller(&px, 4, [0, 0, 4, 2], (2, 1)), [0, 0, 0, 255, 255, 255]);
        // Larger than it is: its points again.
        assert_eq!(smaller(&px, 4, [1, 0, 2, 1], (4, 1)), [0, 0, 0, 0, 0, 0, 255, 255, 255, 255, 255, 255]);
    }

    #[test]
    fn a_camera_that_jumps_for_a_frame_is_seen() {
        let at = |x: f64, deg: f64| Told { camera: Some(([x, 0.0, 0.0], [deg.to_radians().cos(), deg.to_radians().sin(), 0.0])), ..Told::default() };
        // The way it goes in a fast dash, a cut, a turn: nothing.
        assert_eq!(jumped(&[at(0.0, 0.0), at(80.0, 0.0), at(160.0, 0.0)]), None);
        assert_eq!(jumped(&[at(0.0, 0.0), at(9000.0, 90.0), at(9000.0, 90.0)]), None);
        assert_eq!(jumped(&[at(0.0, 0.0), at(0.0, 9.0), at(0.0, 20.0)]), None);
        // There and back.
        assert!(jumped(&[at(0.0, 0.0), at(40.0, 0.0), at(5.0, 0.0)]).is_some_and(|x| (x.0 - 37.5).abs() < 0.1));
        assert!(jumped(&[at(0.0, 0.0), at(0.0, 10.0), at(0.0, 1.0)]).is_some());
        assert_eq!(jumped(&[at(0.0, 0.0), Told::default(), at(0.0, 0.0)]), None);
    }

    #[test]
    fn how_long_a_movies_pictures_stay_is_counted() {
        // (Whether the picture after each is the same.) Two, two, one, three.
        let mut s = Stays::default();
        for same in [true, false, true, false, false, true, true, false] {
            s.next(same);
        }
        assert_eq!(s.told().unwrap(), "1 for 1, 2 for 2, 1 for 3");
        assert_eq!(s, Stays::default());
    }

    #[test]
    fn where_a_picture_was_made_is_said() {
        let t = Told { frame: 7, after: Some(4.25), seconds: 12.34, world: "msn_ctr2".into(), ..Told::default() };
        assert_eq!(t.way(), "4.2 ms after frame 7");
        assert!(t.place().starts_with("12.3 s, clock 0, msn_ctr2, no scene"));
    }
}
