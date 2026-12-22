//! What the driver made of the game's programs, kept on disk: making one takes it a tenth of a second, taking it from here a
//! thousandth. In a folder for each card with its driver (a new driver makes everything anew; the old one's folder goes once it wasn't
//! used for two weeks): one file with the driver's pieces, each once, and for each program the names of those it is made of; and a file
//! that says where all that lies.
//! Each entry has a sum, so whatever an end in the middle of writing leaves behind is noticed and made again.

use gpu::{Gpu, Keeper};
use parking_lot::{Mutex, RwLock};
use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Write};
use std::path::Path;

/// A file larger than this began long ago, when programs were translated otherwise: it is begun anew.
const MOST: u64 = 2 << 30;
/// Changes when entries are written otherwise.
const FORM: &str = "3";
/// A folder of another card or driver not used for so long goes.
const UNUSED: std::time::Duration = std::time::Duration::from_secs(14 * 24 * 3600);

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
    data: File,
    places: RwLock<HashMap<Vec<u8>, Place>>,
    writing: Mutex<Writing>,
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
    /// `folder`: where all cards' folders lie. None: the driver gives nothing to keep.
    pub fn open(g: &Gpu, folder: &Path) -> Result<Option<Store>, String> {
        let Some(name) = g.pieces_hold_for() else { return Ok(None) };
        let here = folder.join(format!("{name}-{FORM}"));
        std::fs::create_dir_all(&here).map_err(|e| format!("{}: {e}", here.display()))?;
        // (Its time says when it was used last.)
        let _ = std::fs::write(here.join("used"), []);
        // Other cards' and drivers' folders go once they weren't used for two weeks: a PC may have two cards, a driver may be taken
        // back, and a tool between the port and the driver (a profiler) is another driver to it. (On 2026-12-22 the folder of the
        // driver under NVIDIA's profiler took the place of the plain one, 12,333 programs, and the next plain run took it back.)
        for old in std::fs::read_dir(folder).into_iter().flatten().flatten().filter(|e| e.path() != here && e.path().is_dir()) {
            let used = std::fs::metadata(old.path().join("used")).or_else(|_| std::fs::metadata(old.path())).and_then(|m| m.modified());
            if used.is_ok_and(|t| t.elapsed().is_ok_and(|e| e > UNUSED)) {
                let _ = std::fs::remove_dir_all(old.path());
            }
        }
        Self::open_in(&here).map(Some)
    }
    fn open_in(here: &Path) -> Result<Store, String> {
        let (data, places) = (here.join("programs.bin"), here.join("programs.places"));
        if std::fs::metadata(&data).is_ok_and(|m| m.len() > MOST) {
            let _ = std::fs::remove_file(&places);
            let _ = std::fs::remove_file(&data);
        }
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
        Ok(Store { data: open(&data)?, places: RwLock::new(there), writing: Mutex::new(Writing { data: d, places: l, end }) })
    }
    fn get(&self, key: &[u8]) -> Option<Vec<u8>> {
        let p = *self.places.read().get(key)?;
        let mut b = vec![0u8; p.size as usize];
        let mut n = 0;
        while n < b.len() {
            match sys::file::read_at(&self.data, &mut b[n..], p.at + n as u64) {
                Ok(0) | Err(_) => return None,
                Ok(m) => n += m,
            }
        }
        (sum(&b) == p.sum).then_some(b)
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
/// Names in the file: of pieces, and of programs (pipelines, or parts of them).
fn named(what: u8, key: &[u8]) -> Vec<u8> {
    std::iter::once(what).chain(key.iter().copied()).take(39).collect()
}
impl Store {
    fn try_put(&self, key: &[u8], b: &[u8]) {
        if let Err(e) = self.put(key, b) {
            static SAID: std::sync::Once = std::sync::Once::new();
            SAID.call_once(|| gpu::say(1, &format!("programs can't be kept: {e}")));
        }
    }
    /// How many programs there are.
    pub fn programs(&self) -> usize {
        self.places.read().keys().filter(|k| k[0] == b'p').count()
    }
}
impl Keeper for Store {
    fn of(&self, pipeline: &[u8]) -> Option<Vec<Vec<u8>>> {
        let b = self.get(&named(b'p', pipeline))?;
        let (mut l, mut at) = (Vec::new(), 0);
        while at < b.len() {
            let n = b[at] as usize;
            l.push(b.get(at + 1..at + 1 + n)?.to_vec());
            at += 1 + n;
        }
        (!l.is_empty()).then_some(l)
    }
    fn piece(&self, key: &[u8]) -> Option<Vec<u8>> {
        let k = named(b'k', key);
        let b = self.get(&k);
        if b.is_none() {
            // (Broken: the next one that is made takes its place.)
            self.places.write().remove(&k);
        }
        b
    }
    fn keep_piece(&self, key: &[u8], data: &[u8]) {
        self.try_put(&named(b'k', key), data);
    }
    fn keep(&self, pipeline: &[u8], pieces: &[Vec<u8>]) {
        let b: Vec<u8> = pieces.iter().flat_map(|p| std::iter::once(p.len() as u8).chain(p.iter().copied())).collect();
        self.try_put(&named(b'p', pipeline), &b);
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
        assert_eq!((s.programs(), s.piece(b"one")), (1, Some(b"first piece".to_vec())));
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
        assert_eq!((s.piece(b"late"), s.programs()), (Some(vec![9; 800]), 1));
        std::fs::remove_dir_all(&here).unwrap();
    }
}
