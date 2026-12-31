//! What a translation says of its program besides the words for the card, as bytes and back: a later run that has what the driver made of those words
//! needs no translation then. Good for this translator only (`TRANSLATOR`). (After another port of the author's, `shaders/src/emit/kept.rs`.)

use crate::{Class, Constants, Entry, ImageUse, Kind, Shader, Shape, Stage};

/// What the translator is made of, sixteen digits; or, where it makes the same as an earlier one, that one's (`build.rs`, `same.txt`).
pub const TRANSLATOR: &str = env!("TRANSLATOR");
/// What it is made of in any case.
pub const TRANSLATOR_CODE: &str = env!("TRANSLATOR_CODE");

const STAGES: [Stage; 3] = [Stage::Vertex, Stage::Pixel, Stage::Compute];

struct Out(Vec<u8>);
impl Out {
    /// Numbers, seven bits a byte: most are small.
    fn n(&mut self, mut v: u64) {
        while v >= 128 {
            self.0.push(v as u8 | 128);
            v >>= 7;
        }
        self.0.push(v as u8);
    }
    fn many<T>(&mut self, l: &[T], mut f: impl FnMut(&mut Out, &T)) {
        self.n(l.len() as u64);
        l.iter().for_each(|x| f(self, x));
    }
    fn of<T: PartialEq>(&mut self, all: &[T], x: &T) {
        self.n(all.iter().position(|y| y == x).expect("all there are") as u64);
    }
}
struct In<'a>(&'a [u8]);
impl In<'_> {
    fn n(&mut self) -> Option<u64> {
        let mut v = 0;
        for i in 0..10 {
            let (b, rest) = self.0.split_first()?;
            self.0 = rest;
            v |= (*b as u64 & 127) << (7 * i);
            if *b < 128 {
                return Some(v);
            }
        }
        None
    }
    fn u<T: TryFrom<u64>>(&mut self) -> Option<T> {
        self.n()?.try_into().ok()
    }
    fn many<T>(&mut self, mut f: impl FnMut(&mut Self) -> Option<T>) -> Option<Vec<T>> {
        let n: usize = self.u()?;
        // (Each takes a byte at least: a damaged number asks for no memory.)
        (n <= self.0.len()).then(|| (0..n).map(|_| f(self)).collect())?
    }
    fn of<T: Copy>(&mut self, all: &[T]) -> Option<T> {
        all.get(self.u::<usize>()?).copied()
    }
}

impl Shader {
    pub fn said(&self) -> Vec<u8> {
        // (By its parts, so that whoever adds one is told here.)
        let Shader { spirv: _, stage, record, record_words, constants, targets, whole_targets, writes_depth, writes_memory, outputs, inputs, wave, wave64, subgroups, structured, images, formats, warnings } = self;
        let mut o = Out(Vec::new());
        o.of(&STAGES, stage);
        o.n([writes_depth, writes_memory, wave, wave64, subgroups, structured].iter().enumerate().fold(0, |v, (i, s)| v | (**s as u64) << i));
        o.many(record, |o, e| {
            let Entry { kind, slot, at, loose } = e;
            o.of(Kind::ALL, kind);
            [*slot as u64, *at as u64, *loose as u64].iter().for_each(|v| o.n(*v));
        });
        o.n(*record_words as u64);
        o.many(constants, |o, c| {
            let Constants { slot, binding, bytes, reads } = c;
            [*slot as u64, *binding as u64, bytes.map_or(0, |b| b as u64 + 1)].iter().chain(reads).for_each(|v| o.n(*v));
        });
        [*targets as u64, *whole_targets as u64, *outputs as u64, *inputs as u64].iter().for_each(|v| o.n(*v));
        o.many(images, |o, (slot, i)| {
            let ImageUse { resource, shape, class, storage } = i;
            [*slot as u64, *resource as u64, *storage as u64].iter().for_each(|v| o.n(*v));
            o.of(&Shape::ALL, shape);
            o.of(&Class::ALL, class);
        });
        o.many(formats, |o, f| o.n(*f as u64));
        o.many(warnings, |o, w| o.many(w.as_bytes(), |o, b| o.0.push(*b)));
        o.0
    }
    /// The same back, without the words for the card. None: it isn't of this form.
    pub fn from_said(b: &[u8]) -> Option<Shader> {
        let mut i = In(b);
        let stage = i.of(&STAGES)?;
        let switches = i.n()?;
        let is = |k: u32| switches >> k & 1 != 0;
        let s = Shader {
            spirv: Vec::new(),
            stage,
            writes_depth: is(0),
            writes_memory: is(1),
            wave: is(2),
            wave64: is(3),
            subgroups: is(4),
            structured: is(5),
            record: i.many(|i| Some(Entry { kind: i.of(Kind::ALL)?, slot: i.u()?, at: i.u()?, loose: i.n()? != 0 }))?,
            record_words: i.u()?,
            constants: i.many(|i| Some(Constants { slot: i.u()?, binding: i.u()?, bytes: i.n()?.checked_sub(1).map(|b| b as u32), reads: [i.n()?, i.n()?, i.n()?, i.n()?] }))?,
            targets: i.u()?,
            whole_targets: i.u()?,
            outputs: i.u()?,
            inputs: i.u()?,
            images: i.many(|i| {
                let (slot, resource, storage) = (i.u()?, i.u()?, i.n()? != 0);
                Some((slot, ImageUse { resource, shape: i.of(&Shape::ALL)?, class: i.of(&Class::ALL)?, storage }))
            })?,
            formats: i.many(|i| i.u())?,
            warnings: i.many(|i| {
                String::from_utf8(i.many(|i| {
                    let (b, rest) = i.0.split_first()?;
                    i.0 = rest;
                    Some(*b)
                })?)
                .ok()
            })?,
        };
        i.0.is_empty().then_some(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_said_comes_back() {
        let s = Shader {
            spirv: vec![],
            stage: Stage::Pixel,
            record: Kind::ALL.iter().enumerate().map(|(i, k)| Entry { kind: *k, slot: i as u8, at: 40 * i as u16, loose: i % 2 == 0 }).collect(),
            record_words: 700,
            constants: vec![Constants { slot: 13, binding: 10, bytes: Some(196), reads: [u64::MAX, 1, 0, 1 << 63] }, Constants { slot: 1, binding: 11, bytes: None, reads: [0; 4] }],
            targets: 0xff,
            whole_targets: 1,
            writes_depth: true,
            writes_memory: false,
            outputs: 0x8000_0001,
            inputs: 77,
            wave: true,
            wave64: false,
            subgroups: true,
            structured: false,
            images: vec![(12, ImageUse { resource: 200, shape: Shape::CubeArray, class: Class::Uint, storage: true }), (0, ImageUse { resource: 0, shape: Shape::D1, class: Class::Float, storage: false })],
            formats: vec![0, 5, 300],
            warnings: vec!["not all of it is known".into(), String::new()],
        };
        let b = s.said();
        assert_eq!(format!("{:?}", Shader::from_said(&b).unwrap()), format!("{s:?}"));
        // Cut short anywhere, or longer, it is nothing.
        assert!((0..b.len()).all(|n| Shader::from_said(&b[..n]).is_none()));
        assert!(Shader::from_said(&[&b[..], &[0]].concat()).is_none());
        assert_eq!(TRANSLATOR.len(), 16);
    }
}
