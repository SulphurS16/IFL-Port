//! A native PC port of inFAMOUS First Light: starts the player's own copy.
//!
//!   ifl --game <folder> [--own <folder>] [--console] [--seconds <n>] [--limit <frames a second, 0: none>] [--test] [--no-window] [--no-watch]
//!       [--size <width>x<height>] [--render <percent>] [--between auto|off|1|2|3] [--upscale off|dlss|fsr|xess] [--sharpen <0 to 100>]
//!       [--tell-files] [--no-card] [--check-card] [--check-memory] [--trail] [--pictures <frame>,... [--targets]]
//!       [--play <list of steps>] [--skip <program>,...] [--tell-things] [--no-movies] [--helpers <n>] [--programs <folder>]
//!
//! `--size`: of the picture, 1920x1080 as on the PS4 if not given; `--render`: how large the scene is drawn for it, each way (100; 67, 58, 50
//! and 33 are the upscalers' quality, balanced, performance and ultra performance); `--between`: pictures between the game's frames, as many as there is room for, or so many; `--upscale`: in the place of the game's
//! anti-aliasing (its library lies in the folder `upscalers` beside the program). `--sharpen`: the picture made crisper behind that, the interface not. All until there are pages for them in the game's menus.
//! `--test`: the window stays behind all others, nothing is heard, and no device of the player's is looked at; every picture shown is put
//! against those around it, and what is wrong with it is kept (`watching.rs`; `--no-watch`: not, for measuring speed).
//! The lines from the third on are for development: what files are opened; nothing drawn; the graphics interface's own checks; what the
//! processor writes into memory the card has copies of; where the card was when it stopped; pictures of frames in the port's folder, with one of each target; buttons pressed from a list (`script.rs`);
//! programs on the card left out; what the engine draws and leaves out in pictured frames; movies that end at once; how many threads make programs ahead; where those made are kept.
//!
//! Codes it ends with: 0 as wished, 1 the game ended by itself with an error, 2 it can't start (a message says why), 3 a fault
//! (the log says where).

// (What the program asks its system for has the system's names.)
#![allow(non_snake_case)]

mod audio;
mod begins;
mod between;
mod upscaler;
mod compute;
mod display;
mod film;
mod effects;
mod files;
mod first;
mod graphics;
mod hud;
mod keeping;
mod lens;
mod log;
mod look;
mod memory;
mod menus;
mod meter;
mod mouse;
mod moves;
mod movies;
mod packages;
mod pads;
mod pages;
mod paper;
mod pointer;
mod places;
mod probe;
mod psarc;
mod report;
mod saves;
mod scenes;
mod script;
mod settings;
mod signs;
mod sounds;
mod steps;
mod system;
mod targets;
mod texts;
mod tiles;
mod threads;
mod ticks;
mod upgrades;
mod warp;
mod watching;
mod weather;
mod window;

use std::path::PathBuf;
use std::time::{Duration, Instant};

/// The game's program: American version, update 1.04.
const PROGRAM: host::Known = host::Known {
    sha256: "693dc18504f30ae106bcd33cbb0c1d29a3dbbdb330754ee9dc2194ca6b56e240",
    thread_reads: 3674,
    sse4a: &[(0x9748b0, 0x9769d0), (0x9775c0, 0x9793d0)],
};
/// Where it lies in memory: always the same where that is free, so that addresses in reports mean the same.
const PLACES: [usize; 4] = [0x10_0000_0000, 0x18_0000_0000, 0x60_0000_0000, 0x70_0000_0000];

struct Wishes {
    game: Option<PathBuf>,
    own: Option<PathBuf>,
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
    let mut w = Wishes { game: None, own: None, console: false, seconds: None, no_card: false, no_watch: false, check_card: false, trail: false, check_memory: false, play: None, skip: Vec::new(), helpers: None, programs: None, between: None, limit: None, only_now: Vec::new() };
    let mut a = std::env::args().skip(1);
    while let Some(k) = a.next() {
        let mut value = || a.next().ok_or(format!("{k} needs something behind it"));
        match k.as_str() {
            "--game" => w.game = Some(value()?.into()),
            "--own" => w.own = Some(value()?.into()),
            "--console" => w.console = true,
            "--tell-files" => files::TELL.store(true, std::sync::atomic::Ordering::Relaxed),
            "--test" => window::TEST.store(true, std::sync::atomic::Ordering::Relaxed),
            "--no-window" => window::NONE.store(true, std::sync::atomic::Ordering::Relaxed),
            "--no-watch" => w.no_watch = true,
            "--limit" => w.limit = Some(value()?.parse().map_err(|_| "--limit needs a number")?),
            "--size" => w.only_now.push(("display.resolution", value()?)),
            "--render" => w.only_now.push(("graphics.render_scale", value()?)),
            "--between" => w.between = Some(value()?),
            "--upscale" => w.only_now.push(("graphics.smoothing", value()?.replace("off", "game"))),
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
    match why {
        Ok(0) => say!("the game ends"),
        Ok(n) => say!("the game ends with {n}"),
        Err(e) => say!("the game can't go on: {e}"),
    }
    let here = 0u64;
    say!("  called from: {}", report::callers(&raw const here as u64, 16).iter().map(|a| format!("{a:x}")).collect::<Vec<_>>().join(" "));
    leave(if why == Ok(0) { 0 } else { 1 })
}
/// Ends the program in order, whoever asks for it first.
pub fn leave(code: i32) -> ! {
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    std::mem::forget(ONE.lock());
    if let Some(k) = draw::card() {
        k.close();
        watching::finish();
    }
    std::process::exit(code)
}
fn missing(name: &str) -> ! {
    end(Err(&format!("it calls {name}, which nobody answers")))
}
fn cant_start(why: &str) -> ! {
    say!("can't start: {why}");
    eprintln!("{why}");
    std::process::exit(2)
}

/// The graphics card, for all that is drawn.
fn open_card(w: &Wishes) -> Result<(), String> {
    gpu::set_log(|level, text| say!("card: {}{text}", ["", "", "FAULT: "][level.min(2) as usize]));
    // (The upscalers' libraries want some things of the device from the start; without them, or where they can't be, nothing changes.)
    let libraries = upscaler::folders();
    let extras = (!libraries.is_empty()).then_some(&upscale::Wishes as &dyn gpu::Extras);
    upscale::set_folders(libraries, places::own().join("ngx"));
    let g = gpu::Gpu::new(&[], w.check_card, extras)?;
    let helpers = w.helpers.unwrap_or_else(|| std::thread::available_parallelism().map_or(2, |n| n.get() / 2).clamp(1, 8));
    let mut l = memory::layout();
    if let Some(p) = &w.programs {
        l.programs = p.clone();
    }
    let k = draw::open(g, &l, helpers)?;
    *k.skip.lock() = w.skip.clone();
    k.trail.store(w.trail, std::sync::atomic::Ordering::Relaxed);
    k.work.check.on.store(w.check_memory, std::sync::atomic::Ordering::Relaxed);
    Ok(())
}

fn main() {
    let w = wishes().unwrap_or_else(|e| cant_start(&e));
    let own = w.own.clone().unwrap_or_else(|| std::env::current_exe().ok().and_then(|p| p.parent().map(|p| p.join("data"))).unwrap_or_else(|| "data".into()));
    log::start(&own, w.console);
    sys::fault::tell(report::fault);
    // (Before anything of other makers' is loaded: there are few places for the game threads' word, and drivers take some.)
    sys::thread::word_place();
    clib::say_with(log::games);
    clib::run::end_with(end);
    clib::stdio::places(places::any);

    let Some(folder) = w.game.clone() else { cant_start("Where is the game? (--game <folder>)") };
    let game = places::find_game(&folder);
    let Some(newest) = game.first() else { cant_start("There is no game in that folder: a folder with eboot.bin in it is needed.") };
    let program = std::fs::read(newest.join("eboot.bin")).unwrap_or_else(|e| cant_start(&format!("The game's program can't be read: {e}")));
    say!("the game's files: {} folders", game.len());
    places::set(places::Places { game, own });
    settings::open(places::own());
    probe::check_heap();
    if window::TEST.load(std::sync::atomic::Ordering::Relaxed) && settings::get().first() {
        // (Tests are alike whatever the screen, but where they bring settings of their own.)
        for (key, to) in [("display.resolution", "1920x1080"), ("display.frame_limit", "60")] {
            settings::get().only_now(key, to).unwrap_or_else(|e| cant_start(&e));
        }
    }
    for (key, to) in &w.only_now {
        settings::get().only_now(key, to).unwrap_or_else(|e| cant_start(&e));
    }
    if !w.no_card {
        open_card(&w).unwrap_or_else(|e| cant_start(&e));
    }
    window::open().unwrap_or_else(|e| cant_start(&e));
    settings::first_start();
    let (out, render) = settings::sizes(window::own_size());
    say!("the picture: {}x{}, the scene {}x{}", out[0], out[1], render[0], render[1]);
    display::resize(out, render).unwrap_or_else(|e| cant_start(&e));
    settings::begin();
    keeping::at_the_start();
    if let Some(n) = &w.between {
        between::step(&[n]).unwrap_or_else(|e| cant_start(&e));
    }
    if let Some(n) = w.limit {
        settings::LIMIT_SET.store(true, std::sync::atomic::Ordering::Relaxed);
        display::LIMIT.store((n * 1000.0) as u32, std::sync::atomic::Ordering::Relaxed);
    }
    watching::set(window::TEST.load(std::sync::atomic::Ordering::Relaxed) && !w.no_watch);

    // (Before any thread of the game's begins; IFL_CORES=all|home|split for comparing, `cores` in a list of steps.)
    say!("{}", sys::cores::settle(std::env::var("IFL_CORES").ok().and_then(|c| script::cores(&c).ok()).unwrap_or(sys::cores::Plan::All)));

    if let Some(p) = &w.play {
        script::start(p).unwrap_or_else(|e| cant_start(&e));
    }

    let t = Instant::now();
    let imports = [audio::imports(), clib::imports(), files::imports(), memory::imports(), pads::imports(), saves::imports(), system::imports()].concat();
    let mut table = [between::table(), compute::table(), display::table(), effects::table(), files::table(), graphics::table(), hud::table(), lens::table(), memory::table(), menus::table(), mouse::table(), movies::table(), packages::table(), paper::table(), pointer::table(), saves::table(), scenes::table(), signs::table(), sounds::table(), steps::table(), system::table(), targets::table(), threads::table(), ticks::table(), tiles::table(), upscaler::table(), weather::table()].concat();
    if look::ON.load(std::sync::atomic::Ordering::Relaxed) {
        table.extend(look::table());
    }
    if window::TEST.load(std::sync::atomic::Ordering::Relaxed) {
        table.extend(probe::table());
    }
    let calls = moves::calls();
    let swaps = ticks::swaps();
    let p = host::load(program, &PROGRAM, &PLACES, &imports, &table, &calls, &swaps, missing).unwrap_or_else(|e| cant_start(&e.to_string()));
    say!("the program lies at {:#x}; {} functions of ours in it, {} calls and {} swaps, {} of the system's nobody answers; {:.0} ms", p.base, table.len(), calls.len(), swaps.len(), p.missing.len(), t.elapsed().as_secs_f64() * 1e3);

    // What the program gets to start with: how many words, and the words.
    static WORDS: [usize; 4] = [1, 0, 0, 0];
    static NAME: &[u8] = b"/app0/eboot.bin\0";
    let words = Box::leak(Box::new(WORDS));
    words[1] = NAME.as_ptr() as usize;
    let main = clib::threads::start("Main", 4 << 20, sys::thread::Rank::First, p.base + p.entry, words.as_ptr() as usize).unwrap_or_else(|e| cant_start(&format!("A thread can't be started: {e}")));
    // (The program's first thread has the window; the game ends the program by itself.)
    std::thread::spawn(move || {
        clib::threads::join(main);
        end(Ok(0))
    });
    let t = Instant::now();
    window::run(|| w.seconds.is_some_and(|n| t.elapsed() >= Duration::from_secs(n)));
    say!("the end: {}", if w.seconds.is_some() { "the time is up" } else { "the player's wish" });
    leave(0)
}
