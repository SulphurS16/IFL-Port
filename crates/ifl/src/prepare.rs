//! Has the graphics driver make the game's programs before it is played: `ifl --prepare`.
//!
//! A program takes the driver a tenth of a second and more, and a new player's first minutes would need a thousand of them: without this, frames of one to ten
//! seconds wherever something is seen for the first time (measured 2026-12-24 with nothing kept, a test run). What was made is kept (`draw::store`), so this
//! is needed once, and again after an update of the graphics driver or of the port that changes them; with everything there it is over in a moment.
//!
//! **All of them are made before anybody plays**: the 11,000 different ones the packages have, with every form one may turn out to have (`Programs::keep_others`), some 12,000 in all. Which of them play
//! uses was noted in test runs, and they come first, in the order a new player meets them: `known/places.txt` has their names (a hash of each one's code) and where each lies in the American release's
//! packages; `known/formats.txt` what the driver has to make of them for the draws they are used in (`draw::programs::FORMATS`). Names, numbers and places: nothing of a program can be made from them.
//! (`crates/shaders/examples/known.rs` makes the lists.) That is half. Until 2026-12-26 only that half was made first and the rest behind "ready", and in the sixth minute of the author's play an effect
//! no test run had met made four of the rest in one frame, which took 169 ms.
//!
//! Whoever started this may end it at any time by closing its standard input: what is made by then is kept, and what the driver is at then doesn't count as something it crashed in (`gpu::guard`).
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
/// What test runs have met since those two were made, as names and as forms (`tools/known-more.py`). They stay as they are, so that nobody has to prepare again for a few hundred small programs.
const MORE: &str = include_str!("known/more.txt");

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
    // (`IFL_LISTS=0`, a test of the rules: everything that is made ahead is made without what test runs saw, so that a tour shows what a place none of them reached would lack.)
    if std::env::var_os("IFL_LISTS").is_some_and(|v| v == "0") {
        return Known::default();
    }
    let mut used: Vec<&str> = places().1.iter().map(|p| p.0).collect();
    used.dedup();
    let (names, forms) = MORE.split_once("\n\n").unwrap_or_default();
    Known { used, formats: FORMATS, more: [names, forms] }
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
/// Every different program in them (`draw::programs::own`): what draws first, for its lack is seen at once, then what moves particles, by how many packages have it. (Until 2026-12-27 one of each
/// code: a first tour through eight places met 62 programs nobody had prepared, whose code others have with other registers or inputs, and draws waited for them.)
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
                        k.programs(&mut |p| _ = here.entry(draw::programs::own(&p)).or_insert(p));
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

/// How many different programs the American release has: said as long as those of the player's copy aren't counted.
const ALL: usize = 10_976;
/// Where the driver's own words for what it made are kept, if it gives nothing smaller (`Gpu::pieces_hold_for`), and what they were at the start.
pub fn cache_file(made: &Path) -> PathBuf {
    made.join("programs").join("cache.bin")
}
pub fn cache(made: &Path) -> Vec<u8> {
    std::fs::read(cache_file(made)).unwrap_or_default()
}
/// Keeps them, where nothing else does.
pub fn keep_cache(g: &gpu::Gpu, p: &Programs, made: &Path) {
    if g.pieces_hold_for().is_some() || p.keeps() {
        return;
    }
    let b = g.cache_data();
    if let Err(e) = files_kept::replace(&cache_file(made), &b) {
        gpu::say(1, &format!("what the driver made can't be kept: {e}"));
    }
}

/// Whether everything is there for this card, its driver and this version of the port (`ifl --prepared`, for the launcher, which begins nothing by itself but says so): `ready` on the standard output, or
/// nothing. Makes nothing.
pub fn tell(paths: &Paths) -> u8 {
    let g = match gpu::Gpu::new(&cache(&paths.made), false, upscaler::extras(&paths.made)) {
        Ok(g) => g,
        Err(e) => {
            println!("{e}");
            return exit::GRAPHICS;
        }
    };
    if Programs::new(g, 0, Some(&paths.made.join("programs")), Some(memory::MOVES), &tiles::NUMBERS, known()).is_prepared() {
        println!("ready");
    }
    g.ended();
    exit::FINE
}
/// How many threads prepare: as many as the processor has, since the player waits for it (until 2026-12-28 two thirds of them, and at most 12, when it began by itself), behind everything else, so
/// that the PC stays its owner's; fewer where it has little memory. (After another port of the author's, `crates/iss/src/prepare.rs`, 41b49cc.)
fn threads() -> usize {
    // (What one takes at most, and what the rest of the PC is left.)
    const EACH: u64 = 150 << 20;
    const LEFT: u64 = 5 << 30;
    let room = match sys::memory::installed() {
        0 => usize::MAX,
        n => (n.saturating_sub(LEFT) / EACH).max(2) as usize,
    };
    std::thread::available_parallelism().map_or(4, |n| n.get()).min(room)
}
/// Makes everything that isn't kept yet. Says how far it is on the standard output, `<done> <of>`, a line at a time; the last one is `ready`. Ends when that is done, or when its standard input is
/// closed (`listens`: there is somebody who may).
pub fn run(paths: &Paths, folder: &Path, threads: Option<usize>, listens: bool) -> u8 {
    let folders = game::find(folder);
    if folders.is_empty() {
        return exit::NO_GAME;
    }
    // (A card that isn't good enough says so before the game does.)
    let g = match gpu::Gpu::new(&cache(&paths.made), false, upscaler::extras(&paths.made)) {
        Ok(g) => g,
        Err(e) => {
            println!("{e}");
            return exit::GRAPHICS;
        }
    };
    // (Whatever the driver was at then had no part in it.)
    static OPENED: std::sync::OnceLock<&gpu::Gpu> = std::sync::OnceLock::new();
    let _ = OPENED.set(g);
    g.when_lost(|| {
        OPENED.get().into_iter().for_each(|g| g.ended());
        println!("the graphics card stopped working");
        sys::fault::leave(exit::CARD_LOST as i32)
    });
    let p = Programs::new(g, 0, Some(&paths.made.join("programs")), Some(memory::MOVES), &tiles::NUMBERS, known());
    let say_so = || {
        println!("ready");
        let _ = std::io::stdout().flush();
    };
    if p.is_prepared() {
        say_so();
        return exit::FINE;
    }
    if listens {
        let made = paths.made.clone();
        std::thread::spawn(move || {
            let _ = std::io::copy(&mut std::io::stdin(), &mut std::io::sink());
            // (What the driver is at isn't waited for: some programs take it seconds. Threads in the middle of its code don't bear a program that ends in order.)
            g.ended();
            keep_cache(g, p, &made);
            sys::fault::leave(exit::FINE as i32);
        });
    }
    let there = packages(&folders);
    let (names, list) = places();
    let files: Vec<Option<Package>> = names.iter().map(|n| Package::open(there.get(&n.to_lowercase())?)).collect();
    let threads = threads.unwrap_or_else(self::threads).max(1);
    let (done, all, told) = (AtomicUsize::new(0), AtomicUsize::new(ALL), Mutex::new(Instant::now()));
    let make = |x: shaders::Program| {
        let x = p.add(x);
        // (What play has shown of it, and whatever else it may turn out to be.)
        p.keep_as_seen(x);
        p.keep_others(x);
        if g.caps.rays {
            p.keep_corners(x);
        }
        let n = done.fetch_add(1, Relaxed) + 1;
        let mut t = told.lock().unwrap();
        if t.elapsed() >= Duration::from_millis(100) {
            *t = Instant::now();
            println!("{n} {}", all.load(Relaxed).max(n));
            let _ = std::io::stdout().flush();
        }
    };
    // `f` for each number up to `n`, by so many threads. (Translating goes deep.)
    let each = |n: usize, f: &(dyn Fn(usize) + Sync)| {
        let next = AtomicUsize::new(0);
        std::thread::scope(|s| {
            for i in 0..threads {
                let run = || {
                    sys::thread::set_rank(sys::thread::Rank::Behind);
                    while let Some(i) = Some(next.fetch_add(1, Relaxed)).filter(|i| *i < n && !p.is_refused()) {
                        f(i);
                    }
                };
                let _ = std::thread::Builder::new().name(format!("programs {i}")).stack_size(16 << 20).spawn_scoped(s, run);
            }
        });
    };
    // Those play is known to use, where the list says; then all that the packages have and that weren't there.
    let had: Mutex<HashSet<u64>> = Mutex::default();
    let rest = std::thread::scope(|s| {
        let all_there = s.spawn(|| find(&there));
        each(list.len(), &|i| {
            let (name, file, at) = list[i];
            if let Some(x) = files.get(file).and_then(Option::as_ref).and_then(|f| f.program(name, at))
                && had.lock().unwrap().insert(draw::programs::own(&x))
            {
                make(x);
            }
        });
        all_there.join().unwrap_or_default()
    });
    let had = had.into_inner().unwrap();
    all.store(rest.len().max(done.load(Relaxed)), Relaxed);
    let lost = rest.len().saturating_sub(ALL).max(ALL.saturating_sub(rest.len()));
    if lost > 0 {
        gpu::say(1, &format!("this copy has {} programs, the American release {ALL}", rest.len()));
    }
    let known: HashSet<&str> = list.iter().map(|x| x.0).collect();
    let mut rest: Vec<_> = rest.into_iter().filter(|x| !had.contains(&draw::programs::own(x))).collect();
    // (What play uses lies elsewhere in another release, or comes with other registers here: it still comes first.)
    rest.sort_by_key(|x| !known.contains(&name_of(x)[..]));
    let rest: Vec<_> = rest.into_iter().map(|x| Mutex::new(Some(x))).collect();
    each(rest.len(), &|i| _ = rest[i].lock().unwrap().take().map(make));
    // (A card that joins nothing from parts: whole, as test runs saw them.)
    let whole = p.drawn();
    all.fetch_add(whole.len(), Relaxed);
    each(whole.len(), &|i| {
        p.keep_drawn(&whole[i]);
        let n = done.fetch_add(1, Relaxed) + 1;
        let mut t = told.lock().unwrap();
        if t.elapsed() >= Duration::from_millis(100) {
            *t = Instant::now();
            println!("{n} {}", all.load(Relaxed).max(n));
            let _ = std::io::stdout().flush();
        }
    });
    // (What sends rays in the place of some of the game's steps, for each way those are drawn.)
    if g.caps.rays {
        for (steps, program) in crate::rays::ahead() {
            let l = p.drawn_by(steps);
            gpu::say(0, &format!("rays in the place of {} are drawn in {} ways", steps.join(" and "), l.len()));
            each(l.len(), &|i| p.keep_with_pixel(&l[i], &program));
        }
    }
    // (The disk is full: what is there counts, and the launcher says so.)
    if p.is_refused() {
        g.ended();
        return exit::FOLDER;
    }
    p.set_prepared();
    keep_cache(g, p, &paths.made);
    g.ended();
    say_so();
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
    use std::collections::HashMap;
    #[test]
    fn the_list_is_whole() {
        let (files, l) = places();
        assert_eq!(l.len(), PLACES.lines().count() - files.len() - 1);
        assert!(l.len() > 4000 && l.iter().all(|p| p.0.len() == 16 && p.1 < files.len() && p.2 >= 0x98));
        let k = known();
        assert!(k.used.len() > 4000 && k.used.len() <= l.len() && k.formats.lines().count() > 400);
    }
    /// How many of the programs whose pictures turned out to be of other kinds than their code says are among what the rule makes of them: whatever isn't, a place no test run reached may lack too.
    /// (`IFL_GAME=<the game's folder> cargo test -p ifl -- --ignored shapes_by_rule --nocapture`; `IFL_ALL=1`: how many forms the rule asks for in all. After another port of the author's.)
    #[test]
    #[ignore]
    fn shapes_by_rule() {
        use shaders::{Class, Shape};
        let mut list: HashMap<&str, Vec<Vec<(u32, Shape, Class)>>> = HashMap::new();
        for l in FORMATS.lines() {
            let w: Vec<&str> = l.split_whitespace().collect();
            if w.get(1) == Some(&"images") {
                let n: Vec<u32> = w[2..].iter().map(|x| u32::from_str_radix(x, 16).unwrap()).collect();
                list.entry(w[0]).or_default().push(n.chunks_exact(3).map(|x| (x[0], Shape::ALL[x[1] as usize], Class::ALL[x[2] as usize])).collect());
            }
        }
        let folders = game::find(Path::new(&std::env::var("IFL_GAME").unwrap()));
        let (mut right, mut wrong, mut forms, mut had) = (0, vec![], 0, HashSet::new());
        for p in find(&packages(&folders)) {
            let name = name_of(&p);
            let want = list.get(&name[..]);
            if want.is_none() && std::env::var_os("IFL_ALL").is_none() || !had.insert(draw::programs::own(&p)) {
                continue;
            }
            let Ok(s) = p.translate(&shaders::Options::default(), &shaders::Variant::default()) else { continue };
            let is: Vec<_> = s.images.iter().map(|i| (i.1.resource, i.1.shape, i.1.class)).collect();
            let rule = draw::programs::other_shapes(is.clone());
            forms += rule.len();
            for want in want.into_iter().flatten() {
                if rule.contains(want) || *want == is {
                    right += 1;
                } else {
                    let other: Vec<_> = want.iter().map(|w| (w, is.iter().find(|i| i.0 == w.0))).filter(|(w, i)| Some(*w) != *i).collect();
                    let could = is.iter().filter(|i| matches!(i.1, Shape::D3 | Shape::Cube)).count();
                    wrong.push(format!("{name} {:?}: {other:?} of {} pictures, {could} of which could be flat", p.stage, is.len()));
                }
            }
        }
        println!("{} lines: {right} by rule, {} not; {forms} forms in all", list.values().map(Vec::len).sum::<usize>(), wrong.len());
        wrong.iter().for_each(|w| println!("  {w}"));
    }
    /// (`cargo test -p ifl -- --ignored every_program`, with IFL_GAME: how many a real copy has, and how long it takes to find them.)
    #[test]
    #[ignore]
    fn every_program_of_the_owners_copy() {
        let folders = game::find(Path::new(&std::env::var("IFL_GAME").unwrap()));
        let t = Instant::now();
        let l = find(&packages(&folders));
        let compute = l.iter().filter(|p| p.stage == shaders::Stage::Compute).count();
        let codes: HashSet<u64> = l.iter().map(|p| shaders::program::hash(&p.code)).collect();
        println!("{} programs ({} by their code alone) in {:.1} s, {compute} of them compute", l.len(), codes.len(), t.elapsed().as_secs_f64());
        assert!(l.len() > 10_000);
        if let Some(f) = std::env::var_os("IFL_NAMES") {
            std::fs::write(f, l.iter().map(|p| name_of(p) + "\n").collect::<String>()).unwrap();
        }
    }
}
