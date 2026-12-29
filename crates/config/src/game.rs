//! The player's copy of the game: where it lies, whether it is all there, decrypted, the version the port is for, and undamaged. What is wrong is said in short
//! plain lines. The port changes nothing in it and copies nothing from it.
//!
//! Three lists say what a right copy is: every file with its length and its sum (`files.txt`), the sums of the program's code piece by piece (`code.txt`), and those of the places in it the port takes
//! hold of (`holds.txt`). Names, numbers and sums, from which no part of the game can be made. They were made from the American release. Of another one, which nobody here has seen, a file is held
//! against what it says of itself: a package says in its head how long it is, an archive where its last piece ends, and packages, archives and languages come in pairs.
//!
//! (After another port of the author's, `crates/config/src/game.rs`.)

use crate::exit;
use crate::texts::{fill, say};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed};

/// The game's releases by their numbers, and whose they are. The program names all four and asks the console which it is, so it is one program for all (the author has the first: the others weren't
/// tried). What differs are the languages, the first logo and the number.
pub const RELEASES: [(&str, &str); 4] = [("CUSA00575", "America"), ("CUSA00897", "Europe"), ("CUSA00996", "Japan"), ("CUSA01064", "Asia")];
/// The one the lists here were made from.
const TITLE_ID: &str = RELEASES[0].0;
/// The newest update, the same for all.
pub const VERSION: &str = "1.04";
/// Its program by what it loads (`sce_elf::Module::identity`), and the game's without the update.
pub const PROGRAM: &str = "1ac9d1cc4bceea4c279061c9481c51ead87d448d4cb4661df231df9923c9af6d";
const WITHOUT_UPDATE: &str = "01d903984aaaa2b1225905b73eaef3b07c1a92ab8da606b7848f3b559d59e15d";

/// Every file the game plays from, the update's over the game's: how long, the first half of its SHA-256, its path. (`tools/files.py`)
const FILES: &str = include_str!("files.txt");
/// The program's code in pieces of 64 KB, a line each: the first eight bytes of the piece's SHA-256; the first line says how many of them hold code, the others constants alone. (`cargo run -p
/// config --example code`.) For a program that is another file but the same code.
const CODE: &str = include_str!("code.txt");
pub const PIECE: usize = 64 << 10;
/// What the port takes hold of in the program: the functions it stands in for, calls or changes something in. For each where it begins, how long it is, and the first eight bytes of its SHA-256.
/// (`crates/host/examples/holds.rs`.) For a program with other code: it is played only if all of these are in it as they should be, so nothing is ever changed in a wrong place.
const HOLDS: &str = include_str!("holds.txt");
struct File {
    bytes: u64,
    sum: &'static str,
    path: &'static str,
}
fn files() -> impl Iterator<Item = File> {
    FILES.lines().filter_map(|l| {
        let mut w = l.splitn(3, ' ');
        Some(File { bytes: w.next()?.parse().ok()?, sum: w.next()?, path: w.next()? })
    })
}
/// The places of `HOLDS`: from where to where, and what they add up to.
fn holds() -> impl Iterator<Item = (std::ops::Range<usize>, &'static str)> {
    HOLDS.lines().filter_map(|l| {
        let mut w = l.split(' ');
        let mut n = || usize::from_str_radix(w.next()?, 16).ok();
        let (at, long) = (n()?, n()?);
        Some((at..at + long, w.next()?))
    })
}
/// Whether that place of the program is one of those that are looked at before anything is changed in it.
pub fn is_held(at: u32) -> bool {
    holds().any(|h| h.0.contains(&(at as usize)))
}

/// Something that is wrong with the player's copy, in a short line; the exit code that says the same; and which files it is about, if there are several.
#[derive(Clone, Debug, PartialEq)]
pub struct Wrong {
    pub code: u8,
    pub says: String,
    pub files: Vec<String>,
}
/// The exit code for all of it: that of the first thing.
pub fn code(l: &[Wrong]) -> u8 {
    l.first().map_or(exit::FINE, |w| w.code)
}
/// In plain lines: what is wrong, or that nothing is.
pub fn lines(l: &[Wrong]) -> Vec<String> {
    if l.is_empty() { vec![fill("Game found, version {}", &[VERSION])] } else { l.iter().map(|w| w.says.clone()).collect() }
}
/// What there is to say of a copy that can be played: that nobody could try this release yet. (The author has the American one.)
pub fn untested(dir: &Path) -> Option<String> {
    let t = title(find(dir).first()?);
    (t.id != TITLE_ID && RELEASES.iter().any(|r| r.0 == t.id)).then(|| fill("{} is untested but should work.", &[&t.id]))
}

/// What a folder says it is: the game's number, its name, its version, and whether it is an update ("gp" with the console's makers, the game itself is "gd").
#[derive(Clone, Debug, Default, PartialEq)]
struct Title {
    id: String,
    name: String,
    version: String,
    kind: String,
}
fn title(dir: &Path) -> Title {
    let l = std::fs::read(dir.join("sce_sys").join("param.sfo")).map(|b| saves::about(&b)).unwrap_or_default();
    let of = |k: &str| l.iter().find(|x| x.0 == k).map_or(String::new(), |x| x.1.trim().to_string());
    // (Without that record: by the folder's name, "CUSA00575-patch" and the like.)
    let named = || dir.file_name().and_then(|n| n.to_str()).and_then(|n| n.get(..9)).filter(|n| n.starts_with("CUSA") && n[4..].bytes().all(|b| b.is_ascii_digit())).unwrap_or_default().to_string();
    // ("01.04" is 1.04 to everybody.)
    Title { id: Some(of("TITLE_ID")).filter(|t| !t.is_empty()).unwrap_or_else(named), name: of("TITLE").replace(['\u{2122}', '\u{ae}', '\u{fffd}'], ""), version: of("APP_VER").trim_start_matches('0').to_string(), kind: of("CATEGORY") }
}
fn is_update(dir: &Path, t: &Title) -> bool {
    match t.kind.as_str() {
        "gp" => true,
        "gd" => false,
        // ("CUSA00575-patch", "CUSA00575-UPDATE" and the like; a name by itself is the game.)
        _ => dir.file_name().and_then(|n| n.to_str()).map(str::to_lowercase).is_some_and(|n| n.contains("patch") || n.contains("update") || n.contains('-') && !n.contains("app")),
    }
}

/// The folders the game lies in, for a folder the player chose, the update's first: that folder itself, folders in it (two deep), or for one of the two the other
/// beside it. A game and update put together in one folder are that one alone. Nothing: there is no game.
pub fn find(dir: &Path) -> Vec<PathBuf> {
    let has = |d: &Path| d.join("eboot.bin").is_file();
    let below = |d: &Path| -> Vec<PathBuf> {
        let mut l: Vec<PathBuf> = std::fs::read_dir(d).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_dir()).take(400).collect();
        l.sort();
        l
    };
    // (A file in it was meant.)
    let dir = if dir.is_file() { dir.parent().unwrap_or(dir) } else { dir };
    let mut l: Vec<PathBuf> = Vec::new();
    if has(dir) {
        l.push(dir.into());
        let own = title(dir).id;
        if let Some(p) = dir.parent() {
            l.extend(below(p).into_iter().filter(|d| d != dir && has(d) && !own.is_empty() && title(d).id == own));
        }
    }
    let first = below(dir);
    l.extend(first.iter().filter(|d| has(d)).cloned());
    l.extend(first.iter().filter(|d| !has(d)).flat_map(|d| below(d)).filter(|d| has(d)));
    let mut l: Vec<(PathBuf, Title)> = l.into_iter().map(|d| (d.clone(), title(&d))).collect();
    // (Of several games this one.)
    let whole = |id: &str| [false, true].map(|u| l.iter().any(|x| x.1.id == id && is_update(&x.0, &x.1) == u)) == [true; 2];
    let ours = |id: &str| RELEASES.iter().any(|r| r.0 == id);
    // (And of two releases of it one with its update.)
    if let Some(id) = RELEASES.iter().map(|r| r.0).find(|id| whole(id)).map(str::to_string).or_else(|| l.iter().map(|x| x.1.id.clone()).find(|id| ours(id))) {
        l.retain(|x| x.1.id == id);
    }
    let game = l.iter().find(|x| !is_update(&x.0, &x.1)).cloned();
    let id = game.as_ref().or(l.first()).map(|x| x.1.id.clone()).unwrap_or_default();
    // (The newest update; of two alike the one nearest.)
    let update = l.iter().filter(|x| is_update(&x.0, &x.1) && x.1.id == id).rev().max_by(|a, b| a.1.version.cmp(&b.1.version)).cloned();
    update.into_iter().chain(game).map(|x| x.0).collect()
}

/// Why the game's program can't be used.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Unusable {
    Missing,
    Encrypted,
    Damaged,
}
/// How a program the port can play is like the one it was made after.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fit {
    /// To the byte.
    Same,
    /// The same code with other constants, in so many pieces of them: every place the port goes by is where it was.
    Code(usize),
    /// Other code in so many pieces, but all that the port takes hold of is as it should be, and where.
    Holds(usize),
}
/// How a program differs the port can't play: at so many of the places it takes hold of lies something else, first there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Misfit {
    pub places: usize,
    pub first: usize,
}
/// What the game's program is to the port.
#[derive(Clone, Debug, PartialEq)]
enum Program {
    Fits,
    WithoutUpdate,
    Other,
}
/// The game's program: what it is, or why it can't be used.
fn program(path: &Path) -> Result<Program, Unusable> {
    // (Read in small parts first would be quicker, but it is 18 MB.)
    let bytes = std::fs::read(path).map_err(|_| Unusable::Missing)?;
    let m = sce_elf::Module::parse(bytes).map_err(|e| if e.0.contains("encrypted") { Unusable::Encrypted } else { Unusable::Damaged })?;
    let id = m.identity().ok_or(Unusable::Damaged)?;
    Ok(match &id[..] {
        WITHOUT_UPDATE => Program::WithoutUpdate,
        _ if fit(&id, m.code().unwrap_or_default()).is_ok() => Program::Fits,
        _ => Program::Other,
    })
}
/// The sum a piece of code goes by in the lists.
pub fn sum_of(piece: &[u8]) -> String {
    Sha256::digest(piece).iter().take(8).map(|b| format!("{b:02x}")).collect()
}
fn fit(id: &str, code: &[u8]) -> Result<Fit, Misfit> {
    if id == PROGRAM {
        return Ok(Fit::Same);
    }
    let mut l = CODE.lines();
    let first: usize = l.next().and_then(|n| n.parse().ok()).unwrap_or(usize::MAX);
    let sums: Vec<&str> = l.collect();
    let here: Vec<String> = code.chunks(PIECE).map(sum_of).collect();
    let others: Vec<usize> = (0..here.len().max(sums.len())).filter(|&i| here.get(i).map(String::as_str) != sums.get(i).copied()).collect();
    if others.iter().all(|i| *i >= first) {
        return Ok(Fit::Code(others.len()));
    }
    let off: Vec<usize> = holds().filter(|(at, sum)| code.get(at.clone()).is_none_or(|b| sum_of(b) != *sum)).map(|h| h.0.start).collect();
    match off.first() {
        None => Ok(Fit::Holds(others.len())),
        Some(first) => Err(Misfit { places: off.len(), first: *first }),
    }
}
/// What a program (its file's bytes) is to the port, for whoever loads it: its identity, and whether it can be played. None: it can't be read.
pub fn fits(program: &[u8]) -> Option<(String, Result<Fit, Misfit>)> {
    let m = sce_elf::Module::parse(program.to_vec()).ok()?;
    let id = m.identity()?;
    let f = fit(&id, m.code()?);
    Some((id, f))
}
/// Which release lies in these folders (`find`), for the log: its number, and whose it is.
pub fn release(folders: &[PathBuf]) -> String {
    let t = folders.first().map(|d| title(d)).unwrap_or_default();
    let whose = RELEASES.iter().find(|r| r.0 == t.id).map_or("a release of no number the port knows", |r| r.1);
    format!("{} ({whose}) {}", if t.id.is_empty() { "?" } else { &t.id }, t.version)
}

/// A file that only copies with that language have: packages of its texts and voices, archives of its voices. The language, by the game's name for it.
fn language(path: &str) -> Option<&str> {
    let name = path.rsplit('/').next()?;
    if let Some(l) = name.strip_prefix("lang_") {
        return l.split('_').next();
    }
    let l = name.strip_suffix(".psarc")?;
    (!l.starts_with("music_")).then(|| l.split('_').next()).flatten()
}
/// The languages in the player's folders, by the game's names for them, as the names of the packages with their texts have them.
pub fn languages(folders: &[PathBuf]) -> Vec<String> {
    let mut l: Vec<String> = Vec::new();
    for d in folders.iter().map(|f| f.join("art/cache")) {
        for name in std::fs::read_dir(d).into_iter().flatten().flatten().filter_map(|e| e.file_name().into_string().ok()) {
            if let Some(x) = name.to_lowercase().strip_prefix("lang_").and_then(|n| n.strip_suffix("_text.xpps"))
                && !l.iter().any(|y| y == x)
            {
                l.push(x.into());
            }
        }
    }
    l.sort();
    l
}
/// How long a file should be by what stands in it: a package says it in its head (where its data begins and how long that is), an archive by where its last piece ends. None: it doesn't say.
fn long(path: &Path) -> Option<u64> {
    let mut h = [0u8; 48];
    let mut f = std::fs::File::open(path).ok()?;
    f.read_exact(&mut h).ok()?;
    let n = |i: usize| u32::from_le_bytes(h[i * 4..i * 4 + 4].try_into().unwrap()) as u64;
    if &h[..4] == b"KCAP" {
        // (One without data, for a street with nothing on it, ends behind its list of parts.)
        return Some(if n(11) == 0 { n(6) + n(7) } else { n(10) + n(11) });
    }
    if &h[..4] != b"PSAR" {
        return None;
    }
    // (The table: how long it is, what an entry takes, how many there are, how large a block is unpacked; then the entries, then two bytes for each block's length, 0 for a whole one.)
    let big = |b: &[u8]| b.iter().fold(0u64, |v, b| v << 8 | *b as u64);
    let [table, each, count, block] = [12, 16, 20, 24].map(|i| big(&h[i..i + 4]) as usize);
    if each != 30 || block != 0x1_0000 || table > 1 << 28 || 32 + count.checked_mul(each)? > table {
        return None;
    }
    let mut t = vec![0u8; table];
    f.seek(SeekFrom::Start(0)).ok()?;
    f.read_exact(&mut t).ok()?;
    let (entries, blocks) = t[32..].split_at(count * each);
    let end = |e: &[u8]| {
        let (first, size, at) = (big(&e[16..20]) as usize, big(&e[20..25]), big(&e[25..30]));
        let all = size.div_ceil(block as u64) as usize;
        let l = blocks.get(first * 2..(first + all) * 2)?;
        // (A block that packing made no shorter is as long as it is unpacked: the last one as long as what is left.)
        let long = |(i, b): (usize, &[u8])| match big(b) { 0 => (size - i as u64 * block as u64).min(block as u64), n => n };
        Some(at + l.chunks_exact(2).enumerate().map(long).sum::<u64>())
    };
    entries.chunks_exact(each).map(end).try_fold(0, |m, e| Some(m.max(e?)))
}
/// Files by their paths in small letters: where each is and how long.
type There = HashMap<String, (PathBuf, u64)>;
/// The packages with a language's texts: without any there are no words in the game.
const TEXTS: (&str, &str) = ("art/cache/lang_", "_text.xpps");
const ENGLISH: &str = "art/cache/lang_english_text.xpps";
/// What is missing of the American release, what isn't as long as it should be, and files it doesn't have.
fn by_the_list(there: &There) -> (Vec<String>, Vec<String>, There) {
    let all: Vec<(File, String)> = files().map(|f| (f.path.to_lowercase(), f)).map(|(n, f)| (f, n)).collect();
    // (A language of which nothing is there was left out, and the others play without it. One of which something is there has to be whole.)
    let spoken: HashSet<&str> = all.iter().filter(|x| there.contains_key(&x.1)).filter_map(|x| language(x.0.path)).collect();
    let mut missing: Vec<String> = all.iter().filter(|x| !there.contains_key(&x.1) && language(x.0.path).is_none_or(|l| spoken.contains(l))).map(|x| x.0.path.into()).collect();
    if !there.keys().any(|n| n.starts_with(TEXTS.0) && n.ends_with(TEXTS.1)) && !missing.iter().any(|m| m == ENGLISH) {
        missing.push(ENGLISH.into());
    }
    let bad = all.iter().filter(|x| there.get(&x.1).is_some_and(|t| t.1 != x.0.bytes)).map(|x| x.0.path.into()).collect();
    let known: HashSet<&str> = all.iter().map(|x| &x.1[..]).collect();
    (missing, bad, there.iter().filter(|x| !known.contains(&x.0[..])).map(|x| (x.0.clone(), x.1.clone())).collect())
}
/// What is missing of another release. It has languages and a first logo of its own, and whether all else is the same nobody here has seen: a copy that is right must never be called wrong. So what belongs
/// together has to be there. Only where many of the American one's files aren't there, it can't be whole, and those are named.
fn by_itself(there: &There) -> Vec<String> {
    const MANY: usize = 30;
    let common = |f: &File| language(f.path).is_none() && !f.path.ends_with("/splash_america.bsf");
    let missing: Vec<String> = files().filter(|f| common(f) && !there.contains_key(&f.path.to_lowercase())).map(|f| f.path.into()).collect();
    if missing.len() < MANY { lacks(there) } else { missing }
}
/// What a copy must have to be whole, as far as it can be told without a list: what the game begins with, and one of each pair whose other one is there.
fn lacks(there: &There) -> Vec<String> {
    let mut l: Vec<String> = ["art/cache/all_shaders.xpps", "art/cache/world_title.xpps", "art/cache/psarc/music_a.psarc", "art/cache/psarc/music_b.psarc"].map(str::to_string).into();
    for p in there.keys() {
        // (Its finest pictures lie apart from a package; the archives of sounds come in two halves; the update's stand beside the game's.)
        l.extend(p.strip_suffix(".hires.xpps").map(|n| format!("{n}.xpps")));
        if p.ends_with(".psarc") {
            l.extend([("_a.psarc", "_b.psarc"), ("_b.psarc", "_a.psarc"), ("_a_p.psarc", "_a.psarc"), ("_b_p.psarc", "_b.psarc")].iter().filter_map(|(a, b)| Some(format!("{}{b}", p.strip_suffix(a)?))));
        }
    }
    if !there.keys().any(|n| n.starts_with(TEXTS.0) && n.ends_with(TEXTS.1)) {
        l.push(ENGLISH.into());
    }
    l.retain(|p| !there.contains_key(p));
    l.sort();
    l.dedup();
    l
}

/// Every file under a folder's `art`, by its path in small letters: where it is and how long.
fn there(folders: &[PathBuf]) -> There {
    fn into(at: &Path, way: &str, l: &mut There, deep: u32) {
        for e in std::fs::read_dir(at).into_iter().flatten().flatten() {
            let way = format!("{way}/{}", e.file_name().to_string_lossy().to_lowercase());
            match e.metadata() {
                Ok(m) if m.is_dir() && deep < 6 => into(&e.path(), &way, l, deep + 1),
                Ok(m) if m.is_file() => {
                    // (The update's come first and count.)
                    l.entry(way).or_insert((e.path(), m.len()));
                }
                _ => {}
            }
        }
    }
    let mut l = HashMap::new();
    for f in folders {
        for d in std::fs::read_dir(f).into_iter().flatten().flatten().filter(|d| d.file_name().eq_ignore_ascii_case("art")) {
            into(&d.path(), "art", &mut l, 0);
        }
    }
    l
}

/// How far `check` is: files looked at, or bytes read, of so many; false ends it.
pub type Told<'a> = &'a (dyn Fn(u64, u64) -> bool + Sync);

/// Looks at the game in the folder the player chose, and says what is wrong with it (nothing: it can be played). Quick: which it is, whether its program is one the port knows,
/// whether every file is there and as long as it should be. With `whole` every file is read and compared too. None: it was ended before it was through.
pub fn check(dir: &Path, whole: bool, told: Told) -> Option<Vec<Wrong>> {
    if dir.as_os_str().is_empty() {
        return Some(vec![Wrong { code: exit::NO_GAME, says: say("Choose the folder that holds the game and its update.").into(), files: Vec::new() }]);
    }
    let folders = find(dir);
    let Some(first) = folders.first() else {
        return Some(vec![Wrong { code: exit::NO_GAME, says: say("The game isn't in this folder.").into(), files: Vec::new() }]);
    };
    let t = title(first);
    let program = program(&first.join("eboot.bin"));
    // (Its program tells for sure which it is; what the folder says of itself may be missing.)
    let name = Path::new(first.file_name().unwrap_or_default()).join("eboot.bin").display().to_string();
    let known = RELEASES.iter().any(|r| r.0 == t.id);
    let another = known && t.id != TITLE_ID;
    let wrong = |code, says: String| Wrong { code, says, files: Vec::new() };
    // Another game, or without its update: what its files are then says nothing.
    let without = match &program {
        Ok(Program::Fits) => None,
        _ if !t.id.is_empty() && !known => Some(fill("This is {}. The port needs inFAMOUS First Light.", &[&format!("{} {}", t.name, t.id).trim()])),
        p if *p == Ok(Program::WithoutUpdate) || folders.len() == 1 && t.version == "1.00" => {
            Some(fill("Update {} is missing. Put it in a folder named {}.", &[VERSION, &format!("{}-patch", if known { &t.id } else { TITLE_ID })]))
        }
        _ if !t.version.is_empty() && t.version != VERSION => Some(fill("The update is version {}. The port needs {}.", &[&t.version, VERSION])),
        _ => None,
    };
    if let Some(says) = without {
        return Some(vec![wrong(exit::GAME_VERSION, says)]);
    }
    let mut l = Vec::new();
    match &program {
        Ok(Program::Other) if another => l.push(wrong(exit::OTHER_PROGRAM, say(exit::says(exit::OTHER_PROGRAM as u32)).into())),
        Ok(Program::Other) => l.push(wrong(exit::GAME_UNUSABLE, fill("{} was changed. The port needs the original file.", &[&name]))),
        Ok(_) => {}
        Err(Unusable::Encrypted) => l.push(wrong(exit::GAME_UNUSABLE, fill("{} is still encrypted. The port needs decrypted files.", &[&name]))),
        Err(Unusable::Damaged) => l.push(wrong(exit::GAME_UNUSABLE, fill("{} is damaged.", &[&name]))),
        Err(Unusable::Missing) => l.push(wrong(exit::GAME_UNUSABLE, fill("{} is missing.", &[&name]))),
    }
    let there = there(&folders);
    let (missing, mut bad, by_themselves) = if another { (by_itself(&there), Vec::new(), there.clone()) } else { by_the_list(&there) };
    bad.extend(short(&by_themselves, &|n, of| whole || told(n, of))?);
    if whole {
        bad.extend(read(&there, !another, told)?);
    }
    bad.sort();
    bad.dedup();
    for (files, one, more) in [(missing, "{} is missing.", "{} files are missing."), (bad, "{} is damaged.", "{} files are damaged.")] {
        match &files[..] {
            [] => {}
            [f] => l.push(wrong(exit::GAME_UNUSABLE, fill(one, &[f]))),
            _ => l.push(Wrong { code: exit::GAME_UNUSABLE, says: fill(more, &[&files.len().to_string()]), files }),
        }
    }
    Some(l)
}
/// Those that aren't as long as they say themselves. (By several at a time: right after the PC's start each of the thousand has to come from the disk, and one after the other that took seven seconds.)
fn short(there: &There, told: Told) -> Option<Vec<String>> {
    let all: Vec<(&String, &(PathBuf, u64))> = there.iter().collect();
    let (next, stop, bad) = (AtomicUsize::new(0), AtomicBool::new(false), Mutex::new(Vec::new()));
    std::thread::scope(|s| {
        for _ in 0..8 {
            s.spawn(|| {
                while let Some((name, (path, n))) = all.get(next.fetch_add(1, Relaxed)) {
                    if *n == 0 || long(path).is_some_and(|l| l != *n) {
                        bad.lock().unwrap().push(name.to_string());
                    }
                    if !told(next.load(Relaxed).min(all.len()) as u64, all.len() as u64) {
                        stop.store(true, Relaxed);
                    }
                    if stop.load(Relaxed) {
                        return;
                    }
                }
            });
        }
    });
    (!stop.load(Relaxed)).then(|| bad.into_inner().unwrap())
}
/// Reads every file whole: those that can't be read, and, by the list, those that aren't what they should be. None: it was ended.
fn read(there: &There, by_the_list: bool, told: Told) -> Option<Vec<String>> {
    let sums: HashMap<String, File> = files().filter(|_| by_the_list).map(|f| (f.path.to_lowercase(), f)).collect();
    let all: Vec<(&String, &(PathBuf, u64))> = there.iter().collect();
    let of: u64 = all.iter().map(|x| x.1.1).sum();
    let (next, done, stop, bad) = (AtomicUsize::new(0), AtomicU64::new(0), AtomicBool::new(false), Mutex::new(Vec::new()));
    // (Two at a time: a quick disk has more to give than one, a slow one isn't sent to and fro much.)
    std::thread::scope(|s| {
        for _ in 0..2 {
            s.spawn(|| {
                let mut b = vec![0u8; 4 << 20];
                while let Some((name, (path, long))) = all.get(next.fetch_add(1, Relaxed)) {
                    let known = sums.get(&name[..]);
                    let (mut got, mut sum) = (0, Sha256::new());
                    let r = std::fs::File::open(path).and_then(|mut file| {
                        loop {
                            let n = file.read(&mut b)?;
                            if n == 0 || stop.load(Relaxed) {
                                return Ok(());
                            }
                            got += n as u64;
                            if known.is_some() {
                                sum.update(&b[..n]);
                            }
                            if !told((done.fetch_add(n as u64, Relaxed) + n as u64).min(of), of) {
                                stop.store(true, Relaxed);
                            }
                        }
                    });
                    if stop.load(Relaxed) {
                        return;
                    }
                    let other = known.is_some_and(|f| sum.finalize().iter().take(16).map(|b| format!("{b:02x}")).collect::<String>() != f.sum);
                    if r.is_err() || got != *long || other {
                        bad.lock().unwrap().push(known.map_or(name.to_string(), |f| f.path.into()));
                    }
                }
            });
        }
    });
    (!stop.load(Relaxed)).then(|| bad.into_inner().unwrap())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sfo(entries: &[(&str, &str)]) -> Vec<u8> {
        let (mut names, mut values, mut table) = (Vec::new(), Vec::new(), Vec::new());
        for (k, v) in entries {
            table.extend((names.len() as u16).to_le_bytes());
            table.extend(0x0204u16.to_le_bytes());
            [v.len() as u32 + 1, 64, values.len() as u32].iter().for_each(|n| table.extend(n.to_le_bytes()));
            names.extend(k.bytes().chain([0]));
            values.extend(v.bytes().chain(std::iter::repeat_n(0, 64 - v.len())));
        }
        let from = 20 + table.len() as u32;
        let mut f = b"\0PSF\x01\x01\0\0".to_vec();
        [from, from + names.len() as u32, entries.len() as u32].iter().for_each(|n| f.extend(n.to_le_bytes()));
        f.extend(table.into_iter().chain(names).chain(values));
        f
    }
    fn folder(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("ifl-game-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }
    /// A package that says it is so long.
    fn package(long: u32) -> Vec<u8> {
        b"KCAP".iter().copied().chain([0; 36]).chain(16u32.to_le_bytes()).chain((long - 16).to_le_bytes()).chain([0; 16]).collect()
    }
    /// An archive with one file of 70,000 bytes in two blocks, the second as long as it is, so many bytes short.
    fn archive(short: usize) -> Vec<u8> {
        let table = 32 + 30 + 4;
        let mut b = b"PSAR\0\x01\0\x04zlib".to_vec();
        [table as u32, 30, 1, 0x1_0000, 0].iter().for_each(|n| b.extend(n.to_be_bytes()));
        b.extend([0; 16]);
        b.extend(0u32.to_be_bytes());
        b.extend(&70_000u64.to_be_bytes()[3..]);
        b.extend(&(table as u64).to_be_bytes()[3..]);
        b.extend([1000u16.to_be_bytes(), [0; 2]].concat());
        b.resize(table + 1000 + (70_000 - 0x1_0000) - short, 7);
        b
    }
    fn dump(at: &Path, id: &str, version: &str, kind: &str) {
        std::fs::create_dir_all(at.join("sce_sys")).unwrap();
        std::fs::write(at.join("eboot.bin"), "nothing").unwrap();
        std::fs::write(at.join("sce_sys/param.sfo"), sfo(&[("APP_VER", version), ("CATEGORY", kind), ("TITLE", "A Game"), ("TITLE_ID", id)])).unwrap();
    }

    #[test]
    fn the_game_is_found_from_every_side_the_update_first() {
        let d = folder("find");
        // (Names that say nothing or the wrong thing: what the folders say of themselves counts.)
        let (game, update) = (d.join("dumps/CUSA00575-app0"), d.join("dumps/CUSA00575-patch0"));
        dump(&game, TITLE_ID, "01.00", "gd");
        dump(&update, TITLE_ID, "01.04", "gp");
        dump(&d.join("dumps/CUSA00001"), "CUSA00001", "01.00", "gd");
        let both = vec![update.clone(), game.clone()];
        for from in [d.clone(), d.join("dumps"), game.clone(), update.clone(), game.join("eboot.bin")] {
            assert_eq!(find(&from), both, "{}", from.display());
        }
        // Another game alone, and none at all.
        assert_eq!(find(&d.join("dumps/CUSA00001")), [d.join("dumps/CUSA00001")]);
        assert_eq!(find(&d.join("nothing")), Vec::<PathBuf>::new());
        // By their names alone.
        for p in [&game, &update] {
            std::fs::remove_file(p.join("sce_sys/param.sfo")).unwrap();
        }
        assert_eq!(find(&d.join("dumps"))[0], update);
        std::fs::remove_dir_all(&d).unwrap();
    }
    #[test]
    fn the_lists_are_whole() {
        let l: Vec<File> = files().collect();
        assert_eq!(l.len(), FILES.lines().count());
        assert!(l.len() > 600 && l.iter().all(|f| f.bytes > 0 && f.sum.len() == 32 && f.path.starts_with("art/")));
        let languages: std::collections::BTreeSet<&str> = l.iter().filter_map(|f| language(f.path)).collect();
        assert_eq!(languages.into_iter().collect::<Vec<_>>(), ["brazilian", "english", "french", "latino"]);
        let h: Vec<_> = holds().collect();
        assert_eq!(h.len(), HOLDS.lines().count());
        // (No list of the game's functions: those the port has to do with, one in eighty.)
        assert!((400..2000).contains(&h.len()) && h.iter().all(|x| x.1.len() == 16 && !x.0.is_empty()) && h.windows(2).all(|w| w[0].0.end <= w[1].0.start));
        assert!(is_held(h[0].0.start as u32) && is_held(h[0].0.end as u32 - 1) && !is_held(0));
        let c: Vec<&str> = CODE.lines().collect();
        let code: usize = c[0].parse().unwrap();
        assert!(code > 100 && code < c.len() - 1 && c[1..].iter().all(|s| s.len() == 16));
        // (Code of nobody's: nothing of it is the game's.)
        assert_eq!(fit("", &vec![1u8; (c.len() - 1) * PIECE]), Err(Misfit { places: h.len(), first: h[0].0.start }));
        assert_eq!(fit("", &[]), Err(Misfit { places: h.len(), first: h[0].0.start }));
    }
    #[test]
    fn what_is_missing_is_named() {
        let whole: There = files().map(|f| (f.path.to_lowercase(), (PathBuf::new(), f.bytes))).collect();
        let (missing, bad, others) = by_the_list(&whole);
        assert_eq!((missing.len(), bad.len(), others.len()), (0, 0, 0));
        // One is gone, one is too short, one nobody knows; a language was left out, of another a part is gone.
        let mut there = whole.clone();
        there.remove("art/cache/world_title.xpps").unwrap();
        there.get_mut("art/cache/all_shaders.xpps").unwrap().1 -= 1;
        there.insert("art/cache/more.xpps".into(), (PathBuf::new(), 1));
        there.retain(|n, _| language(n) != Some("french"));
        let part = files().find(|f| language(f.path) == Some("latino")).unwrap().path;
        there.remove(&part.to_lowercase()).unwrap();
        let (mut missing, bad, others) = by_the_list(&there);
        missing.sort();
        let mut l = vec![part, "art/cache/world_title.xpps"];
        l.sort();
        assert_eq!((missing, bad), (l.iter().map(|p| p.to_string()).collect(), vec!["art/cache/all_shaders.xpps".to_string()]));
        assert_eq!(others.into_keys().collect::<Vec<_>>(), ["art/cache/more.xpps"]);
        there.retain(|n, _| language(n).is_none());
        assert!(by_the_list(&there).0.contains(&ENGLISH.to_string()));
        // Another release without some files of this one's may be right; one without many isn't whole.
        let names: Vec<String> = files().filter(|f| f.path.ends_with(".hires.xpps")).map(|f| f.path.to_lowercase()).collect();
        assert!(names.len() > 40);
        let less = |n: usize| {
            let mut l = whole.clone();
            l.retain(|p, _| !names[..n].contains(p) && !matches!(language(p), Some("french" | "latino")));
            by_itself(&l)
        };
        assert_eq!((less(5), less(40).len()), (vec![], 40));
    }
    #[test]
    fn what_is_wrong_is_said() {
        let d = folder("says");
        let of = |d: &Path| check(d, false, &|_, _| true).unwrap();
        assert_eq!((code(&of(&d)), of(&d).len()), (exit::NO_GAME, 1));
        assert_eq!(lines(&of(Path::new(""))), ["Choose the folder that holds the game and its update."]);
        dump(&d.join("a"), "CUSA00001", "01.00", "gd");
        let l = of(&d);
        assert_eq!((code(&l), &lines(&l)[..]), (exit::GAME_VERSION, &["This is A Game CUSA00001. The port needs inFAMOUS First Light.".to_string()][..]));
        std::fs::remove_dir_all(d.join("a")).unwrap();
        // This one, without its update: that alone is said.
        dump(&d.join("b"), TITLE_ID, "01.00", "gd");
        assert_eq!(lines(&of(&d)), ["Update 1.04 is missing. Put it in a folder named CUSA00575-patch."]);
        // With it, a program that is none, a file too short, the others missing.
        dump(&d.join("b-patch"), TITLE_ID, "01.04", "gp");
        let p = d.join("b/art/cache/world_title.xpps");
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, "short").unwrap();
        let l = of(&d);
        let name = Path::new("b-patch").join("eboot.bin");
        let gone = files().filter(|f| language(f.path).is_none()).count();
        assert_eq!(lines(&l), [format!("{} is damaged.", name.display()), format!("{gone} files are missing."), "art/cache/world_title.xpps is damaged.".into()]);
        assert!(l[1].files.len() == gone && l[1].files.contains(&ENGLISH.to_string()) && l[2].files.is_empty());
        std::fs::remove_dir_all(&d).unwrap();
    }
    /// Another release: found as the first is, asked for its own update, its languages its own, its files held against what they say themselves.
    #[test]
    fn other_releases_are_known() {
        let d = folder("releases");
        let (game, update) = (d.join("game"), d.join("update"));
        dump(&game, "CUSA00897", "01.00", "gd");
        dump(&d.join("other"), "CUSA00004", "01.00", "gd");
        let of = |d: &Path| check(d, false, &|_, _| true).unwrap();
        assert_eq!(lines(&of(&d)), ["Update 1.04 is missing. Put it in a folder named CUSA00897-patch."]);
        dump(&update, "CUSA00897", "01.04", "gp");
        assert_eq!((find(&d), release(&find(&d))), (vec![update.clone(), game.clone()], "CUSA00897 (Europe) 1.04".to_string()));
        // (A package as long as it says; one that isn't, and an archive; a language only this release has.)
        let put = |n: &str, b: &[u8]| {
            let p = update.join("art/cache").join(n);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, b).unwrap();
        };
        put("lang_german_text.xpps", &package(64));
        put("more.xpps", &package(70));
        put("psarc/german_a.psarc", &archive(0));
        put("psarc/german_b.psarc", &archive(3));
        assert_eq!(languages(&find(&d)), ["german"]);
        let l = of(&d);
        assert_eq!(l.last().map(|w| w.files.clone()), Some(vec!["art/cache/more.xpps".to_string(), "art/cache/psarc/german_b.psarc".into()]));
        assert!(!l.iter().flat_map(|w| &w.files).any(|t| t.contains("lang_") || t.contains("splash_")), "{l:?}");
        assert_eq!(untested(&d), Some("CUSA00897 is untested but should work.".to_string()));
        // Both releases there: the one with its update.
        dump(&d.join("american"), TITLE_ID, "01.00", "gd");
        assert_eq!(find(&d), [update, game]);
        std::fs::remove_dir_all(&d).unwrap();
    }
    /// (`cargo test -p config -- --ignored owners`, with IFL_GAME: a real program, and what is made of it when something in it is another way.)
    #[test]
    #[ignore]
    fn owners_program() {
        let f = find(Path::new(&std::env::var("IFL_GAME").unwrap()))[0].join("eboot.bin");
        let b = std::fs::read(f).unwrap();
        assert_eq!(fits(&b), Some((PROGRAM.to_string(), Ok(Fit::Same))));
        let m = sce_elf::Module::parse(b).unwrap();
        let known = m.code().unwrap();
        let with = |at: usize| {
            let mut c = known.to_vec();
            c[at] ^= 1;
            let t = std::time::Instant::now();
            let r = fit("another", &c);
            println!("{at:#x}: {r:?} in {:.0} ms", t.elapsed().as_secs_f64() * 1e3);
            r
        };
        assert_eq!(fit("another", known), Ok(Fit::Code(0)));
        let constants: usize = CODE.lines().next().unwrap().parse::<usize>().unwrap() * PIECE;
        assert_eq!(with(constants + 5), Ok(Fit::Code(1)));
        let h: Vec<_> = holds().collect();
        let free = h.windows(2).find(|w| w[1].0.start - w[0].0.end > 100).unwrap()[0].0.end + 50;
        assert_eq!(with(free), Ok(Fit::Holds(1)));
        for x in [&h[0], &h[h.len() / 2], &h[h.len() - 1]] {
            assert_eq!(with(x.0.end - 1), Err(Misfit { places: 1, first: x.0.start }));
        }
        // All of it from somewhere on lies 16 bytes further: everything behind that is told.
        let mut c = known.to_vec();
        c.splice(h[100].0.end..h[100].0.end, [0xCC; 16]);
        assert_eq!(fit("another", &c).map_err(|e| (e.first, e.places > 400)), Err((h[101].0.start, true)));
    }
    /// (`cargo test -p config -- --ignored owners`, with IFL_GAME: the whole check of a real copy.)
    #[test]
    #[ignore]
    fn owners_copy() {
        let d = PathBuf::from(std::env::var("IFL_GAME").unwrap());
        for whole in [false, true] {
            let t = std::time::Instant::now();
            let l = check(&d, whole, &|_, _| true).unwrap();
            println!("{} in {:.0} ms: {}", code(&l), t.elapsed().as_secs_f64() * 1e3, lines(&l).join(" "));
            assert_eq!(l, []);
        }
    }
}
