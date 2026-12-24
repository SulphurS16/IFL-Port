//! Getting anywhere for tests: the game's own warps to a mission and checkpoint, and its tree of missions to choose from. The game
//! still has both (its developers' menus for them are gone); the port asks for them from a test's list of steps.
//! What they are was read first in another port of the author's of the same engine (`docs/PROVENANCE.md`).

use crate::say;
use host::theirs;
use std::sync::Mutex;
use std::sync::mpsc::{Sender, channel};
use std::time::Duration;

theirs! {
    // (The missions' director, a mission, a checkpoint or -1 for its first, flags, -1, two that may be 0): queues a warp.
    warp: 0x5bb970, fn(usize, u64, u64, u32, u32, usize, usize) -> u8;
}
/// The missions' director, which the game's own warps go through.
const DIRECTOR: u32 = 0x8185fc0;
/// The tree of missions, checkpoints and the rest: all of them at 0x10, a table by number with the length at 0x20 and the
/// buckets at 0x28 (each: a sum, the number at 8, the task at 0x10, the next at 0x18).
const TASKS: u32 = 0x81f5d60;
/// The developers' own flags for a warp to a mission (the game's name for them is `DevMsnWarpDefault`): respawn all, make the
/// checkpoint available, reset the subtasks, wait for the installation.
pub const DEVELOPERS: u32 = 0x38001;

type Job = Box<dyn FnOnce() + Send>;
static JOBS: Mutex<Vec<Job>> = Mutex::new(Vec::new());

/// Called on the game's main thread at the end of each frame.
pub fn frame() {
    let l = std::mem::take(&mut *JOBS.lock().unwrap());
    l.into_iter().for_each(|j| j());
}
/// Has the game's main thread do something, and waits for it.
pub fn there<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Result<T, String> {
    let (tx, rx): (Sender<T>, _) = channel();
    JOBS.lock().unwrap().push(Box::new(move || {
        let _ = tx.send(f());
    }));
    rx.recv_timeout(Duration::from_secs(60)).map_err(|_| "the game's main thread doesn't come by".to_string())
}

fn read<T: Copy>(at: usize) -> T {
    // SAFETY: the engine's own objects, read on its main thread while nothing changes them.
    unsafe { (at as *const T).read_unaligned() }
}

/// All tasks, a line each: number, kind (3 a mission, 4 a checkpoint), state (1 under way, 2 and more done), flags, the number of
/// its parent; then indented by depth.
fn tasks() -> Result<String, String> {
    let t = host::at(TASKS);
    let (all, buckets, n) = (read::<usize>(t + 0x10), read::<usize>(t + 0x28), read::<u32>(t + 0x20) as usize);
    if all == 0 || buckets == 0 || n == 0 || n > 1 << 20 {
        return Err("no tasks are loaded".into());
    }
    struct Task {
        number: u64,
        kind: u8,
        state: u8,
        flags: u8,
        parent: Option<u64>,
    }
    let mut l = Vec::new();
    for b in 0..n {
        let mut e = read::<usize>(buckets + b * 8);
        while e != 0 && l.len() < 100_000 {
            let task = read::<usize>(e + 0x10);
            if task != 0 {
                let p = read::<i16>(task + 10);
                let parent = (p >= 0).then(|| read::<usize>(all + p as usize * 8)).filter(|p| *p != 0).map(|p| read::<u64>(p));
                l.push(Task { number: read(task), kind: read(task + 8), state: read(task + 0x10), flags: read(task + 0x44), parent });
            }
            e = read::<usize>(e + 0x18);
        }
    }
    // As a tree, children in the order of their numbers.
    let mut out = String::new();
    fn under(l: &[Task], of: Option<u64>, depth: usize, out: &mut String) {
        let mut c: Vec<&Task> = l.iter().filter(|t| t.parent == of).collect();
        c.sort_by_key(|t| t.number);
        for t in c {
            *out += &format!("{}{:016x} kind {} state {} flags {:x}\n", "  ".repeat(depth), t.number, t.kind, t.state, t.flags);
            if depth < 16 {
                under(l, Some(t.number), depth + 1, out);
            }
        }
    }
    let numbers: std::collections::HashSet<u64> = l.iter().map(|t| t.number).collect();
    let tops: Vec<Option<u64>> = {
        let mut v: Vec<Option<u64>> = l.iter().map(|t| t.parent).filter(|p| p.is_none_or(|p| !numbers.contains(&p))).collect();
        v.sort();
        v.dedup();
        v
    };
    for top in tops {
        under(&l, top, 0, &mut out);
    }
    Ok(out)
}
/// Writes the tree of tasks into a file.
pub fn list(file: &std::path::Path) {
    match there(tasks).and_then(|r| r) {
        Ok(l) => {
            say!("{} tasks, in {}", l.lines().count(), file.display());
            if let Err(e) = std::fs::write(file, l) {
                say!("the tasks can't be written: {e}");
            }
        }
        Err(e) => say!("no tasks: {e}"),
    }
}
host::for_game! {
    /// The game's own jumps, told in the log of a test run: a list of steps can ask for the same ones.
    fn told(director: usize, mission: u64, checkpoint: u64, flags: u32, who: u32, a: usize, b: usize) -> u8 {
        let r = theirs::warp()(director, mission, checkpoint, flags, who, a, b);
        say!("the game's own warp: {mission:x} {checkpoint:x} {flags:x} ({who:x} {a:x} {b:x}): {r}");
        r
    }
}
/// The places it asks for them (the seventh is a warp's own second try).
pub fn calls() -> Vec<host::Call> {
    [0x100200, 0x2f68b2, 0x2f6929, 0x2f69b9, 0x5bb933, 0x5bc40f].map(|at| host::Call { at, from: 0x5bb970, ours: told as *const () as usize, hand: &[] }).into()
}
/// Asks the game for a warp to a mission's checkpoint (None: its first). While a scene or another warp runs the game refuses;
/// it is asked again for up to two minutes.
/// `with`: a description that goes along (0: none), as the arenas' jumps have one.
pub fn to(mission: u64, checkpoint: Option<u64>, flags: u32, with: usize) {
    for _ in 0..240 {
        match there(move || theirs::warp()(host::at(DIRECTOR), mission, checkpoint.unwrap_or(u64::MAX), flags, u32::MAX, with, 0)) {
            Ok(0) => std::thread::sleep(Duration::from_millis(500)),
            Ok(_) => return say!("a warp to {mission:016x} {checkpoint:x?} is under way"),
            Err(e) => return say!("no warp: {e}"),
        }
    }
    say!("the game won't warp to {mission:016x} {checkpoint:x?}");
}
