//! Movies: plain H.264 data in files, with their sound in the game's sound archives. The engine's player stays as it is: it reads ahead,
//! cuts the data into pictures, keeps time with the sound and shows what lies in a ring of pictures. What makes pictures of the data was
//! the console's; it is ours: the `video` library, for one movie after another on the engine's thread for it.

use crate::say;
use gnm::words::TextureWish;
use gnm::{Format, Texture, layout};
use host::{for_game, ours, theirs};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use video::{Decoder, Next, Picture};

/// Where the engine's objects keep what is needed here.
mod at {
    /// The decoding thread's own: the player, whether it shall end, the movie it is at.
    pub const END: usize = 8;
    pub const MOVIE: usize = 0x80;
    /// Of the player: something has changed for whoever waits (a mutex, a condition, whether both are made).
    pub const CHANGED: [usize; 3] = [0x70, 0x78, 0x80];
    /// Of a movie: how far it is (2 the ring fills, 3 it is shown, 5 and 6 it ends), its size's number, whether it may begin.
    pub const STATE: usize = 0x38;
    pub const SIZE: usize = 0x54;
    pub const MAY_BEGIN: usize = 0x59;
    /// What is read ahead and cut into pictures, and whether that was all.
    pub const DATA: usize = 0x80;
    pub const DATA_ENDS: usize = 0x2639;
    /// The ring's places (`Place`), how many they are, how large its pictures are, whether it is there; which picture is wanted next, how many were put into it so far.
    pub const RING: usize = 0x26f8;
    pub const PLACE_BYTES: usize = 0x26f0;
    pub const PLACES: usize = 0x27e8;
    pub const PICTURE: usize = 0x26e8;
    pub const HAS_RING: usize = 0x27ec;
    pub const WANTED: usize = 0x27f0;
    pub const PUT: usize = 0x27f4;
    /// Of the player: what a frame is to show, two of them in turn (which movie's size, then where its brightness is described), and which now.
    pub const PLAYER: u32 = 0x1f60d10;
    pub const SHOWN: usize = 0x280;
    pub const SHOWN_NOW: usize = 0x2c0;
    /// The lock for those two and what a frame's end is told by (a mutex, a condition, whether both are made); what the small ones in the world show, which are drawn a
    /// frame later; the two textures that stand in where none plays.
    pub const TURNS: [usize; 3] = [0x40, 0x48, 0x50];
    pub const SMALL: usize = 0x2c4;
    pub const NONE: [u32; 2] = [0x7fb0c30, 0x7fb0c40];
    /// Of the player: the memory for movies of the first of three kinds.
    pub const ROOM: usize = 0x4b8;
    /// Where the console's decoder had its handle: ours stands there.
    pub const DECODER: usize = 0x2670;
    pub const ERROR: usize = 0x26d8;
}
const GIVEN_UP: u32 = 0x8082_0012;

/// The last frame a movie was laid over.
static LAID_OVER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// Whether a movie fills the screen now.
pub fn playing() -> bool {
    let last = LAID_OVER.load(Relaxed);
    last > 0 && crate::display::frames() <= last + 3
}

/// The movies that are open, and when each began: in the log's seconds, and by the game's clock.
static BEGAN: std::sync::Mutex<Vec<(usize, f64, i32)>> = std::sync::Mutex::new(Vec::new());
fn game_clock() -> i32 {
    get(host::at(0xf297a4))
}
/// For tests (`--no-movies`): every movie ends before it begins, as if it couldn't be read.
pub static NONE: AtomicBool = AtomicBool::new(false);
/// The makers' logo before the title is left out (a setting).
pub static NO_LOGOS: AtomicBool = AtomicBool::new(false);

theirs! {
    fill: 0x4f8060, fn(usize, usize, u32);
    take_programs: 0x4e78e0, fn(usize, usize);
    take_numbers: 0x4e79c0, fn(usize, usize, usize);
    room_of: 0x2fc770, fn(usize, usize) -> usize;
    place_in: 0x2fc950, fn(usize, usize, u32) -> usize;
    data_ready: 0x2ff470, fn(usize);
    busy: 0x2f65b0, fn(usize, u8);
    set_state: 0x2f9160, fn(usize, usize, i32);
    read_on: 0x2f4f30, fn(usize) -> u8;
    next_data: 0x2ff740, fn(usize, *mut *const Data) -> u8;
    data_used: 0x2ff840, fn(usize);
    ring_filled: 0x2f5bb0, fn(usize) -> u8;
    ring_room: 0x2f5f10, fn(usize, *mut *mut Place) -> u8;
    ring_next: 0x2f6020, fn(usize);
    darkness: 0x4cc260, fn(f32, usize);
}
/// All data of one picture.
#[repr(C)]
#[derive(Clone, Copy)]
struct Data {
    _size: u64,
    at: *const u8,
    bytes: u64,
    _times: [u64; 3],
}
/// A place in the ring.
#[repr(C)]
struct Place {
    at: usize,
    bytes: u64,
    width: u32,
    height: u32,
}

/// A movie's size by its number.
fn size_of_movie(number: u32) -> (u32, u32) {
    if number < 5 && 0x17 >> number & 1 != 0 { (get(host::at(0xa8aec0) + number as usize * 4), get(host::at(0xa8aee0) + number as usize * 4)) } else { (1920, 1080) }
}
/// What rings of pictures are divided by.
const STEP: usize = 64 << 10;
fn get<T: Copy>(at: usize) -> T {
    // SAFETY: a field of an object of the engine's.
    unsafe { (at as *const T).read_unaligned() }
}
fn put<T>(at: usize, v: T) {
    // SAFETY: as above.
    unsafe { (at as *mut T).write_unaligned(v) }
}
/// Where a movie is, by which the engine picks its picture once a frame.
///
/// The engine takes the sound's position and evens out its steps over the last ten frames, as long as each frame finds it moved. At the
/// PS4's 30 frames a second while a movie plays that is so; at 60 and more many frames find it where it was (it goes on a block of sound at a
/// time), the evening out begins anew each time, and the pictures stay for one, two or three frames as it falls. So here the movie goes with
/// real time and is only drawn to the sound; and where a picture fits a whole number of frames, each gets as many, as on the console.
#[derive(Default)]
struct Clock {
    begun: bool,
    /// When it was last asked (seconds), how long a frame lasts as a rule (0: not known yet), where the movie is, where the sound was and for
    /// how long.
    last: f64,
    frame: f64,
    at: f64,
    sound: f64,
    still: f64,
    /// The picture that is shown (counted from 0), and for how many frames it has been.
    picture: i64,
    stay: u32,
}
/// How long a movie's picture lasts: 29.97 a second.
const PICTURE: f64 = 1.0 / 29.97;
impl Clock {
    fn at(&mut self, now: f64, sound: f64) -> f64 {
        let step = now - self.last;
        self.last = now;
        // (It begins, or another one does; or nobody asked for a while.)
        if !self.begun || step > 0.5 || sound + 0.5 < self.at {
            *self = Clock { begun: true, last: now, frame: 0.0, at: sound, sound, still: 0.0, picture: (sound / PICTURE) as i64, stay: 0 };
        } else {
            let step = step.clamp(1e-4, 0.05);
            self.frame = if self.frame == 0.0 { step } else { self.frame + (step - self.frame) * 0.1 };
            self.still = if sound == self.sound { self.still + step } else { 0.0 };
            self.sound = sound;
            let on = self.at + step;
            // (The sound stands, or is somewhere else: so is the movie.)
            self.at = if self.still > 0.1 || (sound - on).abs() > 0.1 { sound } else { on + (sound - on) * (1.0 - (-step / 0.5).exp()) };
        }
        let (by, frames) = (self.at - (self.picture + 1) as f64 * PICTURE, if self.frame > 0.0 { PICTURE / self.frame } else { 0.0 });
        let even = frames.round();
        // Whether the next one's turn has come (`by`: how long ago its moment was).
        let next = if even >= 1.0 && (frames - even).abs() < 0.04 * even {
            // (Two each at 60, until the sound is more than half a frame off, or four milliseconds where frames are shorter.)
            let off = (0.6 * self.frame).max(0.004);
            if self.stay >= even as u32 { by > -off } else { by > off }
        } else {
            by >= 0.0
        };
        if next {
            self.picture = (self.picture + 1).max((self.at / PICTURE) as i64);
            self.stay = 0;
        }
        self.stay += 1;
        // (The engine makes the picture's number of it: its middle, so that nothing is lost on the way.)
        (self.picture as f64 + 0.5) * PICTURE
    }
}
static CLOCK: std::sync::Mutex<Option<(usize, Clock)>> = std::sync::Mutex::new(None);

/// The player ended it, or something went wrong.
fn over(movie: usize) -> bool {
    matches!(get::<i32>(movie + at::STATE), 5 | 6) || get::<u32>(movie + at::ERROR) == GIVEN_UP
}

/// How the engine lays out a picture: brightness, behind it both colours in half the size, as plain rows. (Where the second begins.)
fn laid(width: u32, height: u32) -> Option<(layout::Laid, layout::Laid, usize)> {
    let of = |w: u32, h: u32, f: u32| {
        let t = Texture::new(&TextureWish { kind: 9, width: w, height: h, depth: 1, mips: 1, slices: 1, format: Format(f), mode: 8, ..TextureWish::default() })?;
        layout::level(&t, 0)
    };
    let (y, c) = (of(width, height, 0x20_4001)?, of(width >> 1, height >> 1, 0x22_C003)?);
    let from = (y.slice as usize).next_multiple_of(c.align as usize);
    Some((y, c, from))
}
/// The bytes a picture needs there.
fn bytes(width: u32, height: u32) -> usize {
    laid(width, height).map_or(0, |(_, c, from)| from + c.slice as usize).max((width * height * 3 / 2) as usize)
}
/// Ten places for a movie's pictures, or as many as there is room for, four at least (0x2f5dc0).
///
/// (The engine reckons with width x height x 3/2. The clips on the page of upgrades, 544x304, lie there with rows of 576, which is 512 bytes more than the places that makes: none of them ever fitted, and
/// the engine began each anew a hundred times a second. On the console the last row of colours ran over into the next place. Seen on 2026-12-26.)
fn make_ring(movie: usize, width: u32, height: u32) -> bool {
    if get::<u8>(movie + at::HAS_RING) != 0 {
        return get::<[u32; 2]>(movie + at::PICTURE) == [width, height];
    }
    let room = theirs::room_of()(host::at(at::PLAYER), movie);
    if room == 0 {
        return false;
    }
    let one = bytes(width, height).next_multiple_of(STEP);
    let [_, _, end, next] = get::<[usize; 4]>(room);
    let n = (end.saturating_sub(next.next_multiple_of(STEP)) / one).min(10);
    put(movie + at::PLACE_BYTES, one as u32);
    put(movie + at::PLACES, n as u32);
    if n < 4 {
        return false;
    }
    for i in 0..n {
        let place = theirs::place_in()(room, movie, one as u32);
        put(movie + at::RING + i * size_of::<Place>(), [place, one]);
        if place == 0 {
            return false;
        }
    }
    put(movie + at::WANTED, [0u32; 2]);
    put(movie + at::PICTURE, [width, height]);
    put(movie + at::HAS_RING, 1u8);
    theirs::data_ready()(movie + at::DATA);
    true
}
fn copy(p: &Picture, to: &mut Place) -> Result<(), String> {
    let (y, c, from) = laid(p.width as u32, p.height as u32).ok_or("no such texture")?;
    let all = from + c.slice as usize;
    if all as u64 > to.bytes {
        return Err(format!("a picture of {}x{} doesn't fit into {} bytes", p.width, p.height, to.bytes));
    }
    // SAFETY: the place's bytes, which nobody reads before it is handed on.
    let m = unsafe { std::slice::from_raw_parts_mut(to.at as *mut u8, all) };
    for (row, line) in p.brightness.rows().zip(m.chunks_exact_mut(y.pitch as usize)) {
        line[..row.len()].copy_from_slice(row);
    }
    for ((u, v), line) in p.colors[0].rows().zip(p.colors[1].rows()).zip(m[from..].chunks_mut(c.pitch as usize * 2)) {
        for ((u, v), to) in u.iter().zip(v).zip(line.as_chunks_mut::<2>().0) {
            *to = [*u, *v];
        }
    }
    (to.width, to.height) = (p.width as u32, p.height as u32);
    if let Some(k) = draw::card() {
        k.new_pixels(to.at, to.at + all);
    }
    Ok(())
}

/// Where in the ring the picture lies that is put forward now.
fn forward() -> usize {
    let player = host::at(at::PLAYER);
    let now = player + at::SHOWN + (get::<i32>(player + at::SHOWN_NOW) as usize & 1) * 0x20;
    let (described, mut words) = (get::<usize>(now + 0x10), [0u8; 32]);
    // (It stays there when the movie has gone, and with it what it leads to: so it is looked at with care.)
    if described == 0 || !sys::memory::peek(described, &mut words) {
        return 0;
    }
    (Texture(std::array::from_fn(|i| u32::from_le_bytes([0, 1, 2, 3].map(|b| words[i * 4 + b])))).address() as usize) << 8
}
/// Where in the ring the last frames took their pictures from, with the frame's number by our count and by the engine's.
static TAKEN: std::sync::Mutex<[(usize, u64, u64); 8]> = std::sync::Mutex::new([(0, 0, 0); 8]);
/// A frame is handed over; only then the player's thread is told, and puts the next picture forward.
pub fn frame_ends() {
    let frame = crate::display::frames();
    TAKEN.lock().unwrap()[frame as usize % 8] = (forward(), frame, crate::display::handed_over());
}
/// The frame has gone out.
pub fn frame_gone() {
    gone_out(host::at(at::PLAYER))
}
/// Whether a frame may still take its picture from there: it is put forward, or was for one of the last two. (One is still being made of what was put
/// forward before the last one ended, and small movies in the world are shown a frame later.)
fn taken(place: usize) -> bool {
    let now = crate::display::frames();
    place == forward() || TAKEN.lock().unwrap().iter().any(|t| t.0 == place && t.1 + 2 >= now)
}
/// Whether the card hasn't drawn a frame yet that takes its picture from there. (New pixels go to it at once, past the frames on their way. Where it is late, as it waits for a program to be made, more
/// than two are: until 2026-12-26 one of them then showed a picture some places further on, and the next went back, seen in the makers' logo, a test run.)
fn not_drawn(place: usize) -> bool {
    let Some(k) = draw::card() else { return false };
    let last = crate::display::handed_over();
    TAKEN.lock().unwrap().iter().any(|t| t.0 == place && !k.drawn((t.2 + 1).min(last)))
}

/// A place in the ring for the next picture, as soon as there is one; None: the movie is over.
///
/// The engine lets a place be filled again when its picture lies three behind the one that is wanted. When a frame comes late, the one wanted
/// next lies further on at once, while the one before is still on show: so it was overwritten there by the one ten later, for a frame (at a cut the new
/// shot, the old one again, the new one).
fn room(thread: usize, movie: usize) -> Option<Option<&'static mut Place>> {
    let player: usize = get(thread);
    let mut waited = 0;
    while get::<u8>(thread + at::END) == 0 && !over(movie) {
        // (The first ones are only kept ready until it may begin.)
        if get::<i32>(movie + at::STATE) == 2 && theirs::ring_filled()(movie) != 0 {
            if get::<u8>(movie + at::MAY_BEGIN) == 0 {
                wait_for_change(player);
                continue;
            }
            theirs::set_state()(player, movie, 3);
        }
        let mut p = std::ptr::null_mut();
        if theirs::ring_room()(movie, &mut p) == 0 {
            return None;
        }
        // SAFETY: a place in the movie's ring, ours until it is handed on.
        let place = unsafe { p.as_mut() }?;
        let (put, wanted) = (get::<u32>(movie + at::PUT), get::<u32>(movie + at::WANTED));
        // (Never to be shown: the movie is past it already.)
        if put < wanted {
            return Some(None);
        }
        // (The one that is wanted can't wait for a frame that waits for it. What is on its way to the card waits for no movie.)
        if put > wanted && taken(place.at) && waited < 200 || not_drawn(place.at) && waited < 5000 {
            waited += 1;
            std::thread::sleep(std::time::Duration::from_millis(1));
            continue;
        }
        return Some(Some(place));
    }
    None
}
fn wait_for_change(player: usize) {
    locked(player, at::CHANGED, |m, c| _ = clib::wait::scePthreadCondWait(c as *mut _, m as *mut _))
}
/// With one of the player's locks held, which is made when it is first needed: its mutex and its condition.
fn locked<T>(player: usize, lock: [usize; 3], f: impl FnOnce(usize, usize) -> T) -> T {
    use clib::wait::*;
    let [m, c, made] = lock.map(|o| player + o);
    if get::<u8>(made) == 0 {
        put(made, 1u8);
        scePthreadMutexInit(m as *mut _, std::ptr::null(), std::ptr::null());
        scePthreadCondInit(c as *mut _, 0, std::ptr::null());
    }
    scePthreadMutexLock(m as *mut _);
    let r = f(m, c);
    scePthreadMutexUnlock(m as *mut _);
    r
}

// --- Which picture is on show -------------------------------------------------------------------------------------------------------------------------------------

/// What the engine says of the movie on show: what it is (3 a film, 4 a menu's, below 3 a small one in the world), how many pictures it holds beside and below each other,
/// where its brightness and its colour are described.
///
/// There are two such pairs of descriptions for a movie, which take turns. Its thread (0x2fde50) waits until a frame has gone out (`gone_out`), puts one pair forward, and at once
/// writes the other anew for the next picture, without a place at first. Whoever draws asks which pair it is and reads it a little later. At the PS4's pace the thread was through long
/// before that; here a frame can follow the last within two milliseconds, and when the thread wakes late the pair is wiped between the asking and the reading: that frame is
/// green. (Found and brought about by another port of the author's; the same code here.) So whoever asks gets a copy, made while the engine's own lock holds the pair, and left alone
/// while a frame may still read it.
#[repr(C)]
#[derive(Clone, Copy)]
struct OnShow {
    kind: i32,
    _one: i32,
    _beside: [i32; 2],
    pair: [usize; 2],
}
type Words = [u32; 8];
/// So many are made before the first is written again: one for each picture that is put forward.
const COPIES: usize = 256;
struct Copies {
    place: usize,
    next: usize,
    last: ([usize; 2], [Words; 2], usize),
    pixels: [u32; 2],
}
static MADE: std::sync::Mutex<Copies> = std::sync::Mutex::new(Copies { place: 0, next: 0, last: ([0; 2], [[0; 8]; 2], 0), pixels: [0; 2] });
fn on_show_now(player: usize) -> OnShow {
    locked(player, at::TURNS, |_, _| {
        let mut on: OnShow = get(player + at::SHOWN + (get::<i32>(player + at::SHOWN_NOW) as usize & 1) * 0x20);
        // (What it leads to may be gone with its movie: looked at with care.)
        let mut words = [[0u32; 8]; 2];
        // SAFETY: numbers, seen as their bytes.
        let there = (0..5).contains(&on.kind) && on.pair.iter().zip(&mut words).all(|(at, w)| *at != 0 && sys::memory::peek(*at, unsafe { std::slice::from_raw_parts_mut(w.as_mut_ptr() as *mut u8, 32) }));
        if there && !*THEIRS {
            let mut c = MADE.lock().unwrap();
            if c.last.2 == 0 || c.last.0 != on.pair || c.last.1 != words {
                if c.place == 0 {
                    c.place = Box::leak(vec![[[0u32; 8]; 2]; COPIES].into_boxed_slice()).as_mut_ptr() as usize;
                }
                let at = c.place + c.next * size_of::<[Words; 2]>();
                c.next = (c.next + 1) % COPIES;
                put(at, words);
                c.last = (on.pair, words, at);
            }
            on.pair = [c.last.2, c.last.2 + size_of::<Words>()];
            // (Whose pixels: where they lie. The descriptions take turns with every frame.)
            let pixels = [words[0][0], words[0][1] & 0xff];
            if std::mem::replace(&mut c.pixels, pixels) != pixels {
                WIPED[2].fetch_add(1, Relaxed);
            }
        }
        on
    })
}
/// To bring the fault about (`IFL_MOVIE_LATE=<ms>`): the movies' thread hears so much later that a frame has gone out, as it may on a busy PC, and as much time passes between
/// asking and drawing.
static LATE: std::sync::LazyLock<u64> = std::sync::LazyLock::new(|| std::env::var("IFL_MOVIE_LATE").ok().and_then(|v| v.parse().ok()).unwrap_or(0));
/// (`IFL_MOVIES=theirs`: the engine's own pair, as it was, to compare.)
static THEIRS: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| std::env::var("IFL_MOVIES").is_ok_and(|v| v == "theirs"));
/// How many frames of films there were, in how many of them the engine's own pair was another one by the end of the drawing, and how many different pictures they had.
static WIPED: [std::sync::atomic::AtomicU32; 3] = [const { std::sync::atomic::AtomicU32::new(0) }; 3];
/// For the log, once a movie closes.
fn films() -> String {
    let [n, wiped, pictures] = WIPED.each_ref().map(|x| x.swap(0, Relaxed));
    if n == 0 { String::new() } else { format!("; {n} frames of it drawn with {pictures} different pictures, {wiped} of them while the engine wrote their description anew") }
}
/// Hands on what is ready. False: there is no more, or the movie is over.
fn hand_on(thread: usize, movie: usize, d: &mut Decoder) -> bool {
    loop {
        match d.next() {
            Ok(Next::NotYet) => return true,
            Ok(Next::End) => return false,
            Ok(Next::Picture(p)) => {
                let Some(to) = room(thread, movie) else { return false };
                if let Some(to) = to
                    && let Err(e) = copy(&p, to)
                {
                    say!("a movie's picture: {e}");
                    return false;
                }
                theirs::ring_next()(movie);
            }
            Err(e) => {
                say!("a movie: {e}");
                return true;
            }
        }
    }
}

fn ready() -> Result<(), String> {
    static READY: OnceLock<Result<(), String>> = OnceLock::new();
    let load = || {
        let here = std::env::current_exe().ok().and_then(|p| p.parent().map(|p| p.to_path_buf()));
        video::load(&here.into_iter().collect::<Vec<_>>())
    };
    READY.get_or_init(load).clone()
}

// SAFETY: the engine's own objects.
for_game! {
    fn on_show(player: usize, to: *mut OnShow) {
        // SAFETY: the caller's room for it.
        unsafe { to.write_unaligned(on_show_now(player)) }
    }
    /// A film's frame, whole.
    fn film(player: usize) -> bool {
        let on = on_show_now(player);
        if on.kind != 3 {
            return false;
        }
        let theirs = || locked(player, at::TURNS, |_, _| get::<[usize; 2]>(player + at::SHOWN + (get::<i32>(player + at::SHOWN_NOW) as usize & 1) * 0x20 + 0x10));
        let asked = (*LATE > 0).then(|| {
            let pair = theirs();
            std::thread::sleep(std::time::Duration::from_millis(*LATE));
            pair
        });
        over_screen(get(host::at(0x7fb07f0)), get(host::at(0x1153f70)), on.pair[0], on.pair[1]);
        theirs::darkness()(0.0, host::at(0x7fa7260));
        WIPED[0].fetch_add(1, Relaxed);
        WIPED[1].fetch_add(asked.is_some_and(|p| p != theirs()) as u32, Relaxed);
        true
    }
    /// For the small ones in the world, and for the menus.
    fn small(player: usize, brightness: *mut usize, colour: *mut usize) -> bool {
        named(on_show_now(player), 0..3, brightness, colour)
    }
    fn in_menus(player: usize, brightness: *mut usize, colour: *mut usize) -> bool {
        named(on_show_now(player), 4..5, brightness, colour)
    }
    /// A frame has gone out: what the small ones show is kept for the next, and the movies' thread may put another picture forward. (The engine's own read the pair when it had let
    /// go of the lock.)
    fn gone_out(player: usize) {
        let on = on_show_now(player);
        let kept: [Words; 2] = if (0..3).contains(&on.kind) { on.pair.map(get) } else { at::NONE.map(|t| get(get::<usize>(host::at(t)) + 0x18)) };
        put(player + at::SMALL, kept);
        let tell = move || locked(player, at::TURNS, |_, c| _ = clib::wait::scePthreadCondBroadcast(c as *mut _));
        if *LATE == 0 {
            return tell();
        }
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(*LATE));
            tell()
        });
    }
    /// Room for the pictures of movies, one movie at a time of each of three kinds by their size: rings of ten. (The console's decoder worked there too, and in as much of the heap: the
    /// engine took 192 MB of what the card reads, which can't be put out of the PC's memory, and 68 of the heap.)
    fn rings(player: usize) {
        let mut most = [0usize; 3];
        for number in 0..5u32 {
            let (width, height) = size_of_movie(number);
            let kind = get::<i32>(host::at(0xa8b0a0) + number as usize * 4) as usize;
            most[kind] = most[kind].max(bytes(width, height));
        }
        for (kind, most) in most.into_iter().enumerate() {
            let size = 10 * most.next_multiple_of(STEP);
            let (at, of) = (crate::memory::near(size, STEP, 0x48), player + at::ROOM + kind * 0x48);
            // (What it is given out in, where it begins and ends, what comes next.)
            [STEP, at, at + size, at].into_iter().enumerate().for_each(|(i, v)| put(of + 8 * i, v));
        }
    }
    /// Makes ready for a movie: a decoder, and the ring its pictures go into. 0: it can't be played.
    fn open(thread: usize, movie: usize) -> u64 {
        let number: u32 = get(movie + at::SIZE);
        let (width, height) = size_of_movie(number);
        put(thread + at::MOVIE, movie);
        // (The logo is the only movie that plays before there is a world.)
        if NONE.load(Relaxed) || NO_LOGOS.load(Relaxed) && !crate::menus::in_a_world() {
            say!("movie {number} ({width}x{height}) left out");
            return 0;
        }
        say!("movie {number} ({width}x{height}) begins");
        // (Small ones are less work than handing them round.)
        let threads = if height > 400 { 4 } else { 1 };
        let d = match ready().and_then(|()| Decoder::new(threads)) {
            Ok(d) => d,
            Err(e) => {
                static ONCE: std::sync::Once = std::sync::Once::new();
                ONCE.call_once(|| say!("movies can't play: {e}"));
                return 0;
            }
        };
        put(movie + at::DECODER, Box::into_raw(Box::new(d)));
        if !make_ring(movie, width, height) {
            say!("no room for the pictures of a movie of {width}x{height}");
            return 0;
        }
        theirs::busy()(movie, 1);
        theirs::set_state()(get(thread), movie, 2);
        BEGAN.lock().unwrap().push((movie, crate::log::seconds(), game_clock()));
        1
    }
    /// The movie's data into pictures, until there is no more or the player ends it.
    fn decode(thread: usize) {
        let movie: usize = get(thread + at::MOVIE);
        // SAFETY: made by `open`; only this thread uses it until the movie is closed.
        let Some(d) = (unsafe { get::<*mut Decoder>(movie + at::DECODER).as_mut() }) else { return };
        d.reset();
        while get::<u8>(thread + at::END) == 0 {
            if over(movie) || theirs::read_on()(movie) == 0 {
                return;
            }
            let mut data = std::ptr::null();
            if theirs::next_data()(movie + at::DATA, &mut data) != 0 {
                // SAFETY: the engine's read-ahead, which keeps it until it is told that it was used.
                let bytes = unsafe { std::slice::from_raw_parts((*data).at, (*data).bytes as usize) };
                match d.send(bytes, 0) {
                    Ok(false) => {}
                    Ok(true) => theirs::data_used()(movie + at::DATA),
                    Err(e) => {
                        say!("a movie: {e}");
                        theirs::data_used()(movie + at::DATA);
                    }
                }
                if !hand_on(thread, movie, d) {
                    return;
                }
            } else if get::<u8>(movie + at::DATA_ENDS) != 0 {
                let _ = d.send(&[], 0);
                hand_on(thread, movie, d);
                return;
            } else {
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
        }
    }
    /// Where the movie is, from where its sound is (`Clock`): asked once a frame, for a movie with sound.
    fn clock(player: usize, sound: f32) -> f32 {
        let mut c = CLOCK.lock().unwrap();
        let c = match &mut *c {
            Some((p, c)) if *p == player => c,
            c => &mut c.insert((player, Clock::default())).1,
        };
        c.at(crate::log::seconds(), sound as f64) as f32
    }
    /// It isn't needed any more.
    fn close(movie: usize) {
        let d: *mut Decoder = get(movie + at::DECODER);
        if !d.is_null() {
            let began = {
                let mut l = BEGAN.lock().unwrap();
                l.iter().position(|b| b.0 == movie).map(|i| l.swap_remove(i))
            };
            // (All of the game's have 29.97 pictures a second. Those over the whole screen go by their sound, the televisions of the city by the game's clock.)
            let pace = began.map(|b| {
                let (n, game) = (get::<i32>(movie + at::WANTED), (game_clock() - b.2) as f64 / 1440.0);
                format!(" after {:.1} s, {game:.1} of the game's, at its picture {n} ({:.1} s of film)", crate::log::seconds() - b.1, n as f64 / 29.97)
            }).unwrap_or_default();
            say!("a movie is over{pace}{}", films());
            put(movie + at::DECODER, 0usize);
            // SAFETY: made by `open`; the engine closes a movie when its decoding has ended.
            drop(unsafe { Box::from_raw(d) });
        }
        own::close()(movie)
    }

    /// A movie is laid over the screen. The game has it as wide as the screen whatever that one's shape: on a taller one its first and last
    /// rows are drawn out to the edge, on a wider one what doesn't fit is cut off.
    fn over_screen(effect: usize, context: usize, light: usize, color: usize) {
        LAID.set(true);
        LAID_OVER.store(crate::display::frames(), Relaxed);
        own::over_screen()(effect, context, light, color);
        LAID.set(false);
    }
    /// A rectangle over the whole target or a part of it (`to`: its corners, from -1 to 1), with a part of a picture (`from`: 0 to 1). A
    /// movie's: all of it, as large as it fits, on black.
    fn rectangle(effect: usize, context: usize, tint: u32, to: *const [f32; 4], from: *const [f32; 4], kept: i32) {
        // SAFETY: the screen's shape as the engine has it (width and height at a height of 1080), and what the movie's place was given.
        let (shape, from_) = unsafe { ((host::at(0x1f272c0) as *const [i32; 2]).read(), if from.is_null() { None } else { Some(from.read_unaligned()) }) };
        let taller = shape[1] as f32 * 16.0 / (shape[0].max(1) as f32 * 9.0);
        let Some([left, _, right, foot]) = from_.filter(|_| LAID.get() && (taller - 1.0).abs() > 1e-3) else {
            return own::rectangle()(effect, context, tint, to, from, kept);
        };
        // (Black by the engine's way to fill a target; then its programs for a movie again. What they read stays where it is.)
        theirs::fill()(get(host::at(0x7fb0760)), context, 0xff00_0000);
        theirs::take_programs()(effect, context);
        theirs::take_numbers()(effect, context, 0);
        let (x, y) = (taller.min(1.0), (1.0 / taller).min(1.0));
        // (The picture's last rows are only there to make its height round: the game's own share of it, at the PS4's shape.)
        own::rectangle()(effect, context, tint, &[-x, -y, x, y], &[left, 0.0, right, foot * 2.0 / (1.0 + taller)], kept)
    }
}
fn named(on: OnShow, kinds: std::ops::Range<i32>, brightness: *mut usize, colour: *mut usize) -> bool {
    let is = kinds.contains(&on.kind);
    if is {
        // SAFETY: the caller's room for both.
        unsafe { (brightness.write_unaligned(on.pair[0]), colour.write_unaligned(on.pair[1])) };
    }
    is
}
thread_local! {
    /// While this thread lays a movie over the screen (others may be drawing rectangles of their own).
    static LAID: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}
ours! {
    rings: 0x2f86b0, fn(usize), rings;
    open: 0x2f7f00, fn(usize, usize) -> u64, open;
    decode: 0x2f7bb0, fn(usize), decode;
    close (also): 0x2f61c0, fn(usize), close;
    clock: 0x2fe360, fn(usize, f32) -> f32, clock;
    on_show: 0x2fbfa0, fn(usize, *mut OnShow), on_show;
    film: 0x2fc0f0, fn(usize) -> bool, film;
    small: 0x2fb000, fn(usize, *mut usize, *mut usize) -> bool, small;
    in_menus: 0x2fc1b0, fn(usize, *mut usize, *mut usize) -> bool, in_menus;
    gone_out: 0x2faee0, fn(usize), gone_out;
    over_screen (also): 0x4f99e0, fn(usize, usize, usize, usize), over_screen;
    rectangle (also): 0x4e80e0, fn(usize, usize, u32, *const [f32; 4], *const [f32; 4], i32), rectangle;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// For how many frames each picture stays at `rate`, for a minute: the frames come up to `off` seconds early or late, the sound's position goes
    /// on by blocks of 1024 samples. And how far the movie was from the sound at most, after its first second.
    fn stays(rate: f64, off: f64) -> (std::collections::BTreeMap<u32, u32>, f64) {
        let (mut c, mut l, mut last, mut stay, mut far) = (Clock::default(), std::collections::BTreeMap::new(), -1i64, 0, 0f64);
        for n in 0..(60.0 * rate) as u64 {
            let wobble = ((n * 7919 % 101) as f64 / 50.0 - 1.0) * off;
            let now = 5.0 + n as f64 / rate + wobble;
            let real = now - 5.0 + 0.01;
            let sound = (real * 48000.0 / 1024.0).floor() * 1024.0 / 48000.0;
            let picture = (c.at(now, sound) as f32 * 29.97) as i64;
            assert!(picture >= last, "it never goes back");
            if picture != last {
                if last >= 0 {
                    *l.entry(stay).or_default() += 1;
                }
                (last, stay) = (picture, 0);
            }
            stay += 1;
            if real > 1.0 {
                far = far.max((picture as f64 * PICTURE - real).abs());
            }
        }
        (l, far)
    }

    #[test]
    fn a_movies_pictures_come_evenly_at_every_rate() {
        for (rate, each) in [(30.0, 1), (60.0, 2), (120.0, 4), (240.0, 8)] {
            let (l, far) = stays(rate, 0.0015);
            let (even, all) = (l.get(&each).copied().unwrap_or(0), l.values().sum::<u32>());
            // (At 240 a frame is shorter than the wobble: now and then one more or less.)
            assert!(all - even <= if rate > 200.0 { 24 } else { 8 } && all > 1780, "at {rate}: {l:?}");
            assert!(far < 0.06, "at {rate}: {far} s from the sound");
        }
        // (Where they don't fit, a frame more or less.)
        for (rate, low, high) in [(75.0, 2, 3), (144.0, 4, 5), (165.0, 5, 6)] {
            let (l, far) = stays(rate, 0.0005);
            assert!(l.iter().filter(|x| !(low..=high).contains(x.0)).map(|x| x.1).sum::<u32>() <= 4, "at {rate}: {l:?}");
            assert!(far < 0.06, "at {rate}: {far} s from the sound");
        }
    }

    #[test]
    fn a_movie_stands_and_goes_on_with_its_sound() {
        let mut c = Clock::default();
        let picture = |c: &mut Clock, now: f64, sound: f64| (c.at(now, sound) as f32 * 29.97) as i64;
        for n in 0..120 {
            picture(&mut c, n as f64 / 60.0, n as f64 / 60.0);
        }
        // The sound stands for two seconds: so does the movie, at once but for a few pictures.
        let l: Vec<i64> = (0..120).map(|n| picture(&mut c, 2.0 + n as f64 / 60.0, 2.0)).collect();
        assert!(l[119] - l[0] <= 4 && l[20] == l[119], "{l:?}");
        // And goes on with it.
        let end = (0..60).map(|n| picture(&mut c, 4.0 + n as f64 / 60.0, 2.0 + n as f64 / 60.0)).last().unwrap();
        assert!((end - 89).abs() <= 2, "{end}");
        // Another one from its start.
        assert_eq!(picture(&mut c, 9.0, 0.0), 0);
    }
}
