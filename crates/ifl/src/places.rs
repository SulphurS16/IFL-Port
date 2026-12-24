//! Where the game's paths lie on this PC.

use crate::saves;
use std::path::{Component, Path, PathBuf};
use std::sync::OnceLock;

pub struct Places {
    /// The player's copy: the update's files first, then the game's.
    pub game: Vec<PathBuf>,
    /// The player's folder: settings, saves (`config::paths`).
    pub own: PathBuf,
    /// What can be made again: programs for the graphics card.
    pub made: PathBuf,
}
static PLACES: OnceLock<Places> = OnceLock::new();
pub fn set(p: Places) {
    let _ = PLACES.set(p);
}
pub fn own() -> &'static std::path::Path {
    &get().own
}
pub fn made() -> &'static std::path::Path {
    &get().made
}
pub fn get() -> &'static Places {
    PLACES.get().expect("set at the start")
}

/// A path of the game's that may be read: the newest there is. None: there is no such file.
pub fn read(name: &str) -> Option<PathBuf> {
    let (root, rest) = split(name)?;
    match root {
        "app0" => get().game.iter().find_map(|g| in_folder(g, rest)),
        "download0" => in_folder(&get().own.join("download"), rest),
        saves::ROOT => saves::file(&clean(rest), false),
        _ => None,
    }
}
/// A path of the game's that may be written.
pub fn write(name: &str) -> Option<PathBuf> {
    let (root, rest) = split(name)?;
    match root {
        "download0" => Some(get().own.join("download").join(clean(rest))),
        saves::ROOT => saves::file(&clean(rest), true),
        _ => None,
    }
}
/// For the C functions.
pub fn any(name: &str, to_write: bool) -> Option<PathBuf> {
    if to_write { write(name) } else { read(name) }
}

/// "/app0/art/x" is "app0" and "art/x".
fn split(name: &str) -> Option<(&str, &str)> {
    name.strip_prefix('/').map(|n| n.split_once('/').unwrap_or((n, "")))
}
/// Without ways up and out.
fn clean(rest: &str) -> PathBuf {
    Path::new(rest).components().filter(|c| matches!(c, Component::Normal(_))).collect()
}
fn in_folder(folder: &Path, rest: &str) -> Option<PathBuf> {
    let p = folder.join(clean(rest));
    if p.exists() {
        return Some(p);
    }
    // Where letters' cases count, the files may be written another way than the game does.
    let mut at = folder.to_path_buf();
    for c in clean(rest).components() {
        let want = c.as_os_str().to_str()?;
        at = std::fs::read_dir(&at).ok()?.flatten().map(|e| e.path()).find(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.eq_ignore_ascii_case(want)))?;
    }
    Some(at)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_updates_files_come_first_and_nothing_leads_outside() {
        let t = std::env::temp_dir().join(format!("ifl-places-{}", std::process::id()));
        for f in ["CUSA00575/eboot.bin", "CUSA00575/art/a.x", "CUSA00575/art/b.x", "CUSA00575-patch/eboot.bin", "CUSA00575-patch/art/A.x"] {
            let p = t.join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, f).unwrap();
        }
        let game = config::game::find(&t);
        assert_eq!(game, [t.join("CUSA00575-patch"), t.join("CUSA00575")]);
        set(Places { game, own: t.join("own"), made: t.join("own") });
        let text = |n: &str| read(n).map(|p| std::fs::read_to_string(p).unwrap());
        assert_eq!((text("/app0/art/a.x").as_deref(), text("/app0/art/B.X").as_deref()), (Some("CUSA00575-patch/art/A.x"), Some("CUSA00575/art/b.x")));
        assert!(read("/app0/../x").is_none() && read("/data/app/x").is_none() && write("/app0/x").is_none());
        assert_eq!(write("/download0/../a/b"), Some(t.join("own/download/a/b")));
        std::fs::remove_dir_all(t).unwrap();
    }
}
