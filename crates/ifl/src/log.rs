//! What the port tells: lines with the time and the thread, in a file and (asked for) on the console. Nothing personal: the player's own
//! folder, which has their name in it, becomes `~`.

use std::fs::File;
use std::io::Write;
use std::path::Path;
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

struct Log {
    start: Instant,
    file: Mutex<Option<File>>,
    console: bool,
}
static LOG: OnceLock<Log> = OnceLock::new();

/// Starts a new file.
pub fn start(file: &Path, console: bool) {
    let _ = LOG.set(Log { start: Instant::now(), file: Mutex::new(File::create(file).ok()), console });
}
/// Seconds since the log began, as its lines give them.
pub fn seconds() -> f64 {
    LOG.get().map_or(0.0, |l| l.start.elapsed().as_secs_f64())
}
pub fn line(text: std::fmt::Arguments) {
    let Some(l) = LOG.get() else { return eprintln!("{text}") };
    let t = l.start.elapsed().as_secs_f64();
    let who = clib::threads::name().map(str::to_string).or_else(|| std::thread::current().name().map(str::to_string)).unwrap_or_default();
    let s = config::paths::nobodys(&format!("{t:9.3} [{who}] {text}\n"));
    if let Ok(mut f) = l.file.lock()
        && let Some(f) = f.as_mut()
    {
        let _ = f.write_all(s.as_bytes());
    }
    if l.console {
        eprint!("{s}");
    }
}
/// What a program that is about to end still has to say. (The file may be held by this very thread, or by one that no longer runs: not waited for for long.)
pub fn last_words(text: std::fmt::Arguments) {
    let Some(l) = LOG.get() else { return eprintln!("{text}") };
    let who = clib::threads::name().map(str::to_string).or_else(|| std::thread::current().name().map(str::to_string)).unwrap_or_default();
    let s = config::paths::nobodys(&format!("{:9.3} [{who}] {text}\n", l.start.elapsed().as_secs_f64()));
    for _ in 0..100 {
        let mut f = match l.file.try_lock() {
            Ok(f) => f,
            Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner(),
            Err(std::sync::TryLockError::WouldBlock) => {
                std::thread::sleep(std::time::Duration::from_millis(5));
                continue;
            }
        };
        f.as_mut().map(|f| f.write_all(s.as_bytes()));
        break;
    }
    eprint!("{s}");
}
#[macro_export]
macro_rules! say {
    ($($t:tt)*) => { $crate::log::line(format_args!($($t)*)) };
}

/// What the game prints itself, a line at a time.
pub fn games(text: &str) {
    static REST: Mutex<String> = Mutex::new(String::new());
    let mut r = REST.lock().unwrap();
    r.push_str(text);
    while let Some(i) = r.find('\n') {
        let l: String = r.drain(..=i).collect();
        if !l.trim().is_empty() {
            say!("game: {}", l.trim_end());
        }
    }
}
