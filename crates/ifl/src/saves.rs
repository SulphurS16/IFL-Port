//! Saves: a folder for each of the game's, in the port's own folder, named as the PS4 names them.
//!
//! **None gets lost** (2026-12-29): one that is written goes into a folder beside its place, counts as soon as it is whole and on the disk, and moves over file by file, whoever holds one of them just then
//! (`saves::place`; a virus scanner holds what was just written, and Windows moves nothing that is held). What can't be kept is told: the engine writes a save (0x22a5e0) without looking whether all of it could be
//! written or it was closed well. (Together with another port of the author's, whose part this is, after another port. Until then one held file, or a full disk, cost a save, and nobody was told.)

use crate::say;
use config::keeping::ours as is_ours;
use host::{for_game, ours};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::{Mutex, TryLockError};
use std::time::{Duration, Instant, SystemTime};

const NOT_THERE: u32 = 0x809f_0008;
const NO_ROOM: u32 = 0x809f_000a;
const FAILED: u32 = 0x809f_000b;
/// What the game writes to while a save is open.
pub const ROOT: &str = "savedata0";
/// The game's own file in each, and what it says about itself.
const DATA: &str = "dis.dat";
const ABOUT: &str = "about.txt";

/// The save that is open: where it lies, the folder beside that it is written into, if it is, and how many writes of the game's had failed when it was opened.
struct Open {
    at: PathBuf,
    new: Option<PathBuf>,
    failed: u32,
}
static OPEN: Mutex<Option<Open>> = Mutex::new(None);
fn all() -> PathBuf {
    crate::keeping::folder()
}
/// The game has none open while this is held (it waits meanwhile). Waited for so long at the most.
pub fn quiet(long: Duration) -> Option<impl Drop> {
    let since = Instant::now();
    loop {
        match OPEN.try_lock() {
            Ok(o) if o.is_none() => return Some(o),
            Err(TryLockError::Poisoned(o)) => return Some(o.into_inner()),
            // (Let go of before the rest: the match would hold it all the while, and whoever is at the save needs it.)
            o => drop(o),
        }
        if since.elapsed() >= long {
            return None;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}
/// The game ends: what is being written gets the time it needs to be kept.
pub fn at_the_end() {
    let since = Instant::now();
    let kept = quiet(Duration::from_secs(5)).is_some();
    if !kept || since.elapsed() > Duration::from_millis(5) {
        say!("the end waited {:.0} ms for a save{}", since.elapsed().as_secs_f64() * 1e3, if kept { "" } else { " that isn't kept yet" });
    }
}
/// Before the game begins: what waits beside its place since the last time goes there, and what was begun and never finished goes away.
pub fn start() {
    for (at, e) in saves::settle_all(&all(), true, is_ours) {
        say!("the save {} still isn't in its place: {e}", at.display());
    }
    // (Versions before 2026-12-29 kept the one before beside each file, and gave them other names in turn: after a stop in between only that one is there.)
    for at in config::keeping::NAMES.iter().map(|n| all().join(n).join(DATA)) {
        let before = at.with_extension("dat.before");
        if !at.exists() && before.is_file() && std::fs::rename(&before, &at).is_ok() {
            say!("a save was only half written the last time; the one before it is back");
        }
    }
}
/// A file of the open save, to read or to write.
pub fn file(rest: &Path, write: bool) -> Option<PathBuf> {
    let mut open = OPEN.lock().unwrap();
    let o = open.as_mut()?;
    if write {
        if o.new.is_none() {
            o.new = saves::beside(&o.at).inspect_err(|e| say!("the save {} can't be written: {e}", o.at.display())).ok();
        }
        return Some(o.new.as_ref()?.join(rest));
    }
    let new = o.new.as_ref().map(|n| n.join(rest)).filter(|p| p.is_file());
    new.or_else(|| Some(saves::lies(&o.at, rest.to_str()?))).filter(|p| p.is_file())
}
/// The engine's error for one of the system's.
fn error_for(e: &std::io::Error) -> u32 {
    match e.kind() {
        std::io::ErrorKind::StorageFull | std::io::ErrorKind::QuotaExceeded => NO_ROOM,
        _ => FAILED,
    }
}
/// A save that was written is the one there is from now on.
fn finish(o: &Open, new: &Path) -> std::io::Result<()> {
    let failed = o.failed != clib::stdio::failed();
    if failed || std::fs::metadata(new.join(DATA)).map_or(0, |m| m.len()) == 0 {
        // (The engine doesn't look at that either.)
        return Err(clib::stdio::why().filter(|_| failed).unwrap_or_else(|| std::io::Error::other("it has no data")));
    }
    crate::keeping::before_a_change();
    let since = Instant::now();
    let waits = saves::put(new, &o.at, false)?;
    say!("the save {} is kept ({:.0} ms)", o.at.file_name().unwrap_or_default().to_string_lossy(), since.elapsed().as_secs_f64() * 1e3);
    if let Some(e) = waits {
        say!("  but not in its place yet, another program is in the way: {e}");
    }
    Ok(())
}
/// Why the save that was closed last isn't kept (the engine's error; 0: it is).
static LOST: AtomicU32 = AtomicU32::new(0);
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
    Told(i32, i32),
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
                3 => Asked::Told(int(pointer(at + 0x58)), int(at + 0x38)),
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
                    l.push(one("New Save", "Keeps your other saves."));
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
            // (By the system's number for it; `what`: 1 saving, 2 loading, 3 deleting. As another port of the author's has them, `crates/iss/src/dialogs.rs`.)
            Asked::Told(n, what) => {
                let (text, two) = match n {
                    1 => ("There are no saves.", false),
                    2 if what == 2 => ("Load this save?", true),
                    2 if what == 3 => ("Delete this save?", true),
                    2 => ("Save the game?", true),
                    3 => ("Overwrite this save?", true),
                    4 | 8 => ("There isn't enough space to save.", false),
                    6 => ("This save is damaged.", false),
                    7 if what == 2 => ("The game was loaded.", false),
                    7 if what == 3 => ("The save was deleted.", false),
                    7 => ("The game was saved.", false),
                    _ => ("Please wait.", false),
                };
                let l = if two { vec![one("Yes", ""), one("No", "")] } else { vec![one("OK", "")] };
                (ask(Question { title: String::new(), text: say(text).into(), answers: l }) == Some(0)) as u64
            }
            Asked::Error(n) => {
                let text = format!("{} (0x{n:08X})", say("There is a problem with your saves."));
                (ask(Question { title: String::new(), text, answers: vec![one("OK", "")] }) == Some(0)) as u64
            }
        }
    }
}
/// A save as the player knows it: what the game called it, and when it was written.
fn kept(name: &str) -> crate::pages::Answer {
    let folder = all().join(name);
    let about = std::fs::read_to_string(saves::lies(&folder, ABOUT)).unwrap_or_default();
    let mut lines = about.lines().map(str::trim).filter(|l| !l.is_empty());
    let label = lines.next().unwrap_or(name).to_string();
    let time = std::fs::metadata(saves::lies(&folder, DATA)).and_then(|m| m.modified()).ok().and_then(sys::time::on_the_wall);
    let right = time.map_or(String::new(), |[y, m, d, h, min]| format!("{y}-{m:02}-{d:02}  {h:02}:{min:02}"));
    let kind = config::texts::say(if name.contains("Auto") { "Saved by the game at a checkpoint." } else { "Saved by you." });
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
        let (at, title) = (all().join(&name), text(title));
        let mut open = OPEN.lock().unwrap();
        let mut save = Open { at: at.clone(), new: None, failed: clib::stdio::failed() };
        if title.is_empty() {
            // (One of inFAMOUS Second Son's of the same name is none of ours, though the game would read it.)
            if !is_ours(&name, &at) {
                return;
            }
            // (One that waited for another program has its chance here. And one that can't be read just now isn't damaged: the engine would go on with an older one.)
            let _ = saves::settle(&at);
            let _ = files_kept::patiently(saves::SHORT, || std::fs::File::open(saves::lies(&at, DATA)));
            if !saves::lies(&at, DATA).is_file() {
                return;
            }
        } else {
            // (Where one of the other game's lies, none of ours comes: the player is told.)
            let free = saves::is_free(&all(), &name, is_ours);
            let begun = free.and_then(|()| saves::beside(&at)).and_then(|new| std::fs::write(new.join(ABOUT), format!("{title}\n{}\n", text(about))).map(|_| new));
            match begun {
                Ok(new) => save.new = Some(new),
                Err(e) => {
                    say!("the save {name} can't be written: {e}");
                    o.result = error_for(&e);
                    return;
                }
            }
        }
        let at = format!("/{ROOT}");
        o.at[..at.len()].copy_from_slice(at.as_bytes());
        o.result = 0;
        *open = Some(save);
        // The engine counts how many are open.
        unsafe { *(host::at(0x1133a80) as *mut i32) += 1 };
        say!("the save {name} is opened to {}", if title.is_empty() { "read" } else { "write" });
    }
    fn sceSaveDataUmount(_at: *const u8) -> i32 {
        // (Held until all of it is kept: whoever ends the program or changes the saves waits for that.)
        let mut open = OPEN.lock().unwrap();
        // (Read only: nothing changes.)
        let r = open.as_ref().and_then(|o| Some((o, o.new.as_ref()?))).map_or(Ok(()), |(o, new)| finish(o, new));
        let name = open.take().map(|o| o.at);
        match r {
            Ok(()) => 0,
            Err(e) => {
                say!("the save {} isn't kept: {e}", name.unwrap_or_default().display());
                LOST.store(error_for(&e), Relaxed);
                error_for(&e) as i32
            }
        }
    }
    /// Writes one: 0, or an error, which the engine tells the player.
    fn write(saved: usize, slot: i32, blocks: *mut i32) -> u32 {
        LOST.store(0, Relaxed);
        let r = own::write_save()(saved, slot, blocks);
        let r = if r == 0 { LOST.swap(0, Relaxed) } else { r };
        // SAFETY: the caller's place for how much room it takes, which the engine sets only where there is too little, and hands on for every error.
        if r != 0 && !blocks.is_null() {
            unsafe { *blocks = 0 };
        }
        r
    }
    /// Which saves there are, by the beginning of their names; the newest first where that is asked.
    fn sceSaveDataDirNameSearch(s: *const Search, f: *mut Found) -> i32 {
        let (s, f) = unsafe { (&*s, &mut *f) };
        let wanted = if s.name.is_null() { String::new() } else { unsafe { clib::string(s.name) } };
        let fits = |n: &str| match wanted.split_once('%') {
            Some((begin, _)) => n.starts_with(begin),
            None => wanted.is_empty() || n == wanted,
        };
        let folder = all();
        let mut l: Vec<(SystemTime, String)> = saves::names(&folder, DATA, is_ours).into_iter().filter(|n| n.len() < 32 && fits(n)).filter_map(|name| {
            let time = std::fs::metadata(saves::lies(&folder.join(&name), DATA)).and_then(|m| m.modified()).ok()?;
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
    write_save (also): 0x22a5e0, fn(usize, i32, *mut i32) -> u32, write;
    ask: 0x227d90, fn(*const u32, *mut [u8; 32]) -> u64, ask;
}
crate::system! {
    sceSaveDataUmount, sceSaveDataDirNameSearch,
    sceSaveDataTerminate = fine as *const () as usize,
}
