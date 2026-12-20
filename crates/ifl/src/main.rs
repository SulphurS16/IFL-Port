//! A native PC port of inFAMOUS First Light: starts the player's own copy.
//!
//!   ifl --game <folder> [--own <folder>] [--console] [--seconds <n>] [--tell-files]
//!
//! Codes it ends with: 0 as wished, 1 the game ended by itself with an error, 2 it can't start (a message says why), 3 a fault
//! (the log says where).

// (What the program asks its system for has the system's names.)
#![allow(non_snake_case)]

mod audio;
mod compute;
mod display;
mod files;
mod graphics;
mod log;
mod memory;
mod movies;
mod pads;
mod places;
mod psarc;
mod report;
mod saves;
mod system;
mod targets;
mod threads;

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
}
fn wishes() -> Result<Wishes, String> {
    let mut w = Wishes { game: None, own: None, console: false, seconds: None };
    let mut a = std::env::args().skip(1);
    while let Some(k) = a.next() {
        let mut value = || a.next().ok_or(format!("{k} needs something behind it"));
        match k.as_str() {
            "--game" => w.game = Some(value()?.into()),
            "--own" => w.own = Some(value()?.into()),
            "--console" => w.console = true,
            "--tell-files" => files::TELL.store(true, std::sync::atomic::Ordering::Relaxed),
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
    std::process::exit(if why == Ok(0) { 0 } else { 1 })
}
fn missing(name: &str) -> ! {
    end(Err(&format!("it calls {name}, which nobody answers")))
}
fn cant_start(why: &str) -> ! {
    say!("can't start: {why}");
    eprintln!("{why}");
    std::process::exit(2)
}

fn main() {
    let w = wishes().unwrap_or_else(|e| cant_start(&e));
    let own = w.own.unwrap_or_else(|| std::env::current_exe().ok().and_then(|p| p.parent().map(|p| p.join("data"))).unwrap_or_else(|| "data".into()));
    log::start(&own, w.console);
    sys::fault::tell(report::fault);
    clib::say_with(log::games);
    clib::run::end_with(end);
    clib::stdio::places(places::any);

    let Some(folder) = w.game else { cant_start("Where is the game? (--game <folder>)") };
    let game = places::find_game(&folder);
    let Some(newest) = game.first() else { cant_start("There is no game in that folder: a folder with eboot.bin in it is needed.") };
    let program = std::fs::read(newest.join("eboot.bin")).unwrap_or_else(|e| cant_start(&format!("The game's program can't be read: {e}")));
    say!("the game's files: {} folders", game.len());
    places::set(places::Places { game, own });

    let t = Instant::now();
    let imports = [audio::imports(), clib::imports(), files::imports(), memory::imports(), pads::imports(), saves::imports(), system::imports()].concat();
    let table = [compute::table(), display::table(), files::table(), graphics::table(), memory::table(), movies::table(), saves::table(), system::table(), targets::table(), threads::table()].concat();
    let p = host::load(program, &PROGRAM, &PLACES, &imports, &table, missing).unwrap_or_else(|e| cant_start(&e.to_string()));
    say!("the program lies at {:#x}; {} functions of ours in it, {} of the system's nobody answers; {:.0} ms", p.base, table.len(), p.missing.len(), t.elapsed().as_secs_f64() * 1e3);

    // What the program gets to start with: how many words, and the words.
    static WORDS: [usize; 4] = [1, 0, 0, 0];
    static NAME: &[u8] = b"/app0/eboot.bin\0";
    let words = Box::leak(Box::new(WORDS));
    words[1] = NAME.as_ptr() as usize;
    let main = clib::threads::start("Main", 4 << 20, sys::thread::Rank::First, p.base + p.entry, words.as_ptr() as usize).unwrap_or_else(|e| cant_start(&format!("A thread can't be started: {e}")));
    match w.seconds {
        Some(n) => {
            std::thread::sleep(Duration::from_secs(n));
            say!("the time is up");
            std::process::exit(0);
        }
        None => clib::threads::join(main),
    }
}
