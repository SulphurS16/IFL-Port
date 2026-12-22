//! A quick hasher for the tables a draw looks things up in, keyed by addresses and words nobody picks to hurt: Rust's default
//! hasher (SipHash, made to withstand chosen keys) costs much more on each of the many lookups a frame makes. Each word is folded
//! in with a multiplication; the last steps are SplitMix64's finalizer (Sebastiano Vigna, public domain), so that the low bits the
//! tables index by depend on all bits of the key.

use std::hash::{BuildHasherDefault, Hasher};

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
}
