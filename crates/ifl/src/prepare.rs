//! Has the graphics driver make the game's programs before it is played: `ifl --prepare`.
//!
//! A program takes the driver a tenth of a second and more, and a new player's first minutes would need a thousand of them: without this, frames of one to ten
//! seconds wherever something is seen for the first time (measured 2026-12-24 with nothing kept, a test run). What was made is kept (`draw::store`), so this
//! is needed once, and again after an update of the graphics driver or of the port that changes them; with everything there it is over in a moment.
//!
//! **Which programs there are is found in the player's own packages** (`find`), in the engine's structures: a record names its code by its place, and the code's end says what it is. No list of them
//! comes with the port (the author, 2026-12-26: nothing made from the game is in what is published). Until then one did, with the 4,400 play was known to use; now it is all 11,000, which takes the
//! player's first start longer. The game itself makes what a package brings as it is loaded, and first what it was seen to use on this PC.

use crate::{memory, tiles, upscaler};
use config::{exit, game, paths::Paths};
use draw::programs::{Known, Programs};
use std::io::Write;
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::time::{Duration, Instant};

/// What the renderer is told of the programs play uses (`draw::Layout::known`): nothing, it notes for itself what it met on this PC.
pub fn known() -> Known {
    Known { used: Vec::new(), formats: "" }
}

/// A package's file, and where the pieces its records name begin.
struct Package {
    file: std::fs::File,
    data: u64,
    long: u64,
    /// The parts with the engine's structures, where records lie (the others hold textures, corners and code): where in the file, how long.
    parts: Vec<(u64, u64)>,
}
/// So far apart pieces of code are read in one go.
const GAP: u64 = 256 << 10;
fn word(b: &[u8], at: usize) -> u32 {
    b.get(at..at + 4).map_or(0, |b| u32::from_le_bytes(b.try_into().unwrap()))
}
impl Package {
    /// (Its head: where the directory lies, how long that is, where the data begins and how long it is. The directory: how many parts there are at its third word; from the eleventh on ten words
    /// for each: how many things, what kind, how long, where.)
    fn open(path: &Path) -> Option<Package> {
        let file = std::fs::File::open(path).ok()?;
        let read = |at: u64, n: usize| {
            let mut b = vec![0u8; n];
            (sys::file::read_at(&file, &mut b, at).ok()? == n).then_some(b)
        };
        let head = read(0, 0x30)?;
        let [table, bytes, data, long] = [0x18, 0x1c, 0x28, 0x2c].map(|at| word(&head, at) as u64);
        if &head[..4] != b"KCAP" || bytes < 40 || bytes > 64 << 20 {
            return None;
        }
        let d = read(table, bytes as usize)?;
        let part = |i: usize| {
            let at = 40 + i * 40;
            (word(&d, at + 8) >> 8 == 0xff).then(|| (data + word(&d, at + 16) as u64, word(&d, at + 12) as u64))
        };
        let parts = (0..(word(&d, 8) as usize).min(d.len() / 40)).filter_map(part).filter(|p| p.0 + p.1 <= data + long).collect();
        Some(Package { file, data, long, parts })
    }
    /// All programs whose records lie in it, one after the other.
    fn programs(&self, each: &mut dyn FnMut(shaders::Program)) {
        const FOOTER: u64 = shaders::program::FOOTER as u64;
        // (What may be a record: a size, code at a place within the data, nothing in the word above that.)
        let mut l: Vec<(u64, u64, Vec<u8>)> = Vec::new();
        for &(from, long) in &self.parts {
            let mut b = vec![0u8; long as usize];
            if sys::file::read_at(&self.file, &mut b, from).ok() != Some(b.len()) {
                continue;
            }
            for at in (0..b.len().saturating_sub(16)).step_by(4) {
                let (size, code) = ((word(&b, at) & 0x7F_FFFF) as u64, word(&b, at + 8) as u64);
                if size > FOOTER && word(&b, at + 12) == 0 && b[at + 3] < 64 && code != 0 && code + size <= self.long {
                    l.push((code, size, b[at..b.len().min(at + 0x400)].to_vec()));
                }
            }
        }
        l.sort_by_key(|x| x.0);
        // Their code, neighbours together; what doesn't end as code does isn't one.
        let mut rest = &l[..];
        while let Some(first) = rest.first() {
            let (from, mut to, mut n) = (first.0, first.0, 0);
            while let Some(x) = rest.get(n).filter(|x| n == 0 || x.0 <= to + GAP && x.0 - from < 32 << 20) {
                (to, n) = (to.max(x.0 + x.1 + word(&x.2, 4) as u64 % 0x1_0000 * 16), n + 1);
            }
            let mut b = vec![0u8; (to.min(self.long) - from) as usize];
            let got = sys::file::read_at(&self.file, &mut b, self.data + from).unwrap_or(0);
            for (code, _, record) in &rest[..n] {
                let Some((size, more)) = shaders::Program::sizes(record) else { continue };
                let at = (code - from) as usize;
                if let Some(binary) = b[..got].get(at..at + size + more)
                    && let Some((p, _)) = shaders::Program::read(record, binary)
                {
                    each(p);
                }
            }
            rest = &rest[n..];
        }
    }
}
/// Every different program of the player's copy: what draws first, for its lack is seen at once, then what moves particles, by how many packages have it.
fn find(folders: &[std::path::PathBuf]) -> Vec<shaders::Program> {
    let mut files = std::collections::BTreeMap::new();
    for f in folders {
        // (The update's stand in for the game's.)
        for e in std::fs::read_dir(f.join("art").join("cache")).into_iter().flatten().flatten() {
            if let Ok(name) = e.file_name().into_string().map(|n| n.to_lowercase())
                && name.ends_with(".xpps")
                && !name.ends_with(".hires.xpps")
            {
                files.entry(name).or_insert(e.path());
            }
        }
    }
    let files: Vec<_> = files.into_values().collect();
    let (next, found) = (AtomicUsize::new(0), Mutex::new(std::collections::HashMap::<u64, (shaders::Program, usize)>::new()));
    std::thread::scope(|s| {
        for _ in 0..sys::cores::count().clamp(1, 4) {
            s.spawn(|| {
                sys::thread::set_rank(sys::thread::Rank::Behind);
                while let Some(f) = files.get(next.fetch_add(1, Relaxed)) {
                    let mut here = std::collections::HashMap::new();
                    if let Some(k) = Package::open(f) {
                        k.programs(&mut |p| _ = here.entry(shaders::program::hash(&p.code)).or_insert(p));
                    }
                    let mut l = found.lock().unwrap();
                    here.into_iter().for_each(|(h, p)| l.entry(h).or_insert((p, 0)).1 += 1);
                }
            });
        }
    });
    let mut l: Vec<_> = found.into_inner().unwrap().into_iter().collect();
    l.sort_by_key(|(h, (p, n))| (p.stage == shaders::Stage::Compute, std::cmp::Reverse(*n), *h));
    l.into_iter().map(|x| x.1.0).collect()
}

/// Makes every program of the player's copy that isn't kept yet. Says how far it is on the standard output, `<done> <of>`, a line at a time; the last one is `ready`. Who started it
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
    let t = Instant::now();
    let list: Vec<_> = find(&folders).into_iter().map(|p| Mutex::new(Some(p))).collect();
    gpu::say(0, &format!("{} programs found in the game's packages in {:.1} s", list.len(), t.elapsed().as_secs_f64()));
    // (Two thirds of the processor, and behind everything else: the PC stays its owner's. More than a dozen at once does drivers no good.)
    let threads = threads.unwrap_or(sys::cores::count() * 2 / 3).clamp(1, 12);
    let (next, done) = (AtomicUsize::new(0), AtomicUsize::new(0));
    let told = Mutex::new(Instant::now());
    std::thread::scope(|s| {
        for i in 0..threads {
            let run = || {
                sys::thread::set_rank(sys::thread::Rank::Behind);
                while let Some(x) = list.get(next.fetch_add(1, Relaxed)) {
                    if let Some(x) = x.lock().unwrap().take() {
                        let x = p.add(x);
                        p.keep(x);
                        p.keep_others(x);
                        // (After another driver: what play has shown of it is made anew too.)
                        if p.is_seen(x) {
                            p.ready_as_seen(x);
                        }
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
    /// (`cargo test -p ifl -- --ignored every_program`, with IFL_GAME: how many a real copy has, and how long it takes to find them.)
    #[test]
    #[ignore]
    fn every_program_of_the_owners_copy() {
        let folders = game::find(Path::new(&std::env::var("IFL_GAME").unwrap()));
        let t = Instant::now();
        let l = find(&folders);
        let compute = l.iter().filter(|p| p.stage == shaders::Stage::Compute).count();
        println!("{} programs in {:.1} s, {compute} of them compute", l.len(), t.elapsed().as_secs_f64());
        assert!(l.len() > 10_000);
        if let Some(f) = std::env::var_os("IFL_NAMES") {
            std::fs::write(f, l.iter().map(|p| format!("{:016x}\n", shaders::program::hash(&p.code))).collect::<String>()).unwrap();
        }
    }
}
