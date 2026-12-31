//! Sound: where the sound library's finished pieces go, and how its ATRAC9 streams are decoded. The library itself (Wwise) is part of
//! the game's program and mixes there.

use crate::say;
use atrac9::Decoder;
use host::for_game;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering::Relaxed};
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

/// The device's channels while one plays; 0: none does, and pieces are taken at the pace a device takes them.
static PLAYS: AtomicUsize = AtomicUsize::new(0);
/// It takes nothing any more: that pace instead, until it asks again.
static STALLED: AtomicBool = AtomicBool::new(false);
/// How long the library waits for the device to take something.
const PATIENCE: Duration = Duration::from_millis(250);
/// Whose turn it is to play: a thread that isn't any more ends without touching anything (`keep_playing`). When the one that plays began to let its device go; none: it plays, or looks for one.
static TURN: AtomicU32 = AtomicU32::new(0);
static LEAVING: Mutex<Option<Instant>> = Mutex::new(None);

/// Begins to play, once: tests don't, unless they are to give a device silence.
fn begin() {
    static ON: std::sync::Once = std::sync::Once::new();
    if !crate::window::TEST.load(Relaxed) || UNHEARD.load(Relaxed) {
        ON.call_once(|| _ = std::thread::Builder::new().name("sound".into()).spawn(keep_playing));
    }
}
/// Sees to it that there is a thread that plays. One that doesn't come back from letting a device go (a driver that hangs) is left alone after a while, and another one takes over. (After another port of the author's.
/// Until 2026-12-31 the library's own thread opened and closed the device: a device that dropped out for a moment could stop all sound for good, and the game with it.)
fn keep_playing() {
    loop {
        let turn = TURN.fetch_add(1, Relaxed) + 1;
        *LEAVING.lock().unwrap() = None;
        let Ok(t) = std::thread::Builder::new().name("sound device".into()).spawn(move || look_after(turn)) else {
            std::thread::sleep(Duration::from_secs(2));
            continue;
        };
        while !t.is_finished() {
            std::thread::sleep(Duration::from_millis(500));
            if LEAVING.lock().unwrap().is_some_and(|t| t.elapsed() >= Duration::from_secs(5)) {
                say!("sound: a device isn't let go: another thread plays from now on");
                break;
            }
        }
    }
}
/// From now on nobody waits for the device: before it is let go, which can take long where it is gone already.
fn leaves(turn: u32) {
    if TURN.load(Relaxed) == turn {
        PLAYS.store(0, Relaxed);
        WAITING.lock().unwrap().clear();
        TAKEN.notify_all();
        *LEAVING.lock().unwrap() = Some(Instant::now());
    }
}
/// Looks after the device: opens it, again when the settings ask for another one or it is gone, and until one works.
fn look_after(turn: u32) {
    let mut failures = 0u32;
    while TURN.load(Relaxed) == turn {
        let begun = Instant::now();
        let r = play(turn);
        if TURN.load(Relaxed) != turn {
            return;
        }
        leaves(turn);
        *LEAVING.lock().unwrap() = None;
        match r {
            Ok(()) => failures = 0,
            Err(e) => {
                // (One that played and is gone: at once on what is there now.)
                if begun.elapsed() >= Duration::from_secs(5) {
                    failures = 0;
                }
                if failures == 0 {
                    say!("sound: no device: {e}. The game goes on without sound until one works");
                }
                failures += 1;
                std::thread::sleep(Duration::from_millis(if failures == 1 { 300 } else { 2000 }));
            }
        }
    }
}
fn wish() -> (String, String) {
    let s = crate::settings::get();
    (s.get("sound.device"), s.get("sound.speakers"))
}
/// The channels a wish names; none: as many as are heard.
fn speakers(wish: &str) -> Option<usize> {
    match wish {
        "stereo" => Some(2),
        "surround" => Some(8),
        _ => None,
    }
}
/// Which devices there are, once a run.
fn listed(names: impl Iterator<Item = String>) {
    static LISTED: AtomicBool = AtomicBool::new(false);
    if !LISTED.swap(true, Relaxed) {
        say!("sound: devices {}", names.map(|d| format!("\"{d}\"")).collect::<Vec<_>>().join(", "));
    }
}
/// It plays: what, for the log, and the game's sound goes there from now on.
fn plays(turn: u32, name: &str, channels: usize, about: &str) {
    if TURN.load(Relaxed) != turn {
        return;
    }
    say!("sound: \"{name}\" ({about}) gets {channels}{}", if UNHEARD.load(Relaxed) { ", all of it silence" } else { "" });
    WAITING.lock().unwrap().clear();
    STALLED.store(false, Relaxed);
    PLAYS.store(channels, Relaxed);
}
/// Whether something else is wanted than what plays, or another thread plays: looked at whenever a setting has changed.
fn another(turn: u32, wish: &(String, String), changes: &mut u32) -> bool {
    let now = crate::settings::get().changes();
    TURN.load(Relaxed) != turn || std::mem::replace(changes, now) != now && *wish != self::wish()
}
/// Plays on the wanted device until another one is wanted, or the one to play on is another one now (Ok), or it fails (Err).
#[cfg(windows)]
fn play(turn: u32) -> Result<(), String> {
    use sys::sound::{self, Opened};
    let (wish, mut changes) = (wish(), crate::settings::get().changes());
    listed(sound::look().unwrap_or_default().all.into_iter().map(|d| d.0));
    let mut opened = |o: &Opened| {
        if !o.asked {
            say!("sound: there is no device \"{}\" now: the system's own choice plays", wish.0);
        }
        plays(turn, &o.name, o.channels, &format!("{} channels, {} samples a second, {} at a time", o.device.0, o.device.1, o.device.2));
    };
    let mut mix = |to: &mut [f32], n: usize| if TURN.load(Relaxed) == turn { give(to, n) } else { to.fill(0.0) };
    sound::play(Some(wish.0.as_str()).filter(|w| !w.is_empty()), speakers(&wish.1), 48_000, &mut mix, &mut opened, &mut || another(turn, &wish, &mut changes), &mut || leaves(turn))
}
/// The same by SDL, where the system has no way of its own here.
#[cfg(not(windows))]
fn play(turn: u32) -> Result<(), String> {
    static CHANNELS: AtomicUsize = AtomicUsize::new(2);
    let (wish, mut changes) = (wish(), crate::settings::get().changes());
    let there = sdl::sounds();
    listed(there.iter().map(|d| d.1.clone()));
    let device = named(&wish.0, &there).cloned();
    if device.is_none() && !wish.0.is_empty() {
        say!("sound: there is no device \"{}\" now: the system's own choice plays", wish.0);
    }
    let id = device.as_ref().map_or(sdl::DEFAULT, |d| d.0);
    let has = sdl::channels(id).unwrap_or(2);
    let channels = speakers(&wish.1).unwrap_or(match has {
        8.. => 8,
        6..=7 => 6,
        _ => 2,
    });
    CHANNELS.store(channels, Relaxed);
    let _sound = sdl::Sound::open(id, channels as u32, 48_000, |to| give(to, CHANNELS.load(Relaxed)))?;
    plays(turn, device.as_ref().map_or("the system's own choice", |d| d.1.as_str()), channels, &format!("{has} channels"));
    let mut elsewhere = 0;
    loop {
        std::thread::sleep(Duration::from_millis(200));
        // (The system's own choice is followed by SDL; a device that was picked and is gone, or back again, is ours to see. Seen for a second, so that one that flickers settles first.)
        elsewhere = if !wish.0.is_empty() && named(&wish.0, &sdl::sounds()).cloned() != device { elsewhere + 1 } else { 0 };
        if elsewhere >= 5 || another(turn, &wish, &mut changes) {
            leaves(turn);
            return Ok(());
        }
    }
}
/// The device meant by a name: the whole of it, or a part, whatever the letters' size.
#[cfg(any(not(windows), test))]
fn named<'a>(name: &str, there: &'a [(u32, String)]) -> Option<&'a (u32, String)> {
    let name = name.to_lowercase();
    if name.is_empty() {
        return None;
    }
    there.iter().find(|d| d.1.to_lowercase() == name).or_else(|| there.iter().find(|d| d.1.to_lowercase().contains(&name)))
}
/// So many moments are kept ready for the device: one piece, as on the console, and more once that didn't do.
static AHEAD: AtomicUsize = AtomicUsize::new(SAMPLES);
/// How often the device ran dry in the middle of something so far: a crackle each.
static GAPS: AtomicU32 = AtomicU32::new(0);
pub fn gaps() -> u32 {
    GAPS.load(Relaxed)
}
/// The device's thread asks for its next samples, in so many channels.
fn give(to: &mut [f32], n: usize) {
    static LEVEL: Mutex<Level> = Mutex::new(Level { last: [0.0; 8], there: 0.0, loud: 1.0, held: 1.0 });
    let n = n.clamp(1, 8);
    if STALLED.swap(false, Relaxed) {
        say!("sound: the device takes sound again");
    }
    let loud = if UNHEARD.load(Relaxed) || MUTE_BEHIND.load(Relaxed) && crate::window::behind() { 0.0 } else { VOLUME.load(Relaxed) as f32 / 100.0 };
    let mut l = LEVEL.lock().unwrap();
    let lacked = l.fill(&mut WAITING.lock().unwrap(), to, n, loud);
    TAKEN.notify_one();
    l.keep(to, n);
    drop(l);
    // (Not while the game is held in the background.)
    let ahead = AHEAD.load(Relaxed);
    GAPS.fetch_add((lacked && !crate::window::held()) as u32, Relaxed);
    if lacked && ahead < 3 * SAMPLES && !crate::window::held() {
        AHEAD.store(ahead + SAMPLES / 4, Relaxed);
        say!("sound: the device ran dry; {} moments are kept ready from now on", ahead + SAMPLES / 4);
    }
}
/// How the sound comes, goes and keeps within what the device can play. (After another port of the author's, `crates/runtime/src/audio.rs` there. Until 2026-12-26 a gap, Mute in Background and another
/// volume broke the sound off from one sample to the next, which clicks, and many sounds at once were cut off at the top, which rattles.)
struct Level {
    /// What was heard last, in each channel; whether there is something to be heard (1) or not, or on the way.
    last: [f32; 8],
    there: f32,
    /// The volume, on its way to what it is set to; what all is turned down by where it would be louder than the device can play.
    loud: f32,
    held: f32,
}
/// Moments over which a sound comes or goes that would else break off: 2.7 ms.
const FADE: f32 = 128.0;
impl Level {
    /// The next samples in `n` channels, from what waits. Whether something was lacking that had been playing until then.
    fn fill(&mut self, waits: &mut VecDeque<f32>, to: &mut [f32], n: usize, loud: f32) -> bool {
        let mut lacked = false;
        for f in to.chunks_exact_mut(n) {
            self.loud += (loud - self.loud).clamp(-1.0 / FADE, 1.0 / FADE);
            if waits.len() >= n {
                self.there = (self.there + 1.0 / FADE).min(1.0);
                for (i, v) in waits.drain(..n).enumerate() {
                    self.last[i] = v;
                }
            } else {
                // (What was heard last dies away.)
                lacked |= self.there == 1.0;
                self.there = (self.there - 1.0 / FADE).max(0.0);
            }
            f.iter_mut().zip(&self.last).for_each(|(v, l)| *v = l * self.there * self.loud);
        }
        lacked
    }
    /// Keeps the peaks of many sounds at once below what the device can play: turned down just before one, and back up over a fifth of a second.
    fn keep(&mut self, out: &mut [f32], n: usize) {
        const PART: usize = 32;
        const MOST: f32 = 0.985;
        let need: Vec<f32> = out.chunks(PART * n).map(|p| MOST / p.iter().fold(MOST, |m, v| m.max(v.abs()))).collect();
        for (i, p) in out.chunks_mut(PART * n).enumerate() {
            let next = need[i].min(need.get(i + 1).copied().unwrap_or(1.0));
            let (from, to) = (self.held, next.min(self.held + PART as f32 / 9600.0).min(1.0));
            self.held = to;
            if from == 1.0 && to == 1.0 {
                continue;
            }
            let k = (p.len() / n).max(1);
            for (j, f) in p.chunks_exact_mut(n).enumerate() {
                let g = from + (to - from) * (j + 1) as f32 / k as f32;
                f.iter_mut().for_each(|v| *v *= g);
            }
        }
        out.iter_mut().for_each(|v| *v = v.clamp(-1.0, 1.0));
    }
}
/// Both fronts at once are heard as loudly as one alone at this part of it each.
const PART: f32 = std::f32::consts::FRAC_1_SQRT_2;
/// A piece for the device, in its channels: front left and right, centre, deep, behind left and right, beside left and right. `hand`: what the game has for the
/// speaker in the controller, one channel, heard from the middle (short, or empty, where there is nothing).
fn put(w: &mut VecDeque<f32>, s: &[f32], has: usize, wants: usize, hand: &[f32]) {
    for (k, f) in s.chunks_exact(has).enumerate() {
        let from = w.len();
        match (has, wants) {
            (8, 2) => {
                // (Centre and sides go to both fronts at equal loudness; the deep channel is left out, as the standard says.)
                // (Louder than one: `Level::keep` sees to that.)
                let side = |i: usize| f[i] + PART * (f[2] + f[4 + i] + f[6 + i]);
                w.extend([side(0), side(1)]);
            }
            // (Five speakers and a deep one: what is behind and beside comes from the two that are left for it.)
            (8, 6) => w.extend([f[0], f[1], f[2], f[3], f[6] + PART * f[4], f[7] + PART * f[5]]),
            (h, n) if h == n => w.extend(f),
            _ => w.extend((0..wants).map(|i| if i < 2 { f[i.min(has - 1)] } else { 0.0 })),
        }
        if let Some(x) = hand.get(k).filter(|x| **x != 0.0) {
            let to = if wants > 2 { 2..3 } else { 0..wants };
            let part = if to.len() == 2 { PART } else { 1.0 };
            to.for_each(|i| w[from + i] += x * part);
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
        begin();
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
                    // (Asked with the queue held: another device may take over with other channels.)
                    let mut w = WAITING.lock().unwrap();
                    heard = Some(PLAYS.load(Relaxed)).filter(|n| *n > 0 && !STALLED.load(Relaxed));
                    if let Some(n) = heard {
                        put(&mut w, unsafe { std::slice::from_raw_parts(piece, SAMPLES * p.channels) }, p.channels, n, &hand);
                    }
                }
                if p.kind == 0 {
                    let s = unsafe { std::slice::from_raw_parts(piece, SAMPLES * p.channels) };
                    let l = s.iter().fold(0f32, |a, b| a.max(b.abs()));
                    o.loudest = o.loudest.max(l);
                }
            }
            o.pieces += 1;
            if let Some(n) = heard {
                // One piece stays ahead of the device, as on the console, or as many moments as it has shown to need. A device that stops asking doesn't stop the game: the pieces go on at their pace without it.
                drop(o);
                let w = WAITING.lock().unwrap();
                let ahead = AHEAD.load(Relaxed);
                let (mut w, r) = TAKEN.wait_timeout_while(w, PATIENCE, |w| w.len() > ahead * n && PLAYS.load(Relaxed) == n).unwrap();
                if r.timed_out() {
                    w.clear();
                    if !STALLED.swap(true, Relaxed) {
                        say!("sound: the device takes nothing any more: the game goes on without sound until it does");
                    }
                } else if w.len() > (3 * SAMPLES + ahead) * n {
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
    fn a_gap_and_another_volume_come_softly_and_peaks_stay_whole() {
        let mut l = Level { last: [0.0; 8], there: 0.0, loud: 1.0, held: 1.0 };
        let step = |o: &[f32], from: f32| o.chunks_exact(2).fold((from, 0f32), |(b, m), f| (f[0], m.max((f[0] - b).abs()))).1;
        let mut out = vec![0.0; 2048];
        // It begins, goes on, breaks off after 300 moments: no step larger than a fade's.
        let mut w: VecDeque<f32> = std::iter::repeat_n(0.8, 2 * 1324).collect();
        assert!(!l.fill(&mut w, &mut out, 2, 1.0) && step(&out, 0.0) < 0.01 && out[2047] == 0.8);
        assert!(l.fill(&mut w, &mut out, 2, 1.0) && step(&out, 0.8) < 0.01 && out[2047] == 0.0);
        // Muted while it plays.
        w.extend(std::iter::repeat_n(0.8, 4096));
        l.fill(&mut w, &mut out, 2, 1.0);
        l.fill(&mut w, &mut out, 2, 0.0);
        assert!(step(&out, 0.8) < 0.01 && out[2047] == 0.0);
        // A peak twice as loud as can be played keeps its shape: nothing is cut off, and it is turned down before it comes.
        let mut out: Vec<f32> = (0..2048).map(|i| ((i / 2) as f32 * 0.1).sin() * if (800..1200).contains(&i) { 2.0 } else { 0.4 }).collect();
        l.keep(&mut out, 2);
        assert!(out.iter().all(|v| v.abs() <= 0.986) && out.iter().filter(|v| v.abs() > 0.98).count() < 40);
    }
    #[test]
    fn a_device_is_found_by_its_name() {
        let l = [(1, "Speakers (Realtek)".to_string()), (2, "Headphones".to_string()), (3, "Headphones (2)".to_string())];
        assert_eq!(named("headphones", &l).map(|d| d.0), Some(2));
        assert_eq!(named("realtek", &l).map(|d| d.0), Some(1));
        assert_eq!((named("", &l), named("tv", &l)), (None, None));
        // The speaker in the hand: heard from the middle, by two speakers or the centre one. (What is louder than can be played `Level::keep` turns down.)
        let put = |s: &[f32], wants: usize| -> Vec<f32> {
            let mut w = VecDeque::new();
            self::put(&mut w, s, 8, wants, &[0.2]);
            w.into()
        };
        let w = put(&[0.5; 16], 2);
        assert!((w[0] - w[2] - 0.2 * PART).abs() < 1e-6 && (w[0] - 0.5 - PART * 1.7).abs() < 1e-6, "{w:?}");
        let w = put(&[0.1; 16], 8);
        assert_eq!((w[1], w[2], w[10]), (0.1, 0.1 + 0.2, 0.1));
        // By six: nothing of what is behind is lost.
        let w = put(&[0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0], 6);
        assert_eq!((w.len(), w[4], w[5]), (6, PART, 1.0));
        assert_eq!((speakers("auto"), speakers("stereo"), speakers("surround")), (None, Some(2), Some(8)));
    }
}
