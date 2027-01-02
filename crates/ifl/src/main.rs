//! A native PC port of inFAMOUS First Light: starts the player's own copy.
//!
//!   ifl [--game <folder>] [--own <folder>] [--safe-mode] [--launcher] [--console] [--seconds <n>] [--limit <frames a second, 0: none>] [--test] [--no-window] [--no-watch]
//!       [--size <width>x<height>] [--render <percent>] [--between auto|off|1|2|3] [--upscale off|dlss|fsr|xess] [--sharpen <0 to 100>] [--set <setting>=<value>]
//!       [--tell-files] [--no-card] [--check-card] [--check-memory] [--trail] [--pictures <frame>,... [--targets]]
//!       [--play <list of steps>] [--skip <program>,...] [--tell-things] [--no-movies] [--helpers <n>] [--programs <folder>]
//!   ifl --check-game <folder> [--whole]    whether the game in that folder can be played: what is wrong, a line each, or that nothing is; ends with the code
//!       that says the same (0: it can). `--whole` reads every byte.
//!   ifl --probe-hardware [<width>x<height>]    this device in a line, then the settings that suit it, a line each (`setting = value`).
//!   ifl --prepare [<threads>]    has the graphics driver make what the game will need of it and keeps that (`prepare.rs`); once for each card and driver.
//!   ifl --prepared               says `ready` if all of that is there, and makes nothing.
//!   ifl --version
//!
//! `--game`: where the player's copy lies, if not where the settings say. `--own`: everything of the player's in that folder (`config::paths` has where it lies
//! else). `--safe-mode`: this once with settings as on a PS4, in a window; the player's own stay as they are. `--launcher`: whoever started it tells the player how it
//! ended; else the port's launcher is opened for that.
//! `--size`: of the picture; `--render`: how large the scene is drawn for it, each way (100; 67, 58, 50 and 33 are the upscalers' quality, balanced, performance and
//! ultra performance); `--between`: pictures between the game's frames, as many as there is room for, or so many; `--upscale`: in the place of the game's
//! anti-aliasing (its library lies in the folder `upscalers` beside the program). `--sharpen`: the picture made crisper behind that, the interface not. All for this run alone.
//! `--test`: the window stays behind all others, nothing is heard, and no device of the player's is looked at; every picture shown is put
//! against those around it, and what is wrong with it is kept (`watching.rs`; `--no-watch`: not, for measuring speed).
//! The lines from the third on are for development: what files are opened; nothing drawn; the graphics interface's own checks; what the
//! processor writes into memory the card has copies of; where the card was when it stopped; pictures of frames in the port's folder, with one of each target; buttons pressed from a list (`script.rs`);
//! programs on the card left out; what the engine draws and leaves out in pictured frames; movies that end at once; how many threads make programs ahead; where those made are kept.
//!
//! What the codes mean that it ends with stands in `config::exit`.

// (No console window for a player; what it says goes where whoever started it wants it.)
#![cfg_attr(windows, windows_subsystem = "windows")]
// (What the program asks its system for has the system's names.)
#![allow(non_snake_case)]

mod audio;
mod ahead;
mod attacks;
mod begins;
mod between;
mod blasts;
mod boom;
mod buttons;
mod upscaler;
mod casters;
mod cloth;
mod compute;
#[cfg(feature = "counted")]
mod counted;
mod dice;
mod display;
mod film;
mod effects;
mod fetch;
mod evenly;
mod eye;
mod fighter;
mod files;
mod first;
mod flights;
mod gives;
mod graphics;
mod hand;
mod held;
mod hitches;
mod hud;
mod inhand;
mod jobs;
mod keeping;
mod laps;
mod lens;
mod letters;
mod log;
mod look;
mod looks;
mod marks;
mod memory;
mod menus;
mod meter;
mod mouse;
mod moves;
mod movies;
mod nomemory;
mod notice;
mod obstacles;
mod often;
mod packages;
mod pads;
mod pages;
mod paper;
mod pointer;
mod pools;
mod physics;
mod places;
mod prepare;
mod probe;
mod psarc;
mod far;
mod rays;
mod report;
mod runs;
mod saves;
mod scenes;
mod script;
mod settings;
mod shake;
mod shutter;
mod side;
mod signs;
mod slowed;
mod sorts;
mod sounds;
mod steps;
mod system;
mod targets;
mod tiles;
mod threads;
mod ticks;
mod trial;
mod trophies;
mod upgrades;
mod warp;
mod watching;
mod waves;
mod weather;
mod window;

use config::{exit, game, paths::Paths};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

/// The game's program, update 1.04: one for all releases.
const PROGRAM: host::Known = host::Known {
    identity: config::game::PROGRAM,
    thread_reads: Some(3674),
    sse4a: &[(0x9748b0, 0x9769d0), (0x9775c0, 0x9793d0)],
    kin: &[],
};
/// All that the port puts into the game's program: functions in the place of the game's, single calls that go to ours, instructions that become a call, ticks that become the time as it was.
struct Takes {
    table: Vec<host::Replace>,
    calls: Vec<host::Call>,
    swaps: Vec<host::Swap>,
    sinces: Vec<host::Since>,
}
impl Takes {
    /// `things`: with what tells of things (`--tell-things`); `test`: with what only test runs need.
    fn new(things: bool, test: bool) -> Takes {
        let mut table = [begins::table(), between::table(), blasts::table(), boom::table(), buttons::table(), casters::table(), cloth::table(), compute::table(), display::table(), effects::table(), eye::table(), files::table(), flights::table(), graphics::table(), held::table(), hud::table(), lens::table(), marks::table(), memory::table(), menus::table(), mouse::table(), movies::table(), obstacles::table(), often::table(), packages::table(), paper::table(), physics::table(), pointer::table(), saves::table(), scenes::table(), shake::table(), signs::table(), sorts::hooks(), shutter::table(), sounds::table(), steps::table(), system::table(), targets::table(), threads::table(), ticks::table(), tiles::table(), trophies::table(), upscaler::table(), waves::table(), weather::table()].concat();
        // (`IFL_POOLS=0`: the game's own, for comparing.)
        if std::env::var_os("IFL_POOLS").is_none_or(|v| v != "0") {
            table.extend(pools::table());
        }
        // (`IFL_JOBS=0`: the engine's own job queue, for comparing.)
        if std::env::var_os("IFL_JOBS").is_none_or(|v| v != "0") {
            table.extend(jobs::table());
        }
        if things {
            table.extend(look::table());
        }
        if test {
            table.extend(probe::table());
            table.extend(dice::table());
            table.extend(ahead::table());
        }
        let mut calls = moves::calls();
        calls.extend(looks::calls());
        if test {
            calls.extend(warp::calls());
            calls.extend(probe::calls());
        }
        Takes { table, calls, swaps: ticks::swaps(), sinces: ticks::sinces() }
    }
    /// Where in the program that is. (All of them are on the list a program that isn't the known one is looked at by, `config::game::is_held`.)
    fn places(&self) -> Vec<u32> {
        let changed = self.table.iter().map(|r| r.at).chain(self.calls.iter().map(|c| c.at)).chain(self.swaps.iter().map(|s| s.at)).chain(self.sinces.iter().map(|s| s.at));
        changed.chain(PROGRAM.sse4a.iter().map(|r| r.0)).collect()
    }
}
/// Where it lies in memory: always the same where that is free, so that addresses in reports mean the same.
const PLACES: [usize; 4] = [0x10_0000_0000, 0x18_0000_0000, 0x60_0000_0000, 0x70_0000_0000];

struct Wishes {
    game: Option<PathBuf>,
    own: Option<PathBuf>,
    safe: bool,
    console: bool,
    seconds: Option<u64>,
    no_card: bool,
    no_watch: bool,
    check_card: bool,
    trail: bool,
    check_memory: bool,
    play: Option<PathBuf>,
    skip: Vec<String>,
    helpers: Option<usize>,
    programs: Option<PathBuf>,
    between: Option<String>,
    limit: Option<f64>,
    /// Settings for this run alone.
    only_now: Vec<(&'static str, String)>,
}
fn wishes() -> Result<Wishes, String> {
    let mut w = Wishes { game: None, own: None, safe: false, console: false, seconds: None, no_card: false, no_watch: false, check_card: false, trail: false, check_memory: false, play: None, skip: Vec::new(), helpers: None, programs: None, between: None, limit: None, only_now: Vec::new() };
    let mut a = std::env::args().skip(1);
    while let Some(k) = a.next() {
        let mut value = || a.next().ok_or(format!("{k} needs something behind it"));
        match k.as_str() {
            "--game" => w.game = Some(value()?.into()),
            "--own" => w.own = Some(value()?.into()),
            "--safe-mode" => w.safe = true,
            "--launcher" => TOLD_BY_OTHERS.store(true, std::sync::atomic::Ordering::Relaxed),
            "--console" => w.console = true,
            "--tell-files" => files::TELL.store(true, std::sync::atomic::Ordering::Relaxed),
            "--test" => window::TEST.store(true, std::sync::atomic::Ordering::Relaxed),
            "--no-window" => window::NONE.store(true, std::sync::atomic::Ordering::Relaxed),
            "--no-watch" => w.no_watch = true,
            "--limit" => w.limit = Some(value()?.parse().map_err(|_| "--limit needs a number")?),
            "--size" => w.only_now.push(("display.resolution", value()?)),
            "--render" => w.only_now.push(("graphics.render_scale", value()?)),
            "--between" => w.between = Some(value()?),
            "--upscale" => {
                // (`dlss`, or with how much of the picture it draws: `dlss:balanced`.)
                let v = value()?;
                let (by, quality) = v.split_once(':').unwrap_or((&v, "native"));
                w.only_now.extend([("graphics.upscaling", by.to_string()), ("graphics.upscaling_quality", quality.to_string())]);
            }
            "--sharpen" => w.only_now.push(("graphics.sharpening", value()?)),
            "--set" => {
                let v = value()?;
                let (key, to) = v.split_once('=').ok_or("--set needs a setting and what it is to be: --set sound.volume=50")?;
                w.only_now.push((key.to_string().leak(), to.to_string()));
            }
            // (For tests: a sound device is opened, and gets silence.)
            "--unheard" => audio::UNHEARD.store(true, std::sync::atomic::Ordering::Relaxed),
            "--no-card" => w.no_card = true,
            "--check-card" => w.check_card = true,
            "--trail" => w.trail = true,
            "--no-movies" => movies::NONE.store(true, std::sync::atomic::Ordering::Relaxed),
            "--tell-things" => look::ON.store(true, std::sync::atomic::Ordering::Relaxed),
            "--check-memory" => w.check_memory = true,
            "--skip" => w.skip = value()?.split(',').map(str::to_string).collect(),
            "--programs" => w.programs = Some(value()?.into()),
            "--helpers" => w.helpers = Some(value()?.parse().map_err(|_| "--helpers needs a number")?),
            "--play" => w.play = Some(value()?.into()),
            "--targets" => display::PICTURES.lock().unwrap().1 = true,
            "--pictures" => display::PICTURES.lock().unwrap().0 = value()?.split(',').map(|n| n.parse().map_err(|_| "--pictures needs numbers")).collect::<Result<_, _>>()?,
            "--seconds" => w.seconds = Some(value()?.parse().map_err(|_| "--seconds needs a number")?),
            _ => return Err(format!("{k} means nothing here")),
        }
    }
    Ok(w)
}

/// Ends the program by the game's wish, or because it can't go on.
pub fn end(why: Result<i32, &str>) -> ! {
    stop(if why == Ok(0) { exit::FINE } else { exit::GAVE_UP }, why)
}
/// The same, with what the player is to know.
pub fn stop(code: u8, why: Result<i32, &str>) -> ! {
    match why {
        Ok(0) => say!("the game ends"),
        Ok(n) => say!("the game ends with {n}"),
        Err(e) => say!("the game can't go on: {e}"),
    }
    let here = 0u64;
    say!("  called from: {}", report::callers(&raw const here as u64, 16).iter().map(|a| format!("{a:x}")).collect::<Vec<_>>().join(" "));
    leave(code)
}
/// Ends the program in order, whoever asks for it first.
pub fn leave(code: u8) -> ! {
    runs(false);
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    std::mem::forget(ONE.lock());
    // (The end asks the graphics driver for a few last things. One that never comes back from a call, as NVIDIA's did in another port of the author's on 2026-12-26 behind other windows, doesn't
    // keep the program and its window.)
    let in_any_case = move || {
        std::thread::sleep(std::time::Duration::from_secs(25));
        say!("the graphics driver doesn't answer: the program ends without it");
        tell_the_player(code);
        sys::fault::leave(code as i32)
    };
    let _ = std::thread::Builder::new().name("the end".into()).spawn(in_any_case);
    ENDS.store(code as i32, std::sync::atomic::Ordering::SeqCst);
    // (What of the player's is being written just now is on the disk before the program ends.)
    saves::at_the_end();
    trophies::at_the_end();
    WRITTEN.store(true, std::sync::atomic::Ordering::SeqCst);
    if let Some(k) = draw::card() {
        // (What the driver keeps is asked for once it compiles nothing any more: Intel's faulted there on a player's PC, in another port of the author's.)
        if k.close() {
            prepare::keep_cache(k.g, k.programs, places::made());
        }
        watching::finish();
        hitches::finish();
    }
    tell_the_player(code);
    over(code)
}
/// The code the program is ending with (-1: it isn't), and that all of the player's is on the disk.
static ENDS: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(-1);
static WRITTEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// A fault while the program ends (a graphics driver on its way out, as Intel's did there) is nobody's crash any more: it ends as it was going to, once what is the player's is written.
pub fn ends_anyway() {
    use std::sync::atomic::Ordering::SeqCst;
    let code = ENDS.load(SeqCst);
    if code < 0 {
        return;
    }
    let from = Instant::now();
    while !WRITTEN.load(SeqCst) && from.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(20));
    }
    say!("something faulted while the program ended: it ends all the same");
    if code != exit::FINE as i32 {
        tell_the_player(code as u8);
    }
    sys::fault::leave(code)
}
/// The program's end, once all is said. (In the build that counts what it does most, `tools/package.py --count`, the counts are written first: Rust's own end goes past the step of the C library that would.)
fn over(code: u8) -> ! {
    #[cfg(ifl_counted)]
    {
        unsafe extern "C" {
            fn __llvm_profile_write_file() -> i32;
        }
        // SAFETY: the counters' own function, which is in every program built with them.
        let r = unsafe { __llvm_profile_write_file() };
        println!("counts written ({r})");
    }
    std::process::exit(code as i32)
}
fn missing(name: &str) -> ! {
    end(Err(&format!("it calls {name}, which nobody answers")))
}
fn cant_start(code: u8, why: &str) -> ! {
    runs(false);
    say!("can't start: {why}");
    eprintln!("{why}");
    tell_the_player(code);
    std::process::exit(code as i32)
}

/// For tests (`tongue <language>`): words of ours in a language this copy of the game hasn't got.
static TONGUE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(usize::MAX);
pub fn speak(language: &str) -> Result<(), String> {
    let n = if language == "off" { usize::MAX } else { config::texts::number(language).ok_or("a language by the engine's name for it")? };
    TONGUE.store(n, std::sync::atomic::Ordering::Relaxed);
    Ok(())
}
/// Whoever started the program tells the player how it ended (`--launcher`).
static TOLD_BY_OTHERS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// It ended other than the player wished: the port's launcher says what happened and what to do, unless somebody else does. (Also from a fault: nothing of this
/// program's state is needed.)
pub fn tell_the_player(code: u8) {
    use std::sync::atomic::Ordering::Relaxed;
    if code == exit::FINE || TOLD_BY_OTHERS.load(Relaxed) || window::TEST.load(Relaxed) || window::NONE.load(Relaxed) {
        return;
    }
    let beside = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf)).unwrap_or_default();
    let mut c = std::process::Command::new(beside.join(format!("ifl-launcher{}", std::env::consts::EXE_SUFFIX)));
    if c.current_dir(&beside).args(["--ended", &code.to_string()]).spawn().is_err() {
        // (Without the launcher a box of the system's, if there is as much as that.)
        let text = config::texts::say(exit::says(code as u32)).to_string();
        if sdl::loaded() || sdl::load(&[beside]).is_ok() {
            sdl::message(config::NAME, &text);
        }
    }
}
/// Which language the port's own words are in, by the console's number: the one the engine has for its texts, before there is an engine the player's choice or the system's. English where the
/// game's own letters lack some of that language's (`paper::writes`).
fn language() -> usize {
    let test = TONGUE.load(std::sync::atomic::Ordering::Relaxed);
    if test < config::texts::LANGUAGES.len() && paper::writes(test) {
        return test;
    }
    let n = match host::base() {
        0 => system::LANGUAGE.load(std::sync::atomic::Ordering::Relaxed),
        // SAFETY: the engine's word for it.
        _ => unsafe { *(host::at(0xf2d4c8) as *const i32) },
    };
    usize::try_from(n).ok().filter(|n| paper::writes(*n)).unwrap_or(config::texts::ENGLISH)
}

/// The graphics card, for all that is drawn.
fn open_card(w: &Wishes) -> Result<(), String> {
    gpu::set_log(|level, text| say!("card: {}{text}", ["", "", "FAULT: "][level.min(2) as usize]));
    // (The upscalers' libraries want some things of the device from the start; without them, or where they can't be, nothing changes.)
    let g = gpu::Gpu::new(&prepare::cache(places::made()), w.check_card, if w.safe { None } else { upscaler::extras(places::made()) })?;
    // (Cards of 8 GB and less leave little memory lying empty between pictures. Larger ones take it in large pieces, which the driver is asked for less often. `IFL_SPARING=0|1`.)
    let sparing = std::env::var("IFL_SPARING").map_or(g.memory_of_the_card() <= 9 << 30, |v| v != "0");
    gpu::SPARING.store(sparing, std::sync::atomic::Ordering::Relaxed);
    if sparing {
        say!("  sparing with the card's memory");
    }
    let helpers = w.helpers.unwrap_or_else(|| (sys::cores::count() / 2).clamp(1, 8));
    let mut l = memory::layout();
    if let Some(p) = &w.programs {
        l.programs = p.clone();
    }
    // (Those play is known to use are made ready with their package, where the PC and its card have room: up to a gigabyte of the PC's memory. Elsewhere they wait on the disk for the first draw that needs
    // them, half a millisecond each. From 2026-12-25 to 27 they did everywhere, as dashes through the city were as smooth. But the first picture of a new place wants hundreds at once: on a busy PC a new
    // game stood still for a second when its opening film was over, a test run. `IFL_LEAVE=all|used|asked`: to compare.)
    let which = std::env::var("IFL_LEAVE").ok().and_then(|v| ["all", "used", "asked"].iter().position(|w| *w == v));
    let free = sys::memory::free();
    let room = free >= 8 << 30 && g.memory_of_the_card() > 7 << 30;
    say!("  {:.1} GB of the PC's memory free: programs {}", free as f64 / (1u64 << 30) as f64, if which.map_or(room, |w| w < 2) { "are made ready with their places" } else { "wait on the disk until something is drawn with them" });
    draw::programs::LEAVE.store(which.unwrap_or(if room { 1 } else { 2 }) as u8, std::sync::atomic::Ordering::Relaxed);
    draw::programs::DRAWN.store(window::TEST.load(std::sync::atomic::Ordering::Relaxed), std::sync::atomic::Ordering::Relaxed);
    draw::again::ROWS_CHECKED.store(std::env::var("IFL_ROWS").is_ok_and(|v| v == "check"), std::sync::atomic::Ordering::Relaxed);
    let k = draw::open(g, &l, helpers)?;
    far::start(k);
    *k.skip.lock() = w.skip.clone();
    k.trail.store(w.trail, std::sync::atomic::Ordering::Relaxed);
    k.work.check.on.store(w.check_memory, std::sync::atomic::Ordering::Relaxed);
    Ok(())
}

/// One at a time in a folder of settings and saves: whoever is at it holds a file there for as long as it lives. None: the disk knows no such thing, and it goes
/// without. Else why it can't be.
fn one_at_a_time(paths: &Paths) -> Result<Option<std::fs::File>, (u8, String)> {
    let cant = |e: std::io::Error| (exit::FOLDER, format!("The port's own folder can't be written: {e}"));
    std::fs::create_dir_all(&paths.user).and_then(|_| std::fs::create_dir_all(&paths.made)).map_err(cant)?;
    let f = std::fs::File::options().write(true).create(true).truncate(false).open(paths.user.join(config::paths::LOCK)).map_err(cant)?;
    match f.try_lock() {
        Err(std::fs::TryLockError::WouldBlock) => Err((exit::RUNNING, "The game is running already.".into())),
        Err(_) => Ok(None),
        Ok(()) => Ok(Some(f)),
    }
}
static HELD: OnceLock<Option<std::fs::File>> = OnceLock::new();
/// From now on the file that is held says that the game runs, or no more: the launcher sees by it whether the last run was cut off.
pub fn runs(on: bool) {
    use std::io::{Seek, Write};
    if let Some(Some(mut f)) = HELD.get().map(Option::as_ref) {
        let _ = f.set_len(0).and_then(|()| f.rewind()).and_then(|()| if on { f.write_all(config::paths::RUNNING.as_bytes()) } else { Ok(()) });
    }
}
/// What is asked on the command line instead of playing: answered, and the code to end with.
fn asked() -> Option<u8> {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let a: Vec<&str> = a.iter().map(String::as_str).collect();
    match a[..] {
        ["--version"] => println!("{}", config::VERSION),
        // (For tests: whether a list of steps can be read, before a run is begun with it.)
        ["--check-steps", file] => {
            // (Some steps name files they write into the run's folder: here nothing is written.)
            places::set(places::Places { game: Vec::new(), add_ons: Vec::new(), own: PathBuf::new(), made: PathBuf::new() });
            if let Err(e) = script::check(Path::new(file)) {
                println!("{e}");
                return Some(exit::ARGUMENTS);
            }
        }
        // (For development: the places of the game's program where something is put, for the list of those that are looked at, `host/examples/holds.rs`.)
        ["--places"] => Takes::new(true, true).places().iter().for_each(|at| println!("{at:#x}")),
        ["--check-game", folder] | ["--check-game", folder, "--whole"] => {
            let l = game::check(Path::new(folder), a.len() == 3, &|_, _| true).unwrap_or_default();
            game::lines(&l).iter().for_each(|l| println!("{l}"));
            l.iter().flat_map(|w| &w.files).for_each(|f| println!("  {f}"));
            return Some(game::code(&l));
        }
        ["--probe-hardware"] | ["--probe-hardware", _] => {
            let size = a.get(1).and_then(|s| s.split_once('x')).and_then(|(w, h)| Some([w.parse().ok()?, h.parse().ok()?])).unwrap_or([1920, 1080]);
            let g = match gpu::Gpu::new(&[], false, upscaler::extras(&Paths::here().made)) {
                Ok(g) => g,
                Err(e) => {
                    println!("{e}");
                    return Some(exit::GRAPHICS);
                }
            };
            let d = first::of(g, size);
            println!("{}", first::said(&d));
            first::write_down(g, &Paths::here().made);
            first::choose(&d).iter().for_each(|(k, v)| println!("{k} = {v}"));
        }
        // (Whether all of it is there for this card: the launcher asks before it offers to prepare.)
        ["--prepared"] => return Some(prepare::tell(&Paths::here())),
        // (`--prepare [<threads>]`)
        ["--prepare"] | ["--prepare", _] | ["--prepare", _, "--until-closed"] => {
            let paths = Paths::here();
            let folder = PathBuf::from(config::list::open(&paths.settings()).0.get("game.folder"));
            // (Not while the game is played: it does the same itself.)
            let _held = match one_at_a_time(&paths) {
                Ok(f) => f,
                Err((code, _)) => return Some(code),
            };
            let listens = a.last().is_some_and(|w| *w == "--until-closed");
            return Some(prepare::run(&paths, &folder, a.get(1).and_then(|n| n.parse().ok()), listens));
        }
        _ => return None,
    }
    Some(exit::FINE)
}

fn main() {
    sys::console();
    if let Some(code) = asked() {
        over(code);
    }
    config::texts::read_in(language);
    let test = std::env::args().any(|a| a == "--test");
    // (First of all: whatever else is wrong with a test's options, it tells nobody in a box on the desktop.)
    window::TEST.store(test || std::env::var_os("IFL_TEST").is_some(), std::sync::atomic::Ordering::Relaxed);
    let w = wishes().unwrap_or_else(|e| cant_start(exit::ARGUMENTS, &e));
    let mut taken = None;
    let paths = match &w.own {
        Some(own) => Paths::in_one(own),
        // (Whatever a test forgets, it stays away from the player's things.)
        None if test && Paths::here().how == config::paths::How::Installed => Paths::in_one(&std::env::current_exe().unwrap_or_default().with_file_name("data")),
        // (Started before the launcher of a new copy was.)
        None => {
            let (p, t) = config::carry::here(&std::env::current_exe().unwrap_or_default());
            taken = t;
            p
        }
    };
    log::start(&paths.log(std::time::SystemTime::now()), w.console);
    report::mistakes();
    say!("version {} for {}, {}", config::VERSION, std::env::consts::OS, sys::about());
    if let Some(t) = &taken {
        let from = config::paths::nobodys(&t.from.display().to_string());
        say!("settings and saves were taken over from {from}{}", t.wrong.as_ref().map_or(String::new(), |e| format!(", but not all of them: {}", config::paths::nobodys(e))));
    }
    nomemory::begin();
    // (`IFL_CORES=4` or `4x1`: as on a processor with so many cores, two threads each or one; `4+4`: with two halves of so many.)
    if let Some((cores, threads, halves)) = std::env::var("IFL_CORES").ok().and_then(|c| {
        if let Some((n, _)) = c.split_once('+') {
            return Some((n.parse().ok()?, 2, true));
        }
        let (cores, threads) = c.split_once('x').unwrap_or((&c, "2"));
        Some((cores.parse().ok()?, threads.parse().ok()?, false))
    }) {
        say!("{}", sys::cores::hold(cores, threads, halves));
    }
    let lacks = sys::lacks();
    if !lacks.is_empty() {
        cant_start(exit::PROCESSOR, &format!("the processor has no {}", lacks.join(", ")));
    }
    sys::fault::tell(report::fault);
    sys::fault::sent_back(gpu::guard::way_back);
    // (Before anything of other makers' is loaded: there are few places for the game threads' word, and drivers take some.)
    sys::thread::word_place();
    clib::say_with(log::games);
    clib::run::end_with(end);
    clib::stdio::places(places::any);

    let _ = HELD.set(one_at_a_time(&paths).unwrap_or_else(|(code, e)| cant_start(code, &e)));
    runs(true);
    settings::open(&paths, w.safe);
    if std::env::var_os("IFL_HEAP").is_some_and(|v| v == "far") {
        say!("heap: middling pieces lie 4 GB apart");
        clib::heap::far::on();
    }
    probe::check_heap();
    let folder = w.game.clone().unwrap_or_else(|| PathBuf::from(settings::get().get("game.folder")));
    let folders = if folder.as_os_str().is_empty() { Vec::new() } else { game::find(&folder) };
    if folders.is_empty() {
        cant_start(exit::NO_GAME, exit::says(exit::NO_GAME as u32));
    }
    let t = Instant::now();
    let wrong = game::check(&folder, false, &|_, _| true).unwrap_or_default();
    let add_ons = places::find_add_ons(&folder);
    say!(
        "the game's files: {} in {} folders; {} Add-ons: {} ({:.0} ms)",
        game::release(&folders),
        folders.len(),
        game::lines(&wrong).join(" "),
        if add_ons.is_empty() { "none".into() } else { add_ons.join(", ") },
        t.elapsed().as_secs_f64() * 1e3
    );
    if !wrong.is_empty() {
        cant_start(game::code(&wrong), &game::lines(&wrong).join(" "));
    }
    // (`IFL_FRONT`, for tests: a folder whose files go before the player's: another release's card, `playgo.pgm`, or a program made to lie otherwise, `host/examples/kin.rs`.)
    let mut folders = folders;
    if let Some(f) = std::env::var_os("IFL_FRONT").filter(|_| window::TEST.load(std::sync::atomic::Ordering::Relaxed)) {
        folders.insert(0, f.into());
    }
    let file = folders.iter().map(|f| f.join("eboot.bin")).find(|f| f.is_file()).unwrap_or_default();
    let program = std::fs::read(file).unwrap_or_else(|e| cant_start(exit::GAME_UNUSABLE, &format!("The game's program can't be read: {e}")));
    places::set(places::Places { game: folders, add_ons, own: paths.user, made: paths.made });
    if window::TEST.load(std::sync::atomic::Ordering::Relaxed) && settings::get().first() {
        // (Tests are alike whatever the screen, but where they bring settings of their own.)
        for (key, to) in [("display.resolution", "1920x1080"), ("display.frame_limit", "60")] {
            settings::get().only_now(key, to).unwrap_or_else(|e| cant_start(exit::START, &e));
        }
    }
    for (key, to) in &w.only_now {
        settings::get().only_now(key, to).unwrap_or_else(|e| cant_start(exit::ARGUMENTS, &e));
    }
    if !w.no_card {
        open_card(&w).unwrap_or_else(|e| cant_start(exit::GRAPHICS, &e));
        // (Whoever starts the game past the launcher gets it with the first time's work done all the same.)
        let alone = !test && !w.safe && w.own.is_none() && !TOLD_BY_OTHERS.load(std::sync::atomic::Ordering::Relaxed);
        if alone && draw::card().is_some_and(|k| !k.programs.is_prepared()) && prepare::by_the_launcher() {
            runs(false);
            say!("the game isn't prepared for this graphics card yet: the launcher asks whether to do that first");
            std::process::exit(exit::FINE as i32);
        }
    }
    window::open().unwrap_or_else(|e| cant_start(exit::START, &e));
    if !w.safe {
        settings::first_start();
        // (In safe mode the upscalers aren't even looked at.)
        if let Some(k) = draw::card() {
            first::write_down(k.g, places::made());
        }
    }
    let (out, render) = settings::sizes(window::own_size());
    say!("the picture: {}x{}, the scene {}x{}", out[0], out[1], render[0], render[1]);
    display::resize(out, render).unwrap_or_else(|e| cant_start(exit::GRAPHICS, &e));
    settings::begin();
    // (Memory for play lies ready before it is needed: the driver takes its time for it, and a scene stood still meanwhile. So much of the PC's as it can spare. After another port of the author's.)
    if let Some(k) = draw::card() {
        k.g.keep_ready(match sys::memory::installed() >> 30 {
            15.. => 8,
            11.. => 5,
            _ => 3,
        });
    }
    eye::start();
    saves::start();
    keeping::at_the_start();
    if let Some(n) = &w.between {
        between::step(&[n]).unwrap_or_else(|e| cant_start(exit::ARGUMENTS, &e));
    }
    if let Some(n) = w.limit {
        settings::LIMIT_SET.store(true, std::sync::atomic::Ordering::Relaxed);
        display::LIMIT.store((n * 1000.0) as u32, std::sync::atomic::Ordering::Relaxed);
    }
    watching::set(window::TEST.load(std::sync::atomic::Ordering::Relaxed) && !w.no_watch);

    #[cfg(feature = "counted")]
    counted::large();
    // (Before any thread of the game's begins; IFL_CORES=all|home|split|near for comparing, `cores` in a list of steps.)
    say!("{}", sys::cores::settle(std::env::var("IFL_CORES").ok().and_then(|c| script::cores(&c).ok()).unwrap_or(sys::cores::Plan::Near)));
    // (`IFL_EXACT=0`: as it was, to compare.)
    if std::env::var("IFL_EXACT").is_ok_and(|v| v == "0") || !sys::time::exact() {
        say!("whoever waits in this program is woken by the system's coarse beat");
    }

    if let Some(p) = &w.play {
        script::start(p).unwrap_or_else(|e| cant_start(exit::ARGUMENTS, &e));
    }

    let t = Instant::now();
    let imports = [audio::imports(), clib::imports(), files::imports(), memory::imports(), pads::imports(), saves::imports(), system::imports()].concat();
    // (`IFL_EARLY=0`: no frame begins before the card is done with the one before the last, for comparing.)
    if std::env::var_os("IFL_EARLY").is_some_and(|v| v == "0") {
        begins::EARLY.store(false, std::sync::atomic::Ordering::Relaxed);
    }
    let _ = sys::spans::NAME.set(clib::threads::name);
    let test = window::TEST.load(std::sync::atomic::Ordering::Relaxed);
    let Takes { table, calls, swaps, sinces } = Takes::new(look::ON.load(std::sync::atomic::Ordering::Relaxed), test);
    // A file that isn't the known one is played if all that is changed here is in it as in that one (`game::fits`): the same code in another wrapping, for older consoles say, or with something else changed.
    let (mut identity, mut thread_reads) = (PROGRAM.identity, PROGRAM.thread_reads);
    if let Some((id, fit)) = game::fits(&program) {
        match fit {
            Ok(game::Fit::Same) => {}
            Ok(f) => {
                identity = id.leak();
                match f {
                    game::Fit::Holds(n) => {
                        thread_reads = None;
                        say!("this isn't the program the port was made after: other code in {n} of its pieces, but none where the port takes hold of it");
                    }
                    game::Fit::Code(n) => say!("this isn't the program the port was made after, but its code is the same: other constants in {n} of its pieces"),
                    game::Fit::Same => {}
                }
            }
            Err(e) => say!("this isn't the program the port was made after: something else at {} of the places it takes hold of, first at {:#x}", e.places, e.first),
        }
    }
    // (For development, `IFL_KIN=<file>`: where each of the known program's functions lies, by which one built otherwise is known again, `host::kin`. That list, of all functions the game has, stays here.)
    let kin = std::env::var_os("IFL_KIN").and_then(|f| std::fs::read(f).ok()).map_or(&[][..], |b| Vec::leak(b));
    let known = host::Known { identity, thread_reads, kin, ..PROGRAM };
    let p = host::load(program, &known, &PLACES, &imports, &table, &calls, &swaps, &sinces, missing).unwrap_or_else(|e| {
        let code = match &e {
            host::Error::Unreadable(_) => exit::GAME_UNUSABLE,
            host::Error::Unknown(_) => exit::OTHER_PROGRAM,
            host::Error::Broken(_) => exit::ADDRESSES,
        };
        cant_start(code, &e.to_string())
    });
    say!("the program lies at {:#x}; {} functions of ours in it, {} calls, {} swaps and {} ticks, {} of the system's nobody answers; {:.0} ms", p.base, table.len(), calls.len(), swaps.len(), sinces.len(), p.missing.len(), t.elapsed().as_secs_f64() * 1e3);

    if let n @ 1.. = host::WITHOUT_SSE4A.load(std::sync::atomic::Ordering::Relaxed) {
        say!("{n} of its functions go without AMD's own instructions (SSE4a), as on Intel's processors");
    }
    if let Some(t) = host::kinship() {
        say!("this isn't the program the port was made after, but nearly: {t}");
    }

    // What the program gets to start with: how many words, and the words.
    static WORDS: [usize; 4] = [1, 0, 0, 0];
    static NAME: &[u8] = b"/app0/eboot.bin\0";
    let words = Box::leak(Box::new(WORDS));
    words[1] = NAME.as_ptr() as usize;
    let main = clib::threads::start("Main", 4 << 20, sys::thread::Rank::First, p.base + p.entry, words.as_ptr() as usize).unwrap_or_else(|e| cant_start(exit::START, &format!("A thread can't be started: {e}")));
    // (The program's first thread has the window; the game ends the program by itself.)
    std::thread::spawn(move || {
        clib::threads::join(main);
        end(Ok(0))
    });
    let t = Instant::now();
    // (A test run has no window to close: a file `stop` in its folder ends it, `tools/close.py`.)
    let stop = places::own().join("stop");
    let stopped = || window::TEST.load(std::sync::atomic::Ordering::Relaxed) && stop.is_file();
    window::run(|| w.seconds.is_some_and(|n| t.elapsed() >= Duration::from_secs(n)) || stopped());
    say!("the end: {}", if stopped() { "a test's wish" } else if w.seconds.is_some() { "the time is up" } else { "the player's wish" });
    leave(exit::FINE)
}

#[cfg(test)]
mod tests {
    /// Whoever has functions of the game's to take over must be in the one table of them: a part that is forgotten there does nothing, and nobody says so (2026-12-26, `held.rs`).
    #[test]
    fn every_part_is_in_the_table() {
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let main = std::fs::read_to_string(src.join("main.rs")).unwrap();
        let mut seen = 0;
        for f in std::fs::read_dir(&src).unwrap() {
            let f = f.unwrap().path();
            let (name, text) = (f.file_stem().unwrap().to_string_lossy().into_owned(), std::fs::read_to_string(&f).unwrap_or_default());
            if text.lines().any(|l| l.trim_start().starts_with("ours! {")) && name != "main" {
                seen += 1;
                assert!([format!("{name}::table()"), format!("{name}::hooks()")].iter().any(|t| main.contains(t.as_str())), "{name}.rs isn't in the table");
            }
        }
        assert!(seen > 30);
    }
    /// Every place of the game's program something is put in, and every function of its that is called, is on the list of those that are looked at in a program that isn't the known one: else one built
    /// otherwise could be changed in a wrong place. (To make the list anew: `docs/TESTING.md`, "The lists that go with the port".)
    #[test]
    fn every_place_is_looked_at() {
        let mut at = super::Takes::new(true, true).places();
        assert!(at.len() > 400);
        for f in std::fs::read_dir(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src")).unwrap() {
            for l in std::fs::read_to_string(f.unwrap().path()).unwrap_or_default().split(": 0x").skip(1) {
                let (n, rest) = l.split_at(l.find(|c: char| !c.is_ascii_hexdigit()).unwrap_or(l.len()));
                at.extend(rest.starts_with(", fn(").then(|| u32::from_str_radix(n, 16).unwrap()));
            }
        }
        let l: Vec<String> = at.iter().filter(|a| !config::game::is_held(**a)).map(|a| format!("{a:#x}")).collect();
        assert!(l.is_empty(), "not on the list: {}", l.join(" "));
    }
}
