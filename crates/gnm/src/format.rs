//! The console's formats: how a texel lies in memory, what kind of number it is, and which channel each component reads.

/// Bits of a texel by the number of its layout; for blocks of 4 x 4 texels what one texel takes. None: no such layout.
pub fn bits(data: u8) -> Option<u32> {
    Some(match data {
        0 => 0,
        59 | 60 => 1,
        35 | 38 => 4,
        1 | 36 | 37 | 39..=41 | 44..=49 | 57 => 8,
        2 | 3 | 16..=19 | 32 | 33 | 50 | 51 | 58 => 16,
        4..=10 | 20 | 21 | 34 | 52..=54 => 32,
        11 | 12 | 22 | 55 | 56 => 64,
        13 => 96,
        14 => 128,
        _ => return None,
    })
}
/// How many texels lie together: 4 x 4 in blocks, 8 of one bit each.
pub fn together(data: u8) -> u32 {
    match data {
        35..=41 => 16,
        59 | 60 => 8,
        _ => 1,
    }
}

/// What a component reads: one of the two numbers, or a channel.
pub const ZERO: u32 = 0;
pub const ONE: u32 = 1;
pub const X: u32 = 4;
pub const Y: u32 = 5;
pub const Z: u32 = 6;
pub const W: u32 = 7;

/// Kinds of numbers.
pub mod number {
    pub const UNORM: u32 = 0;
    pub const SNORM: u32 = 1;
    pub const UINT: u32 = 4;
    pub const SINT: u32 = 5;
    pub const FLOAT: u32 = 7;
    pub const SRGB: u32 = 9;
}

/// Layout, number and channels in one word, as the library hands them around.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
#[repr(transparent)]
pub struct Format(pub u32);

impl Format {
    pub const fn new(data: u32, number: u32, channels: [u32; 4]) -> Format {
        Format(data & 0xFF | (number & 0xF) << 8 | (channels[0] & 7) << 12 | (channels[1] & 7) << 15 | (channels[2] & 7) << 18 | (channels[3] & 7) << 21)
    }
    pub fn data(self) -> u8 {
        self.0 as u8
    }
    pub fn number(self) -> u32 {
        self.0 >> 8 & 0xF
    }
    /// What component `i` reads (none: 2).
    pub fn channel(self, i: u32) -> u32 {
        if i < 4 { self.0 >> (12 + 3 * i) & 7 } else { 2 }
    }
    pub fn bits(self) -> u32 {
        bits(self.data()).unwrap_or(u32::MAX)
    }
    /// Bits of what lies together: a block, or one texel.
    pub fn bits_together(self) -> u32 {
        if self.data() > 60 { 0 } else { self.bits().wrapping_mul(together(self.data())) }
    }
    pub fn is_block(self) -> bool {
        (35..=41).contains(&self.data())
    }

    /// A colour target's format: its layout, the kind of number and the order of channels in it.
    pub fn of_color(data: u32, number: u32, order: u32) -> Format {
        let channels = match (data, order) {
            // One, two, three and four channels: first at the bottom, then the other ways a target may have them.
            (1 | 2 | 4 | 38 | 59 | 60, 0) => [X, ZERO, ZERO, ONE],
            (1 | 2 | 4 | 38 | 59 | 60, 1) => [ZERO, X, ZERO, ONE],
            (1 | 2 | 4 | 38 | 59 | 60, 2) => [ZERO, ZERO, X, ONE],
            (1 | 2 | 4 | 38 | 59 | 60, 3) => [ZERO, ZERO, ZERO, X],
            (3 | 5 | 11 | 20 | 21 | 22 | 39 | 44..=57, 0) => [X, Y, ZERO, ONE],
            (3 | 5 | 11 | 20 | 21 | 22 | 39 | 44..=57, 1) => [X, ZERO, ZERO, Y],
            (3 | 5 | 11 | 20 | 21 | 22 | 39 | 44..=57, 2) => [Y, X, ZERO, ONE],
            (3 | 5 | 11 | 20 | 21 | 22 | 39 | 44..=57, 3) => [Y, ZERO, ZERO, X],
            (6 | 7 | 13 | 16 | 32..=34 | 40 | 58, 0) => [X, Y, Z, ONE],
            (6 | 7 | 13 | 16 | 32..=34 | 40 | 58, 1) => [X, Y, ZERO, Z],
            (6 | 7 | 13 | 16 | 32..=34 | 40 | 58, 2) => [Z, Y, X, ONE],
            (6 | 7 | 13 | 16 | 32..=34 | 40 | 58, 3) => [Z, Y, ZERO, X],
            (8 | 9 | 10 | 12 | 14 | 17..=19 | 35..=37 | 41, 0) => [X, Y, Z, W],
            (8 | 9 | 10 | 12 | 14 | 17..=19 | 35..=37 | 41, 1) => [Z, Y, X, W],
            (8 | 9 | 10 | 12 | 14 | 17..=19 | 35..=37 | 41, 2) => [W, Z, Y, X],
            (8 | 9 | 10 | 12 | 14 | 17..=19 | 35..=37 | 41, 3) => [Y, Z, W, X],
            _ => [ZERO, ZERO, ZERO, ONE],
        };
        Format::new(data, if number == 6 { number::SRGB } else { number }, channels)
    }
    /// A depth target's: 1 has 16 bits, 3 is a fraction of 32.
    pub fn of_depth(kind: u32) -> Format {
        let (data, number) = match kind {
            1 => (2, number::UNORM),
            3 => (4, number::FLOAT),
            _ => (0, 0),
        };
        Format::new(data, number, [X; 4])
    }
    /// The whole numbers beside it.
    pub fn of_stencil(there: bool, number: u32) -> Format {
        Format::new(there as u32, number, [X; 4])
    }
    /// A layout with its channels in the plain order: what is missing reads as nothing, the last as one.
    pub fn plain(data: u32, number: u32) -> Format {
        let there = |l: u64| data < 64 && l >> data & 1 != 0;
        let channel = |l, c, other| if there(l) { c } else { other };
        Format::new(data, number, [channel(!1, X, ZERO), channel(0x07FF_FFBF_FFFF_FFE8, Y, ZERO), channel(0x0400_0F3F_FF8F_F7C0, Z, ZERO), channel(0x0E38_FF8E_D700, W, ONE)])
    }
}
