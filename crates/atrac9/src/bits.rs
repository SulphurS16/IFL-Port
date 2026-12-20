//! MSB-first bit reader (LibAtrac9 `bit_reader.c`). Bytes past the end of
//! the buffer read as zero (the C reader reads whatever follows; only bits
//! inside a complete frame ever reach a result).

pub(crate) struct BitReader<'a> {
    buf: &'a [u8],
    pub pos: usize,
}

impl<'a> BitReader<'a> {
    pub fn new(buf: &'a [u8]) -> Self {
        BitReader { buf, pos: 0 }
    }

    fn byte(&self, i: usize) -> i32 {
        self.buf.get(i).copied().unwrap_or(0) as i32
    }

    /// PeekInt: the same masks and shifts, including the arithmetic shift of
    /// the 32-bit window (its high bits never survive a caller's use).
    pub fn peek(&self, bits: i32) -> i32 {
        let byte = self.pos / 8;
        let bit = (self.pos % 8) as i32;
        if bits <= 9 {
            let mut v = self.byte(byte) << 8 | self.byte(byte + 1);
            v &= 0xFFFF >> bit;
            return v >> (16 - bits - bit);
        }
        if bits <= 17 {
            let mut v = self.byte(byte) << 16 | self.byte(byte + 1) << 8 | self.byte(byte + 2);
            v &= 0xFF_FFFF >> bit;
            return v >> (24 - bits - bit);
        }
        if bits <= 25 {
            let mut v = self.byte(byte) << 24 | self.byte(byte + 1) << 16 | self.byte(byte + 2) << 8 | self.byte(byte + 3);
            v &= (0xFFFF_FFFFu32 >> bit) as i32;
            return v >> (32 - bits - bit);
        }
        self.peek_fallback(bits)
    }

    fn peek_fallback(&self, mut count: i32) -> i32 {
        let mut value = 0i32;
        let mut byte = self.pos / 8;
        let mut bit = (self.pos % 8) as i32;
        while count > 0 {
            if bit >= 8 {
                bit = 0;
                byte += 1;
            }
            let n = count.min(8 - bit);
            let mask = 0xFF >> bit;
            let cur = (mask & self.byte(byte)) >> (8 - bit - n);
            value = value.wrapping_shl(n as u32) | cur;
            bit += n;
            count -= n;
        }
        value
    }

    pub fn read(&mut self, bits: i32) -> i32 {
        let v = self.peek(bits);
        self.pos += bits as usize;
        v
    }

    pub fn read_signed(&mut self, bits: i32) -> i32 {
        let v = self.peek(bits);
        self.pos += bits as usize;
        sign_extend(v, bits)
    }

    pub fn read_offset_binary(&mut self, bits: i32) -> i32 {
        let offset = 1 << (bits - 1);
        let v = self.peek(bits) - offset;
        self.pos += bits as usize;
        v
    }

    pub fn align(&mut self, multiple: usize) {
        if self.pos % multiple != 0 {
            self.pos += multiple - self.pos % multiple;
        }
    }
}

/// SignExtend32: the low `bits` bits as a signed value.
pub(crate) fn sign_extend(value: i32, bits: i32) -> i32 {
    if !(1..=32).contains(&bits) {
        return value;
    }
    let shift = 32 - bits as u32;
    value.wrapping_shl(shift) >> shift
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_msb_first_across_widths() {
        let data = [0b1011_0011, 0b0101_1100, 0xFF, 0x80, 0x01, 0x23];
        let mut br = BitReader::new(&data);
        assert_eq!(br.read(3), 0b101);
        assert_eq!(br.read(9), 0b1_0011_0101);
        assert_eq!(br.read_signed(4), -4); // 0b1100
        // 18..25 bits use the 32-bit window (as in C, only signed reads use it).
        assert_eq!(br.read_signed(20), 0xFF800 - (1 << 20));
        assert_eq!(br.pos, 36);
        br.align(8);
        assert_eq!(br.pos, 40);
        assert_eq!(br.read(30), 0x23 << 22); // fallback path, zeros past the end
        assert_eq!(sign_extend(0b0111, 3), -1);
        assert_eq!(sign_extend(5, 4), 5);
        let mut br = BitReader::new(&[0x00, 0x40]);
        assert_eq!(br.read_offset_binary(5), -16);
        assert_eq!(br.read_offset_binary(5), -15);
    }
}
