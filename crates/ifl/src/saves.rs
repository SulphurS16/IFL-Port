//! Saves: a folder for each of the game's, in the port's own folder, named as the PS4 names them. Data is written beside the old one
//! and takes its place only when it is whole; the one before is kept.

use crate::say;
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
    crate::keeping::folder()
}
/// Does something to all saves while the game has none of them open, which waits meanwhile. (None: one stays open too long.)
pub fn at_rest<T>(what: impl FnOnce() -> T) -> Option<T> {
    for _ in 0..300 {
        let open = OPEN.lock().unwrap();
        if open.is_none() {
            return Some(what());
        }
        drop(open);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    None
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

/// What the game wants to know, out of the record the PS4's window took.
#[derive(Debug)]
enum Asked {
    /// Which save, to write (1), to read (2) or to delete (3), and whether it may be a new one.
    Which { what: i32, names: Vec<String>, new: bool },
    /// A text of the game's: with yes and no, or only to be read.
    Text { text: String, two: bool },
    /// One of the PS4's own texts by its number.
    Told(i32),
    Error(i32),
}
impl Asked {
    /// # Safety
    /// The record as the engine has filled it.
    unsafe fn read(at: usize) -> Option<Asked> {
        unsafe {
            let int = |at: usize| (at as *const i32).read_unaligned();
            let pointer = |at: usize| (at as *const usize).read_unaligned();
            let text = |p: usize| if p == 0 { String::new() } else { clib::string(p as *const u8) };
            Some(match int(at + 0x34) {
                1 => {
                    let l = pointer(at + 0x48);
                    let (names, n) = (pointer(l + 0x10), int(l + 0x18).clamp(0, 1024) as usize);
                    let names = (0..n).map(|i| text(names + i * 32)).collect();
                    Asked::Which { what: int(at + 0x38), names, new: pointer(l + 0x20) != 0 }
                }
                2 => {
                    let m = pointer(at + 0x50);
                    Asked::Text { text: text(pointer(m + 8)), two: matches!(int(m), 1 | 3) }
                }
                3 => Asked::Told(int(pointer(at + 0x58))),
                4 => Asked::Error(int(pointer(at + 0x60))),
                _ => return None,
            })
        }
    }
    /// Asks the player, and hands the answer on as the window did: 1 for yes or a choice, 0 for no, less for going back.
    fn answered(self, chosen: *mut [u8; 32]) -> u64 {
        use crate::pages::{Answer, Question, ask};
        use config::texts::say;
        let one = |label: &str, help: &str| Answer { label: say(label).into(), right: String::new(), help: say(help).into() };
        const BACK: u64 = 0xffff_ffff;
        match self {
            Asked::Which { what, names, new } => {
                let title = match what { 1 => "Save Game", 2 => "Load Game", _ => "Delete a Save" };
                let mut l = Vec::new();
                if new {
                    l.push(one("New save", "Keeps the saves that are there."));
                }
                l.extend(names.iter().map(|n| kept(n)));
                match ask(Question { title: say(title).into(), text: String::new(), answers: l }) {
                    None => BACK,
                    Some(i) => {
                        if let Some(n) = i.checked_sub(new as usize).and_then(|i| names.get(i)).filter(|_| !chosen.is_null()) {
                            let mut b = [0u8; 32];
                            b[..n.len().min(31)].copy_from_slice(&n.as_bytes()[..n.len().min(31)]);
                            // SAFETY: the engine's room for the name.
                            unsafe { *chosen = b };
                        }
                        1
                    }
                }
            }
            Asked::Text { text, two } => {
                let l = if two { vec![one("Yes", ""), one("No", "")] } else { vec![one("OK", "")] };
                (ask(Question { title: String::new(), text, answers: l }) == Some(0)) as u64
            }
            Asked::Told(n) => {
                let (text, two) = match n {
                    1 => ("There is no save.", false),
                    2 => ("Is this the one?", true),
                    3 => ("There is a save in this place already. Write over it?", true),
                    4 | 8 => ("There is not enough room on the disk for the save.", false),
                    6 => ("This save is broken and can't be read.", false),
                    _ => ("Something went wrong with the saves.", false),
                };
                let l = if two { vec![one("Yes", ""), one("No", "")] } else { vec![one("OK", "")] };
                (ask(Question { title: String::new(), text: say(text).into(), answers: l }) == Some(0)) as u64
            }
            Asked::Error(n) => {
                let text = format!("{} (0x{n:08x})", say("Something went wrong with the saves."));
                (ask(Question { title: String::new(), text, answers: vec![one("OK", "")] }) == Some(0)) as u64
            }
        }
    }
}
/// A save as the player knows it: what the game called it, and when it was written.
fn kept(name: &str) -> crate::pages::Answer {
    let folder = all().join(name);
    let about = std::fs::read_to_string(folder.join("about.txt")).unwrap_or_default();
    let mut lines = about.lines().map(str::trim).filter(|l| !l.is_empty());
    let label = lines.next().unwrap_or(name).to_string();
    let time = std::fs::metadata(folder.join("dis.dat")).and_then(|m| m.modified()).ok().and_then(sys::time::on_the_wall);
    let right = time.map_or(String::new(), |[y, m, d, h, min]| format!("{y}-{m:02}-{d:02}  {h:02}:{min:02}"));
    let kind = config::texts::say(if name.contains("Auto") { "Written by the game itself at a checkpoint." } else { "Written by you." });
    let more: Vec<&str> = lines.collect();
    crate::pages::Answer { label, right, help: [more.join("\n"), kind.into()].join("\n").trim().into() }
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
        let Some(f) = OPEN.lock().unwrap().take() else { return 0 };
        // (Read only: nothing changes.)
        let written = std::fs::read_dir(&f).into_iter().flatten().flatten().any(|f| f.file_name().to_str().is_some_and(|n| n.ends_with(NEW)));
        if written {
            crate::keeping::before_a_change();
        }
        if let Err(e) = settle(&f) {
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
    /// The PS4's windows about saves (which one, one that is there already, a full disk, a broken one): a page in the game's own picture asks the player, and the
    /// game's thread for saves waits for the answer, as it waited for the window.
    fn ask(question: *const u32, chosen: *mut [u8; 32]) -> u64 {
        if !chosen.is_null() {
            unsafe { *chosen = [0; 32] };
        }
        let Some(q) = (unsafe { Asked::read(question as usize + 8) }) else { return 1 };
        say!("the game asks about a save: {q:?}");
        q.answered(chosen)
    }
    fn fine() -> i32 {
        0
    }
    /// Is there a save of Second Son's on this console, and how far is Delsin in it? With one the arenas can be played as him, with the powers he has there. The
    /// port's players get him as he is at that game's end: 4, the furthest of five steps. (2: the search is done.)
    fn second_son(search: usize) -> u32 {
        // SAFETY: the engine's own object of its thread for saves.
        unsafe { *((search + 0x20018) as *mut u32) = 4 };
        2
    }
}
ours! {
    second_son: 0x229bb0, fn(usize) -> u32, second_son;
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
