//! The trophies: which the player has earned, and when.
//!
//! The game has a small layer of its own for them (an object with a flag each, 0x62d840 to 0x62e120), whose thread asked the console. Here they lie in `trophies.txt` in the
//! player's folder, a line each: `trophy <number> <seconds since 1970>` (as other ports of the author's write them, so that their shared launcher can read it). The first
//! one is the platinum, which the console gave by itself once all others were there; so does the port. A note in the picture says that one was earned.
//!
//! What they are called stands in the player's copy (`sce_sys/trophy/trophy00.trp`), sealed for the console. Where the player's own tools have opened it (the texts lie
//! there as `.SFM` instead of `.ESFM` then) the names are shown, else only how many there are. The port opens nothing.

use crate::{places, say};
use config::texts;
use host::{for_game, ours};
use pages::{Draw, Letters, Rect, Style};
use std::collections::{BTreeMap, VecDeque};
use std::sync::Mutex;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

const FILE: &str = "trophies.txt";
/// Room for flags in the game's object.
const ROOM: usize = 26;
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

/// What the player's copy says of them: how many there are, and their names in a language, if they can be read.
#[derive(Default)]
struct Set {
    count: u32,
    names: BTreeMap<u32, String>,
}
/// A `.trp`: 0xDCA24D00, a version, the size, how many files, how long an entry; then the entries (a name of 32 bytes, where, how long).
fn set(b: &[u8], languages: &[u32]) -> Option<Set> {
    let word = |o: usize| Some(u32::from_be_bytes(b.get(o..o + 4)?.try_into().ok()?) as usize);
    if word(0)? != 0xDCA2_4D00 {
        return None;
    }
    let (version, n, each) = (word(4)?, word(16)?.min(4096), word(20)?);
    let from = if version >= 2 { 0x60 } else { 0x40 };
    let files: Vec<(String, &[u8])> = (0..n)
        .filter_map(|i| {
            let e = b.get(from + i * each..)?.get(..48)?;
            let name = String::from_utf8_lossy(&e[..32]).trim_end_matches('\0').to_uppercase();
            let place = |o: usize| u64::from_be_bytes(e[o..o + 8].try_into().unwrap()) as usize;
            Some((name, b.get(place(32)..place(32).checked_add(place(40))?)?))
        })
        .collect();
    let count = files.iter().filter(|f| f.0.starts_with("TROP") && f.0.ends_with(".PNG")).count() as u32;
    let texts = languages.iter().map(|l| format!("TROP_{l:02}.SFM")).chain(["TROP.SFM".into()]).find_map(|w| files.iter().find(|f| f.0 == w)).map(|f| String::from_utf8_lossy(f.1));
    let between = |t: &str, a: &str, z: &str| t.split_once(a).and_then(|x| x.1.split_once(z)).map(|x| x.0.trim().to_string());
    let plain = |t: String| t.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&");
    let names = texts.map_or(BTreeMap::new(), |t| t.split("<trophy ").skip(1).filter_map(|t| Some((between(t, "id=\"", "\"")?.parse().ok()?, plain(between(t, "<name>", "</name>")?)))).collect());
    Some(Set { count, names })
}
fn of_the_copy() -> Set {
    // (The console's numbers for the four languages the game has.)
    let language = crate::system::LANGUAGE.load(std::sync::atomic::Ordering::Relaxed);
    let languages: &[u32] = match language { 2 | 22 => &[2, 22, 1], 3 | 20 => &[20, 3, 1], 7 | 17 => &[17, 7, 1], _ => &[1] };
    let l = places::get().game.iter().filter_map(|g| std::fs::read(g.join("sce_sys").join("trophy").join("trophy00.trp")).ok());
    let mut s = l.filter_map(|b| set(&b, languages)).next().unwrap_or_default();
    if s.count == 0 {
        s.count = 25;
    }
    s
}

/// One is earned. (Again: nothing happens.)
fn earn(n: u32, now: u64) {
    let mut l = EARNED.lock().unwrap();
    if n >= ROOM as u32 || l.contains_key(&n) {
        return;
    }
    l.insert(n, now);
    let s = of_the_copy();
    let note = |n: u32, l: &BTreeMap<u32, u64>| {
        say!("trophy {n} is earned, {} of {}", l.len(), s.count);
        NOTES.lock().unwrap().0.push_back(s.names.get(&n).cloned().unwrap_or_else(|| texts::fill("{} of {}", &[&l.len().to_string(), &s.count.to_string()])));
    };
    note(n, &l);
    if !l.contains_key(&0) && (1..s.count).all(|k| l.contains_key(&k)) {
        l.insert(0, now);
        note(0, &l);
    }
    let file = places::own().join(FILE);
    let new = file.with_extension("new");
    if let Err(e) = std::fs::write(&new, written(&l)).and_then(|_| std::fs::rename(&new, &file)) {
        say!("trophies: {FILE} can't be written: {e}");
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
        let l = std::fs::read_to_string(places::own().join(FILE)).map(|t| read(&t)).unwrap_or_default();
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
    fn ask(o: *mut u8, what: u64, which: u64) {
        if what as u32 == 1 && which < ROOM as u64 {
            earn(which as u32, now());
            // SAFETY: as above.
            EARNED.lock().unwrap().keys().for_each(|n| unsafe { *o.add(FLAGS + *n as usize) = 1 });
        }
    }
    fn end(_o: *mut u8) {}
}
ours! {
    start: 0x62d840, fn(*mut u8), start;
    ask: 0x62d970, fn(*mut u8, u64, u64), ask;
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
    let head = texts::say("Trophy earned").to_uppercase();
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
    #[test]
    fn names_only_where_they_lie_open() {
        // Two files: a picture, and texts that are open or sealed.
        let make = |texts: &str| {
            let xml = "<trophyconf><trophy id=\"000\" ttype=\"P\"><name>A &amp; B</name></trophy><trophy id=\"001\" ttype=\"B\"><name>C</name></trophy></trophyconf>";
            let mut b = vec![0u8; 0x60 + 3 * 64];
            [0xDCA2_4D00u32, 3, 0, 0, 3, 64].iter().enumerate().for_each(|(i, w)| b[i * 4..i * 4 + 4].copy_from_slice(&w.to_be_bytes()));
            for (i, (name, data)) in [("TROP000.PNG", "x"), ("TROP001.PNG", "y"), (texts, xml)].into_iter().enumerate() {
                let (at, e) = (b.len() as u64, 0x60 + i * 64);
                b[e..e + name.len()].copy_from_slice(name.as_bytes());
                b[e + 32..e + 40].copy_from_slice(&at.to_be_bytes());
                b[e + 40..e + 48].copy_from_slice(&(data.len() as u64).to_be_bytes());
                b.extend(data.bytes());
            }
            b
        };
        let s = set(&make("TROP_01.SFM"), &[17, 1]).unwrap();
        assert_eq!((s.count, s.names.get(&0).map(String::as_str), s.names.get(&1).map(String::as_str)), (2, Some("A & B"), Some("C")));
        assert!(set(&make("TROP_01.ESFM"), &[1]).unwrap().names.is_empty() && set(b"nothing", &[1]).is_none());
    }
}
