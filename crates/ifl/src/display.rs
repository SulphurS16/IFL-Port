//! The engine's display: its sizes, the two pictures it shows in turn, the contexts of a frame, and the frame's beginning and end.
//! All of it is one object of the engine's, whose functions are ours.

use crate::graphics::{FRAMES, TIME_STEPS, of, use_program};
use crate::targets::{self, Targets};
use crate::{compute, say};
use draw::List;
use gnm::{Buffer, Format};
use gnm::nobody::Nobody;
use host::{for_game, ours, theirs};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU64, AtomicUsize, Ordering::*};
use std::time::{Duration, Instant};

/// Where the object keeps what others of the engine look at.
mod at {
    pub const OUT: usize = 0;
    pub const GAMMA: usize = 8;
    pub const RENDER: usize = 0xc;
    /// What a frame writes for the card, in three parts of the engine's: which it uses, how far, until where; in near memory or not.
    pub const PARTS: [(usize, usize, bool); 3] = [(0x28, 0x70_0000, true), (0x58, 0xF0_0000, false), (0x88, 0x4_0000, true)];
    pub const TIMES: usize = 0x118;
    pub const SAFE_AREA_FIXED: usize = 0x120;
    pub const IN_FRAME: usize = 0x121;
    pub const MARK: usize = 0x124;
    pub const COUNT: usize = 0x128;
    pub const HANDED_OVER: usize = 0x130;
    pub const DEPTH: usize = 0x138;
    /// The two pictures that are shown in turn, and which is drawn.
    pub const SHOWN: [usize; 2] = [0x8c4, 0x1050];
    pub const WHICH: usize = 0x17dc;
    pub const MAIN: usize = 0x17e0;
    pub const PART_2: usize = 0x1f6c;
    /// The frame's first and last context, and the one the main thread writes to.
    pub const FIRST: usize = 0x1f80;
    pub const LAST: usize = 0xfe10;
    pub const CURRENT: usize = 0x1dca0;
    /// Contexts for the jobs, as they ask for them.
    pub const OTHERS: usize = 0x1dcc0;
    pub const OTHERS_SIZE: usize = 0xdef0;
    pub const OTHERS_NUMBER: usize = 0xdf0ee0;
    pub const OTHERS_USED: usize = 0xdf0ef0;
    pub const OTHERS_DONE: usize = 0xdf0ef4;
    /// There is a screen that can show HDR; the player's wish for it (the game's own option).
    pub const HDR_CAN: usize = 0xdf0f09;
    pub const HDR_WISH: usize = 0xdf0f0c;
    pub const LOCK_30: usize = 0xdf0ef8;
    pub const MOVIES: usize = 0xdf0efc;
    pub const OPENED: usize = 0xdf0f00;
    pub const CHANGED: usize = 0xdf0f04;
    pub const LARGER: usize = 0xdf0f05;
    /// HDR is wished for, and is there: the engine asks for both.
    pub const HDR: [usize; 2] = [0xdf0f07, 0xdf0f08];
    /// The sizes targets can have: now, and at most.
    pub const SIZES: usize = 0xdf0f14;
    pub const LARGEST: usize = 0xdf0f7c;
}
const OTHERS: usize = 0xfe;
/// The sizes to begin with: of what is shown, and of the picture the scene is drawn as. (All else the engine works out from these two.)
pub static WISHED: Mutex<([u32; 2], [u32; 2])> = Mutex::new(([1920, 1080], [1920, 1080]));
/// The largest picture there can be, of what is shown as of the scene (of any shape with as many points): the engine's targets have places with room for that,
/// so any size up to it can be switched to while the game runs. (Addresses only: `memory::for_target`. As many points as 15360 by 8640 have, but numbers no real
/// size has, nor its half, its quarter and so on: by them the engine's first making of each set is told from the second, `is_largest`.)
const MOST: [u32; 2] = [16368, 8110];
/// The sizes its targets come in, as the engine works them out from those two: of what is shown, of the scene (twice), a half, a quarter and so on.
fn all_sizes(out: [u32; 2], render: [u32; 2]) -> [[u32; 2]; 13] {
    let half = |s: [u32; 2], by: u32| [s[0] >> by, s[1] >> by];
    let quarter = [(render[0] >> 2).max(480), (render[1] >> 2).max(270)];
    let tiles = half(render, 1).map(|v| v.div_ceil(20));
    [out, render, render, half(render, 1), quarter, half(quarter, 1), half(quarter, 2), half(quarter, 3), half(quarter, 4), tiles, render, render, half(render, 1)]
}
/// Whether a set of targets is asked for as large as its kind can become: the engine makes each so first, for its place, then as large as it is now.
pub fn is_largest(size: [u32; 2]) -> bool {
    all_sizes(MOST, MOST).contains(&size)
}
/// Where a frame goes on from the anti-aliasing on, where the scene is drawn in another size than what is shown.
static LARGER: Mutex<Option<draw::instead::Larger>> = Mutex::new(None);
pub fn larger() -> Option<draw::instead::Larger> {
    *LARGER.lock().unwrap()
}
/// Its targets (0: none were needed yet), a set of the engine's like the others: as large as what is shown, as the main one is, with a depth of its own.
static LARGER_SET: AtomicUsize = AtomicUsize::new(0);
/// The scene is drawn in another size than what is shown, or not any more. With the sizes set, and the sets made anew if that is a change.
fn larger_or_not(d: usize) {
    let set = LARGER_SET.load(Relaxed);
    *LARGER.lock().unwrap() = None;
    if get::<[u32; 2]>(d + at::OUT) == get::<[u32; 2]>(d + at::RENDER) {
        return;
    }
    let t = if set != 0 {
        set as *mut Targets
    } else {
        // SAFETY: the engine's own form of targets, empty as it begins with them; kept for good.
        let t = Box::leak(Box::new(unsafe { std::mem::zeroed::<Targets>() })) as *mut Targets;
        let wishes = [0x1000_0001, DEPTH_WISH];
        theirs::targets_of_kind()(t, 0, 2, wishes.as_ptr(), 0x2f, 0, 0, 1, 1);
        LARGER_SET.store(t as usize, Relaxed);
        t
    };
    // SAFETY: made just now, or by an earlier change; only this thread changes it.
    let t = unsafe { &*t };
    let Some(k) = draw::card() else { return };
    let (c, z) = (&t.all[0], &t.all[t.depth.max(0) as usize]);
    match (k.images.color(&c.color, &k.work), k.images.depth(&z.depth, &k.work)) {
        (Ok(color), Ok(depth)) => *LARGER.lock().unwrap() = Some(draw::instead::Larger { color, depth, entry: k.images.look(&c.read.0, &k.work).entry }),
        (a, b) => say!("no target as large as what is shown: {}", a.err().or(b.err()).unwrap_or_default()),
    }
}
/// A depth target's flags, as the engine wants its own.
const DEPTH_WISH: u32 = 0x500_0002;

/// Other sizes wished for while the game runs: they are there from the next frame on.
static NEXT: Mutex<Option<([u32; 2], [u32; 2])>> = Mutex::new(None);
pub fn wished() -> ([u32; 2], [u32; 2]) {
    *WISHED.lock().unwrap()
}
/// The game's own HDR, which has a row on its page of options ("Unavailable" unless it is told that there is such a screen): the window's display is set to HDR; the
/// player wants it; the display takes it now. For tests: on any display, or only as if there were such a one.
pub static HDR_THERE: AtomicBool = AtomicBool::new(false);
/// The player's switch for it in PC Settings and in the launcher (`display.hdr`), with which the game's own option goes.
pub static HDR_SWITCH: AtomicBool = AtomicBool::new(true);
pub static HDR_WANTED: AtomicBool = AtomicBool::new(false);
pub static HDR_TAKEN: AtomicBool = AtomicBool::new(false);
pub static HDR_ANYWAY: AtomicBool = AtomicBool::new(false);
pub static HDR_AS_IF: AtomicBool = AtomicBool::new(false);
/// For tests: the display counts as it is set.
pub static HDR_ASKED: AtomicBool = AtomicBool::new(false);
/// How bright it is to be: in percent of the game's own, whose white is at about 100 nits; 0: with white where the system has it on that screen.
pub static HDR_BRIGHT: AtomicU32 = AtomicU32::new(0);
/// The screen's white and its brightest, in nits (`window.rs`).
pub static HDR_LIGHT: Mutex<(f32, f32)> = Mutex::new((80.0, 80.0));
/// The game's own brightness is a curve of the video output's in the original (0x237250), and a factor on the scene that keeps the middle where it is (0x1da1c0): the
/// picture's last step draws the curve. In HDR the original leaves it out, so that its option did the reverse of what it says there: here it counts then too.
/// (Until 2026-12-24 nobody drew it, and the option did the reverse everywhere.) `hdr`: the picture is in HDR10's terms.
pub fn light(hdr: bool) -> screen::Light {
    let curve = get::<f32>(host::at(0x1113498)) * 0.916_666_6;
    let power = if curve.is_finite() && (0.25..=4.0).contains(&curve) && (curve - 1.0).abs() > 0.002 { 1.0 / curve } else { 1.0 };
    if !hdr {
        return screen::Light { power, ..Default::default() };
    }
    let (white, most) = *HDR_LIGHT.lock().unwrap();
    let scale = match HDR_BRIGHT.load(Relaxed) {
        // (Its texts and movies have white at 108.)
        0 => (white / 108.0).clamp(1.0, 4.0),
        n => n as f32 / 100.0,
    };
    // (A screen that doesn't say how bright it can be is taken for one of 1,000 nits.)
    screen::Light { scale, power, peak: if most > 250.0 { most } else { 1000.0 } }
}
fn hdr_wished() -> bool {
    HDR_ANYWAY.load(Relaxed) || HDR_WANTED.load(Relaxed) && (HDR_TAKEN.load(Relaxed) || HDR_AS_IF.load(Relaxed))
}
/// Tells the game what the display is, and takes its player's wish.
fn look_at_hdr(d: usize) {
    let there = HDR_THERE.load(Relaxed) || HDR_AS_IF.load(Relaxed);
    put(d + at::HDR_CAN, there as u8);
    // (Two switches for one thing. Where the game's own turns while its page of options is open, the player has turned it, and it counts here too; else it goes with the port's: what a save brings
    // of it is what it was when that was written. From another port of the author's, `crates/iss/src/graphics/hdr.rs`, 41b49cc.)
    static WAS: AtomicI32 = AtomicI32::new(-1);
    let (now, was) = ((get::<i32>(d + at::HDR_WISH) != 0) as i32, WAS.load(Relaxed));
    if was >= 0 && now != was && crate::pages::on_the_games_options() {
        let _ = crate::settings::set("display.hdr", if now != 0 { "on" } else { "off" });
    }
    let wished = HDR_SWITCH.load(Relaxed) as i32;
    if now != wished {
        put(d + at::HDR_WISH, wished);
    }
    WAS.store(wished, Relaxed);
    HDR_WANTED.store(there && wished != 0, Relaxed);
}
/// Another size of the picture, or of the scene drawn for it. Before the engine has opened its display they are what it begins with.
pub fn resize(out: [u32; 2], render: [u32; 2]) -> Result<(), String> {
    let room = |s: [u32; 2]| s[0] as u64 * s[1] as u64 <= MOST[0] as u64 * MOST[1] as u64 && s.iter().all(|n| (64..=16384).contains(n));
    let most = draw::card().map_or(16384, |k| k.g.caps.max_image);
    if !room(out) || !room(render) || out.iter().chain(&render).any(|n| *n > most) || all_sizes(out, render).into_iter().any(is_largest) {
        return Err(format!("a picture of {}x{} with a scene of {}x{} is larger than there can be", out[0], out[1], render[0], render[1]));
    }
    *WISHED.lock().unwrap() = (out, render);
    if sizes().0.0 != 0 {
        *NEXT.lock().unwrap() = Some((out, render));
    }
    Ok(())
}
/// The sizes everything else goes by.
fn set_sizes(d: usize, out: [u32; 2], render: [u32; 2]) {
    put(d + at::OUT, out);
    put(d + at::RENDER, render);
    put(d + at::SIZES, all_sizes(out, render));
    // The space the interface is laid out in, by which every camera's width goes too (its height stays: a wider screen shows more at the sides), and how far it
    // stays away from the edges.
    let was: [i32; 2] = get(host::at(SPACE));
    let now = [(1080.0 * out[0] as f64 / out[1] as f64).round() as i32, 1080];
    put(host::at(SPACE), [now[0], now[1], 16, 16]);
    crate::hud::again();
    // (Cameras get their shape once, when they are made.)
    let shape = |s: [i32; 2]| s[0] as f32 / s[1] as f32;
    let mut view: usize = if was[1] > 0 && now != was { get(host::at(VIEWS)) } else { 0 };
    while view != 0 {
        if (get::<f32>(view + SHAPE) - shape(was)).abs() < 1e-4 {
            theirs::shape()(shape(now), view);
        }
        view = get(view + NEXT_VIEW);
    }
    if let Some(k) = draw::card() {
        // (A smaller scene keeps the textures' detail.)
        k.read_surfaces(Some((render[1] as f32 / out[1] as f32).log2().min(0.0)), None);
    }
}
/// The width of the space the interface is laid out in (1080 units are its height).
pub fn wide() -> i32 {
    get(host::at(SPACE))
}
/// The interface's space; the first of the cameras, of one the next, its picture's width by its height.
const SPACE: u32 = 0x1f272c0;
const VIEWS: u32 = 0x81a4208;
const NEXT_VIEW: usize = 0x5f8;
const SHAPE: usize = 0x59c;
/// Between two frames: the sizes wished for meanwhile, the engine's own way (0x237670, where a PS4 Pro goes from one screen to another).
///
/// The same way goes over to HDR and back (0x237670 does both): what is drawn for the screen lies in ten bits a colour then, in HDR10's terms.
fn change_sizes(d: usize) {
    look_at_hdr(d);
    let was = sizes();
    let (is, hdr) = (get::<u8>(d + at::HDR[0]) != 0, hdr_wished());
    let (out, render) = NEXT.lock().unwrap().take().unwrap_or(([was.0.0, was.0.1], [was.1.0, was.1.1]));
    if was == ((out[0], out[1]), (render[0], render[1])) && is == hdr {
        return;
    }
    let t = Instant::now();
    // (Nothing on its way may meet targets of another size.)
    if draw::card().is_some_and(|k| !k.all_through()) {
        say!("the picture keeps its size: the card doesn't come to rest");
        return;
    }
    crate::upscaler::leaves();
    let each = || {
        for o in [at::DEPTH, at::SHOWN[0], at::SHOWN[1], at::MAIN] {
            theirs::make_again()((d + o) as *mut Targets);
        }
        theirs::all_again()(host::at(0xf84740));
        match LARGER_SET.load(Relaxed) {
            0 => (),
            set => theirs::make_again()(set as *mut Targets),
        }
    };
    targets::again(each, || {
        at::HDR.iter().for_each(|h| put(d + h, hdr as u8));
        set_sizes(d, out, render)
    });
    larger_or_not(d);
    crate::tiles::room_for(render[0], render[1]);
    put(d + at::CHANGED, 1u8);
    crate::upscaler::sized();
    let how = match (is, hdr) { (false, true) => ", in HDR from now on", (true, false) => ", no longer in HDR", _ => "" };
    say!("the picture: {}x{}, the scene {}x{} (before {}x{}, {}x{}){how}, changed in {:.0} ms", out[0], out[1], render[0], render[1], was.0.0, was.0.1, was.1.0, was.1.1, t.elapsed().as_secs_f64() * 1e3);
}
/// The size of what is shown, and of the picture the scene is drawn as: noughts until the engine has opened its display.
pub fn sizes() -> ((u32, u32), (u32, u32)) {
    // (An upscaler that is wanted from the start asks before the game's program is there.)
    if host::base() == 0 {
        return Default::default();
    }
    let d = host::at(0x11362d0);
    let ([a, b], [c, e]) = (get::<[u32; 2]>(d + at::OUT), get::<[u32; 2]>(d + at::RENDER));
    ((a, b), (c, e))
}

theirs! {
    context_new: 0x13f200, fn(usize);
    context_reset: 0x13f6e0, fn(usize);
    context_begin: 0x13fdf0, fn(usize);
    state_new: 0x13f180, fn(*mut u32);
    bind: 0x13ffa0, fn(usize, usize, *const i32);
    targets_of_kind: 0x3823b0, fn(*mut Targets, i32, i32, *const u32, u32, usize, usize, u32, u32);
    times_new: 0x1c5d90, fn(usize);
    times_begin: 0x1c5de0, fn(usize, usize);
    times_end: 0x1c5e30, fn(usize, usize);
    light_begin: 0x195f70, fn(usize, u32);
    light_wait: 0x1960f0, fn(usize);
    lamps_end: 0x1927c0, fn(usize);
    reflections_begin: 0x6877e0, fn(usize);
    make_again: 0x382420, fn(*mut Targets);
    all_again: 0x1bc1d0, fn(usize);
    shape: 0x65c350, fn(f32, usize);
    job_list: 0x29f790, fn(usize, usize, usize) -> usize;
    jobs_behind: 0x2a05e0, fn(usize, usize);
}
fn put<T>(at: usize, v: T) {
    // SAFETY: a field of the engine's object.
    unsafe { (at as *mut T).write_unaligned(v) }
}
fn get<T: Copy>(at: usize) -> T {
    // SAFETY: as above.
    unsafe { (at as *const T).read_unaligned() }
}

/// Frames a second, at most (0: as many as there can be), in thousandths.
pub static LIMIT: AtomicU32 = AtomicU32::new(60_000);
static FRAME: AtomicU64 = AtomicU64::new(0);
/// Microseconds the game waited for frames before (counted anew for each of the log's lines), and in all.
static WAITED: AtomicU64 = AtomicU64::new(0);
static WAITED_ALL: AtomicU64 = AtomicU64::new(0);
/// Of all: for the card.
static WAITED_CARD: AtomicU64 = AtomicU64::new(0);
/// So long the game waited for the card.
pub fn waited_for_the_card(from: Instant) {
    let us = from.elapsed().as_micros() as u64;
    WAITED.fetch_add(us, Relaxed);
    WAITED_ALL.fetch_add(us, Relaxed);
    WAITED_CARD.fetch_add(us, Relaxed);
}
/// Microseconds the game waited in all, and how much of that for the card. (The rest: for the limit, for the display, to begin late.)
pub fn waits() -> (u64, u64) {
    (WAITED_ALL.load(Relaxed), WAITED_CARD.load(Relaxed))
}
/// Microseconds the game waited in all for the card, the frame limit and the display, and how many frames there were.
pub fn waited() -> (u64, u64) {
    (WAITED_ALL.load(Relaxed), FRAME.load(Relaxed))
}
/// The last frame that was handed over, by the engine's own count.
pub fn handed_over() -> u64 {
    get(host::at(0x11362d0) + at::COUNT)
}
pub fn frames() -> u64 {
    FRAME.load(Relaxed)
}

/// What does the lists where there is no card.
static NOBODY: Mutex<Option<Nobody>> = Mutex::new(None);
pub fn card_time() -> u64 {
    (clib::time::running().as_nanos() as u64).wrapping_mul(TIME_STEPS / 1_000_000) / 1000
}
/// Has a list done that isn't a frame's.
/// What smoke and sparks take the card, for the log.
fn smoke() -> Option<String> {
    let (all, by, drawn, looked) = draw::card()?.smoke();
    (all > 0).then(|| format!("  smoke and sparks in {all} frames, by blocks of points in {by}: {drawn:.2} ms of the card lately, {looked:.2} for outlines in front of them"))
}
pub fn play(l: &mut List) {
    match draw::card() {
        Some(k) => k.hand_over(vec![l.hand_over(k.empty())], None),
        None => alone(l),
    }
}
fn alone(l: &mut List) {
    let mut c = NOBODY.lock().unwrap();
    // SAFETY: lists of the game's, with its own places in memory.
    unsafe { c.get_or_insert_with(|| Nobody::new(card_time)).play(&l.ops) }
    l.ops.clear();
}
/// Frames pictures are made of (`--pictures`), and whether of every target.
pub static PICTURES: Mutex<(Vec<u64>, bool)> = Mutex::new((Vec::new(), false));
/// For tests: the game stands still between two frames.
pub static STILL: AtomicBool = AtomicBool::new(false);
/// Pictures of the next frame: the name, whether of every target.
pub static WANTED: Mutex<Vec<(String, bool)>> = Mutex::new(Vec::new());
/// Pictures with all targets of the first frames that have so many draws: their name, how many so far and how many in all, the draws.
pub static BEGINS: Mutex<Option<(String, u32, u32, usize)>> = Mutex::new(None);
/// The next frames are written down whole (`constants` in a list of steps): their name, how many so far and how many in all.
pub static TELL: Mutex<Option<(String, u32, u32)>> = Mutex::new(None);
fn frame_end(number: u64, shown: &Targets, show: bool) -> draw::Frame {
    let mut pictures = pictures(number, shown);
    // (A pictured frame's list of steps comes with the pictures asked for by name, not with a film's.)
    let steps = (!pictures.is_empty()).then(|| crate::places::own().join(format!("frame-{number}-steps.txt")));
    pictures.extend(crate::film::wanted(number, (shown.all[0].color.address() as usize) << 8));
    // (The scene's camera goes with the frame where pictures after it may be made.)
    let (notes, more) = crate::between::noted(number, (shown.all[0].color.address() as usize) << 8);
    crate::scenes::frame();
    pictures.extend(more);
    let next = {
        let mut t = TELL.lock().unwrap();
        let name = t.as_ref().map(|(name, i, n)| if *n > 1 { format!("{name}{i}") } else { name.clone() });
        *t = t.take().map(|(name, i, n)| (name, i + 1, n)).filter(|(_, i, n)| i < n);
        name
    };
    let tell = next.map(|name| {
        // (With the scene's camera as it stands: the view object everything of the scene is drawn by.)
        let camera: usize = get(host::at(0x81a41f8));
        if camera != 0 {
            // SAFETY: the engine's object, larger than this.
            let _ = std::fs::write(crate::places::own().join(format!("{name}-camera.bin")), unsafe { std::slice::from_raw_parts(camera as *const u8, 0x800) });
        }
        crate::places::own().join(name)
    });
    draw::Frame { number, shown: show.then_some((shown.all[0].color.address() as usize) << 8), pictures, steps, tell, notes }
}
fn pictures(frame: u64, shown: &Targets) -> Vec<draw::Wanted> {
    let mut names = std::mem::take(&mut *WANTED.lock().unwrap());
    let mut p = PICTURES.lock().unwrap();
    if let Some(i) = p.0.iter().position(|n| *n == frame) {
        p.0.remove(i);
        names.push((format!("frame-{frame}"), p.1));
    }
    let file = |name: String| crate::places::own().join(name);
    let mut l = Vec::new();
    if let Some((name, _)) = names.first() {
        crate::look::end(name);
    }
    for (name, all) in names {
        l.push(((shown.all[0].color.address() as usize) << 8, 0, file(format!("{name}.png")), draw::picture::CODED, 1));
        if let Some(k) = draw::card().filter(|_| all) {
            // (Each layer of those that have some: a lamp's shadows lie in one of four.)
            let layers = |what: &str| what.split('-').nth(1).and_then(|s| s.split('x').nth(2)?.parse::<u32>().ok()).unwrap_or(1);
            let layer = |i: u32| if i == 0 { String::new() } else { format!("-layer{i}") };
            l.extend(k.images.drawn().into_iter().flat_map(|(at, n, what)| (0..layers(&what)).map(move |i| (at, n, what.clone(), i))).map(|(at, n, what, i)| (at, i, file(format!("{name}-{n:03}-{what}{}.png", layer(i))), 1.0, 1)));
        }
    }
    l
}

/// Where the engine's parts of a frame's memory stand in its display, and their sizes.
pub fn parts() -> [(usize, usize, bool); 3] {
    at::PARTS
}
/// The engine has each of its parts twice, for frames in turn: while the card is at one, it writes for the next. Here a frame may begin while the card is still at the one before the last
/// (`begins`), so there is a third of each, behind the two the engine's object has room for.
const TURNS: usize = 3;
static PART: AtomicU32 = AtomicU32::new(0);
/// Where the next part of a frame's memory begins and ends.
fn turn_parts(d: usize, which: u32) {
    PART.store(which, Relaxed);
    for (p, size, _) in at::PARTS {
        let here = get::<usize>(d + p) + which as usize * size;
        if let Some(k) = draw::card() {
            k.space.begun_anew(here, here + size);
        }
        put(d + p + 0x10, here);
        put(d + p + 0x18, here + size);
        put(d + p + 0x28, which & 1);
    }
}
/// Takes memory for this frame from one of its parts, whose last bytes may be kept for others.
fn take_part(d: usize, part: usize, size: u32, align: u32, keep: usize) -> Option<usize> {
    let p = d + at::PARTS[part].0;
    let end = get::<usize>(p + 0x18) - keep;
    let place = |next: usize| next.next_multiple_of(align.max(1) as usize);
    // SAFETY: a field of the engine's object, which its threads count up together.
    let next = unsafe { AtomicUsize::from_ptr((p + 0x10) as *mut usize) };
    next.fetch_update(AcqRel, Acquire, |n| Some(place(n) + size as usize).filter(|to| *to <= end)).ok().map(place)
}
/// Little pieces of what the processor writes, out of a stretch the calling thread has to itself. (They all counted up one number, some thousand times a frame, and each time a core had to fetch it from the one that had
/// counted last: 5 to 8 % of what the jobs did that write draws down, 2026-12-31. After another port of the author's, `placement.rs`.)
fn small_room(d: usize, size: u32, align: u32) -> Option<usize> {
    const STRETCH: usize = 8 << 10;
    // (The frame and its part of the memory, where the stretch goes on, where it ends.)
    thread_local!(static MINE: std::cell::Cell<[usize; 4]> = const { std::cell::Cell::new([usize::MAX; 4]) });
    let (size, align) = (size as usize, align.max(1) as usize);
    if size == 0 || size > STRETCH / 8 || align > 256 || !SMALL.load(Relaxed) {
        return None;
    }
    let (frame, part) = (frames() as usize, PART.load(Relaxed) as usize);
    let [f, p, at, end] = MINE.get();
    let from = at.wrapping_add(align - 1) & !(align - 1);
    if (f, p) == (frame, part) && from + size <= end {
        MINE.set([f, p, from + size, end]);
        return Some(from);
    }
    let at = take_part(d, 0, STRETCH as u32, 256, 0)?;
    MINE.set([frame, part, at + size, at + STRETCH]);
    Some(at)
}
/// Off (`switch small off` in a list of steps): from the common place each time, to compare.
pub static SMALL: AtomicBool = AtomicBool::new(true);
/// The same for the port's own (0: there is none left).
pub fn memory_of_frame(size: usize, align: usize) -> usize {
    frame_memory(host::at(0x11362d0), size as u32, align as u32)
}
/// Moving things' hints (in which cell of the light probes each corner lies) are one buffer for the engine, and what it draws knows its
/// own ones by their distance from that buffer's beginning. So all of them have to come from one part, the one the card's programs write;
/// this much of its end is theirs alone.
const FOR_HINTS: usize = 1 << 20;
fn full(what: &str) {
    static SAID: AtomicBool = AtomicBool::new(false);
    if !SAID.swap(true, Relaxed) {
        say!("a frame needs more memory than it has: {what}");
    }
}
/// The exposure goes by a running sum of measured brightnesses (0x1c1090): a single one that is no number stays in it until the next cut, and the picture is
/// far too dark until then. That only comes of a fault elsewhere, so the log says it.
fn exposure_counts() {
    static WAS: AtomicBool = AtomicBool::new(false);
    let lost = !get::<f32>(host::at(0xfa3a2c)).is_finite();
    if lost && !WAS.swap(lost, Relaxed) {
        say!("frame {}: FAULT: the brightness measured is no number, the picture stays dark until the next cut", frames());
    } else if !lost {
        WAS.store(false, Relaxed);
    }
}
fn gamma(d: usize) {
    put(d + at::GAMMA, if get::<u8>(d + at::HDR[0]) != 0 { 1.0 } else { get::<f32>(host::at(0x1113498)) * 0.916_666_6 });
}

// SAFETY, for all of these: `d` is the engine's one display, `c` one of its contexts.
for_game! {
    /// The sizes everything else goes by.
    fn open(d: usize) {
        let (out, render) = *WISHED.lock().unwrap();
        put(d + at::LARGER, 0u8);
        put(d + at::LARGEST, all_sizes(MOST, MOST));
        set_sizes(d, out, render);
        put(d + at::SAFE_AREA_FIXED, 0u8);
    }
    /// Brightness is measured by a program on the card in fields of 128 by 72 points (0x197960 adds them up): the engine has room for a PS4 Pro's, 625. Here for
    /// those of the largest picture there can be; without it the fields of a picture above 3200 by 1800 were written over what lies behind them, for good.
    /// (0x197660 does the same and is never called.)
    fn brightness_fields(o: usize) {
        own::brightness_fields()(o);
        const FIELDS: u32 = 1 << 14;
        for b in [o + 0x244, o + 0x258] {
            let at = targets::take(true, FIELDS as u64 * 4, 0xe);
            let w: [u32; 4] = get(b);
            put(b, [at as u32, w[1] & !0xfff | (at >> 32) as u32 & 0xfff, FIELDS, w[3]]);
        }
    }
    /// What the processor writes for the card; then what both write, if it isn't enough. (None: the engine leaves the thing out.)
    fn frame_memory(d: usize, size: u32, align: u32) -> usize {
        if let Some(at) = small_room(d, size, align) {
            return at;
        }
        let there = || take_part(d, 0, size, align, 0).or_else(|| take_part(d, 1, size, align, FOR_HINTS));
        if size == 0 { 0 } else { there().unwrap_or_else(|| { full("what it draws"); 0 }) }
    }
    /// The other way round: for the card's programs to write.
    fn card_memory(d: usize, size: u32, align: u32) -> usize {
        let there = || take_part(d, 1, size, align, FOR_HINTS).or_else(|| take_part(d, 0, size, align, 0));
        if size == 0 { 0 } else { there().unwrap_or_else(|| { full("what programs on the card write"); 0 }) }
    }
    fn hints_begin(d: usize) -> usize {
        get(d + at::PARTS[1].0)
    }
    fn hints_end(d: usize) -> usize {
        get::<usize>(d + at::PARTS[1].0) + TURNS * at::PARTS[1].1
    }
    fn hints_take(count: u32, to: *mut Buffer) {
        let d = host::at(0x11362d0);
        let here = take_part(d, 1, count * 2, 16, 0).unwrap_or_else(|| { full("hints for the light"); hints_begin(d) });
        let mut b = Buffer::elements(here as u64, get::<Format>(host::at(0x8067560)), 2, count);
        b.set_memory(0x6d);
        unsafe { to.write_unaligned(b) };
    }
    fn create(d: usize) {
        crate::effects::before_the_maps();
        put(d + at::OPENED, get::<i32>(d + at::OPENED) + 1);
        open(d);
        put(d + at::MARK, compute::new_mark());
        (context_open(d + at::FIRST, 0), context_open(d + at::LAST, 0));
        for (p, size, near) in at::PARTS {
            // (The second is for what the processor and the card's programs write in turn.)
            let here = match draw::card() {
                Some(k) if !near => k.both,
                _ => targets::take(near, (TURNS * size) as u64, 0x2e),
            };
            put(d + p, [here, here + size]);
            put(d + p + 0x20, size as u32);
        }
        turn_parts(d, 0);
        const DEPTH: u32 = DEPTH_WISH;
        let make = |o: usize, kind: i32, wishes: &[u32], depth: usize| theirs::targets_of_kind()((d + o) as *mut Targets, kind, wishes.len() as i32, wishes.as_ptr(), 0x2f, 0, depth, 1, 1);
        make(at::DEPTH, 1, &[DEPTH], 0);
        let depth = unsafe { &*((d + at::DEPTH) as *const Targets) };
        make(at::MAIN, 1, &[0x1000_0001, DEPTH | 0x10], &raw const depth.all[depth.depth as usize].depth as usize);
        // (Of the main one only the first three channels are drawn.)
        put(d + at::MAIN + 0x24, 7u32);
        at::SHOWN.iter().for_each(|o| make(*o, 0, &[0x2040_0001], 0));
        larger_or_not(d);
        if larger().is_some() {
            crate::upscaler::scaled();
        }
        // (Room for the others too: noughts that take no memory before they are written to.)
        // SAFETY: a size that isn't nothing; it stays for good.
        BEYOND_AT.store(unsafe { std::alloc::alloc_zeroed(std::alloc::Layout::from_size_align(BEYOND * at::OTHERS_SIZE, 64).unwrap()) } as usize, Relaxed);
        (0..OTHERS).for_each(|i| context_new(context(d, i)));
        put(d + at::OTHERS_NUMBER, OTHERS as u32);
        theirs::times_new()(d + at::TIMES);
        let mut b = Buffer::bytes(get(d + at::PARTS[1].0), 0);
        b.set_memory(0x6f);
        put(d + at::PART_2, b);
    }
    fn gone(_d: usize) {}

    /// A context before its first use.
    fn context_open(c: usize, _small: usize) {
        put(c + 0xde60, 0u32);
        put(c + 0xd070, 0u32);
        of(c + 8).reset();
    }
    /// The library's part of a context as if new: from its table of slots.
    fn slots_reset(t: usize) {
        of(t - 0x120).reset();
    }
    fn nothing(_c: usize) {}
    /// A vertex and a pixel program, as the engine's files pair them.
    fn programs(c: usize, pair: usize) {
        put(c + 0xde38, pair);
        let p: usize = get(pair + 0x10);
        use_program(c + 0x128, 2, get(p + 0x38));
        crate::graphics::fetch_program(c + 0x128, get(p + 0x30));
        use_program(c + 0x128, 1, get(p + 0x40));
        // What the engine has in its own slots must be told again.
        for f in [0xd189, 0xd2e9, 0xd389, 0xd459, 0xd7a9, 0xd839, 0xd889, 0xd939, 0xd989, 0xda11] {
            put(c + f, 1u8);
        }
    }
    /// A job writes down a pass's draws, or a piece of them, in a context. It finishes the list itself, while it still has all of it at hand: the main thread, and who helped it, had to fetch it from the core
    /// that had written it (0.1 ms of each frame, `taken`; 2026-12-31, after another port of the author's, `calls.rs`). **Before it counts as done**: the main thread goes on by that count alone (`jobs::drawn`),
    /// whatever the job still does. (For an hour it was finished behind it: two threads were at one list, its records went over others', and the card was lost, a test run.)
    fn draws(c: usize) {
        let since = Instant::now();
        let write: usize = get(c + 0xde98);
        if write != 0 {
            // SAFETY: the pass's own function, for this context, as the engine calls it (0x236050).
            unsafe { std::mem::transmute::<usize, host::game_fn!(fn(usize))>(write)(c) };
        }
        if FINISHED.load(Relaxed) && let Some(k) = draw::card() {
            let l = of(c + 8);
            if !l.ops.is_empty() && l.done.is_none() {
                l.done = Some(l.hand_over(k.empty()));
            }
        }
        crate::laps::DRAWS.fetch_add(since.elapsed().as_nanos() as u64, Relaxed);
        // SAFETY: the engine's own count of contexts that are done, which its jobs count up together.
        unsafe { &*((host::at(0x11362d0) + 0xdf0ef4) as *const AtomicU32) }.fetch_add(1, SeqCst);
    }
    /// Into how large pieces a pass's draws are cut, each a job with a context of its own (0x1cb2a0 and three like it; the cut comes between two materials).
    /// The game takes 1,000 for nearly every pass, for a console's six processors: the largest pass was one or two long jobs, and the main thread waited for them (0x2398d0)
    /// while the other workers had nothing to do.
    fn draws_a_job(pass: i32) -> i32 {
        let its = its_most(pass as u32);
        let most = SPLIT.load(Relaxed);
        if most == 0 || contexts_used() > SPLIT_UNTIL || SPLIT_EACH.load(Relaxed) && frames() / 4 % PASSES != pass as u64 { its } else { its.min(most as i32) }
    }
    /// Where a piece (its first and last draw at +0x18) is cut. The engine doesn't look whether it has a context left for the next one: once few are left the cut comes at the very end, as the
    /// engine itself has it where everything left is of one material.
    /// It cuts between two materials only. In some passes (the depth of what is solid, the pictures' own for motion) nearly all is of one, and up to 1,500 draws stayed one job of 1 to 2.4 ms,
    /// which everybody waited for: such a run is cut in the middle. Each piece sets its material up anew before it draws, so nothing is lost but that. (Not in the seventh pass, which puts what
    /// is of one material in order by how near it is.)
    fn cut_at(piece: usize, pass: u32, most: i32, at: *mut i32) {
        let [from, to] = get::<[i32; 2]>(piece + 0x18);
        if contexts_used() >= CUT_UNTIL {
            // SAFETY: the engine's place for the answer.
            return unsafe { *at = to };
        }
        own::cut_at()(piece, pass, most, at);
        // SAFETY: as above.
        let its = unsafe { *at } - from;
        if pass != 7 && most < its_most(pass) && its > most + most / 2 && CUTS_RUNS.load(Relaxed) {
            // SAFETY: as above.
            unsafe { *at = from + most };
        }
    }
    /// A context that goes on where another was cut: the next piece of a pass's draws (0x1cb2a0) and the like. The engine hands on only what it notes itself (how
    /// corners, depth and stencil are treated, the targets); all else the console's card simply still had from the commands before. Our lists begin as new, so the
    /// piece gets it from the context it was cut from. (Without that every second piece of the decals was drawn without blending: white sheets on the ground.)
    fn context_from(d: usize, from: usize, state: usize) -> usize {
        // (`state` is the engine's note of how things stand. Where it lies in another context than `from`, which then only gives the order, that one is meant.)
        let whose = state.wrapping_sub(0xde48);
        CUT_FROM.set(if is_context(d, whose) { whose } else { from });
        let c = goes_on(d, from, state);
        CUT_FROM.set(0);
        c
    }
    /// A new one behind another, which goes on with how things stood when that one began.
    fn context_after(d: usize, from: usize) -> usize {
        goes_on(d, from, from + 0xdeb0)
    }
    fn context_next_one(d: usize) -> usize {
        context_next(d)
    }
    /// The passes' first jobs: one for each context so far that has something to draw, to begin once the draws are sorted.
    fn passes_begin(d: usize, behind: usize) {
        let l: Vec<usize> = (0..contexts_used() as usize).map(|i| context(d, i)).filter(|c| get::<u8>(c + 0xdea8) != 0).collect();
        if contexts_used() == 0 {
            return;
        }
        // (The list as the engine makes it: its state, how many, its neighbours, then each job's state, what it calls, with what.)
        let list = theirs::job_list()(host::at(0x1f40f00), l.len() * 0x18 + 0x18, 0x10);
        put(list, [0u32, l.len() as u32, 0, 0, 0, 0]);
        l.iter().enumerate().for_each(|(i, c)| put(list + 0x18 + i * 0x18, [0, host::at(0x236050), *c]));
        theirs::jobs_behind()(behind, list);
    }
    /// A job's context goes on with how things stood for another. (On the PS4 only the engine's note of it was copied: the card was
    /// told at the end of the list before.)
    fn go_on_as(c: usize, state: *const u32) {
        own::go_on_as()(c, state);
        // (First the targets: binding them also says which colours are written, and which part of them. The game's first pass, depth alone, has switched all colours off
        // since; when the targets came last its second pieces wrote into them, and whatever they had drawn shone pure white.)
        let targets: usize = get(state as usize + 32);
        if targets != 0 {
            theirs::bind()(c, targets, (state as usize + 40) as *const i32);
        }
        // (A piece of a pass goes on with everything its context was told before the cut, blending for one: `context_from`.)
        let from = CUT_FROM.get();
        if from != 0 {
            *of(c + 8).state() = of(from + 8).now().clone();
        }
        let w: [u32; 8] = get(state as usize);
        let s = of(c + 8).state();
        let into = [&mut s.raster, &mut s.clip, &mut s.render_control];
        into.into_iter().enumerate().filter(|(i, _)| w[6] >> i & 1 != 0).for_each(|(i, s)| *s = w[i]);
        if w[6] & 0x10 != 0 {
            s.depth_control = w[4];
        }
        if w[6] & 0x20 != 0 {
            s.stencil_ops = w[5];
        }
        s.stencil_refs = [w[7]; 2];
    }

    fn begin(d: usize, flags: u32) {
        FRAMES.next();
        draw::RECORDS.next();
        crate::look::begin(!WANTED.lock().unwrap().is_empty());
        put(d + at::IN_FRAME, 1u8);
        put(d + at::CHANGED, 0u8);
        change_sizes(d);
        crate::effects::look();
        crate::hud::look();
        let (first, last) = (d + at::FIRST, d + at::LAST);
        theirs::context_reset()(first);
        theirs::context_reset()(last);
        theirs::context_begin()(first);
        theirs::context_begin()(last);
        theirs::bind()(first, d + at::MAIN, std::ptr::null());
        theirs::bind()(last, d + at::MAIN, std::ptr::null());
        put(d + at::CURRENT, first);
        gamma(d);
        theirs::light_begin()(host::at(0xf2f750), flags);
        theirs::reflections_begin()(host::at(0x821e910));
        put(d + at::OTHERS_DONE, 0u32);
        theirs::times_begin()(d + at::TIMES, first);
    }
    fn light_used(o: usize, i: i32) -> bool {
        !of(o + 0x950 + i as usize * 0xde90 + 8).ops.is_empty()
    }
    /// Everything of the frame is written down; `flags` 4: it is to be shown.
    fn hand_over(d: usize, flags: u32) {
        let _s = sys::spans::span("hands over", 0);
        let current: usize = get(d + at::CURRENT);
        theirs::times_end()(d + at::TIMES, current);
        theirs::bind()(current, 0, std::ptr::null());
        theirs::light_wait()(host::at(0xf2f750));
        theirs::lamps_end()(host::at(0xf2eaa0));
        // The engine has pools for what its jobs write for the card; a frame for which one was too small isn't complete.
        let full = get::<u16>(host::at(0xf75a54)) != 0 || [0x81a44d8, 0x81a44e8].iter().any(|p| get::<[i32; 2]>(host::at(*p)).windows(2).all(|w| w[0] > w[1]));
        if full {
            say!("frame {}: one of the engine's pools was too small", frames());
        }
        let count = get::<u64>(d + at::COUNT) + 1;
        put(d + at::COUNT, count);
        of(current + 8).mark(compute::mark(get(d + at::MARK)), 2, count);

        // The contexts in the order the engine gives them.
        let light = (0..5).map(|i| host::at(0xf300a0) + i * 0xde90);
        CONTEXTS.fetch_max(get(d + at::OTHERS_USED), Relaxed);
        let mut jobs: Vec<usize> = (0..contexts_used() as usize).map(|i| context(d, i)).collect();
        // (Of two alike the one that was taken first.)
        jobs.sort_by_key(|c| (get::<i32>(c + 0xde90), get::<u32>(c + 0xde94)));
        let all: Vec<usize> = light.chain([d + at::FIRST]).chain(jobs.iter().copied()).chain([d + at::LAST]).collect();
        crate::movies::frame_ends();
        crate::movies::frame_gone();
        match draw::card() {
            Some(k) => {
                let s = sys::spans::span("its lists taken", 0);
                let since = Instant::now();
                let (lists, draws, layered) = taken(k, &all, d);
                crate::laps::GATHERS.fetch_add(since.elapsed().as_nanos() as u64, Relaxed);
                drop(s);
                let mut b = BEGINS.lock().unwrap();
                *b = match b.take() {
                    Some((name, i, n, least)) if i > 0 || lists.iter().map(|l| l.draws.len()).sum::<usize>() >= least => {
                        WANTED.lock().unwrap().push((format!("{name}{i}"), true));
                        (i + 1 < n).then_some((name, i + 1, n, least))
                    }
                    b => b,
                };
                drop(b);
                let shown = unsafe { &*((d + at::SHOWN[get::<u32>(d + at::WHICH) as usize & 1]) as *const Targets) };
                {
                    let _s = sys::spans::span("to the card's thread", 0);
                    k.hand_over_known(lists, Some(frame_end(count, shown, flags & 4 != 0)), draws, layered);
                }
                // (What the next frame writes over is what the one before this was drawn from: some of it from its beginning on, most of it once it comes to its lists.)
                crate::begins::handed(k, count);
                crate::attacks::look(k, count);
            }
            None => all.iter().for_each(|c| alone(of(c + 8))),
        }
        put(d + at::HANDED_OVER, count);
        crate::ahead::handed(count);
        exposure_counts();
        if flags & 4 != 0 {
            put(d + at::WHICH, 1 - get::<u32>(d + at::WHICH));
        }
        let turns = if crate::begins::EARLY.load(Relaxed) { TURNS } else { 2 };
        let s = sys::spans::span("what the next frame needs", 0);
        turn_parts(d, (PART.load(Relaxed) + 1) % turns as u32);
        drop(s);
        // What others look through as soon as a context counts as taken (`passes_begin`) is as new from now on. The rest, all over its 57 KB, whoever takes it next does, on its own thread: for some
        // hundred contexts that was a tenth of a millisecond of the main thread's. (Were all of it left to the taker, a pass could begin once more with what the last frame left there, for as
        // long as that thread is held up between taking the number and emptying it: a test run, 2026-12-26.)
        // (`taken` did it, as it had each in its hands.)
        if draw::card().is_none() {
            jobs.iter().for_each(|c| anew(d, *c));
        }
        put(d + at::OTHERS_USED, 0u32);
        put(d + at::IN_FRAME, 0u8);
        pace(d);
        let (t, before) = (Instant::now(), WAITED_ALL.load(Relaxed));
        crate::trial::frame(count + 1);
        crate::begins::begin(count + 1);
        // (Its waits for the card have been counted already, `waited_for_the_card`. Counted twice, the overlay had nothing left for the processor.)
        let there = WAITED_ALL.load(Relaxed) - before;
        WAITED_ALL.fetch_add((t.elapsed().as_micros() as u64).saturating_sub(there), Relaxed);
    }

    /// The game's own wish for 30 frames a second: its option, and while a movie plays.
    fn lock_30(d: usize, on: u8) {
        put(d + at::LOCK_30, on);
    }
    fn movie_begins(d: usize) {
        put(d + at::MOVIES, get::<i32>(d + at::MOVIES) + 1);
    }
    fn movie_ends(d: usize) {
        put(d + at::MOVIES, (get::<i32>(d + at::MOVIES) - 1).max(0));
    }
    fn gamma_again(d: usize) {
        gamma(d);
    }
    fn gamma_put(to: f32, d: usize) {
        put(d + at::GAMMA, to);
    }
}
thread_local! {
    /// The context another is being cut from just now, on this thread.
    static CUT_FROM: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}
/// How many draws one of the engine's jobs writes down at most (`split <n>` in a list of steps; 0: the game's own way), how many of its contexts may be in use for
/// that, and the most that were in one frame.
pub static SPLIT: AtomicU32 = AtomicU32::new(150);
/// For development (`split <n> each`): only one pass is cut so in a frame, for four frames each, so that a film shows which one doesn't bear it.
pub static SPLIT_EACH: AtomicBool = AtomicBool::new(false);
const PASSES: u64 = 42;
const SPLIT_UNTIL: u32 = 800;
/// With so many in use no pass is cut any further. (As many cuts as there are threads can be under way at that moment; what isn't cut from a pass takes a few more.)
const CUT_UNTIL: u32 = 920;

/// More contexts than the engine has. Its 254 lie in its display's object, and it never looks whether one is left. Cut into small pieces, a crowded street's passes want up to 300: with the
/// engine's alone the passes that came last stayed whole, and in one place everybody waited 2.5 ms of a 6.7 ms frame for a single job (2026-12-25). (As many again until 2027-01-02: a player of the
/// other ports of the author's had 463 of its 512 in use, with shadows and detail at 300 %, and here the game ends where there are too few.) One takes memory only once it is wanted.
const BEYOND: usize = 770;
static BEYOND_AT: AtomicUsize = AtomicUsize::new(0);
static BEYOND_READY: [AtomicBool; BEYOND] = [const { AtomicBool::new(false) }; BEYOND];
/// Where the engine's context of a number lies, or the port's.
fn context(d: usize, i: usize) -> usize {
    match i.checked_sub(OTHERS) {
        None => d + at::OTHERS + i * at::OTHERS_SIZE,
        Some(i) => BEYOND_AT.load(Relaxed) + i * at::OTHERS_SIZE,
    }
}
/// The next one nobody has yet in this frame.
fn context_next(d: usize) -> usize {
    // SAFETY: the engine's own count, which its jobs count up together.
    let i = unsafe { &*((d + at::OTHERS_USED) as *const AtomicU32) }.fetch_add(1, Relaxed) as usize;
    assert!(i < OTHERS + BEYOND, "more drawing contexts than there are");
    let c = context(d, i);
    if USED[i].swap(false, Acquire) {
        theirs::context_reset()(c);
    }
    // (Made when first wanted: each takes memory. Nobody else has this number now.)
    if i >= OTHERS && !BEYOND_READY[i - OTHERS].swap(true, Relaxed) {
        context_new(c);
    }
    c
}
fn context_new(c: usize) {
    theirs::context_new()(c);
    clean(c);
    context_open(c, 0);
}
/// A new one that comes in the order where `from` stands and begins with how things stand in the engine's note `state`.
fn goes_on(d: usize, from: usize, state: usize) -> usize {
    let c = context_next(d);
    put(c + 0xde90, get::<u64>(from + 0xde90));
    put(c + 0xdeb0, get::<[u64; 7]>(state));
    go_on_as(c, state as *const u32);
    c
}
/// Whether something is one of the contexts passes are drawn with.
fn is_context(d: usize, c: usize) -> bool {
    let within = |from: usize, n: usize| c >= from && c < from + n * at::OTHERS_SIZE && (c - from) % at::OTHERS_SIZE == 0;
    within(d + at::OTHERS, OTHERS) || within(BEYOND_AT.load(Relaxed), BEYOND) || [d + at::FIRST, d + at::LAST].contains(&c)
}
/// A context is as new for all that others look through; `context_next` does the rest.
fn anew(d: usize, c: usize) {
    clean(c);
    let own = d + at::OTHERS;
    let i = if (own..own + OTHERS * at::OTHERS_SIZE).contains(&c) { (c - own) / at::OTHERS_SIZE } else { OTHERS + (c - BEYOND_AT.load(Relaxed)) / at::OTHERS_SIZE };
    USED[i].store(true, Release);
}
/// The frame's lists out of its contexts, in their order (those nothing was written into are empty), how many draws there are, whether textures are put together in any. Whoever has nothing to do
/// helps: each lies all over memory another core wrote last, and for the main thread alone that was a quarter of a millisecond in a busy street (2026-12-26).
fn taken(k: &'static draw::Card, all: &[usize], d: usize) -> (Vec<draw::list::Made>, u32, bool) {
    const AT_ONCE: usize = 12;
    let mut lists = Vec::with_capacity(all.len());
    let (to, draws, layered) = (lists.spare_capacity_mut().as_mut_ptr() as usize, AtomicU32::new(0), AtomicBool::new(false));
    let (last, behind) = (all.len() - 1, Mutex::new(Vec::new()));
    crate::jobs::share(all.len().div_ceil(AT_ONCE), |piece| {
        for i in piece * AT_ONCE..((piece + 1) * AT_ONCE).min(all.len()) {
            let l = of(all[i] + 8);
            let done = l.done.take();
            let m = if l.ops.is_empty() {
                let x = l.leaves();
                if x != (0, 0) && crate::window::TEST.load(Relaxed) {
                    static TOLD: AtomicU32 = AtomicU32::new(0);
                    let n = TOLD.fetch_add(1, Relaxed) + 1;
                    if n <= 40 || n.is_multiple_of(500) {
                        say!("frame {}: list {i} of {} has no command, but {} copies and {} bytes of records ({n} of these so far)", frames(), all.len(), x.0, x.1);
                    }
                }
                l.let_go();
                done.unwrap_or_default()
            } else {
                let rest = l.hand_over(k.empty());
                match done {
                    None => rest,
                    // (Somebody wrote on behind the job.)
                    Some(first) => {
                        draws.fetch_add(rest.draws.len() as u32, Relaxed);
                        layered.fetch_or(rest.layered, Relaxed);
                        behind.lock().unwrap().push((i, rest));
                        first
                    }
                }
            };
            draws.fetch_add(m.draws.len() as u32, Relaxed);
            if m.layered {
                layered.store(true, Relaxed);
            }
            // SAFETY: each of them is written once, into memory for as many.
            unsafe { (to as *mut draw::list::Made).add(i).write(m) };
            // (The five for light, the first and the last are the engine's own to begin anew.)
            if (6..last).contains(&i) {
                anew(d, all[i]);
            }
        }
    });
    // SAFETY: all of them are written.
    unsafe { lists.set_len(all.len()) };
    let mut behind = behind.into_inner().unwrap();
    behind.sort_by_key(|b| std::cmp::Reverse(b.0));
    behind.into_iter().for_each(|(i, m)| lists.insert(i + 1, m));
    (lists, draws.into_inner(), layered.into_inner())
}
/// Off (`switch finished_lists off` in a list of steps): they are finished as the frame is handed over, to compare.
pub static FINISHED: AtomicBool = AtomicBool::new(true);
/// Those that hold what an earlier frame left in them.
static USED: [AtomicBool; OTHERS + BEYOND] = [const { AtomicBool::new(false) }; OTHERS + BEYOND];
fn contexts_used() -> u32 {
    get(host::at(0x11362d0) + at::OTHERS_USED)
}
static CONTEXTS: AtomicU32 = AtomicU32::new(0);
/// How many draws of a pass the engine would let one job write down.
fn its_most(pass: u32) -> i32 {
    own::draws_a_job()(pass as i32)
}
/// Whether runs of one material are cut too (`switch cuts_runs off` in a list of steps, to compare).
pub static CUTS_RUNS: AtomicBool = AtomicBool::new(true);
/// The engine's own fields of a job's context.
fn clean(c: usize) {
    put(c + 0xde90, -1i32);
    put(c + 0xde94, [0u32; 4]);
    put(c + 0xdea1, 0u64);
    theirs::state_new()((c + 0xdeb0) as *mut u32);
}

/// For the report: pictures between frames.
fn between(card: u64, pictures: u32, following: u64, of: u64, k: &draw::Card) -> String {
    let [made, late, cut, still, waited, gathered, changed] = crate::between::counted();
    if pictures == 0 && late + cut + still == 0 {
        return String::new();
    }
    let ms = |us: u64, n: u64| us as f64 / 1e3 / n.max(1) as f64;
    let off = crate::between::off();
    let off = if off[0] > 0.05 || off[1] > 0.005 { format!(", which came up to {:.1} cm and {:.2} degrees elsewhere", off[0], off[1]) } else { String::new() };
    let foreseen = match crate::between::foreseen() {
        f if f.steps == 0 => String::new(),
        f => format!(
            "; {} steps of things foreseen to {:.3} cm ({:.3} if they were as long as the last), {} of them known ahead, to {:.3} cm ({} pictures by what was noted of the next frame, {} not at all); {:.1} parts and {:.1} lamps a frame go with their objects (of {:.0} in all, {:.0} on objects, {:.0} with glares), {:.3} ms of the game's to note them; {:.1} people by both their lots of bones, {:.1} by one, {:.1} of them known ahead; {:.0} draws on {:.0} joints, looked up in {:.2} ms, laid out in {:.2} {:.2?}",
            f.steps,
            f.by_clock / f.steps as f64,
            f.as_last / f.steps as f64,
            f.known,
            f.off / (f.known as f64).max(1.0),
            f.late - f.blind.min(f.late),
            f.blind,
            f.parts as f64 / of.max(1) as f64,
            f.lamps as f64 / of.max(1) as f64,
            f.lit[0] as f64 / made.max(1) as f64,
            f.lit[1] as f64 / made.max(1) as f64,
            f.lit[2] as f64 / made.max(1) as f64,
            f.noting as f64 / 1e6 / of.max(1) as f64,
            f.people[0] as f64 / made.max(1) as f64,
            f.people[1] as f64 / made.max(1) as f64,
            f.people[2] as f64 / made.max(1) as f64,
            f.draws as f64 / made.max(1) as f64,
            f.joints as f64 / made.max(1) as f64,
            f.looking as f64 / 1e3 / made.max(1) as f64,
            f.laying as f64 / 1e3 / made.max(1) as f64,
            f.parts_of_it.map(|t| t as f64 / 1e3 / made.max(1) as f64),
        ),
    };
    let shown = k.window.lock().as_ref().map_or(String::new(), |w| {
        let (a, b, late, uneven) = w.shown();
        let off = crate::window::uneven().map_or(String::new(), |(n, ms, seen)| format!(", {ms:.2} ms off their moments, {seen} of {n} by more than 2.5"));
        format!(", {a} frames and {b} of them shown ({late} late), {:.2} ms uneven{off}", uneven as f64 / 1e3)
    });
    format!("; {:.2} pictures between frames ({made} in all), each {:.2} ms on the card, {:.2} ms a frame to make them ({:.2} gathering, {:.2} waiting for the camera{off}); without: {late} no camera, {cut} cut, {still} still; more or fewer {changed} times{foreseen}{shown}", pictures as f64 / of as f64, ms(card, pictures as u64), ms(following, of), ms(gathered, of), ms(waited, of))
}

/// (To compare, `switch loads_wait on|off`: loads keep to the limit, as until 2026-12-24.)
pub static WAITS_FOR_LOADS: AtomicBool = AtomicBool::new(false);
/// A load goes on by the frames now, as many as there can be: only so many of them are shown as the limit allows (`window`).
pub fn loads() -> bool {
    crate::packages::hurries() && !WAITS_FOR_LOADS.load(Relaxed)
}
/// The most pictures a second, in thousandths (0: as many as there can be): the player's limit, or one from outside that lets fewer through (`screen::outside`).
pub fn most() -> u32 {
    let own = LIMIT.load(Relaxed);
    outside(own).unwrap_or(own)
}
/// The one from outside, where it is what holds the pictures.
fn outside(own: u32) -> Option<u32> {
    screen::outside::rate().map(|r| (r * 1e3) as u32).filter(|r| own == 0 || *r < own)
}
/// How long a frame lasts by the limit, if one holds the game: the pictures between frames count too. (With V-Sync the display itself holds the frames, where the limit isn't lower than its
/// rate: two clocks that nearly agree would show a frame twice now and then, or drop one.)
pub fn step_of() -> Option<Duration> {
    let limit = most();
    let held = crate::window::rate().is_some_and(|r| limit as f64 >= r * 1e3 - 500.0) && crate::window::SHOWS.get().is_some_and(|s| s.paces());
    (limit > 0 && !held).then(|| Duration::from_secs_f64(crate::between::share() as f64 * 1e3 / limit as f64))
}
/// The end of a frame: says now and then how it goes, and waits where there is a limit.
fn pace(_d: usize) {
    crate::warp::frame();
    crate::probe::frame();
    crate::steps::frame();
    while STILL.load(Relaxed) || crate::window::held() {
        std::thread::sleep(Duration::from_millis(5));
    }
    struct Pace {
        next: Instant,
        since: Instant,
        draws: u64,
        runs: u64,
        longest: Duration,
        last: Instant,
    }
    static PACE: Mutex<Option<Pace>> = Mutex::new(None);
    // Frames between two reports (for measuring: IFL_FRAME_LINES=<frames>).
    static EVERY: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    let step = *EVERY.get_or_init(|| std::env::var("IFL_FRAME_LINES").ok().and_then(|v| v.parse().ok()).filter(|&n| n > 0).unwrap_or(120));
    let now = Instant::now();
    let n = FRAME.fetch_add(1, Relaxed) + 1;
    let mut p = PACE.lock().unwrap();
    let p = p.get_or_insert_with(|| Pace { next: now, since: now, draws: 0, runs: 0, longest: Duration::ZERO, last: now });
    p.longest = p.longest.max(now - p.last);
    crate::hitches::frame(now - p.last);
    crate::slowed::frame(now - p.last);
    crate::laps::frame();
    if n.is_power_of_two() && n < step || n.is_multiple_of(step) {
        let mut c = NOBODY.lock().unwrap();
        let c = c.get_or_insert_with(|| Nobody::new(card_time));
        let of = if n.is_multiple_of(step) { step } else { n - n / 2 };
        let more = draw::card().map_or(String::new(), |k| {
            let x = std::mem::take(&mut *k.counts.lock());
            (c.draws, c.runs) = (c.draws + x.draws as u64, c.runs + x.runs as u64);
            let (images, looks) = k.images.count();
            format!(", {} small runs a frame as {}, {} passes, {} waits ({} for draws' numbers), {} lost; {images} images ({} MB) with {looks} looks, {} MB of buffers ({} went back), {} MB sent; {:?} programs and pipelines (in packages {} programs, {} textures and {} buffers, {} ms; buffers made ready {} ms while loading, {} ms when first drawn; still {} and {}; {}), waited for {} of them {} ms; making commands {:.2} ms, waiting for the card {:.2} ms; the card {:.2} ms a frame and {:.2} ms apart; {:.1} lists apart a frame in {:.1} submissions, each {:.2} ms from hand-over to done ({:.2} ms making, sent after {:.2} ms, {} waited for a frame, {} took {} KB along){}", x.joined as u64 / of, x.joins as u64 / of, x.passes as u64 / of, x.waits as u64 / of, x.numbers as u64 / of, x.lost, k.images.bytes.load(Relaxed) >> 20, k.space.twins.load(Relaxed) >> 20, k.space.returned.load(Relaxed) >> 20, k.work.sent.load(Relaxed) >> 20, k.programs.count(), crate::packages::SEEN[0].load(Relaxed), crate::packages::SEEN[1].load(Relaxed), crate::packages::SEEN[3].load(Relaxed), crate::packages::SEEN[2].load(Relaxed) / 1000, k.space.readied[0].load(Relaxed) / 1000, k.space.readied[1].load(Relaxed) / 1000, k.programs.left(), k.ahead.left(), { let [old, new, bad, lost] = k.g.kept_counts(); format!("{old} from disk, {} made ({lost} not kept), {bad} not taken, {} translated", new + lost, k.programs.translated_now.load(Relaxed)) }, k.programs.waited.0.swap(0, Relaxed), k.programs.waited.1.swap(0, Relaxed) / 1000, x.making as f64 / 1e3 / of as f64, WAITED.swap(0, Relaxed) as f64 / 1e3 / of as f64, x.card as f64 / 1e3 / x.card_frames.max(1) as f64, x.card_apart as f64 / 1e3 / x.card_frames.max(1) as f64, x.apart as f64 / of as f64, x.apart_submissions as f64 / of as f64, x.apart_done as f64 / 1e3 / x.apart.max(1) as f64, x.apart_making as f64 / 1e3 / x.apart.max(1) as f64, x.apart_sent as f64 / 1e3 / x.apart.max(1) as f64, x.apart_after, x.apart_took.0, x.apart_took.1 >> 10, if x.apart_hopped == 0 { String::new() } else { let h = x.apart_hops.map(|t| t as f64 / 1e3 / x.apart_hopped as f64); format!("; after hand-over: taken {:.2}, submitted {:.2}, begun on the card {:.2}, ended {:.2}, seen {:.2}, marks written {:.2} ms", h[0], h[1], h[2], h[3], h[4], h[5]) } + &format!("; memory put behind buffers {} times", { static LAST: AtomicU64 = AtomicU64::new(0); let n = k.g.binds_made(); n - LAST.swap(n, Relaxed) }) + &{ let a = x.across.map(|b| b / 1024 / of); between(x.between, x.pictures, x.following, of, k) + &format!("; read across the bus a frame: {} KB of indices, {} KB of vertices, {} KB of buffers, {} KB of constants; {} KB carried along instead", a[0], a[1], a[2], a[3], a[4]) })
        });
        let held = sys::memory::used().unwrap_or(0) as f64 / (1u64 << 30) as f64;
        say!("frame {n}: {:.2} ms each, the longest {:.0} ms, {} draws and {} compute runs a frame, {} MB a frame's data and {} MB of records, {held:.2} GB of memory{more}{}", (now - p.since).as_secs_f64() * 1e3 / of as f64, p.longest.as_secs_f64() * 1e3, (c.draws - p.draws) / of, (c.runs - p.runs) / of, FRAMES.size() >> 20, draw::RECORDS.size() >> 20, crate::hitches::told() + &crate::begins::told());
        let w = crate::compute::waited();
        let ms = |i: usize| w[i] as f64 / 1e3 / of as f64;
        let left = draw::card().map_or(0, |k| k.programs.left_there.load(Relaxed));
        say!("  at most {} of {} contexts in use; {left} programs of packages left alone until somebody asks", CONTEXTS.swap(0, Relaxed), OTHERS + BEYOND);
        let soon = crate::jobs::WRONG.swap(0, Relaxed);
        if soon != 0 {
            say!("  {soon} times the draws' end would have been taken too soon, had what was begun been read before what is done");
        }
        say!("  the main thread waited for the particles {:.2} ms a frame before their results, {:.2} behind them, {:.2} before the next frame; {:.0} of their lights a frame, {} had no place", ms(0), ms(1), ms(2), w[3] as f64 / of as f64, w[4]);
        crate::far::tell(of as u64);
        let h = crate::compute::hits();
        if h[0] > 0 {
            say!("  particles that may hit something: {:.1} systems a frame, {} of them read where they lie, {:.0} KB a frame brought over (at most {:.0})", h[0] as f64 / of as f64, h[1], h[2] as f64 / 1024.0 / of as f64, h[3] as f64 / 1024.0);
        }
        if crate::files::TELL.load(Relaxed) {
            crate::memory::tell();
        }
        crate::memory::check();
        if let Some(m) = crate::moves::report() {
            say!("{m}");
        }
        let [with, without, told] = draw::instead::FRAMES.each_ref().map(|n| n.swap(0, Relaxed));
        if with > 0 {
            say!("  the upscaler: {with} frames had all it needs, {without} didn't; it was told of rain, smoke or fire in {told}");
        }
        if let Some(m) = crate::shake::report() {
            say!("{m}");
        }
        for m in [crate::sounds::told(), crate::looks::told(), crate::shutter::told(), crate::often::told(), crate::cloth::told(), crate::flights::told(), crate::packages::told(), crate::scenes::told(), smoke(), crate::compute::went_on()].into_iter().flatten() {
            say!("{m}");
        }
        let (pieces, loudest) = crate::audio::played();
        say!("  sound: {:.1} s so far, the loudest {loudest:.3}, {} gaps", pieces as f64 * 1024.0 / 48_000.0, crate::audio::gaps());
        for (at, is, wanted) in c.waits.drain(..) {
            say!("  a wait nothing fulfilled: {} is {is:x}, not {wanted:x}", crate::report::place(at as u64));
        }
        (p.since, p.draws, p.runs, p.longest) = (now, c.draws, c.runs, Duration::ZERO);
    }
    if loads() {
        // (Nobody plays, and a load goes on by one small step after another, many of them one a frame: with a limit of 60 one of 80 frames took 1.35 s, of which it worked a tenth. So it
        // has no limit; but no frame is shorter than a millisecond, which no part of the game is made for.)
        sys::time::sleep_until(p.last + Duration::from_millis(1));
        p.next = Instant::now();
    } else if let Some(step) = step_of().or(crate::packages::HOLDS.load(Relaxed).then_some(Duration::from_micros(8_333))) {
        // (Nor more than 120 a second behind a cover or a movie, where nothing is to be seen of them.)
        p.next = (p.next + step).max(now - step);
        // (With a limit from outside a moment sooner or later, by how long that one held the last picture.)
        if outside(LIMIT.load(Relaxed)).is_some() {
            let by = screen::outside::shift(crate::between::share());
            let much = Duration::from_nanos(by.unsigned_abs());
            p.next = if by < 0 { p.next.checked_sub(much).unwrap_or(p.next) } else { p.next + much };
        }
        sys::time::sleep_until(p.next);
        screen::outside::flipped();
        WAITED_ALL.fetch_add(now.elapsed().as_micros() as u64, Relaxed);
    }
    if !crate::begins::goes_through() {
        crate::compute::settle(false);
    }
    p.last = Instant::now();
}

ours! {
    create: 0x236410, fn(usize), create;
    open: 0x236990, fn(usize), open;
    brightness_fields (also): 0x198660, fn(usize), brightness_fields;
    gone: 0x237020, fn(usize), gone;
    frame_memory: 0x237300, fn(usize, u32, u32) -> usize, frame_memory;
    card_memory: 0x237380, fn(usize, u32, u32) -> usize, card_memory;
    hints_begin: 0x237520, fn(usize) -> usize, hints_begin;
    hints_end: 0x237530, fn(usize) -> usize, hints_end;
    hints_take: 0x5040f0, fn(u32, *mut Buffer), hints_take;
    begin: 0x237670, fn(usize, u32), begin;
    hand_over: 0x2388c0, fn(usize, u32), hand_over;
    gamma_again: 0x237250, fn(usize), gamma_again;
    gamma_put: 0x237600, fn(f32, usize), gamma_put;
    rate: 0x239920, fn(usize), nothing;
    lock_30: 0x239950, fn(usize, u8), lock_30;
    movie_begins: 0x239990, fn(usize), movie_begins;
    movie_ends: 0x2399d0, fn(usize), movie_ends;

    context_open: 0x13f650, fn(usize, usize), context_open;
    slots_reset: 0x129a0, fn(usize), slots_reset;
    card_as_new: 0x13f9c0, fn(usize), nothing;
    programs: 0x13fa50, fn(usize, usize), programs;
    go_on_as (also): 0x140670, fn(usize, *const u32), go_on_as;
    draws_a_job (also): 0x1c6d40, fn(i32) -> i32, draws_a_job;
    cut_at (also): 0x1c6d60, fn(usize, u32, i32, *mut i32), cut_at;
    context_from: 0x2397a0, fn(usize, usize, usize) -> usize, context_from;
    context_after: 0x239720, fn(usize, usize) -> usize, context_after;
    context_next: 0x239700, fn(usize) -> usize, context_next_one;
    draws: 0x236050, fn(usize), draws;
    passes_begin: 0x239810, fn(usize, usize), passes_begin;
    light_used: 0x196160, fn(usize, i32) -> bool, light_used;
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn no_real_size_is_taken_for_the_largest() {
        for w in (320..=8192).step_by(2) {
            for by in [[16, 9], [16, 10], [21, 9], [32, 9], [4, 3], [5, 4]] {
                let s = [w, w * by[1] / by[0] / 2 * 2];
                if s[1] >= 200 {
                    assert!(!all_sizes(s, s).into_iter().any(is_largest), "{s:?}");
                }
            }
        }
        // The engine's own for the PS4's picture.
        assert_eq!(all_sizes([1920, 1080], [1920, 1080])[3..10], [[960, 540], [480, 270], [240, 135], [120, 67], [60, 33], [30, 16], [48, 27]]);
    }
}
