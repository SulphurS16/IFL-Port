//! Has the graphics driver make the game's programs before it is played: `ifl --prepare`.
//!
//! A program takes the driver a tenth of a second and more, and a new player's first minutes would need a thousand of them: without this, frames of one to ten
//! seconds wherever something is seen for the first time (measured 2026-12-24 with nothing kept, a test run). What was made is kept (`draw::store`), so this
//! is needed once, and again after an update of the graphics driver or of the port that changes them; with everything there it is over in a moment.
//!
//! Which programs play uses was noted while testing: `known/places.txt` has their names (a hash of each one's code), in the order they are met, and where each lies in
//! the player's own files; `known/formats.txt` what the driver has to make of them for the draws they are used in (`draw::programs::FORMATS`). Numbers and places,
//! nothing of the programs. (Made by `crates/shaders/examples/known.rs`.) The game itself makes first what is on that list, then the rest, while it is played.

use crate::{memory, tiles, upscaler};
use config::{exit, game, paths::Paths};
use draw::programs::{Known, Programs};
use std::io::Write;
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::time::{Duration, Instant};

const PLACES: &str = include_str!("known/places.txt");
const FORMATS: &str = include_str!("known/formats.txt");

/// The files' names, and the programs: name, number of the file, where its record lies there.
fn places() -> (Vec<&'static str>, Vec<(&'static str, usize, u64)>) {
    let (files, programs) = PLACES.split_once("\n\n").unwrap_or_default();
    let one = |l: &'static str| {
        let mut w = l.split(' ');
        Some((w.next()?, usize::from_str_radix(w.next()?, 16).ok()?, u64::from_str_radix(w.next()?, 16).ok()?))
    };
    (files.lines().collect(), programs.lines().filter_map(one).collect())
}
/// What the renderer is told of it (`draw::Layout::known`).
pub fn known() -> Known {
    let mut used: Vec<&str> = places().1.iter().map(|p| p.0).collect();
    used.dedup();
    Known { used, formats: FORMATS }
}

/// One of the packages: where the pieces its records name begin.
struct Package {
    file: std::fs::File,
    data: u64,
}
fn open(folders: &[std::path::PathBuf], name: &str) -> Option<Package> {
    let file = folders.iter().find_map(|f| std::fs::File::open(f.join("art").join("cache").join(name)).ok())?;
    let mut b = [0u8; 4];
    sys::file::read_at(&file, &mut b, 0x28).ok()?;
    Some(Package { file, data: u32::from_le_bytes(b) as u64 })
}
impl Package {
    /// The program whose record lies there. None: it isn't there (another file than it should be).
    fn program(&self, name: &str, at: u64) -> Option<shaders::Program> {
        let mut header = vec![0u8; 0x400];
        let n = sys::file::read_at(&self.file, &mut header, at).ok()?;
        header.truncate(n);
        let (size, more) = shaders::Program::sizes(&header)?;
        let from = self.data + u32::from_le_bytes(header.get(8..12)?.try_into().ok()?) as u64;
        let mut binary = vec![0u8; size + more];
        (sys::file::read_at(&self.file, &mut binary, from).ok()? == binary.len()).then_some(())?;
        let p = shaders::Program::read(&header, &binary)?.0;
        (format!("{:016x}", shaders::program::hash(&p.code)) == name).then_some(p)
    }
}

/// Makes everything on the list that isn't kept yet. Says how far it is on the standard output, `<done> <of>`, a line at a time; the last one is `ready`. Who started it
/// may end it at any time: what is made by then is kept.
pub fn run(paths: &Paths, folder: &Path, threads: Option<usize>) -> u8 {
    let folders = game::find(folder);
    if folders.is_empty() {
        return exit::NO_GAME;
    }
    // (A card that isn't good enough says so before the game does.)
    let g = match gpu::Gpu::new(&[], false, upscaler::extras(&paths.made)) {
        Ok(g) => g,
        Err(e) => {
            println!("{e}");
            return exit::GRAPHICS;
        }
    };
    let p = Programs::new(g, 0, Some(&paths.made.join("programs")), Some(memory::MOVES), &tiles::NUMBERS, known());
    if p.is_prepared() {
        println!("ready");
        return exit::FINE;
    }
    let (names, list) = places();
    let files: Vec<Option<Package>> = names.iter().map(|n| open(&folders, n)).collect();
    // (Two thirds of the processor, and behind everything else: the PC stays its owner's. More than a dozen at once does drivers no good.)
    let threads = threads.unwrap_or(std::thread::available_parallelism().map_or(4, |n| n.get()) * 2 / 3).clamp(1, 12);
    let (next, done) = (AtomicUsize::new(0), AtomicUsize::new(0));
    let told = Mutex::new(Instant::now());
    std::thread::scope(|s| {
        for i in 0..threads {
            let run = || {
                sys::thread::set_rank(sys::thread::Rank::Behind);
                while let Some((name, file, at)) = list.get(next.fetch_add(1, Relaxed)) {
                    if let Some(x) = files.get(*file).and_then(Option::as_ref).and_then(|f| f.program(name, *at)) {
                        let x = p.add(x);
                        p.ready(x);
                        p.ready_as_seen(x);
                    }
                    let n = done.fetch_add(1, Relaxed) + 1;
                    let mut t = told.lock().unwrap();
                    if t.elapsed() >= Duration::from_millis(100) {
                        *t = Instant::now();
                        println!("{n} {}", list.len());
                        let _ = std::io::stdout().flush();
                    }
                }
            };
            // (Translating goes deep.)
            let _ = std::thread::Builder::new().name(format!("programs {i}")).stack_size(16 << 20).spawn_scoped(s, run);
        }
    });
    p.set_prepared();
    println!("ready");
    exit::FINE
}
/// The game was started by itself, and hasn't been prepared for this card yet: the launcher does that first and then starts it. False: it can't.
pub fn by_the_launcher() -> bool {
    let beside = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf)).unwrap_or_default();
    std::process::Command::new(beside.join(format!("ifl-launcher{}", std::env::consts::EXE_SUFFIX))).current_dir(&beside).arg("--play").spawn().is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_list_is_whole() {
        let (files, l) = places();
        assert_eq!(l.len(), PLACES.lines().count() - files.len() - 1);
        assert!(l.len() > 3000 && l.iter().all(|p| p.0.len() == 16 && p.1 < files.len() && p.2 >= 0x98));
        let k = known();
        assert!(k.used.len() > 3000 && k.used.len() <= l.len());
    }
}
