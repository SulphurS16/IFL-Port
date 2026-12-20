//! Huffman codebooks (LibAtrac9 `huffCodes.c`): the tables are generated into
//! `huffman_tables.rs`; each codebook's lookup is built at first use.

use crate::bits::{BitReader, sign_extend};
use std::sync::OnceLock;

pub(crate) struct Book {
    bits: &'static [u8],
    codes: &'static [u16],
    length: usize,
    pub value_count: i32,
    pub value_count_power: i32,
    pub value_bits: i32,
    pub value_max: i32,
    max_bit_size: i32,
    lookup: OnceLock<Box<[u8]>>,
}

impl Book {
    #[allow(clippy::too_many_arguments)]
    pub(crate) const fn new(bits: &'static [u8], codes: &'static [u16], length: usize, value_count: i32, value_count_power: i32, value_bits: i32, value_max: i32, max_bit_size: i32) -> Book {
        Book { bits, codes, length, value_count, value_count_power, value_bits, value_max, max_bit_size, lookup: OnceLock::new() }
    }

    /// InitHuffmanCodebook: the value index of every `max_bit_size`-bit prefix.
    fn lookup(&self) -> &[u8] {
        self.lookup.get_or_init(|| {
            let mut dest = vec![0u8; 1 << self.max_bit_size];
            for i in 0..self.length {
                if self.bits[i] == 0 {
                    continue;
                }
                let unused = self.max_bit_size - self.bits[i] as i32;
                let start = (self.codes[i] as usize) << unused;
                for d in &mut dest[start..start + (1 << unused)] {
                    *d = i as u8;
                }
            }
            dest.into_boxed_slice()
        })
    }

    /// ReadHuffmanValue.
    pub fn read(&self, br: &mut BitReader, signed: bool) -> i32 {
        let code = br.peek(self.max_bit_size) as usize;
        let value = self.lookup().get(code).copied().unwrap_or(0);
        br.pos += self.bits[value as usize] as usize;
        if signed { sign_extend(value as i32, self.value_bits) } else { value as i32 }
    }

    /// DecodeHuffmanValues: unpacks `value_count` signed values from each group value.
    pub fn decode_values(&self, spectrum: &mut [i32], mut index: usize, band_count: i32, values: &[i32]) {
        let value_count = (band_count >> self.value_count_power) as usize;
        let mask = (1 << self.value_bits) - 1;
        for &v in &values[..value_count] {
            let mut value = v;
            for _ in 0..self.value_count {
                spectrum[index] = sign_extend(value & mask, self.value_bits);
                index += 1;
                value >>= self.value_bits;
            }
        }
    }
}
