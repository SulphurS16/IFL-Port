//! The player's copy of the game: where it lies, whether it is all there, decrypted, the version the port is for, and undamaged. What is wrong is said in short
//! plain lines. The port changes nothing in it and copies nothing from it.
//!
//! (After another port of the author's, `crates/config/src/game.rs`.)

use crate::exit;
use crate::texts::{fill, say};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::Read;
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

/// Something that is wrong with the player's copy, in a short line; and the exit code that says the same.
#[derive(Clone, Debug, PartialEq)]
pub struct Wrong {
    pub code: u8,
    pub says: String,
}
/// The exit code for all of it: that of the first thing.
pub fn code(l: &[Wrong]) -> u8 {
    l.first().map_or(exit::FINE, |w| w.code)
}
/// In plain lines: what is wrong, or that nothing is.
pub fn lines(l: &[Wrong]) -> Vec<String> {
    if l.is_empty() { vec![say("The game's files are fine.").into()] } else { l.iter().map(|w| w.says.clone()).collect() }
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
/// What the game's program is to the port.
#[derive(Clone, Debug, PartialEq)]
enum Program {
    /// The one it knows; or the same code with other constants in so many pieces: every place the port goes by is where it was.
    Fits(usize),
    WithoutUpdate,
    /// Another one, by the first digits of its identity.
    Other(String),
}
/// The game's program: what it is, or why it can't be used.
fn program(path: &Path) -> Result<Program, Unusable> {
    let bytes = std::fs::read(path).map_err(|_| Unusable::Missing)?;
    // (Told apart by the words of the reader: a sealed one, or one that isn't whole or no program at all.)
    let m = sce_elf::Module::parse(bytes).map_err(|e| if e.0.contains("encrypted") { Unusable::Encrypted } else { Unusable::Damaged })?;
    let id = m.identity().ok_or(Unusable::Damaged)?;
    Ok(match &id[..] {
        PROGRAM => Program::Fits(0),
        WITHOUT_UPDATE => Program::WithoutUpdate,
        _ => m.code().and_then(same_code).map_or_else(|| Program::Other(id[..16].into()), Program::Fits),
    })
}
/// The sum a piece of code goes by in `CODE`.
pub fn sum_of(piece: &[u8]) -> String {
    Sha256::digest(piece).iter().take(8).map(|b| format!("{b:02x}")).collect()
}
/// Whether this is the known program's code, byte for byte; then in how many of its pieces of constants something is another way. None: it isn't.
fn same_code(code: &[u8]) -> Option<usize> {
    let mut l = CODE.lines();
    let holds: usize = l.next()?.parse().ok()?;
    let sums: Vec<&str> = l.collect();
    let here: Vec<&[u8]> = code.chunks(PIECE).collect();
    let differ: Vec<usize> = (here.len() == sums.len()).then(|| (0..sums.len()).filter(|i| sum_of(here[*i]) != sums[*i]).collect())?;
    differ.iter().all(|i| *i >= holds).then_some(differ.len())
}
/// The identity of a program the port can run (its file's bytes): the known one's, or its own where the code is the same.
pub fn fits(program: &[u8]) -> Option<String> {
    let m = sce_elf::Module::parse(program.to_vec()).ok()?;
    let id = m.identity()?;
    (id == PROGRAM || m.code().and_then(same_code).is_some()).then_some(id)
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
/// How long a file should be by what stands in it, for copies the port has no list of: a package says it in its head (where its data begins and how long that is). None: it doesn't say.
fn long(path: &Path) -> Option<u64> {
    let mut h = [0u8; 48];
    std::fs::File::open(path).ok()?.read_exact(&mut h).ok()?;
    let n = |i: usize| u32::from_le_bytes(h[i * 4..i * 4 + 4].try_into().unwrap()) as u64;
    (&h[..4] == b"KCAP").then(|| n(10) + n(11))
}

/// Every file under a folder's `art`, by its path in small letters: where it is and how long.
fn there(folders: &[PathBuf]) -> HashMap<String, (PathBuf, u64)> {
    fn into(at: &Path, way: &str, l: &mut HashMap<String, (PathBuf, u64)>, deep: u32) {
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

/// How far `check` is: bytes read of so many; false ends it.
pub type Told<'a> = &'a (dyn Fn(u64, u64) -> bool + Sync);

/// Looks at the game in the folder the player chose, and says what is wrong with it (nothing: it can be played). Quick: which it is, whether its program is the right
/// one, whether every file is there and as long as it should be. With `whole` every file is read and compared; None then: that was ended before it was through.
pub fn check(dir: &Path, whole: Option<Told>) -> Option<Vec<Wrong>> {
    if dir.as_os_str().is_empty() {
        return Some(vec![Wrong { code: exit::NO_GAME, says: say("Choose the folder that holds the game and its update.").into() }]);
    }
    let folders = find(dir);
    let Some(first) = folders.first() else {
        return Some(vec![Wrong { code: exit::NO_GAME, says: say("The game isn't in this folder.").into() }]);
    };
    let t = title(first);
    let program = program(&first.join("eboot.bin"));
    let mut l = Vec::new();
    let mut wrong = |code, says: String| l.push(Wrong { code, says });
    // (Its program tells for sure which it is; what the folder says of itself may be missing.)
    let name = Path::new(first.file_name().unwrap_or_default()).join("eboot.bin").display().to_string();
    let known = RELEASES.iter().any(|r| r.0 == t.id);
    let missing = || fill("The update {} is missing. It goes in a folder named {}.", &[VERSION, &format!("{}-patch", if known { &t.id } else { TITLE_ID })]);
    match &program {
        Ok(Program::Fits(_)) => {}
        _ if !t.id.is_empty() && !known => wrong(exit::GAME_VERSION, fill("It holds {}. The port needs inFAMOUS First Light.", &[&format!("{} {}", t.name, t.id).trim()])),
        Ok(Program::WithoutUpdate) => wrong(exit::GAME_VERSION, missing()),
        _ if folders.len() == 1 && t.version == "1.00" => wrong(exit::GAME_VERSION, missing()),
        _ if !t.version.is_empty() && t.version != VERSION => wrong(exit::GAME_VERSION, fill("The update is version {}. The port needs {}.", &[&t.version, VERSION])),
        // (Another release with a program of its own: the port can't know its places. Its number tells which.)
        Ok(Program::Other(id)) if known && t.id != TITLE_ID => wrong(exit::GAME_VERSION, fill("This release has a program the port doesn't know. Please report it as {}.", &[id])),
        Ok(Program::Other(_)) => wrong(exit::GAME_UNUSABLE, fill("{} was changed. The port needs the original file.", &[&name])),
        Err(Unusable::Encrypted) => wrong(exit::GAME_UNUSABLE, fill("{} is still encrypted. The port needs decrypted files.", &[&name])),
        Err(Unusable::Damaged) => wrong(exit::GAME_UNUSABLE, fill("{} is damaged.", &[&name])),
        Err(Unusable::Missing) => wrong(exit::GAME_UNUSABLE, fill("{} is missing.", &[&name])),
    }
    let there = there(&folders);
    let mut all: Vec<(File, Option<(PathBuf, u64)>)> = files().map(|f| { let t = there.get(f.path).or_else(|| there.get(&f.path.to_lowercase())).cloned(); (f, t) }).collect();
    // (Another release has other languages and another first logo, and what else it has its own way nobody has seen: a file of another length is held against what it says itself.)
    let (another, mut torn, mut mute) = (known && t.id != TITLE_ID, Vec::new(), false);
    if another {
        all.retain(|x| language(x.0.path).is_none() && !x.0.path.ends_with("/splash_america.bsf"));
        let whole = |path: &Path, n: u64| n > 0 && long(path).is_none_or(|l| l == n);
        torn = there.iter().filter(|(_, (path, n))| !whole(path, *n)).map(|x| x.0.clone()).collect();
        torn.sort();
        all.retain(|x| x.1.as_ref().is_none_or(|t| t.1 == x.0.bytes));
        mute = languages(&folders).is_empty();
    }
    let damaged = match whole {
        Some(told) => read(&all, told)?,
        None => Vec::new(),
    };
    let missing: Vec<&str> = all.iter().filter(|x| x.1.is_none()).map(|x| x.0.path).chain(mute.then_some("art/cache/lang_english_text.xpps")).collect();
    let bad = all.iter().filter(|x| x.1.as_ref().is_some_and(|t| t.1 != x.0.bytes) || !another && damaged.contains(&x.0.path)).map(|x| x.0.path);
    let bad: Vec<&str> = bad.chain(torn.iter().map(|t| &t[..])).collect();
    for (l, one, more) in [(missing, "{} is missing.", "{} files are missing. The first is {}."), (bad, "{} is damaged.", "{} files are damaged. The first is {}.")] {
        match l[..] {
            [] => {}
            [f] => wrong(exit::GAME_UNUSABLE, fill(one, &[f])),
            [f, ..] => wrong(exit::GAME_UNUSABLE, fill(more, &[&l.len().to_string(), f])),
        }
    }
    Some(l)
}
/// Reads every file whole: those that aren't what they should be. None: it was ended.
fn read(all: &[(File, Option<(PathBuf, u64)>)], told: Told) -> Option<Vec<&'static str>> {
    let of: u64 = all.iter().filter(|x| x.1.is_some()).map(|x| x.0.bytes).sum();
    let (next, done, stop, bad) = (AtomicUsize::new(0), AtomicU64::new(0), AtomicBool::new(false), Mutex::new(Vec::new()));
    // (Two at a time: a quick disk has more to give than one, a slow one isn't sent to and fro much.)
    std::thread::scope(|s| {
        for _ in 0..2 {
            s.spawn(|| {
                let mut b = vec![0u8; 4 << 20];
                while let Some((f, t)) = all.get(next.fetch_add(1, Relaxed)) {
                    let Some((path, _)) = t else { continue };
                    let mut h = Sha256::new();
                    let r = std::fs::File::open(path).and_then(|mut file| {
                        loop {
                            let n = file.read(&mut b)?;
                            if n == 0 || stop.load(Relaxed) {
                                return Ok(());
                            }
                            h.update(&b[..n]);
                            if !told((done.fetch_add(n as u64, Relaxed) + n as u64).min(of), of) {
                                stop.store(true, Relaxed);
                            }
                        }
                    });
                    if stop.load(Relaxed) {
                        return;
                    }
                    let sum: String = h.finalize().iter().take(16).map(|b| format!("{b:02x}")).collect();
                    if r.is_err() || sum != f.sum {
                        bad.lock().unwrap().push(f.path);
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
    fn dump(at: &Path, id: &str, version: &str, kind: &str) {
        std::fs::create_dir_all(at.join("sce_sys")).unwrap();
        std::fs::write(at.join("eboot.bin"), "nothing").unwrap();
        std::fs::write(at.join("sce_sys/param.sfo"), sfo(&[("APP_VER", version), ("CATEGORY", kind), ("TITLE", "A Game"), ("TITLE_ID", id)])).unwrap();
    }

    #[test]
    fn the_list_is_whole() {
        let l: Vec<File> = files().collect();
        assert_eq!(l.len(), FILES.lines().count());
        assert!(l.len() > 600 && l.iter().all(|f| f.bytes > 0 && f.sum.len() == 32 && f.path.starts_with("art/")));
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
    fn what_is_wrong_is_said() {
        let d = folder("says");
        let of = |d: &Path| check(d, None).unwrap();
        assert_eq!((code(&of(&d)), of(&d).len()), (exit::NO_GAME, 1));
        assert_eq!(lines(&of(Path::new(""))), ["Choose the folder that holds the game and its update."]);
        dump(&d.join("a"), "CUSA00001", "01.00", "gd");
        let l = of(&d);
        assert_eq!((code(&l), l[0].says.as_str()), (exit::GAME_VERSION, "It holds A Game CUSA00001. The port needs inFAMOUS First Light."));
        std::fs::remove_dir_all(d.join("a")).unwrap();
        // This one, without its update; a file too short, the others missing.
        dump(&d.join("b"), TITLE_ID, "01.00", "gd");
        let f = files().next().unwrap();
        let p = d.join("b").join(f.path);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, "short").unwrap();
        let l = lines(&of(&d));
        assert_eq!(l[0], "The update 1.04 is missing. It goes in a folder named CUSA00575-patch.");
        assert_eq!(l[1], format!("{} files are missing. The first is {}.", files().count() - 1, files().nth(1).unwrap().path));
        assert_eq!(l[2], format!("{} is damaged.", f.path));
        std::fs::remove_dir_all(&d).unwrap();
    }
    /// Another release: found as the first is, asked for its own update, its languages its own, its files held against what they say themselves.
    #[test]
    fn other_releases_are_known() {
        let d = folder("releases");
        let (game, update) = (d.join("game"), d.join("update"));
        dump(&game, "CUSA00897", "01.00", "gd");
        dump(&d.join("other"), "CUSA00004", "01.00", "gd");
        let of = |d: &Path| check(d, None).unwrap();
        assert_eq!(lines(&of(&d))[0], "The update 1.04 is missing. It goes in a folder named CUSA00897-patch.");
        dump(&update, "CUSA00897", "01.04", "gp");
        assert_eq!((find(&d), release(&find(&d))), (vec![update.clone(), game.clone()], "CUSA00897 (Europe) 1.04".to_string()));
        // (A package as long as it says; one that isn't; a language only this release has.)
        let package = |long: u32| b"KCAP".iter().copied().chain([0; 36]).chain(16u32.to_le_bytes()).chain(long.to_le_bytes()).chain([0; 32]).collect::<Vec<u8>>();
        let first = files().find(|f| language(f.path).is_none() && f.path.ends_with(".xpps")).unwrap();
        for (at, long) in [(first.path, 64), ("art/cache/lang_german_text.xpps", 64), ("art/cache/more.xpps", 70)] {
            let p = update.join(at);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, package(long)).unwrap();
        }
        assert_eq!(languages(&find(&d)), ["german"]);
        let l = lines(&of(&d));
        assert!(l.iter().any(|t| t == "art/cache/more.xpps is damaged."), "{l:?}");
        assert!(!l.iter().any(|t| t.contains("lang_") || t.contains("splash_america")), "{l:?}");
        // Both releases there: the one with its update.
        dump(&d.join("american"), TITLE_ID, "01.00", "gd");
        assert_eq!(find(&d), [update, game]);
        std::fs::remove_dir_all(&d).unwrap();
    }
    #[test]
    fn a_files_language_is_known_by_its_name() {
        let l: std::collections::BTreeSet<&str> = files().filter_map(|f| language(f.path)).collect();
        assert_eq!(l.into_iter().collect::<Vec<_>>(), ["brazilian", "english", "french", "latino"]);
    }
    #[test]
    fn the_same_code_with_another_constant_fits() {
        let l: Vec<&str> = CODE.lines().collect();
        let holds: usize = l[0].parse().unwrap();
        assert!(holds > 100 && holds < l.len() - 1 && l[1..].iter().all(|s| s.len() == 16));
        // (Code of nobody's: nothing of it is the game's.)
        assert_eq!(same_code(&vec![1u8; (l.len() - 1) * PIECE]), None);
        assert_eq!(same_code(&[0; 100]), None);
    }
    /// (`cargo test -p config -- --ignored owners`, with IFL_GAME: the whole check of a real copy.)
    #[test]
    #[ignore]
    fn owners_copy() {
        let d = PathBuf::from(std::env::var("IFL_GAME").unwrap());
        for whole in [false, true] {
            let t = std::time::Instant::now();
            let l = check(&d, whole.then_some(&|_, _| true)).unwrap();
            println!("{} in {:.0} ms: {}", code(&l), t.elapsed().as_secs_f64() * 1e3, lines(&l).join(" "));
            assert_eq!(l, []);
        }
    }
}
