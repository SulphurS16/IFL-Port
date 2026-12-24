//! Things that lie in stretches of the game's memory: found by where they begin, and by the memory they lie in.

use std::collections::BTreeMap;

pub trait Lies: Copy {
    /// From where to where.
    fn lies(&self) -> (usize, usize);
    fn is(&self, other: &Self) -> bool;
}

/// Longer than this is long: there are thousands of short things, and few of these.
const LONG: usize = 256 << 10;

pub struct Places<T> {
    /// By where they begin; several can lie at one place, the last put there behind.
    all: BTreeMap<usize, Vec<T>>,
    /// The long ones once more, and the longest: how far back one that covers an address may begin.
    long: BTreeMap<usize, Vec<T>>,
    longest: usize,
}
impl<T> Default for Places<T> {
    fn default() -> Self {
        Places { all: BTreeMap::new(), long: BTreeMap::new(), longest: LONG }
    }
}
impl<T: Lies> Places<T> {
    pub fn put(&mut self, x: T) {
        let (from, to) = x.lies();
        self.all.entry(from).or_default().push(x);
        if to - from > LONG {
            self.long.entry(from).or_default().push(x);
            self.longest = self.longest.max(to - from);
        }
    }
    pub fn take(&mut self, x: &T) {
        let from = x.lies().0;
        for l in [&mut self.all, &mut self.long] {
            if let Some(there) = l.get_mut(&from) {
                there.retain(|y| !y.is(x));
                if there.is_empty() {
                    l.remove(&from);
                }
            }
        }
    }
    /// Those that begin there.
    pub fn at(&self, from: usize) -> &[T] {
        self.all.get(&from).map_or(&[], |l| l)
    }
    /// Those that begin at the last place before this one.
    pub fn before(&self, to: usize) -> &[T] {
        self.all.range(..to).next_back().map_or(&[], |x| x.1)
    }
    /// Those that have a part of this stretch: first the long ones that begin far before it, then by where they begin.
    pub fn over(&self, from: usize, to: usize) -> impl DoubleEndedIterator<Item = T> {
        let near = from.saturating_sub(LONG);
        let before = self.long.range(from.saturating_sub(self.longest)..near);
        before.chain(self.all.range(near..to.max(near))).flat_map(|x| x.1.iter().copied()).filter(move |x| x.lies().1 > from)
    }
    pub fn all(&self) -> impl Iterator<Item = T> {
        self.all.values().flatten().copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[derive(Clone, Copy, PartialEq, Debug)]
    struct One(usize, usize, u32);
    impl Lies for One {
        fn lies(&self) -> (usize, usize) {
            (self.0, self.1)
        }
        fn is(&self, other: &Self) -> bool {
            self.2 == other.2
        }
    }
    #[test]
    fn found_as_by_looking_at_each() {
        // (Numbers that look like chance and are the same every time.)
        let mut n = 0x1234_5678_9ABC_DEF1u64;
        let mut next = |most: usize| {
            n ^= n << 13;
            n ^= n >> 7;
            n ^= n << 17;
            (n % most as u64) as usize
        };
        let (mut p, mut plain) = (Places::default(), Vec::<One>::new());
        assert_eq!(p.over(1 << 30, (1 << 30) + 1).count(), 0, "{:?}", p.at(5) as &[One]);
        for i in 0..4000 {
            if next(3) == 0 && !plain.is_empty() {
                let x = plain.swap_remove(next(plain.len()));
                p.take(&x);
            } else {
                let from = next(64 << 20) & !0xFFF;
                let kind = next(3);
                let x = One(from, from + 1 + next([4 << 10, 100 << 10, 9 << 20][kind]), i);
                plain.push(x);
                p.put(x);
            }
            let from = next(64 << 20);
            let kind = next(3);
            let to = from + 1 + next([1, 300 << 10, 5 << 20][kind]);
            let mut a: Vec<u32> = p.over(from, to).map(|x| x.2).collect();
            let mut b: Vec<u32> = plain.iter().filter(|x| x.0 < to && x.1 > from).map(|x| x.2).collect();
            a.sort();
            b.sort();
            assert_eq!(a, b);
        }
        assert_eq!(p.all().count(), plain.len());
        plain.iter().for_each(|x| p.take(x));
        assert_eq!((p.all().count(), p.long.len()), (0, 0));
    }
}
