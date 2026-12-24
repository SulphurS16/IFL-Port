//! Sound: where the sound library's finished pieces go, and how its ATRAC9 streams are decoded. The library itself (Wwise) is part of
//! the game's program and mixes there.

use crate::say;
use atrac9::Decoder;
use host::for_game;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

/// One piece of the library's: so many samples of each channel, 48,000 a second.
const SAMPLES: usize = 1024;
const PIECE: Duration = Duration::from_nanos(1_000_000_000 * SAMPLES as u64 / 48_000);
const BAD: i32 = 0x8026_0001u32 as i32;

struct Port {
    kind: i32,
    channels: usize,
}
/// What waits for the device: numbers for all its channels, piece by piece; and who is told when it took some.
static WAITING: Mutex<VecDeque<f32>> = Mutex::new(VecDeque::new());
static TAKEN: Condvar = Condvar::new();
/// How loud (a setting, hundredths), and whether nothing is heard while another program is in front.
pub static VOLUME: AtomicU32 = AtomicU32::new(100);
pub static MUTE_BEHIND: AtomicBool = AtomicBool::new(false);
/// Tests play to nobody; with `sound on` in a list of steps they open a device all the same, and give it silence.
pub static UNHEARD: AtomicBool = AtomicBool::new(false);

/// The device that plays: what was wished for (`sound.device`, `sound.speakers`), which there were then, how many channels it gets.
struct Playing {
    wish: (String, String),
    there: Vec<(u32, String)>,
    channels: usize,
    /// (Closing it would stop the sound. None: nothing is heard.)
    sound: Option<sdl::Sound>,
    /// When it was last looked whether all is as wished.
    looked: Instant,
    changes: u32,
}
static PLAYING: Mutex<Option<Playing>> = Mutex::new(None);
/// So often a device that is gone, or another one that has come, is looked for.
const LOOK: Duration = Duration::from_secs(2);

/// The device's channels: the one the settings name, opened anew when they or the devices change. The system's own choice is followed by SDL.
fn device() -> Option<usize> {
    if crate::window::TEST.load(Relaxed) && !UNHEARD.load(Relaxed) {
        return None;
    }
    let mut p = PLAYING.lock().unwrap();
    let changes = crate::settings::get().changes();
    if let Some(p) = p.as_mut() {
        if p.changes == changes && p.looked.elapsed() < LOOK {
            return p.sound.as_ref().map(|_| p.channels);
        }
        (p.changes, p.looked) = (changes, Instant::now());
        let same = p.wish == wish() && if p.sound.is_none() || !p.wish.0.is_empty() { sdl::sounds() == p.there } else { true };
        if same {
            return p.sound.as_ref().map(|_| p.channels);
        }
    }
    // (The old one first: some devices can be open once only.)
    let first = p.take().is_none();
    let (wish, there) = (wish(), sdl::sounds());
    if first {
        say!("sound: devices {}", there.iter().map(|d| format!("\"{}\"", d.1)).collect::<Vec<_>>().join(", "));
    }
    let named = named(&wish.0, &there);
    if named.is_none() && !wish.0.is_empty() {
        say!("sound: there is no device \"{}\" now: the system's own choice plays", wish.0);
    }
    let id = named.map_or(sdl::DEFAULT, |d| d.0);
    let has = sdl::channels(id).unwrap_or(2);
    let channels = speakers(&wish.1, has);
    WAITING.lock().unwrap().clear();
    let sound = match sdl::Sound::open(id, channels as u32, 48_000, give) {
        Ok(s) => {
            say!("sound: {} with {has} channels gets {channels}", named.map_or("the system's own choice".into(), |d| format!("\"{}\"", d.1)));
            Some(s)
        }
        Err(e) => {
            say!("sound: no device: {e}");
            None
        }
    };
    let plays = sound.is_some();
    *p = Some(Playing { wish, there, channels, sound, looked: Instant::now(), changes });
    plays.then_some(channels)
}
fn wish() -> (String, String) {
    let s = crate::settings::get();
    (s.get("sound.device"), s.get("sound.speakers"))
}
/// The device meant by a name: the whole of it, or a part, whatever the letters' size.
fn named<'a>(name: &str, there: &'a [(u32, String)]) -> Option<&'a (u32, String)> {
    let name = name.to_lowercase();
    if name.is_empty() {
        return None;
    }
    there.iter().find(|d| d.1.to_lowercase() == name).or_else(|| there.iter().find(|d| d.1.to_lowercase().contains(&name)))
}
/// Two channels, or all eight the game mixes: for more than two speakers, and where the system makes such sound for headphones (it says the device has
/// eight channels then). What the device has fewer of SDL puts together.
fn speakers(wish: &str, has: u32) -> usize {
    match wish {
        "stereo" => 2,
        "surround" => 8,
        _ => if has >= 6 { 8 } else { 2 },
    }
}
/// The device's thread asks for its next samples. (Too late: silence.)
fn give(to: &mut [f32]) {
    let mut w = WAITING.lock().unwrap();
    let loud = if UNHEARD.load(Relaxed) || MUTE_BEHIND.load(Relaxed) && crate::window::behind() { 0.0 } else { VOLUME.load(Relaxed) as f32 / 100.0 };
    for t in to {
        *t = w.pop_front().unwrap_or(0.0) * loud;
    }
    drop(w);
    TAKEN.notify_one();
}
/// Both fronts at once are heard as loudly as one alone at this part of it each.
const PART: f32 = std::f32::consts::FRAC_1_SQRT_2;
/// A piece for the device, in its channels: front left and right, centre, deep, behind left and right, beside left and right. `hand`: what the game has for the
/// speaker in the controller, one channel, heard from the middle (short, or empty, where there is nothing).
fn put(s: &[f32], has: usize, wants: usize, hand: &[f32]) {
    let mut w = WAITING.lock().unwrap();
    for (k, f) in s.chunks_exact(has).enumerate() {
        let from = w.len();
        match (has, wants) {
            (8, 2) => {
                // (Centre and sides go to both fronts at equal loudness; the deep channel is left out, as the standard says.)
                let side = |i: usize| (f[i] + PART * (f[2] + f[4 + i] + f[6 + i])).clamp(-1.0, 1.0);
                w.extend([side(0), side(1)]);
            }
            (h, n) if h == n => w.extend(f),
            _ => w.extend((0..wants).map(|i| if i < 2 { f[i.min(has - 1)] } else { 0.0 })),
        }
        if let Some(x) = hand.get(k).filter(|x| **x != 0.0) {
            let to = if wants > 2 { 2..3 } else { 0..wants };
            let part = if to.len() == 2 { PART } else { 1.0 };
            to.for_each(|i| w[from + i] = (w[from + i] + x * part).clamp(-1.0, 1.0));
        }
    }
}
/// What the game has for the speaker in the controller, until the next piece for everything else goes out; whether something is heard from it, and how loud it was.
struct InHand {
    waits: VecDeque<f32>,
    sounds: bool,
    loudest: f32,
}
static IN_HAND: Mutex<InHand> = Mutex::new(InHand { waits: VecDeque::new(), sounds: false, loudest: 0.0 });
/// Those sounds are heard with the others (`sound.controller`).
static HEARD: AtomicBool = AtomicBool::new(true);
pub fn controllers_sounds(on: bool) {
    HEARD.store(on, Relaxed);
}
fn for_the_hand(s: &[f32]) {
    let mut h = IN_HAND.lock().unwrap();
    let l = s.iter().fold(0f32, |a, b| a.max(b.abs()));
    if (l > 0.0005) != h.sounds {
        h.sounds = !h.sounds;
        if h.sounds {
            say!("sound: something for the controller's speaker");
        } else {
            say!("sound: nothing more for the controller's speaker (at most {:.3})", std::mem::take(&mut h.loudest));
        }
    }
    h.loudest = h.loudest.max(l);
    // (A few pieces at most: when nobody takes the others nothing piles up here.)
    if h.waits.len() < 4 * SAMPLES {
        h.waits.extend(s);
    }
}

/// The ports the library has open, and when the device wants the next piece.
struct Out {
    ports: Vec<Option<Port>>,
    next: Option<Instant>,
    pieces: u64,
    loudest: f32,
}
static OUT: Mutex<Out> = Mutex::new(Out { ports: Vec::new(), next: None, pieces: 0, loudest: 0.0 });

/// What was played so far: pieces, and the loudest sample since the last question.
pub fn played() -> (u64, f32) {
    let mut o = OUT.lock().unwrap();
    (o.pieces, std::mem::take(&mut o.loudest))
}

// SAFETY, for all of these: the library's own pieces, of the sizes it opened its ports with.
for_game! {
    fn sceAudioOutOpen(_user: i32, kind: i32, _number: i32, samples: u32, rate: u32, form: u32) -> i32 {
        let channels = match form & 0xFF {
            3 => 1,
            4 => 2,
            5 | 7 => 8,
            _ => return BAD,
        };
        if samples as usize != SAMPLES || rate != 48_000 {
            return BAD;
        }
        let mut o = OUT.lock().unwrap();
        o.ports.push(Some(Port { kind, channels }));
        say!("sound: port {} of kind {kind} with {channels} channels", o.ports.len());
        o.ports.len() as i32
    }
    fn sceAudioOutClose(port: i32) -> i32 {
        if let Some(p) = OUT.lock().unwrap().ports.get_mut((port - 1) as usize) {
            *p = None;
        }
        0
    }
    /// One port's piece; none: waits for what was given before.
    fn sceAudioOutOutput(port: i32, piece: *const f32) -> i32 {
        if !piece.is_null() {
            let one = (port, piece);
            sceAudioOutOutputs(&one, 1);
        }
        0
    }
    /// A piece for each port. Comes back when the device wants the next ones: that is the library's clock.
    fn sceAudioOutOutputs(list: *const (i32, *const f32), n: u32) -> i32 {
        // (The sound stands still with the game.)
        while crate::window::held() {
            std::thread::sleep(Duration::from_millis(5));
        }
        let wait = {
            let mut o = OUT.lock().unwrap();
            let mut heard = None;
            for i in 0..n as usize {
                let (port, piece) = unsafe { *list.add(i) };
                let Some(Some(p)) = o.ports.get((port - 1) as usize) else { continue };
                if p.kind != 0 && p.channels == 1 && !piece.is_null() {
                    for_the_hand(unsafe { std::slice::from_raw_parts(piece, SAMPLES) });
                }
                if p.kind == 0 && heard.is_none() {
                    let mut hand: Vec<f32> = { let mut h = IN_HAND.lock().unwrap(); let n = h.waits.len().min(SAMPLES); h.waits.drain(..n).collect() };
                    if !HEARD.load(Relaxed) {
                        hand.clear();
                    }
                    heard = device().inspect(|n| put(unsafe { std::slice::from_raw_parts(piece, SAMPLES * p.channels) }, p.channels, *n, &hand));
                }
                if p.kind == 0 {
                    let s = unsafe { std::slice::from_raw_parts(piece, SAMPLES * p.channels) };
                    let l = s.iter().fold(0f32, |a, b| a.max(b.abs()));
                    o.loudest = o.loudest.max(l);
                }
            }
            o.pieces += 1;
            if let Some(n) = heard {
                // One piece stays ahead of the device, as on the console. (A device that stops asking doesn't stop the game.)
                drop(o);
                let most = Duration::from_millis(200);
                let w = WAITING.lock().unwrap();
                let mut w = TAKEN.wait_timeout_while(w, most, |w| w.len() > SAMPLES * n).unwrap().0;
                if w.len() > 4 * SAMPLES * n {
                    w.clear();
                }
                return 0;
            }
            let now = Instant::now();
            // Nothing is heard: the pieces are taken at the pace a device takes them.
            let next = o.next.map_or(now, |t| t + PIECE).max(now - 4 * PIECE);
            o.next = Some(next);
            next.saturating_duration_since(now)
        };
        if !wait.is_zero() {
            std::thread::sleep(wait);
        }
        0
    }
    fn fine() -> i32 {
        0
    }
}

/// One of the library's ATRAC9 streams.
struct Stream {
    decoder: Option<Decoder>,
    samples: u64,
}
static STREAMS: Mutex<Vec<Option<Stream>>> = Mutex::new(Vec::new());
const FAILED: i32 = 0x8093_0016u32 as i32;

#[derive(Clone, Copy)]
#[repr(C)]
struct Part {
    at: *mut u8,
    size: usize,
}
/// What is told about a piece of work: how it went; bytes used, bytes written, samples in all; the stream's form; frames decoded.
#[repr(C)]
struct Told {
    result: i32,
    inner: i32,
    used: i32,
    written: i32,
    samples: u64,
    channels: u32,
    mask: u32,
    rate: u32,
    encoding: u32,
    bits: u32,
    _rest: u32,
    frames: u32,
    _rest2: u32,
}
const _: () = assert!(std::mem::size_of::<Told>() == 0x38);

impl Stream {
    /// Decodes as many frames as there are and as fit: (bytes used, bytes written, frames).
    fn decode(&mut self, mut input: &[u8], out: &mut [i16]) -> Result<(usize, usize, u32), atrac9::Error> {
        let d = self.decoder.as_mut().ok_or(atrac9::Error::BadConfigData)?;
        let c = *d.config();
        let (frame, whole) = (c.frame_samples * c.channels, input.len());
        let (mut written, mut frames, mut of_super) = (0, 0, 0);
        while written + frame <= out.len() && !input.is_empty() {
            // (A superframe's frames share its bytes; what its last leaves over is filling.)
            if d.index_in_superframe() == 0 && input.len() < c.superframe_bytes {
                break;
            }
            let n = d.decode_frame(input)?;
            of_super += n;
            d.write_s16(&mut out[written..written + frame]);
            written += frame;
            frames += 1;
            let mut next = n;
            if d.index_in_superframe() == 0 {
                next += c.superframe_bytes.saturating_sub(of_super);
                of_super = 0;
            }
            input = &input[next.min(input.len())..];
        }
        self.samples += frames as u64 * c.frame_samples as u64;
        Ok((whole - input.len(), written * 2, frames))
    }
}
// SAFETY, for all of these: the library's own lists, buffers and places for results.
for_game! {
    fn sceAjmInitialize(_more: i64, context: *mut u32) -> i32 {
        unsafe { *context = 1 };
        0
    }
    fn sceAjmInstanceCreate(_context: u32, _codec: u32, _form: u64, number: *mut u32) -> i32 {
        let mut s = STREAMS.lock().unwrap();
        let free = s.iter().position(Option::is_none).unwrap_or_else(|| {
            s.push(None);
            s.len() - 1
        });
        s[free] = Some(Stream { decoder: None, samples: 0 });
        unsafe { *number = free as u32 };
        0
    }
    fn sceAjmInstanceDestroy(_context: u32, number: u32) -> i32 {
        if let Some(s) = STREAMS.lock().unwrap().get_mut(number as usize) {
            *s = None;
        }
        0
    }
    /// A stream begins (0x4000: its form is in the four bytes given), or begins anew (0x2000).
    fn sceAjmBatchJobControlBufferRa(work: usize, number: u32, what: u64, given: *const [u8; 4], _size: usize, told: *mut [i32; 2], _told_size: usize, _from: usize) -> usize {
        let mut l = STREAMS.lock().unwrap();
        let mut r = 0;
        if let Some(Some(s)) = l.get_mut(number as usize) {
            let form = if what & 0x4000 != 0 && !given.is_null() { Some(unsafe { *given }) } else { s.decoder.as_ref().map(|d| d.config().data) };
            s.decoder = form.and_then(|f| Decoder::new(f).map_err(|e| say!("sound: a stream whose form {f:x?} isn't known: {e:?}")).ok());
            s.samples = 0;
            r = if s.decoder.is_some() { 0 } else { FAILED };
        }
        if !told.is_null() {
            unsafe { *told = [r, 0] };
        }
        work
    }
    /// Decodes from some pieces into others. (The library gathers such work for the console's own decoder; here it is done at once.)
    fn sceAjmBatchJobRunSplitBufferRa(work: usize, number: u32, _what: u64, from: *const Part, from_n: usize, to: *const Part, to_n: usize, told: *mut Told, _told_size: usize, _from: usize) -> usize {
        let (from, to) = unsafe { (std::slice::from_raw_parts(from, from_n), std::slice::from_raw_parts(to, to_n)) };
        let part = |p: &Part| if p.size == 0 || p.at.is_null() { &[][..] } else { unsafe { std::slice::from_raw_parts(p.at, p.size) } };
        let mut l = STREAMS.lock().unwrap();
        let t = unsafe { &mut *told };
        *t = Told { result: FAILED, inner: 0, used: 0, written: 0, samples: 0, channels: 0, mask: 0, rate: 0, encoding: 0, bits: 0, _rest: 0, frames: 0, _rest2: 0 };
        let Some(Some(s)) = l.get_mut(number as usize) else { return work };
        // Pieces that follow each other only for the library are put together.
        let filled: Vec<&Part> = from.iter().filter(|p| p.size > 0).collect();
        let joined: Vec<u8>;
        let input = if let [one] = filled[..] { part(one) } else {
            joined = filled.iter().flat_map(|p| part(p)).copied().collect();
            &joined
        };
        let room: usize = to.iter().map(|p| p.size / 2).sum();
        let mut whole = Vec::new();
        let first = to.first().filter(|p| p.size / 2 == room && p.at.is_aligned_to_2());
        let out = match first {
            Some(p) => unsafe { std::slice::from_raw_parts_mut(p.at.cast::<i16>(), room) },
            None => {
                whole.resize(room, 0i16);
                &mut whole[..]
            }
        };
        match s.decode(input, out) {
            Ok((used, written, frames)) => {
                if first.is_none() {
                    let mut rest = &whole[..written / 2];
                    for p in to {
                        let n = (p.size / 2).min(rest.len());
                        unsafe { std::ptr::copy_nonoverlapping(rest.as_ptr().cast::<u8>(), p.at, n * 2) };
                        rest = &rest[n..];
                    }
                }
                let c = *s.decoder.as_ref().unwrap().config();
                (t.result, t.used, t.written, t.samples, t.frames) = (0, used as i32, written as i32, s.samples, frames);
                (t.channels, t.rate) = (c.channels as u32, c.sample_rate);
            }
            Err(e) => {
                t.inner = e.code() as i32;
                say!("sound: a stream can't be decoded: {e:?}");
            }
        }
        work
    }
}
trait Aligned {
    fn is_aligned_to_2(&self) -> bool;
}
impl Aligned for *mut u8 {
    fn is_aligned_to_2(&self) -> bool {
        (*self as usize).is_multiple_of(2)
    }
}

crate::system! {
    sceAudioOutOpen, sceAudioOutClose, sceAudioOutOutput, sceAudioOutOutputs,
    sceAudioOutInit = fine as *const () as usize,
    sceAudioOutSetVolume = fine as *const () as usize,
    sceAjmInitialize, sceAjmInstanceCreate, sceAjmInstanceDestroy, sceAjmBatchJobControlBufferRa, sceAjmBatchJobRunSplitBufferRa,
    sceAjmModuleRegister = fine as *const () as usize,
    sceAjmModuleUnregister = fine as *const () as usize,
    sceAjmFinalize = fine as *const () as usize,
    sceAjmBatchStartBuffer = fine as *const () as usize,
    sceAjmBatchWait = fine as *const () as usize,
    sceAjmBatchErrorDump = fine as *const () as usize,
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_device_is_found_by_its_name() {
        let l = [(1, "Speakers (Realtek)".to_string()), (2, "Headphones".to_string()), (3, "Headphones (2)".to_string())];
        assert_eq!(named("headphones", &l).map(|d| d.0), Some(2));
        assert_eq!(named("realtek", &l).map(|d| d.0), Some(1));
        assert_eq!((named("", &l), named("tv", &l)), (None, None));
        // The speaker in the hand: heard from the middle, by two speakers or the centre one, and never beyond the loudest.
        put(&[0.5; 16], 8, 2, &[0.2]);
        let w: Vec<f32> = WAITING.lock().unwrap().drain(..).collect();
        assert!((w[0] - w[2] - 0.0).abs() < 1e-6 && w[0] == 1.0, "{w:?}");
        put(&[0.1; 16], 8, 8, &[0.2]);
        let w: Vec<f32> = WAITING.lock().unwrap().drain(..).collect();
        assert_eq!((w[1], w[2], w[10]), (0.1, 0.1 + 0.2, 0.1));
        assert_eq!((speakers("auto", 2), speakers("auto", 6), speakers("auto", 8), speakers("stereo", 8), speakers("surround", 2)), (2, 8, 8, 2, 8));
    }
}
