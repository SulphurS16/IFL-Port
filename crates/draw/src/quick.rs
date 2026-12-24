//! A quick hasher for the tables a draw looks things up in, keyed by addresses and words nobody picks to hurt: Rust's default
//! hasher (SipHash, made to withstand chosen keys) costs much more on each of the many lookups a frame makes. Each word is folded
//! in with a multiplication; the last steps are SplitMix64's finalizer (Sebastiano Vigna, public domain), so that the low bits the
//! tables index by depend on all bits of the key.

use std::hash::{BuildHasherDefault, Hash, Hasher};

#[derive(Default, Clone, Copy)]
pub struct Quick(u64);

impl Quick {
    #[inline]
    fn add(&mut self, x: u64) {
        self.0 = (self.0.rotate_left(23) ^ x).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    }
}

impl Hasher for Quick {
    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        let mut words = bytes.chunks_exact(8);
        for w in &mut words {
            self.add(u64::from_le_bytes(w.try_into().unwrap()));
        }
        let rest = words.remainder();
        if !rest.is_empty() {
            let mut b = [0u8; 8];
            b[..rest.len()].copy_from_slice(rest);
            self.add(u64::from_le_bytes(b) ^ (rest.len() as u64) << 59);
        }
    }
    #[inline]
    fn write_u8(&mut self, n: u8) {
        self.add(n as u64)
    }
    #[inline]
    fn write_u16(&mut self, n: u16) {
        self.add(n as u64)
    }
    #[inline]
    fn write_u32(&mut self, n: u32) {
        self.add(n as u64)
    }
    #[inline]
    fn write_u64(&mut self, n: u64) {
        self.add(n)
    }
    #[inline]
    fn write_usize(&mut self, n: usize) {
        self.add(n as u64)
    }
    #[inline]
    fn finish(&self) -> u64 {
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
}

/// A table with the quick hasher.
pub type QuickMap<K, V> = std::collections::HashMap<K, V, BuildHasherDefault<Quick>>;

/// What a thread found last in a table that all of them share, looked at before the table: that costs a lock, and even one that is only read passes its place in memory
/// around between the processor's cores, several times for each draw. `N` (a power of two) places, each key at one of them by its hash.
pub struct Lately<K, V, const N: usize> {
    of: u64,
    l: [Option<(K, V)>; N],
}
impl<K: Copy + Eq + Hash, V: Copy, const N: usize> Lately<K, V, N> {
    pub const fn new() -> Self {
        Lately { of: 0, l: [const { None }; N] }
    }
    /// `now`: how often the table lost anything so far; what was found before it last did is forgotten. `find`: asks the table.
    #[inline]
    pub fn get(&mut self, k: &K, now: u64, find: impl FnOnce() -> Option<V>) -> Option<V> {
        if self.of != now {
            self.l = [const { None }; N];
            self.of = now;
        }
        let mut h = Quick::default();
        k.hash(&mut h);
        let place = &mut self.l[(h.finish() >> 32) as usize & (N - 1)];
        match place {
            Some((a, v)) if a == k => Some(*v),
            _ => {
                let v = find()?;
                *place = Some((*k, v));
                Some(v)
            }
        }
    }
}
impl<K: Copy + Eq + Hash, V: Copy, const N: usize> Default for Lately<K, V, N> {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::hash::BuildHasher;
    #[test]
    fn spreads_aligned_addresses() {
        // Places 256 bytes apart, as the game's records lie: the low bits a table of 4096 indexes by take nearly every value.
        let b = BuildHasherDefault::<Quick>::default();
        let mut seen = std::collections::HashSet::new();
        for i in 0..4096usize {
            seen.insert(b.hash_one(0x2_0000_0000usize + i * 256) & 4095);
        }
        assert!(seen.len() > 2500, "{}", seen.len());
        // Words differing in one place only.
        assert_ne!(b.hash_one([1u32, 2, 3].as_slice()), b.hash_one([1u32, 2, 4].as_slice()));
        assert_ne!(b.hash_one((5usize, 7usize, true)), b.hash_one((5usize, 7usize, false)));
    }
    #[test]
    fn found_again_until_something_goes() {
        let (mut l, mut asked) = (super::Lately::<u32, u32, 8>::new(), 0);
        let mut get = |k: u32, now: u64| {
            l.get(&k, now, || {
                asked += 1;
                (k != 13).then_some(k * 2)
            })
        };
        assert_eq!((get(5, 0), get(5, 0), get(5, 0)), (Some(10), Some(10), Some(10)));
        // (What isn't there is asked for each time, and after a change everything once more.)
        assert_eq!((get(13, 0), get(13, 0), get(5, 0), get(5, 1), get(5, 1)), (None, None, Some(10), Some(10), Some(10)));
        (0..100).for_each(|k| assert_eq!(get(k, 1), (k != 13).then_some(k * 2)));
        assert!(asked >= 4 + 90, "{asked}");
    }
}
