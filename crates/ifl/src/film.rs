//! Films for test runs: every so many frames shown, at a fraction of their size, into `<own folder>/<name>/` with `times.txt` (each
//! picture's number, its frame, the game's clock 0 then in 1/1440 s, and the log's seconds then: real time, for what goes by it). For looking at motion at two frame rates side by side:
//! at a pretended 450 every 15th frame stands beside every frame at 30 (`tools/filmsheet.py`).

use crate::say;
use std::path::PathBuf;
use std::sync::Mutex;

struct Film {
    dir: PathBuf,
    left: u32,
    every: u64,
    shrink: u32,
    /// The frame the next picture is of (0: the next frame that ends).
    next: u64,
    number: u32,
    times: String,
}
static FILM: Mutex<Option<Film>> = Mutex::new(None);

/// The game's clock 0 in 1/1440 s (`docs/ENGINE.md`, Time).
pub fn clock() -> i32 {
    // SAFETY: a word of the program's own data.
    unsafe { *((host::at(0xf297a0) + 4) as *const i32) }
}

/// Begins a film of so many pictures, one every `every` frames, `shrink` pixels each way made one. One at a time: a new one ends the last.
pub fn start(name: &str, pictures: u32, every: u32, shrink: u32) {
    done();
    let dir = crate::places::own().join(name);
    if let Err(e) = std::fs::create_dir_all(&dir) {
        return say!("the film {name} can't be made: {e}");
    }
    *FILM.lock().unwrap() = Some(Film { dir, left: pictures.max(1), every: every.max(1) as u64, shrink: shrink.max(1), next: 0, number: 0, times: String::new() });
}

/// A frame ends: the picture the film wants of it, if any (`shown`: where the picture to be shown lies, as the renderer names it).
pub fn wanted(frame: u64, shown: usize) -> Option<draw::Wanted> {
    let mut g = FILM.lock().unwrap();
    let f = g.as_mut()?;
    if frame < f.next {
        return None;
    }
    f.next = frame + f.every;
    let file = f.dir.join(format!("{:05}.png", f.number));
    f.times += &format!("{:05} {frame} {} {:.4}\n", f.number, clock(), crate::log::seconds());
    f.number += 1;
    f.left -= 1;
    let w = (shown, 0, file, 1.0, f.shrink);
    if f.left == 0 {
        finish(g.take());
    }
    Some(w)
}

/// A picture between two frames comes: the same, while the film takes every frame. (The next frame may have ended by then. Until 2026-12-27 a film had none of those that came so late, and just
/// they were the ones that were wrong.)
pub fn between(frame: u64, i: usize, part: f64, shown: usize) -> Option<draw::Wanted> {
    let mut g = FILM.lock().unwrap();
    let f = g.as_mut().filter(|f| f.every == 1)?;
    // (Named after the frame's own picture.)
    let n = f.next.checked_sub(frame).filter(|n| *n > 0).and_then(|n| f.number.checked_sub(n as u32))?;
    f.times += &format!("{n:05}-{} {:.4} {} {:.4}\n", i + 1, frame as f64 + part, clock(), crate::log::seconds());
    Some((shown, 0, f.dir.join(format!("{n:05}-{}.png", i + 1)), 1.0, f.shrink))
}

fn finish(f: Option<Film>) {
    if let Some(f) = f {
        if let Err(e) = std::fs::write(f.dir.join("times.txt"), &f.times) {
            say!("the film's times can't be written: {e}");
        }
        say!("film {}: {} pictures", f.dir.file_name().unwrap_or_default().to_string_lossy(), f.number);
    }
}

/// Ends a film under way where it is.
pub fn done() {
    let f = FILM.lock().unwrap().take();
    finish(f);
}
