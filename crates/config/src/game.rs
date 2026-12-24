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

/// The American version, with its update.
pub const TITLE_ID: &str = "CUSA00575";
pub const VERSION: &str = "1.04";
/// Its program by what it loads (`sce_elf::Module::identity`), and the game's without the update.
pub const PROGRAM: &str = "1ac9d1cc4bceea4c279061c9481c51ead87d448d4cb4661df231df9923c9af6d";
const WITHOUT_UPDATE: &str = "01d903984aaaa2b1225905b73eaef3b07c1a92ab8da606b7848f3b559d59e15d";

/// Every file the game plays from, the update's over the game's: how long, the first half of its SHA-256, its path. (`tools/files.py`)
const FILES: &str = include_str!("files.txt");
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
    if l.iter().any(|x| x.1.id == TITLE_ID) {
        l.retain(|x| x.1.id == TITLE_ID);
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
/// The game's program: its identity, or why it can't be used.
fn program(path: &Path) -> Result<String, Unusable> {
    let bytes = std::fs::read(path).map_err(|_| Unusable::Missing)?;
    // (Told apart by the words of the reader: a sealed one, or one that isn't whole or no program at all.)
    let m = sce_elf::Module::parse(bytes).map_err(|e| if e.0.contains("encrypted") { Unusable::Encrypted } else { Unusable::Damaged })?;
    m.identity().ok_or(Unusable::Damaged)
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
        return Some(vec![Wrong { code: exit::NO_GAME, says: say("Choose the folder that holds CUSA00575 and CUSA00575-patch.").into() }]);
    }
    let folders = find(dir);
    let Some(first) = folders.first() else {
        return Some(vec![Wrong { code: exit::NO_GAME, says: say("There is no CUSA00575 folder in it.").into() }]);
    };
    let t = title(first);
    let program = program(&first.join("eboot.bin"));
    let mut l = Vec::new();
    let mut wrong = |code, says: String| l.push(Wrong { code, says });
    // (Its program tells for sure which it is; what the folder says of itself may be missing.)
    let name = Path::new(first.file_name().unwrap_or_default()).join("eboot.bin").display().to_string();
    match &program {
        Ok(p) if p == PROGRAM => {}
        _ if !t.id.is_empty() && t.id != TITLE_ID => wrong(exit::GAME_VERSION, fill("It holds {}. The port needs the American release CUSA00575.", &[&format!("{} {}", t.name, t.id).trim()])),
        Ok(p) if p == WITHOUT_UPDATE => wrong(exit::GAME_VERSION, fill("The update {} is missing. It goes in a folder named CUSA00575-patch.", &[VERSION])),
        _ if folders.len() == 1 && t.version == "1.00" => wrong(exit::GAME_VERSION, fill("The update {} is missing. It goes in a folder named CUSA00575-patch.", &[VERSION])),
        _ if !t.version.is_empty() && t.version != VERSION => wrong(exit::GAME_VERSION, fill("The update is version {}. The port needs {}.", &[&t.version, VERSION])),
        Ok(_) => wrong(exit::GAME_UNUSABLE, fill("{} was changed. The port needs the original file.", &[&name])),
        Err(Unusable::Encrypted) => wrong(exit::GAME_UNUSABLE, fill("{} is still encrypted. The port needs decrypted files.", &[&name])),
        Err(Unusable::Damaged) => wrong(exit::GAME_UNUSABLE, fill("{} is damaged.", &[&name])),
        Err(Unusable::Missing) => wrong(exit::GAME_UNUSABLE, fill("{} is missing.", &[&name])),
    }
    let there = there(&folders);
    let all: Vec<(File, Option<(PathBuf, u64)>)> = files().map(|f| { let t = there.get(f.path).or_else(|| there.get(&f.path.to_lowercase())).cloned(); (f, t) }).collect();
    let damaged = match whole {
        Some(told) => read(&all, told)?,
        None => Vec::new(),
    };
    let missing: Vec<&str> = all.iter().filter(|x| x.1.is_none()).map(|x| x.0.path).collect();
    let bad: Vec<&str> = all.iter().filter(|x| x.1.as_ref().is_some_and(|t| t.1 != x.0.bytes) || damaged.contains(&x.0.path)).map(|x| x.0.path).collect();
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
        assert_eq!(lines(&of(Path::new(""))), ["Choose the folder that holds CUSA00575 and CUSA00575-patch."]);
        dump(&d.join("a"), "CUSA00001", "01.00", "gd");
        let l = of(&d);
        assert_eq!((code(&l), l[0].says.as_str()), (exit::GAME_VERSION, "It holds A Game CUSA00001. The port needs the American release CUSA00575."));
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
