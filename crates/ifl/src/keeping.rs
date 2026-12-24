//! The player's saves over time: where they lie, copies of them made by themselves, bringing one of those back, and saves that come from a PS4 or elsewhere.
//!
//! The copies lie in `saves-backups` beside the saves' own folder: one at each start if anything changed since the last, one more before the game writes when
//! ten minutes have gone by, as many as the player wants kept. Saves from elsewhere (decrypted ones: the port decrypts nothing) are put into `saves-import` and
//! chosen in the game; each goes to a place that is free, nothing is written over.

use crate::texts::say as words;
use crate::{places, say};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::time::{Duration, Instant, SystemTime};

/// The file each of the game's saves is made of, and how one begins (a sealed one of the console's wouldn't).
const FILE: &str = "dis.dat";
const BEGINS: [u8; 4] = [0x8a, 0, 0, 0];

/// How many copies are kept (0: none are made).
static MOST: AtomicU32 = AtomicU32::new(20);
pub fn most(n: u32) {
    MOST.store(n, Relaxed);
}
/// The folder the player chose (nothing: beside the port's settings).
static FOLDER: Mutex<Option<PathBuf>> = Mutex::new(None);
fn own(name: &str) -> PathBuf {
    places::own().join(name)
}
/// Where the saves lie.
pub fn folder() -> PathBuf {
    FOLDER.lock().unwrap().clone().unwrap_or_else(|| own("saves"))
}
/// Where the system has its players' saves, if it has such a place.
pub fn systems() -> Option<PathBuf> {
    const GAME: &str = "inFAMOUS First Light";
    let var = |n: &str| std::env::var_os(n).filter(|v| !v.is_empty()).map(PathBuf::from);
    if cfg!(windows) {
        Some(var("USERPROFILE")?.join("Saved Games").join(GAME))
    } else if cfg!(target_os = "macos") {
        Some(var("HOME")?.join("Library/Application Support").join(GAME))
    } else {
        Some(var("XDG_DATA_HOME").or_else(|| Some(var("HOME")?.join(".local/share")))?.join(GAME))
    }
}
/// Another folder from now on. The saves there are go along if it has none of its own; those that were stay where they are.
pub fn lie_in(at: &str) {
    let to = Some(PathBuf::from(at.trim())).filter(|p| p.is_absolute());
    if to.is_none() && !at.trim().is_empty() {
        return say!("saves: {at} isn't a whole path; they stay where they are");
    }
    let was = folder();
    *FOLDER.lock().unwrap() = to;
    let now = folder();
    if now == was {
        return;
    }
    say!("saves: they lie in {} now", now.display());
    if saves::found(&now, FILE).is_empty() && !saves::found(&was, FILE).is_empty() {
        for s in saves::found(&was, FILE) {
            let r = s.file_name().ok_or_else(|| std::io::Error::other("a folder without a name")).and_then(|n| one(&s, &now.join(n)));
            if let Err(e) = r {
                say!("saves: {} can't go along: {e}", s.display());
            }
        }
    }
}
/// One save's folder, its files alone.
fn one(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for f in std::fs::read_dir(from)?.flatten().map(|f| f.path()).filter(|p| p.is_file()) {
        std::fs::copy(&f, to.join(f.file_name().unwrap_or_default()))?;
    }
    Ok(())
}

/// When this run last made copies.
static LAST: Mutex<Option<Instant>> = Mutex::new(None);
const APART: Duration = Duration::from_secs(600);
fn copied(why: &str) {
    let most = MOST.load(Relaxed);
    if most == 0 {
        return;
    }
    *LAST.lock().unwrap() = Some(Instant::now());
    match saves::copy(&folder(), &own("saves-backups"), SystemTime::now(), most as usize) {
        Ok(Some(to)) => say!("saves: a backup {why}, {}", to.file_name().unwrap_or_default().to_string_lossy()),
        Ok(None) => (),
        Err(e) => say!("saves: no backup {why}: {e}"),
    }
}
/// Before the game begins.
pub fn at_the_start() {
    copied("at the start");
}
/// The game has written a save, which is about to take the place of the one before.
pub fn before_a_change() {
    if LAST.lock().unwrap().is_none_or(|t| t.elapsed() >= APART) {
        copied("before the game saves");
    }
}

/// Something of a list on a page: what stands there, to the right, and beside it.
#[derive(Clone, Default)]
pub struct Shown {
    pub label: String,
    pub right: String,
    pub help: String,
    at: PathBuf,
}
#[derive(Default)]
struct Lists {
    backups: Vec<Shown>,
    others: Vec<Shown>,
    /// The backup that is asked about.
    chosen: Option<Shown>,
    /// What there is to say after something was done.
    said: String,
}
static LISTS: Mutex<Lists> = Mutex::new(Lists { backups: Vec::new(), others: Vec::new(), chosen: None, said: String::new() });
fn when(t: SystemTime) -> String {
    sys::time::on_the_wall(t).map_or(String::new(), |[y, m, d, h, min]| format!("{y}-{m:02}-{d:02}  {h:02}:{min:02}"))
}
/// What the game called a save: the first line of its `about.txt`, or what the console's record says.
fn called(save: &Path) -> Vec<String> {
    if let Ok(t) = std::fs::read_to_string(save.join("about.txt")) {
        return t.lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_string).collect();
    }
    let sfo = ["sce_sys/param.sfo", "param.sfo", "../param.sfo"].iter().find_map(|f| std::fs::read(save.join(f)).ok()).unwrap_or_default();
    let about = saves::about(&sfo);
    ["SUBTITLE", "DETAIL"].iter().filter_map(|k| about.iter().find(|a| a.0 == *k)).map(|a| a.1.trim().to_string()).filter(|t| !t.is_empty()).collect()
}
/// What there is, looked at anew: as one of the pages opens.
pub fn look() {
    let backups = saves::copies(&own("saves-backups")).into_iter().map(|c| {
        let mut names: Vec<String> = c.saves.iter().filter_map(|s| called(s).into_iter().next()).collect();
        names.sort();
        names.dedup();
        Shown { label: when(c.when), right: format!("{}", c.saves.len()), help: names.join("\n"), at: c.folder }
    }).collect();
    let _ = std::fs::create_dir_all(own("saves-import"));
    let others = saves::found(&own("saves-import"), FILE).into_iter().map(|s| {
        let l = called(&s);
        let time = std::fs::metadata(s.join(FILE)).and_then(|m| m.modified()).ok().map_or(String::new(), when);
        let folder = s.file_name().unwrap_or_default().to_string_lossy().into_owned();
        Shown { label: l.first().cloned().unwrap_or_else(|| folder.clone()), right: time, help: l.into_iter().skip(1).chain([folder]).collect::<Vec<_>>().join("\n"), at: s }
    }).collect();
    let mut l = LISTS.lock().unwrap();
    (l.backups, l.others) = (backups, others);
}
pub fn backups() -> Vec<Shown> {
    LISTS.lock().unwrap().backups.clone()
}
pub fn others() -> Vec<Shown> {
    LISTS.lock().unwrap().others.clone()
}
pub fn choose(i: usize) -> bool {
    let mut l = LISTS.lock().unwrap();
    l.chosen = l.backups.get(i).cloned();
    l.chosen.is_some()
}
pub fn chosen() -> Shown {
    LISTS.lock().unwrap().chosen.clone().unwrap_or_default()
}
pub fn said() -> String {
    LISTS.lock().unwrap().said.clone()
}
fn tell(what: Result<String, String>) {
    let t = what.unwrap_or_else(|e| format!("{}\n\n{e}", words("That didn't work. Nothing was changed.")));
    say!("saves: {}", t.replace('\n', " "));
    LISTS.lock().unwrap().said = t;
}
/// The saves of the chosen backup take the place of those there are.
pub fn bring_back() {
    let c = chosen();
    // (Not in the middle of what the game writes.)
    let r = crate::saves::at_rest(|| saves::restore(&c.at, &folder(), &own("saves-backups"), SystemTime::now(), MOST.load(Relaxed).max(1) as usize));
    let r = r.unwrap_or_else(|| Err(std::io::Error::other("the game is saving")));
    tell(r.map(|()| format!("{}  {}", words("These saves are back:"), c.label)).map_err(|e| e.to_string()));
}
/// A save from elsewhere goes to the first place of the player's own that is free.
pub fn take_over(i: usize) {
    let Some(s) = others().into_iter().nth(i) else { return };
    tell(taken(&s.at, &folder()).map(|()| format!("{}  {}", words("This save can be loaded now:"), s.label)));
}
fn taken(from: &Path, to: &Path) -> Result<(), String> {
    let data = std::fs::read(from.join(FILE)).map_err(|e| e.to_string())?;
    if !data.starts_with(&BEGINS) {
        return Err(words("It isn't a save of this game, or it is still encrypted.").into());
    }
    // (Ten places are the player's: `infamousssUser0` to `9`.)
    let free = (0..10).map(|n| to.join(format!("infamousssUser{n}"))).find(|p| !p.join(FILE).is_file()).ok_or_else(|| words("All ten places for saves are taken.").to_string())?;
    let mut about = called(from);
    if about.is_empty() {
        about.push(from.file_name().unwrap_or_default().to_string_lossy().into_owned());
    }
    // (The game's own data last: with that the save is there.)
    let write = || {
        std::fs::create_dir_all(&free)?;
        std::fs::write(free.join("about.txt"), about.join("\n") + "\n")?;
        std::fs::write(free.join(FILE), &data)
    };
    write().map_err(|e: std::io::Error| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_save_from_elsewhere_gets_a_place_of_its_own() {
        let t = std::env::temp_dir().join(format!("ifl-taken-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&t);
        let (from, to) = (t.join("import/CUSA00575/infamousssAuto0"), t.join("saves"));
        std::fs::create_dir_all(&from).unwrap();
        std::fs::write(from.join(FILE), [0x8a, 0, 0, 0, 7]).unwrap();
        std::fs::create_dir_all(to.join("infamousssUser0")).unwrap();
        std::fs::write(to.join("infamousssUser0").join(FILE), "the player's").unwrap();
        assert_eq!(taken(&from, &to), Ok(()));
        assert_eq!(std::fs::read(to.join("infamousssUser1").join(FILE)).unwrap(), [0x8a, 0, 0, 0, 7]);
        assert_eq!(called(&to.join("infamousssUser1")), ["infamousssAuto0"]);
        assert_eq!(std::fs::read(to.join("infamousssUser0").join(FILE)).unwrap(), b"the player's");
        // A sealed one isn't taken.
        std::fs::write(from.join(FILE), "sealed").unwrap();
        assert!(taken(&from, &to).is_err() && !to.join("infamousssUser2").exists());
        std::fs::remove_dir_all(&t).unwrap();
    }
}
