//! Saves: a folder for each of the game's, in the port's own folder, named as the PS4 names them. Data is written beside the old one
//! and takes its place only when it is whole; the one before is kept.

use crate::{places, say};
use host::{for_game, ours};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::SystemTime;

const NOT_THERE: u32 = 0x809f_0008;
const FAILED: u32 = 0x809f_000b;
/// What the game writes to while a save is open.
pub const ROOT: &str = "savedata0";
const NEW: &str = ".new";
const BEFORE: &str = ".before";

/// The save that is open, if one is.
static OPEN: Mutex<Option<PathBuf>> = Mutex::new(None);
fn all() -> PathBuf {
    places::get().own.join("saves")
}
/// A file of the open save, to read or to write.
pub fn file(rest: &Path, write: bool) -> Option<PathBuf> {
    let p = OPEN.lock().unwrap().as_ref()?.join(rest);
    if write { Some(with(&p, NEW)) } else { p.is_file().then_some(p) }
}
fn with(p: &Path, end: &str) -> PathBuf {
    let mut s = p.as_os_str().to_owned();
    s.push(end);
    s.into()
}
/// What was written takes the place of what was there.
fn settle(folder: &Path) -> std::io::Result<()> {
    for f in std::fs::read_dir(folder)?.flatten().map(|f| f.path()) {
        let Some(name) = f.to_str().and_then(|n| n.strip_suffix(NEW)).map(PathBuf::from) else { continue };
        std::fs::OpenOptions::new().write(true).open(&f)?.sync_all()?;
        if name.exists() {
            std::fs::rename(&name, with(&name, BEFORE))?;
        }
        std::fs::rename(&f, &name)?;
    }
    Ok(())
}
/// The folder of one of the game's slots: 0 and 1 its own, 2 to 11 the player's, 12 and 13 the developers'.
fn name_of(slot: i32) -> Option<String> {
    let (kind, first) = match slot {
        0..=1 => (1, 0),
        2..=11 => (0, 2),
        12..=13 => (2, 12),
        _ => return None,
    };
    // SAFETY: the engine's list of three names.
    let kind = unsafe { clib::string(*(host::at(0xdce430) as *const *const u8).add(kind)) };
    Some(format!("infamousss{kind}{}", slot - first))
}
/// The engine's texts: how many share it, then the letters.
fn text(t: *const usize) -> String {
    // SAFETY: a text of the engine's.
    unsafe { clib::string((*t + 2) as *const u8) }
}

/// How the engine holds an open save: the slot, where it lies, how opening went.
#[repr(C)]
struct Opened {
    slot: i32,
    _a: u32,
    at: [u8; 16],
    _more: [u8; 48],
    result: u32,
}
const _: () = assert!(std::mem::offset_of!(Opened, result) == 0x48);
#[repr(C)]
struct Search {
    _user: i32,
    _a: i32,
    _title: *const u8,
    name: *const u8,
    key: u32,
    downwards: u32,
}
#[repr(C)]
struct Found {
    count: u32,
    _a: u32,
    names: *mut [u8; 32],
    room: u32,
    put: u32,
}

// SAFETY, for all of these: the engine's own objects.
for_game! {
    /// Opens a save, to write where it has a title (then it is made if it isn't there), else to read.
    fn open(o: *mut Opened, slot: i32, title: *const usize, about: *const usize, _from_another: *const u8) {
        let o = unsafe { &mut *o };
        *o = Opened { slot, _a: 0, at: [0; 16], _more: [0; 48], result: NOT_THERE };
        let Some(name) = name_of(slot) else { return };
        let (folder, title) = (all().join(&name), text(title));
        if title.is_empty() {
            if !folder.is_dir() {
                return;
            }
        } else if let Err(e) = std::fs::create_dir_all(&folder).and_then(|_| std::fs::write(with(&folder.join("about.txt"), NEW), format!("{title}\n{}\n", text(about)))) {
            say!("the save {name} can't be written: {e}");
            o.result = FAILED;
            return;
        }
        let at = format!("/{ROOT}");
        o.at[..at.len()].copy_from_slice(at.as_bytes());
        o.result = 0;
        *OPEN.lock().unwrap() = Some(folder);
        // The engine counts how many are open.
        unsafe { *(host::at(0x1133a80) as *mut i32) += 1 };
        say!("the save {name} is opened to {}", if title.is_empty() { "read" } else { "write" });
    }
    fn sceSaveDataUmount(_at: *const u8) -> i32 {
        if let Some(f) = OPEN.lock().unwrap().take()
            && let Err(e) = settle(&f)
        {
            say!("a save can't be finished: {e}");
            return FAILED as i32;
        }
        0
    }
    /// Which saves there are, by the beginning of their names; the newest first where that is asked.
    fn sceSaveDataDirNameSearch(s: *const Search, f: *mut Found) -> i32 {
        let (s, f) = unsafe { (&*s, &mut *f) };
        let wanted = if s.name.is_null() { String::new() } else { unsafe { clib::string(s.name) } };
        let fits = |n: &str| match wanted.split_once('%') {
            Some((begin, _)) => n.starts_with(begin),
            None => wanted.is_empty() || n == wanted,
        };
        let mut l: Vec<(SystemTime, String)> = std::fs::read_dir(all()).into_iter().flatten().flatten().filter_map(|e| {
            let name = e.file_name().into_string().ok().filter(|n| n.len() < 32 && fits(n))?;
            let time = std::fs::metadata(e.path().join("dis.dat")).and_then(|m| m.modified()).ok()?;
            Some((time, name))
        }).collect();
        l.sort_by(|a, b| if s.key == 3 { a.cmp(b) } else { a.1.cmp(&b.1) });
        if s.downwards == 1 {
            l.reverse();
        }
        (f.count, f.put) = (l.len() as u32, 0);
        if !f.names.is_null() {
            for (_, n) in l.iter().take(f.room as usize) {
                let mut b = [0u8; 32];
                b[..n.len()].copy_from_slice(n.as_bytes());
                unsafe { f.names.add(f.put as usize).write(b) };
                f.put += 1;
            }
        }
        0
    }
    /// The PS4's windows about saves (a full disk, a broken save, overwriting): answered with yes until they have a place in the
    /// game's own picture.
    fn ask(question: *const u32, _chosen: *mut [u8; 32]) -> u64 {
        say!("the game asks about a save (kind {}), and gets a yes", unsafe { *question.add(15) });
        1
    }
    fn fine() -> i32 {
        0
    }
}
ours! {
    open: 0x22a890, fn(*mut Opened, i32, *const usize, *const usize, *const u8), open;
    ask: 0x227d90, fn(*const u32, *mut [u8; 32]) -> u64, ask;
}
crate::system! {
    sceSaveDataUmount, sceSaveDataDirNameSearch,
    sceSaveDataTerminate = fine as *const () as usize,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_written_replaces_the_old_only_when_whole() {
        let t = std::env::temp_dir().join(format!("ifl-saves-{}", std::process::id()));
        std::fs::create_dir_all(&t).unwrap();
        let data = t.join("dis.dat");
        for n in 1..4u8 {
            std::fs::write(with(&data, NEW), [n; 5]).unwrap();
            settle(&t).unwrap();
            assert_eq!(std::fs::read(&data).unwrap(), [n; 5]);
            assert_eq!(std::fs::read(with(&data, BEFORE)).ok(), (n > 1).then(|| vec![n - 1; 5]));
            assert!(!with(&data, NEW).exists());
        }
        std::fs::remove_dir_all(&t).unwrap();
    }
}
