//! The player's saves as this game has them: where they lie, what each is called, and taking one over that comes from a PS4 or elsewhere. (Copies of all of them
//! and bringing those back are the same for every game: `crates/saves`.)

use crate::NAME;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// The file each of the game's saves is made of, and the number one begins with, that of its form. The game reads 0x73 to 0x8a (0x21dc80) and writes the last; up to 0x7b they are another port's, whose saves have
/// the same names. (A sealed one of the console's begins with anything. Until 2026-12-29 only the last was taken, and a save made with an earlier version of the game was refused.)
pub const FILE: &str = "dis.dat";
const FORMS: std::ops::RangeInclusive<u32> = 0x7c..=0x8a;
/// The folders beside the saves' own: copies of them, and where the player puts saves from elsewhere.
pub const BACKUPS: &str = "saves-backups";
pub const IMPORT: &str = "saves-import";

/// Whether a folder of this name is one of this game's saves (`infamousssAuto0`, `infamousssUser3`, `infamousssDpref0`). Nothing else in the folder the player chose is looked at, copied or removed.
pub fn ours(name: &str) -> bool {
    name.starts_with("infamousss")
}
/// The folder for the saves where the player points at `picked`: that one if it is empty or has saves of this game, else one of their own in it.
pub fn place(picked: &Path) -> PathBuf {
    let names: Vec<String> = std::fs::read_dir(picked).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    let its = names.is_empty() || names.iter().any(|n| ours(n)) || picked.file_name().is_some_and(|n| n == NAME);
    if its { picked.into() } else { picked.join(NAME) }
}
/// Where the saves lie: in the player's folder, or in the one they chose (a whole path).
pub fn folder(user: &Path, chosen: &str) -> PathBuf {
    Some(PathBuf::from(chosen.trim())).filter(|p| p.is_absolute()).unwrap_or_else(|| user.join("saves"))
}
/// Where the system has its players' saves, if it has such a place.
pub fn systems() -> Option<PathBuf> {
    let var = |n: &str| std::env::var_os(n).filter(|v| !v.is_empty()).map(PathBuf::from);
    if cfg!(windows) {
        Some(var("USERPROFILE")?.join("Saved Games").join(NAME))
    } else if cfg!(target_os = "macos") {
        Some(var("HOME")?.join("Library/Application Support").join(NAME))
    } else {
        Some(var("XDG_DATA_HOME").or_else(|| Some(var("HOME")?.join(".local/share")))?.join(NAME))
    }
}

/// One save, as the player knows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Save {
    pub at: PathBuf,
    /// What the game called it, and what it said about it.
    pub label: String,
    pub more: Vec<String>,
    pub time: Option<SystemTime>,
    /// Written by the game itself at a checkpoint.
    pub by_itself: bool,
}
/// What the game called a save: the lines of its `about.txt`, or what the console's record says.
pub fn called(save: &Path) -> Vec<String> {
    if let Ok(t) = std::fs::read_to_string(save.join("about.txt")) {
        return t.lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_string).collect();
    }
    let sfo = ["sce_sys/param.sfo", "param.sfo", "../param.sfo"].iter().find_map(|f| std::fs::read(save.join(f)).ok()).unwrap_or_default();
    let about = saves::about(&sfo);
    ["SUBTITLE", "DETAIL"].iter().filter_map(|k| about.iter().find(|a| a.0 == *k)).map(|a| a.1.trim().to_string()).filter(|t| !t.is_empty()).collect()
}
pub fn describe(save: &Path) -> Save {
    let name = save.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let mut l = called(save).into_iter();
    let label = l.next().unwrap_or_else(|| name.clone());
    let time = std::fs::metadata(save.join(FILE)).and_then(|m| m.modified()).ok();
    Save { at: save.into(), label, more: l.collect(), time, by_itself: name.contains("Auto") }
}
/// The saves under a folder, the newest first.
pub fn list(at: &Path) -> Vec<Save> {
    let mut l: Vec<Save> = saves::found(at, FILE).iter().map(|s| describe(s)).collect();
    l.sort_by(|a, b| b.time.cmp(&a.time).then(a.at.cmp(&b.at)));
    l
}
/// Whether a folder holds a save of this game that isn't sealed.
pub fn open(save: &Path) -> bool {
    use std::io::Read;
    let mut b = [0u8; 4];
    std::fs::File::open(save.join(FILE)).and_then(|mut f| f.read_exact(&mut b)).is_ok() && FORMS.contains(&u32::from_le_bytes(b))
}
/// A save from elsewhere goes to the first place of the player's own that is free; none is written over. What is wrong is said in English (`texts::say`).
pub fn taken(from: &Path, to: &Path) -> Result<(), String> {
    if !open(from) {
        return Err("It is still encrypted or from another game.".into());
    }
    let data = std::fs::read(from.join(FILE)).map_err(|e| e.to_string())?;
    // (Ten places are the player's: `infamousssUser0` to `9`.)
    let free = (0..10).map(|n| to.join(format!("infamousssUser{n}"))).find(|p| !saves::is_there(p, FILE)).ok_or("All ten save slots are full.")?;
    let mut about = called(from);
    if about.is_empty() {
        about.push(from.file_name().unwrap_or_default().to_string_lossy().into_owned());
    }
    // (Whole before it is there, as the game's own are.)
    let write = || {
        let new = saves::beside(&free)?;
        std::fs::write(new.join("about.txt"), about.join("\n") + "\n")?;
        let mut f = std::fs::File::create(new.join(FILE))?;
        f.write_all(&data)?;
        // (It is as old as it was: "Continue" goes by that.)
        if let Ok(t) = std::fs::metadata(from.join(FILE)).and_then(|m| m.modified()) {
            let _ = f.set_modified(t);
        }
        drop(f);
        saves::put(&new, &free, false).map(|_| ())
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
        let l = list(&t.join("import"));
        assert_eq!((l.len(), l[0].label.as_str(), l[0].by_itself), (1, "infamousssAuto0", true));
        // One of an earlier version of the game is; a sealed one and another port's aren't.
        for (begins, is) in [([0x7c, 0, 0, 0], true), ([0x8a, 0, 0, 0], true), (*b"seal", false), ([0x7b, 0, 0, 0], false), ([0x8b, 0, 0, 0], false)] {
            std::fs::write(from.join(FILE), begins).unwrap();
            assert_eq!(open(&from), is);
        }
        std::fs::write(from.join(FILE), "sealed").unwrap();
        assert!(taken(&from, &to).is_err() && !to.join("infamousssUser2").exists());
        // A folder with other things in it gets one for them; an empty one, one with saves and that one itself are taken as they are.
        std::fs::create_dir_all(t.join("documents/letters")).unwrap();
        std::fs::create_dir_all(t.join("empty")).unwrap();
        let own = t.join("documents").join(NAME);
        assert_eq!([place(&t.join("documents")), place(&t.join("empty")), place(&to)], [own.clone(), t.join("empty"), to.clone()]);
        std::fs::create_dir_all(own.join("a folder")).unwrap();
        assert_eq!(place(&own), own);
        std::fs::remove_dir_all(&t).unwrap();
    }
}
