//! Has the graphics driver make the game's programs before it is played: `ifl --prepare`.
//!
//! A program takes the driver a tenth of a second and more, and a new player's first minutes would need a thousand of them: without this, frames of one to ten
//! seconds wherever something is seen for the first time (measured 2026-12-24 with nothing kept, a test run). What was made is kept (`draw::store`), so this
//! is needed once, and again after an update of the graphics driver or of the port that changes them; with everything there it is over in a moment.
//!
//! **Which of them play uses was noted in test runs**: `known/places.txt` has their names (a hash of each one's code), in the order a new player meets them, and where each lies in the American
//! release's packages; `known/formats.txt` what the driver has to make of them for the draws they are used in (`draw::programs::FORMATS`). Names, numbers and places: nothing of a program can be made
//! from them. (`crates/shaders/examples/known.rs` makes the lists.) That is half of the 11,000 the packages have. The rest, which no run ever used, is made when all that is done, for as long as whoever
//! started this leaves it at it: the launcher, until Play is pressed or it is closed. In play one of those is made only when something asks for it (`Programs::soon`).
//!
//! In another release they may lie elsewhere: what isn't where the list says is looked for in all packages (`find`).

use crate::{memory, tiles, upscaler};
use config::{exit, game, paths::Paths};
use draw::programs::{Known, Programs};
use std::collections::{BTreeMap, HashSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::time::{Duration, Instant};

const PLACES: &str = include_str!("known/places.txt");
const FORMATS: &str = include_str!("known/formats.txt");

/// The packages' names, and the programs: name, number of the package, where its record lies there.
fn places() -> (Vec<&'static str>, Vec<(&'static str, usize, u64)>) {
    let (files, programs) = PLACES.split_once("\n\n").unwrap_or_default();
    let one = |l: &'static str| {
        let mut w = l.split(' ');
        Some((w.next()?, usize::from_str_radix(w.next()?, 16).ok()?, u64::from_str_radix(w.next()?, 16).ok()?))
    };
    (files.lines().collect(), programs.lines().filter_map(one).collect())
}
/// What the renderer is told of the programs play uses (`draw::Layout::known`), before it has met any on this PC.
pub fn known() -> Known {
    let mut used: Vec<&str> = places().1.iter().map(|p| p.0).collect();
    used.dedup();
    Known { used, formats: FORMATS }
}
fn name_of(p: &shaders::Program) -> String {
    format!("{:016x}", shaders::program::hash(&p.code))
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
    /// The program whose record lies there. None: another one, or none.
    fn program(&self, name: &str, at: u64) -> Option<shaders::Program> {
        let read = |at: u64, n: usize| {
            let mut b = vec![0u8; n];
            let n = sys::file::read_at(&self.file, &mut b, at).ok()?;
            b.truncate(n);
            Some(b)
        };
        let record = read(at, 0x400)?;
        let (size, more) = shaders::Program::sizes(&record)?;
        let binary = read(self.data + word(&record, 8) as u64, size + more).filter(|b| b.len() == size + more)?;
        shaders::Program::read(&record, &binary).map(|x| x.0).filter(|p| name_of(p) == name)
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
/// The packages of the player's copy that may hold programs, by their names in small letters: the update's stand in for the game's. (The others are the finest pictures of these.)
fn packages(folders: &[PathBuf]) -> BTreeMap<String, PathBuf> {
    let mut files = BTreeMap::new();
    for f in folders {
        for e in std::fs::read_dir(f.join("art").join("cache")).into_iter().flatten().flatten() {
            if let Ok(name) = e.file_name().into_string().map(|n| n.to_lowercase())
                && name.ends_with(".xpps")
                && !name.ends_with(".hires.xpps")
            {
                files.entry(name).or_insert(e.path());
            }
        }
    }
    files
}
/// Every different program in them: what draws first, for its lack is seen at once, then what moves particles, by how many packages have it.
fn find(files: &BTreeMap<String, PathBuf>) -> Vec<shaders::Program> {
    let files: Vec<_> = files.values().collect();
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

/// Makes everything on the list that isn't kept yet. Says how far it is on the standard output, `<done> <of>`, a line at a time; the last one is `ready`. Then it goes on with the rest and says
/// nothing more. Who started it may end it at any time: what is made by then is kept.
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
    let (ready, there) = (p.is_prepared(), packages(&folders));
    let say_so = || {
        println!("ready");
        let _ = std::io::stdout().flush();
    };
    if ready {
        say_so();
        if p.is_all_made() {
            return exit::FINE;
        }
    }
    let (names, list) = places();
    let files: Vec<Option<Package>> = names.iter().map(|n| Package::open(there.get(&n.to_lowercase())?)).collect();
    // (Two thirds of the processor, and behind everything else: the PC stays its owner's. More than a dozen at once does drivers no good.)
    let threads = threads.unwrap_or(sys::cores::count() * 2 / 3).clamp(1, 12);
    let (done, told) = (AtomicUsize::new(0), Mutex::new(Instant::now()));
    let make = |x: shaders::Program| {
        let x = p.add(x);
        // (What play has shown of it, no more; of the few that draw and were never met, what they may turn out to be.)
        if p.is_seen(x) {
            p.keep_as_seen(x);
        } else {
            p.keep(x);
            p.keep_others(x);
        }
        let n = done.fetch_add(1, Relaxed) + 1;
        let mut t = told.lock().unwrap();
        if n <= list.len() && t.elapsed() >= Duration::from_millis(100) {
            *t = Instant::now();
            println!("{n} {}", list.len());
            let _ = std::io::stdout().flush();
        }
    };
    // `f` for each number up to `n`, by so many threads. (Translating goes deep.)
    let all = |n: usize, threads: usize, f: &(dyn Fn(usize) + Sync)| {
        let next = AtomicUsize::new(0);
        std::thread::scope(|s| {
            for i in 0..threads {
                let run = || {
                    sys::thread::set_rank(sys::thread::Rank::Behind);
                    while let Some(i) = Some(next.fetch_add(1, Relaxed)).filter(|i| *i < n) {
                        f(i);
                    }
                };
                let _ = std::thread::Builder::new().name(format!("programs {i}")).stack_size(16 << 20).spawn_scoped(s, run);
            }
        });
    };
    if !ready {
        let lost = Mutex::new(HashSet::new());
        all(list.len(), threads, &|i| {
            let (name, file, at) = list[i];
            match files.get(file).and_then(Option::as_ref).and_then(|f| f.program(name, at)) {
                Some(x) => make(x),
                None => _ = lost.lock().unwrap().insert(name),
            }
        });
        let lost = lost.into_inner().unwrap();
        if !lost.is_empty() {
            let t = Instant::now();
            let l: Vec<_> = find(&there).into_iter().filter(|x| lost.contains(&name_of(x)[..])).map(|x| Mutex::new(Some(x))).collect();
            gpu::say(1, &format!("{} programs don't lie where they do in the American release; {} of them found elsewhere in {:.1} s", lost.len(), l.len(), t.elapsed().as_secs_f64()));
            all(l.len(), threads, &|i| _ = l[i].lock().unwrap().take().map(make));
        }
        p.set_prepared();
        say_so();
    }
    // The rest. Nobody waits for it: half as many threads.
    done.store(list.len(), Relaxed);
    let known: HashSet<&str> = list.iter().map(|x| x.0).collect();
    let rest: Vec<_> = find(&there).into_iter().filter(|x| !known.contains(&name_of(x)[..])).map(|x| Mutex::new(Some(x))).collect();
    all(rest.len(), threads.div_ceil(2), &|i| _ = rest[i].lock().unwrap().take().map(make));
    p.set_all_made();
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
        assert!(l.len() > 4000 && l.iter().all(|p| p.0.len() == 16 && p.1 < files.len() && p.2 >= 0x98));
        let k = known();
        assert!(k.used.len() > 4000 && k.used.len() <= l.len() && k.formats.lines().count() > 400);
    }
    /// (`cargo test -p ifl -- --ignored every_program`, with IFL_GAME: how many a real copy has, and how long it takes to find them.)
    #[test]
    #[ignore]
    fn every_program_of_the_owners_copy() {
        let folders = game::find(Path::new(&std::env::var("IFL_GAME").unwrap()));
        let t = Instant::now();
        let l = find(&packages(&folders));
        let compute = l.iter().filter(|p| p.stage == shaders::Stage::Compute).count();
        println!("{} programs in {:.1} s, {compute} of them compute", l.len(), t.elapsed().as_secs_f64());
        assert!(l.len() > 10_000);
        if let Some(f) = std::env::var_os("IFL_NAMES") {
            std::fs::write(f, l.iter().map(|p| name_of(p) + "\n").collect::<String>()).unwrap();
        }
    }
}
