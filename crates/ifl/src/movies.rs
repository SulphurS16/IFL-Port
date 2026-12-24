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
    /// The ring: which picture is wanted next, how many were put into it so far.
    pub const WANTED: usize = 0x27f0;
    pub const PUT: usize = 0x27f4;
    /// Of the player: what a frame is to show, two of them in turn (which movie's size, then where its brightness is described), and which now.
    pub const PLAYER: u32 = 0x1f60d10;
    pub const SHOWN: usize = 0x280;
    pub const SHOWN_NOW: usize = 0x2c0;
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

/// For tests (`--no-movies`): every movie ends before it begins, as if it couldn't be read.
pub static NONE: AtomicBool = AtomicBool::new(false);
/// The makers' logo before the title is left out (a setting).
pub static NO_LOGOS: AtomicBool = AtomicBool::new(false);

theirs! {
    fill: 0x4f8060, fn(usize, usize, u32);
    take_programs: 0x4e78e0, fn(usize, usize);
    take_numbers: 0x4e79c0, fn(usize, usize, usize);
    make_ring: 0x2f5dc0, fn(usize, u32, u32) -> u8;
    busy: 0x2f65b0, fn(usize, u8);
    set_state: 0x2f9160, fn(usize, usize, i32);
    read_on: 0x2f4f30, fn(usize) -> u8;
    next_data: 0x2ff740, fn(usize, *mut *const Data) -> u8;
    data_used: 0x2ff840, fn(usize);
    ring_filled: 0x2f5bb0, fn(usize) -> u8;
    ring_room: 0x2f5f10, fn(usize, *mut *mut Place) -> u8;
    ring_next: 0x2f6020, fn(usize);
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
/// Where in the ring the last frames took their pictures from, with the frame's number.
static TAKEN: std::sync::Mutex<[(usize, u64); 4]> = std::sync::Mutex::new([(0, 0); 4]);
/// A frame is handed over; only then the player's thread is told, and puts the next picture forward.
pub fn frame_ends() {
    let frame = crate::display::frames();
    TAKEN.lock().unwrap()[frame as usize % 4] = (forward(), frame);
}
/// Whether a frame may still take its picture from there: it is put forward, or was for one of the last two. (One is still being made of what was put
/// forward before the last one ended, and small movies in the world are shown a frame later.)
fn taken(place: usize) -> bool {
    let now = crate::display::frames();
    place == forward() || TAKEN.lock().unwrap().iter().any(|t| t.0 == place && t.1 + 2 >= now)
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
        // (The one that is wanted can't wait for a frame that waits for it.)
        if put > wanted && taken(place.at) && waited < 200 {
            waited += 1;
            std::thread::sleep(std::time::Duration::from_millis(1));
            continue;
        }
        return Some(Some(place));
    }
    None
}
fn wait_for_change(player: usize) {
    use clib::wait::*;
    let [m, c, made] = at::CHANGED.map(|o| player + o);
    if get::<u8>(made) == 0 {
        put(made, 1u8);
        scePthreadMutexInit(m as *mut _, std::ptr::null(), std::ptr::null());
        scePthreadCondInit(c as *mut _, 0, std::ptr::null());
    }
    scePthreadMutexLock(m as *mut _);
    scePthreadCondWait(c as *mut _, m as *mut _);
    scePthreadMutexUnlock(m as *mut _);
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
    /// Makes ready for a movie: a decoder, and the ring its pictures go into. 0: it can't be played.
    fn open(thread: usize, movie: usize) -> u64 {
        // (The engine knows its movies' sizes by their number.)
        let number: u32 = get(movie + at::SIZE);
        let (width, height) = if number < 5 && 0x17 >> number & 1 != 0 { (get(host::at(0xa8aec0) + number as usize * 4), get(host::at(0xa8aee0) + number as usize * 4)) } else { (1920, 1080) };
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
        if theirs::make_ring()(movie, width, height) == 0 {
            say!("no room for the pictures of a movie of {width}x{height}");
            return 0;
        }
        theirs::busy()(movie, 1);
        theirs::set_state()(get(thread), movie, 2);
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
thread_local! {
    /// While this thread lays a movie over the screen (others may be drawing rectangles of their own).
    static LAID: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}
ours! {
    open: 0x2f7f00, fn(usize, usize) -> u64, open;
    decode: 0x2f7bb0, fn(usize), decode;
    close (also): 0x2f61c0, fn(usize), close;
    clock: 0x2fe360, fn(usize, f32) -> f32, clock;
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
