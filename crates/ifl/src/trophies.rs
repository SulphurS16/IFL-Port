//! The trophies: which the player has earned, and when.
//!
//! The game has a small layer of its own for them (an object with a flag each, 0x62d840 to 0x62e120), whose thread asked the console. Here they lie in `trophies.txt` in the
//! player's folder, a line each: `trophy <number> <seconds since 1970>` (as other ports of the author's write them, so that their shared launcher can read it). The first
//! one is the platinum, which the console gave by itself once all others were there; so does the port. A note in the picture says that one was earned.
//!
//! What they are called stands among the game's own texts, in the player's language. (The console took the names from `sce_sys/trophy/trophy00.trp`, where they are
//! sealed; its pictures aren't, and by them the numbers here were put to the names.)

use crate::{places, say};
use config::texts;
use host::{for_game, ours};
use pages::{Draw, Letters, Rect, Style};
use std::collections::{BTreeMap, VecDeque};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering::SeqCst};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const FILE: &str = "trophies.txt";
/// Room for flags in the game's object.
const ROOM: usize = 26;
/// Where the one object of that layer stands (0x103120 to 0x103150 hand it on).
const OBJECT: u32 = 0x81f9c38;
/// Of its object: it can't be used; the console knows of it; the flags; the flags are known.
const FAILED: usize = 0;
const READY: usize = 0x78;
const FLAGS: usize = 0x84;
const KNOWN: usize = 0x9d;

/// Those earned, with the time.
static EARNED: Mutex<BTreeMap<u32, u64>> = Mutex::new(BTreeMap::new());
/// Notes to be shown, one after the other, and since when the first one is.
static NOTES: Mutex<(VecDeque<String>, Option<Instant>)> = Mutex::new((VecDeque::new(), None));

fn read(text: &str) -> BTreeMap<u32, u64> {
    text.lines()
        .filter_map(|l| {
            let mut w = l.strip_prefix("trophy ")?.split_whitespace();
            Some((w.next()?.parse().ok().filter(|n| *n < ROOM as u32)?, w.next()?.parse().ok()?))
        })
        .collect()
}
fn written(l: &BTreeMap<u32, u64>) -> String {
    let lines: String = l.iter().map(|(n, t)| format!("trophy {n} {t}\n")).collect();
    format!("# Trophies earned: number, and when (seconds since 1970).\n{lines}")
}

/// The game's texts with their names and with what they ask for, in the order of their numbers.
const NAMES: [(&str, &str); 25] = [
    ("u_trophy_fl_platinum_name", "u_trophy_fl_platinum_desc"),
    ("u_trophy_fl_ddt_complete_name", "u_trophy_fl_ddt_complete_desc"),
    ("u_trophy_fl_ow1_complete_name", "u_trophy_fl_ow1_complete_desc"),
    ("u_trophy_fl_ow2_complete_name", "u_trophy_fl_ow2_complete_desc"),
    ("u_trophy_fl_story_complete_name", "u_trophy_fl_story_complete_desc"),
    ("u_trophy_fl_all_lumens_name", "u_trophy_fl_all_lumens_desc"),
    ("u_trophy_fl_all_drones_name", "u_trophy_fl_all_drones_desc"),
    ("u_trophy_fl_all_races_name", "u_trophy_fl_all_races_desc"),
    ("u_trophy_fl_all_graffiti_name", "u_trophy_fl_all_graffiti_desc"),
    ("u_trophy_fl_all_upgrades_name", "u_trophy_fl_all_upgrades_desc"),
    ("u_trophy_fl_25_challenges_name", "u_trophy_fl_25_challenges_desc"),
    ("u_trophy_fl_50_challenges_name", "u_trophy_fl_50_challenges_desc"),
    ("u_trophy_fl_75_challenges_name", "u_trophy_fl_75_challenges_desc"),
    ("u_trophy_fl_all_challenges_name", "u_trophy_fl_all_challenges_desc"),
    ("u_ctr1_challenge_score_lv5_title", "u_trophy_ctr_challenge_score_generic_desc"),
    ("u_ctr1b_challenge_score_lv5_title", "u_trophy_ctr_challenge_score_generic_desc"),
    ("u_ctr2b_challenge_score_lv5_title", "u_trophy_ctr_challenge_score_generic_desc"),
    ("u_ctr2_challenge_score_lv5_title", "u_trophy_ctr_challenge_score_generic_desc"),
    ("u_ctr3_challenge_score_lv5_title", "u_trophy_ctr_challenge_score_generic_desc"),
    ("u_ctr_challenge_hack_turret_trainer3_title", "u_trophy_ctr_challenge_hack_turret_desc"),
    ("u_ctr_challenge_hostage3_title", "u_trophy_ctr_challenge_hostage_saves_desc"),
    ("u_challenge_highscore2_title", "u_trophy_ctr_challenge_total_score_desc"),
    ("u_challenge_ionic_kills1_title", "u_trophy_challenge_ionic_kills_desc"),
    ("u_ctr3a_challenge_consec_rocket_kills2_title", "u_trophy_challenge_consec_rocket_kills_desc"),
    ("u_ctr1b_challenge_tkblast_weakkills2_title", "u_trophy_challenge_tkblast_weakkills_desc"),
];
/// Those that tell of the story: hidden until they are earned, as on the console.
const HIDDEN: std::ops::RangeInclusive<usize> = 1..=4;

/// One of them as a page shows it: its name, what it asks for, and when it was earned.
pub struct Shown {
    pub name: String,
    pub asks: String,
    pub earned: Option<SystemTime>,
}
pub fn all() -> Vec<Shown> {
    let l = EARNED.lock().unwrap();
    let shown = |n: usize| {
        let earned = l.get(&(n as u32)).map(|t| UNIX_EPOCH + std::time::Duration::from_secs(*t));
        if HIDDEN.contains(&n) && earned.is_none() {
            return Shown { name: texts::say("Hidden Trophy").into(), asks: texts::say("Its name shows once you earn it.").into(), earned };
        }
        let text = |t: &str| crate::menus::named(t).unwrap_or_else(|| format!("{n}"));
        Shown { name: text(NAMES[n].0), asks: text(NAMES[n].1), earned }
    };
    (0..NAMES.len()).map(shown).collect()
}

/// How many are earned, of how many.
pub fn count() -> (usize, usize) {
    (EARNED.lock().unwrap().len(), NAMES.len())
}

/// One is earned. (Again: nothing happens.)
fn earn(n: u32, now: u64) {
    let mut l = EARNED.lock().unwrap();
    if n >= ROOM as u32 || l.contains_key(&n) {
        return;
    }
    l.insert(n, now);
    let note = |n: u32, l: &BTreeMap<u32, u64>| {
        let name = NAMES.get(n as usize).and_then(|t| crate::menus::named(t.0));
        say!("trophy {n} ({}) is earned, {} of {}", name.as_deref().unwrap_or("without a name"), l.len(), NAMES.len());
        NOTES.lock().unwrap().0.push_back(name.unwrap_or_else(|| texts::fill("{} of {}", &[&l.len().to_string(), &NAMES.len().to_string()])));
    };
    note(n, &l);
    if !l.contains_key(&0) && (1..NAMES.len() as u32).all(|k| l.contains_key(&k)) {
        l.insert(0, now);
        note(0, &l);
    }
    WAITS.fetch_add(1, SeqCst);
    // (Not on the game's own thread: the disk may take a moment, and so may a virus scanner that has the file open.)
    if let Err(e) = std::thread::Builder::new().name("trophies".into()).spawn(keep) {
        WAITS.fetch_sub(1, SeqCst);
        say!("trophies: {FILE} can't be written: {e}");
    }
}
/// How many times the file is still to be written.
static WAITS: AtomicU32 = AtomicU32::new(0);
fn keep() {
    static ONE: Mutex<()> = Mutex::new(());
    let one = ONE.lock().unwrap();
    let file = places::own().join(FILE);
    // (What a file holds that couldn't be read at the start goes along, or nothing is written over it.)
    let r = settings::read(&file).map_err(|e| format!("can't be read ({e}), so nothing is written over it")).and_then(|t| {
        let mut l = EARNED.lock().unwrap();
        t.iter().flat_map(|t| read(t)).for_each(|(n, t)| _ = l.entry(n).and_modify(|x| *x = t.min(*x)).or_insert(t));
        let t = written(&l);
        drop(l);
        files_kept::replace(&file, t.as_bytes()).map_err(|e| format!("can't be written: {e}"))
    });
    if let Err(e) = r {
        say!("trophies: {FILE} {e}");
    }
    drop(one);
    WAITS.fetch_sub(1, SeqCst);
}
/// The game ends: what was earned is written down first.
pub fn at_the_end() {
    let since = Instant::now();
    while WAITS.load(SeqCst) > 0 && since.elapsed() < Duration::from_secs(3) {
        std::thread::sleep(Duration::from_millis(5));
    }
}
fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}
/// For a list of steps: as if the game had given it.
pub fn as_if(n: u32) {
    earn(n, now());
}

for_game! {
    fn start(o: *mut u8) {
        let l = match settings::read(&places::own().join(FILE)) {
            Ok(t) => t.map(|t| read(&t)).unwrap_or_default(),
            Err(e) => {
                say!("trophies: {FILE} can't be read: {e}");
                Default::default()
            }
        };
        // SAFETY: the engine's own object.
        unsafe {
            *o.add(FAILED) = 0;
            o.add(READY).cast::<u32>().write(1);
            l.keys().for_each(|n| *o.add(FLAGS + *n as usize) = 1);
            *o.add(KNOWN) = 1;
        }
        *EARNED.lock().unwrap() = l;
    }
    /// What the engine's thread was asked for: 1, a trophy is earned (else only to look at them again, or to end).
    ///
    /// (`_o` isn't the object: the engine's own never looks at it, so who calls leaves whatever is there. Until 2026-12-26 the flag was set by it: a byte somewhere else in the engine's data,
    /// and in another build of the port the end of the game at the first trophy. `tools/re/unread.py` finds such.)
    fn ask(_o: usize, what: u64, which: u64) {
        if what as u32 == 1 && which < ROOM as u64 {
            earn(which as u32, now());
            // SAFETY: as above; there is one, and this is where it stands.
            EARNED.lock().unwrap().keys().for_each(|n| unsafe { *((host::at(OBJECT) + FLAGS + *n as usize) as *mut u8) = 1 });
        }
    }
    fn end(_o: *mut u8) {}
}
ours! {
    start: 0x62d840, fn(*mut u8), start;
    ask: 0x62d970, fn(usize, u64, u64), ask;
    end: 0x62da60, fn(*mut u8), end;
}

/// A note stands so long, and comes and goes in so much of it.
const STANDS: f32 = 6.0;
const COMES: f32 = 0.35;
/// The note there is just now, in the upper left corner.
pub fn draw() -> Vec<Draw> {
    let mut l = NOTES.lock().unwrap();
    let Some(text) = l.0.front().cloned() else { return Vec::new() };
    let t = l.1.get_or_insert_with(Instant::now).elapsed().as_secs_f32();
    if t > STANDS {
        l.0.pop_front();
        l.1 = None;
        return Vec::new();
    }
    drop(l);
    let strength = (t / COMES).min((STANDS - t) / COMES).clamp(0.0, 1.0);
    let (title, body) = (Style { font: 1, size: 40.0 }, Style { font: 0, size: 32.0 });
    let head = texts::upper(texts::say("Trophy Earned"));
    let letters = crate::paper::Theirs;
    let wide = letters.width(title, &head).max(letters.width(body, &text)) + 56.0;
    // (On the left, beside the sign for the directional buttons: on the right callers have their picture. It slides in from the side.)
    let left = crate::display::wide() as f32 * -0.5 + 150.0 - (1.0 - strength) * 60.0;
    let at = Rect::new(left, 380.0, left + wide.max(300.0), 486.0);
    let all = Rect::new(-4000.0, -540.0, 4000.0, 540.0);
    let x = at.left + 28.0;
    vec![
        Draw::Box { at, colour: [0.03, 0.028, 0.028, 0.86 * strength], clip: all },
        Draw::Box { at: Rect::new(at.left, at.bottom, at.left + 6.0, at.top), colour: [1.0, 0.698, 0.047, strength], clip: all },
        Draw::Text { x, y: 456.0, style: title, colour: [1.0, 0.698, 0.047, strength], text: head, clip: all },
        Draw::Text { x, y: 412.0, style: body, colour: [1.0, 1.0, 1.0, 0.92 * strength], text, clip: all },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_file_is_read_as_it_was_written() {
        let l = BTreeMap::from([(3, 1_798_055_101), (0, 5)]);
        assert_eq!(read(&written(&l)), l);
        assert_eq!(read("trophy 99 1\ntrophy x\n# trophy 1 1\ntrophy 2 7 more\n"), BTreeMap::from([(2, 7)]));
    }
}
