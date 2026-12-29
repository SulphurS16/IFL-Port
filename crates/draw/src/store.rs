//! What the driver made of the game's programs, kept on disk: making one takes it a tenth of a second, taking it from here a
//! thousandth. In a folder for each card with its driver (a new driver makes everything anew; the old one's folder goes once it wasn't
//! used for two weeks): one file with all data, each piece once, and a file that says where all that lies.
//!
//! Four kinds of entries: the driver's pieces; for each pipeline, by the driver's key, the names of the pieces it is made of; for each program (and part of
//! pipelines) by a name of ours the driver's key; and what its translation says of a program (`shaders::Shader::said`). With the last two a start neither
//! translates a program nor asks the driver for a key: both hold for one translator (`Programs`' mark is in their names), so after a change of it
//! programs are translated once more, and found by the driver's key where that is still the same. (After other ports of the author's
//! ports, which found that out.)
//!
//! Each entry has a sum, so whatever an end in the middle of writing leaves behind is noticed and made again.

use gpu::{Gpu, Keeper};
use parking_lot::{Mutex, RwLock};
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};

/// A file larger than this is looked through at the start: what today's translator has no name for goes, if that is half of it or more.
const LARGE: u64 = 1 << 30;
/// Changes when entries are written otherwise.
const FORM: &str = "4";
/// The folder of the marks that say what was prepared, for each card with its driver (`Programs::set_prepared`).
pub const PREPARED: &str = "prepared";
/// A folder of another card or driver not used for so long goes.
const UNUSED: std::time::Duration = std::time::Duration::from_secs(14 * 24 * 3600);
/// The kinds of entries, the first letter of their names.
const PIECE: u8 = b'k';
const PIPELINE: u8 = b'p';
const NAME: u8 = b'n';
const SAID: u8 = b's';

#[derive(Clone, Copy)]
struct Place {
    at: u64,
    size: u64,
    sum: u64,
}
struct Writing {
    data: File,
    places: File,
    end: u64,
}
pub struct Store {
    /// The data, opened several times: Windows lets one thread at a time read through a file as opened once.
    data: Vec<File>,
    places: RwLock<HashMap<Vec<u8>, Place>>,
    writing: Mutex<Writing>,
    /// Something couldn't be written: the disk is full, most likely.
    refused: AtomicBool,
}

fn sum(b: &[u8]) -> u64 {
    b.chunks(8).fold(b.len() as u64 ^ 0x1F12_57ED, |h, c| {
        let mut w = [0u8; 8];
        w[..c.len()].copy_from_slice(c);
        (h ^ u64::from_le_bytes(w)).wrapping_mul(0x9E37_79B9_7F4A_7C15).rotate_left(29)
    })
}
/// How long a line in the second file is: the key (its length in front, 39 bytes of room), where, how long, the sum, the line's own sum.
const LINE: usize = 72;
fn line(key: &[u8], p: &Place) -> [u8; LINE] {
    let mut l = [0u8; LINE];
    l[0] = key.len() as u8;
    l[1..1 + key.len()].copy_from_slice(key);
    [p.at, p.size, p.sum].iter().enumerate().for_each(|(i, v)| l[40 + i * 8..48 + i * 8].copy_from_slice(&v.to_le_bytes()));
    let s = sum(&l[..64]);
    l[64..].copy_from_slice(&s.to_le_bytes());
    l
}
fn place(l: &[u8]) -> Option<(Vec<u8>, Place)> {
    let w = |i: usize| u64::from_le_bytes(l[i..i + 8].try_into().unwrap());
    let n = l[0] as usize;
    (n > 0 && n < 40 && sum(&l[..64]) == w(64)).then(|| (l[1..1 + n].to_vec(), Place { at: w(40), size: w(48), sum: w(56) }))
}
impl Store {
    /// `folder`: where all cards' folders lie. `mark`: of the translator, as the names of what it made begin. None: the driver gives nothing to keep.
    pub fn open(g: &Gpu, folder: &Path, mark: u64) -> Result<Option<Store>, String> {
        let Some(name) = g.pieces_hold_for() else { return Ok(None) };
        let here = folder.join(format!("{name}-{FORM}"));
        std::fs::create_dir_all(&here).map_err(|e| format!("{}: {e}", here.display()))?;
        // (Its time says when it was used last.)
        let _ = std::fs::write(here.join("used"), []);
        // Other cards' and drivers' folders go once they weren't used for two weeks: a PC may have two cards, a driver may be taken
        // back, and a tool between the port and the driver (a profiler) is another driver to it. (On 2026-12-22 the folder of the
        // driver under NVIDIA's profiler took the place of the plain one, 12,333 programs, and the next plain run took it back.)
        // (The marks of what was prepared lie among them and belong to none: until 2026-12-29 they went two weeks after they were made, and everything was to be prepared once more. Those of a card whose
        // folder goes go with it, or going back to it would find all ready and nothing there.)
        for old in std::fs::read_dir(folder).into_iter().flatten().flatten().filter(|e| e.path() != here && e.path().is_dir() && e.file_name() != PREPARED) {
            let used = std::fs::metadata(old.path().join("used")).or_else(|_| std::fs::metadata(old.path())).and_then(|m| m.modified());
            if used.is_ok_and(|t| t.elapsed().is_ok_and(|e| e > UNUSED)) {
                let _ = std::fs::remove_dir_all(old.path());
                let of = |n: &std::ffi::OsStr| n.to_string_lossy().split('-').next().map(str::to_string);
                let whose = of(&old.file_name()).filter(|w| w != name);
                for m in std::fs::read_dir(folder.join(PREPARED)).into_iter().flatten().flatten().filter(|m| whose.is_some() && of(&m.file_name()) == whose) {
                    let _ = std::fs::remove_file(m.path());
                }
            }
        }
        let s = Self::open_in(&here)?;
        if s.writing.lock().end < LARGE {
            return Ok(Some(s));
        }
        s.swept(&here, mark).map(Some)
    }
    fn open_in(here: &Path) -> Result<Store, String> {
        let (data, places) = (here.join("programs.bin"), here.join("programs.places"));
        let open = |p: &Path| File::options().create(true).append(true).read(true).open(p).map_err(|e| format!("{}: {e}", p.display()));
        let (d, mut l) = (open(&data)?, open(&places)?);
        let end = d.metadata().map_err(|e| e.to_string())?.len();
        let mut b = Vec::new();
        l.read_to_end(&mut b).map_err(|e| e.to_string())?;
        // (A line that was cut off would shift all behind it.)
        if b.len() % LINE != 0 {
            // (Who may only add to a file can't cut it.)
            let whole = (b.len() / LINE * LINE) as u64;
            File::options().write(true).open(&places).and_then(|f| f.set_len(whole)).map_err(|e| format!("{}: {e}", places.display()))?;
        }
        let there = b.chunks_exact(LINE).filter_map(place).filter(|(_, p)| p.at + p.size <= end).collect();
        let readers = (0..8).map(|_| open(&data)).collect::<Result<_, _>>()?;
        Ok(Store { data: readers, places: RwLock::new(there), writing: Mutex::new(Writing { data: d, places: l, end }), refused: AtomicBool::new(false) })
    }
    /// What today's translator (`mark`) has names for, in files of their own in the place of these, if that is less than half of it.
    fn swept(self, here: &Path, mark: u64) -> Result<Store, String> {
        let live = self.live(mark);
        let bytes: u64 = { let l = self.places.read(); live.iter().filter_map(|k| l.get(k)).map(|p| p.size).sum() };
        if bytes * 2 > self.writing.lock().end {
            return Ok(self);
        }
        let new = here.join("new");
        let _ = std::fs::remove_dir_all(&new);
        let done = (|| -> Option<()> {
            std::fs::create_dir_all(&new).ok()?;
            let to = Store::open_in(&new).ok()?;
            for k in &live {
                if let Some(b) = self.get(k) {
                    to.put(k, &b).ok()?;
                }
            }
            Some(())
        })();
        gpu::say(0, &format!("kept programs: {} MiB of {} MiB are today's{}", bytes >> 20, self.writing.lock().end >> 20, if done.is_some() { ", the rest goes" } else { "; the rest can't be thrown away" }));
        if done.is_none() {
            let _ = std::fs::remove_dir_all(&new);
            return Ok(self);
        }
        drop(self);
        // (Where it stops between these two, what stands in the list isn't in the data: its sums don't fit, and it is made again.)
        for f in ["programs.bin", "programs.places"] {
            // (Tried again for a while: a virus scanner may still be looking at what was just written.)
            let mut tries = 0;
            while let Err(e) = std::fs::rename(new.join(f), here.join(f)) {
                tries += 1;
                if tries > 100 {
                    return Err(format!("{}: {e}", here.join(f).display()));
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
        }
        let _ = std::fs::remove_dir_all(&new);
        Self::open_in(here)
    }
    /// All entries that names with this mark lead to.
    fn live(&self, mark: u64) -> HashSet<Vec<u8>> {
        let its = |k: &&Vec<u8>| matches!(k[0], NAME | SAID) && k.get(1..9) == Some(&mark.to_le_bytes()[..]);
        let names: Vec<Vec<u8>> = self.places.read().keys().filter(its).cloned().collect();
        let mut live: HashSet<Vec<u8>> = HashSet::new();
        for k in names {
            if k[0] == NAME
                && let Some(key) = self.get(&k)
                && let Some(l) = self.of(&key)
            {
                live.insert(named(PIPELINE, &key));
                live.extend(l.iter().map(|p| named(PIECE, p)));
            }
            live.insert(k);
        }
        live
    }
    fn get(&self, key: &[u8]) -> Option<Vec<u8>> {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        thread_local!(static ME: usize = NEXT.fetch_add(1, Relaxed));
        let data = &self.data[ME.with(|n| *n) % self.data.len()];
        let p = *self.places.read().get(key)?;
        let mut b = vec![0u8; p.size as usize];
        let mut n = 0;
        while n < b.len() {
            match sys::file::read_at(data, &mut b[n..], p.at + n as u64) {
                Ok(0) | Err(_) => return None,
                Ok(m) => n += m,
            }
        }
        (sum(&b) == p.sum).then_some(b)
    }
    /// All of it read once from beginning to end, so that the system has it at hand: what draws want lies all over it in thousands of places, and a hard disk would look for each of them while somebody
    /// plays. (After another port of the author's, its 0194ca1.)
    pub fn read_through(&self) {
        let (from, mut b, mut n) = (std::time::Instant::now(), vec![0u8; 4 << 20], 0u64);
        while let Ok(k @ 1..) = sys::file::read_at(&self.data[0], &mut b, n) {
            n += k as u64;
        }
        gpu::say(0, &format!("the kept programs are at hand: {} MiB read through in {} ms", n >> 20, from.elapsed().as_millis()));
    }
    fn put(&self, key: &[u8], b: &[u8]) -> std::io::Result<()> {
        let sum = sum(b);
        let mut w = self.writing.lock();
        let p = Place { at: w.end, size: b.len() as u64, sum };
        w.data.write_all(b)?;
        w.end += p.size;
        w.places.write_all(&line(key, &p))?;
        drop(w);
        self.places.write().insert(key.to_vec(), p);
        Ok(())
    }
}
/// Names in the file.
fn named(what: u8, key: &[u8]) -> Vec<u8> {
    std::iter::once(what).chain(key.iter().copied()).take(39).collect()
}
impl Store {
    fn try_put(&self, key: &[u8], b: &[u8]) {
        if let Err(e) = self.put(key, b) {
            static SAID: std::sync::Once = std::sync::Once::new();
            SAID.call_once(|| gpu::say(1, &format!("programs can't be kept: {e}")));
            self.refused.store(true, Relaxed);
        }
    }
    /// Whether something couldn't be kept: whoever prepares stops there, and says so.
    pub fn is_refused(&self) -> bool {
        self.refused.load(Relaxed)
    }
    /// How many pipelines (and parts of them) and programs are there.
    pub fn count(&self) -> (usize, usize) {
        let l = self.places.read();
        let n = |w: u8| l.keys().filter(|k| k[0] == w).count();
        (n(PIPELINE), n(SAID))
    }
    /// The driver's key for what has this name (the translator's mark in front).
    pub fn key(&self, name: &[u8]) -> Option<Vec<u8>> {
        self.get(&named(NAME, name))
    }
    /// Whether there is one under that name, without reading it.
    pub fn has_key(&self, name: &[u8]) -> bool {
        self.places.read().contains_key(&named(NAME, name)[..])
    }
    pub fn keep_key(&self, name: &[u8], key: &[u8]) {
        self.try_put(&named(NAME, name), key);
    }
    /// What is said of a program.
    pub fn said(&self, name: &[u8]) -> Option<Vec<u8>> {
        self.get(&named(SAID, name))
    }
    pub fn keep_said(&self, name: &[u8], b: &[u8]) {
        self.try_put(&named(SAID, name), b);
    }
}
impl Keeper for Store {
    fn of(&self, pipeline: &[u8]) -> Option<Vec<Vec<u8>>> {
        let b = self.get(&named(PIPELINE, pipeline))?;
        let (mut l, mut at) = (Vec::new(), 0);
        while at < b.len() {
            let n = b[at] as usize;
            l.push(b.get(at + 1..at + 1 + n)?.to_vec());
            at += 1 + n;
        }
        (!l.is_empty()).then_some(l)
    }
    fn piece(&self, key: &[u8]) -> Option<Vec<u8>> {
        let k = named(PIECE, key);
        let b = self.get(&k);
        if b.is_none() {
            // (Broken: the next one that is made takes its place.)
            self.places.write().remove(&k);
        }
        b
    }
    fn has_piece(&self, key: &[u8]) -> bool {
        self.places.read().contains_key(&named(PIECE, key))
    }
    fn keep_piece(&self, key: &[u8], data: &[u8]) {
        self.try_put(&named(PIECE, key), data);
    }
    fn keep(&self, pipeline: &[u8], pieces: &[Vec<u8>]) {
        let b: Vec<u8> = pieces.iter().flat_map(|p| std::iter::once(p.len() as u8).chain(p.iter().copied())).collect();
        self.try_put(&named(PIPELINE, pipeline), &b);
    }
    fn forget(&self, pipeline: &[u8]) {
        let l = self.of(pipeline).unwrap_or_default();
        let mut p = self.places.write();
        p.remove(&named(PIPELINE, pipeline));
        for k in &l {
            p.remove(&named(PIECE, k));
        }
    }
}
/// The store is the driver's keeper and the programs' own.
pub struct Shared(pub std::sync::Arc<Store>);
impl Keeper for Shared {
    fn of(&self, pipeline: &[u8]) -> Option<Vec<Vec<u8>>> {
        self.0.of(pipeline)
    }
    fn piece(&self, key: &[u8]) -> Option<Vec<u8>> {
        self.0.piece(key)
    }
    fn has_piece(&self, key: &[u8]) -> bool {
        self.0.has_piece(key)
    }
    fn keep_piece(&self, key: &[u8], data: &[u8]) {
        self.0.keep_piece(key, data)
    }
    fn keep(&self, pipeline: &[u8], pieces: &[Vec<u8>]) {
        self.0.keep(pipeline, pieces)
    }
    fn forget(&self, pipeline: &[u8]) {
        self.0.forget(pipeline)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn what_is_kept_comes_back_and_what_is_broken_does_not() {
        let here = std::env::temp_dir().join(format!("store-test-{}", std::process::id()));
        std::fs::create_dir_all(&here).unwrap();
        let names = |l: &[&[u8]]| l.iter().map(|n| n.to_vec()).collect::<Vec<_>>();
        let s = Store::open_in(&here).unwrap();
        s.keep_piece(b"one", b"first piece");
        s.keep_piece(b"shared", &[7; 1000]);
        s.keep(b"one", &names(&[b"one", b"shared"]));
        assert_eq!((s.of(b"one"), s.piece(b"shared"), s.of(b"shared")), (Some(names(&[b"one", b"shared"])), Some(vec![7; 1000]), None));
        drop(s);
        // Another run; then an end in the middle of writing: zeros for data, and half a line.
        let s = Store::open_in(&here).unwrap();
        assert_eq!((s.count().0, s.piece(b"one")), (1, Some(b"first piece".to_vec())));
        s.keep_piece(b"late", &[9; 800]);
        drop(s);
        let mut d = std::fs::read(here.join("programs.bin")).unwrap();
        let n = d.len();
        d[n - 500..].fill(0);
        std::fs::write(here.join("programs.bin"), d).unwrap();
        File::options().append(true).open(here.join("programs.places")).unwrap().write_all(&[1, 2, 3]).unwrap();
        let s = Store::open_in(&here).unwrap();
        assert_eq!((s.piece(b"one"), s.piece(b"late")), (Some(b"first piece".to_vec()), None));
        s.keep_piece(b"late", &[9; 800]);
        drop(s);
        let s = Store::open_in(&here).unwrap();
        assert_eq!((s.piece(b"late"), s.count().0), (Some(vec![9; 800]), 1));
        std::fs::remove_dir_all(&here).unwrap();
    }
    #[test]
    fn what_no_name_leads_to_goes() {
        let here = std::env::temp_dir().join(format!("store-sweep-{}", std::process::id()));
        std::fs::create_dir_all(&here).unwrap();
        let s = Store::open_in(&here).unwrap();
        let name = |mark: u64, n: u8| [&mark.to_le_bytes()[..], &[n]].concat();
        // Three programs, one translated by the translator before, one of whose pieces today's has too.
        for (n, mark, pieces) in [(1u8, 7u64, [b"a", b"b"]), (2, 8, [b"b", b"c"]), (3, 8, [b"c", b"d"])] {
            for p in pieces {
                if !s.has_piece(p) {
                    s.keep_piece(p, &[p[0]; 3000]);
                }
            }
            s.keep(&[n], &pieces.map(|p| p.to_vec()));
            s.keep_key(&name(mark, n), &[n]);
            s.keep_said(&name(mark, n), &[n; 5]);
        }
        s.keep_piece(b"nobody's", &[0; 9000]);
        let s = s.swept(&here, 8).unwrap();
        assert_eq!((s.count(), s.key(&name(7, 1)), s.key(&name(8, 2)), s.said(&name(8, 3))), ((2, 2), None, Some(vec![2]), Some(vec![3; 5])));
        assert_eq!((s.piece(b"a"), s.piece(b"b"), s.piece(b"d"), s.of(&[3])), (None, Some(vec![b'b'; 3000]), Some(vec![b'd'; 3000]), Some(vec![b"c".to_vec(), b"d".to_vec()])));
        // Most of it is today's now: nothing goes.
        let end = s.writing.lock().end;
        let s = s.swept(&here, 8).unwrap();
        assert_eq!(s.writing.lock().end, end);
        // The driver doesn't take one: it and its pieces are made anew.
        s.forget(&[3]);
        assert_eq!((s.of(&[3]), s.has_piece(b"d"), s.has_piece(b"b")), (None, false, true));
        drop(s);
        std::fs::remove_dir_all(&here).unwrap();
    }
}
