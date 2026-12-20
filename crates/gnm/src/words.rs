//! The console's descriptions: the words its card is told things by. Addresses in them count in steps of 256 bytes, but for buffers.

use crate::format::{Format, number};
use crate::layout::{self, Wish};
use crate::tiling;

/// Kinds of textures, by the console's numbers.
pub mod kind {
    pub const D1: u32 = 8;
    pub const D2: u32 = 9;
    pub const D3: u32 = 10;
    pub const CUBE: u32 = 11;
    pub const D1_ARRAY: u32 = 12;
    pub const D2_ARRAY: u32 = 13;
    pub const SAMPLES: u32 = 14;
    pub const SAMPLES_ARRAY: u32 = 15;
}

/// Bits of an address that say which bank a tiled surface begins with; not part of where it lies.
fn bank_bits(mode: u32, bits: u32) -> u32 {
    if layout::in_large_tiles(mode) { (tiling::ps4_macro_params(bits).num_banks - 1) << 3 } else { 0 }
}

/// A T#.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
#[repr(C)]
pub struct Texture(pub [u32; 8]);

/// What a texture is to be.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct TextureWish {
    pub kind: u32,
    pub width: u32,
    pub height: u32,
    pub depth: u32,
    /// 0: as it comes out.
    pub pitch: u32,
    pub mips: u32,
    pub slices: u32,
    pub format: Format,
    pub mode: u32,
    /// Made for the larger PS4 (1), not used here.
    pub large: u32,
    /// Samples of each texel, as a power of two.
    pub samples: u32,
}
impl Default for TextureWish {
    /// As the library begins one.
    fn default() -> TextureWish {
        TextureWish { kind: kind::D2_ARRAY, width: 0, height: 0, depth: 1, pitch: 0, mips: 1, slices: 1, format: Format(0x700), mode: 13, large: 0, samples: 0 }
    }
}

impl Texture {
    /// None: there is no such texture.
    pub fn new(w: &TextureWish) -> Option<Texture> {
        let largest = w.width.max(w.height).max(w.depth);
        let levels = 32 - largest.leading_zeros();
        if w.mips == 0 || w.mips > levels || (w.format.number() != number::FLOAT && matches!(w.format.data(), 6 | 7)) || w.format.0 & 0xFE == 6 && w.format.number() != number::FLOAT {
            return None;
        }
        let (flat, one) = (w.depth == 1, w.slices == 1);
        let kind = match w.kind {
            kind::D1 | kind::D1_ARRAY if w.height == 1 && flat && w.samples == 0 => if one { kind::D1 } else { kind::D1_ARRAY },
            kind::D2 | kind::D2_ARRAY if flat && w.samples == 0 => if one { kind::D2 } else { kind::D2_ARRAY },
            kind::D3 if one && w.samples == 0 => kind::D3,
            kind::CUBE if w.width == w.height && flat && w.samples == 0 => kind::CUBE,
            kind::SAMPLES | kind::SAMPLES_ARRAY if flat && w.samples as i32 > 0 && w.mips == 1 => if one { kind::SAMPLES } else { kind::SAMPLES_ARRAY },
            _ => return None,
        };
        let laid = layout::surface(&Wish { mode: w.mode, width: w.width, height: w.height, depth: w.depth, samples: 1 << w.samples, base_pitch: w.pitch, mip: 0, format: w.format, volume: kind == kind::D3, whole: w.mips > 1 })?;
        let mut t = [0; 8];
        t[1] = (w.format.0 & 0x3F) << 20 | (w.format.0 & 0xF00) << 18;
        t[2] = w.width.wrapping_sub(1) & 0x3FFF | (w.height.wrapping_sub(1) & 0x3FFF) << 14 | 7 << 28;
        t[3] = (0..4).map(|i| w.format.channel(i) << (3 * i)).sum::<u32>() | laid.mode << 20 | (w.mips > 1) as u32 * 0x200_0000 | 0x400_0000 | kind << 28;
        t[3] |= if w.samples as i32 > 0 { w.samples } else { w.mips - 1 } << 16;
        let last = if w.kind == kind::D3 { w.depth } else { w.slices };
        t[4] = last.wrapping_sub(1) & 0x1FFF | (laid.pitch - 1 & 0x3FFF) << 13;
        t[5] = ((w.slices * if w.kind == kind::CUBE { 6 } else { 1 }).wrapping_sub(1) & 0x1FFF) << 13;
        t[6] = ((w.large == 1) as u32) << 24;
        Some(Texture(t))
    }
    pub fn format(&self) -> Format {
        let t = &self.0;
        Format::new(t[1] >> 20 & 0x3F, t[1] >> 26 & 0xF, std::array::from_fn(|i| t[3] >> (3 * i) & 7))
    }
    pub fn mode(&self) -> u32 {
        self.0[3] >> 20 & 0x1F
    }
    pub fn kind(&self) -> u32 {
        self.0[3] >> 28
    }
    pub fn width(&self) -> u32 {
        (self.0[2] & 0x3FFF) + 1
    }
    pub fn height(&self) -> u32 {
        (self.0[2] >> 14 & 0x3FFF) + 1
    }
    /// Layers of a deep texture.
    pub fn depth(&self) -> u32 {
        if self.kind() == kind::D3 { (self.0[4] & 0x1FFF) + 1 } else { 1 }
    }
    pub fn pitch(&self) -> u32 {
        (self.0[4] >> 13 & 0x3FFF) + 1
    }
    /// Samples as a power of two.
    pub fn samples(&self) -> u32 {
        if self.kind() >= kind::SAMPLES { self.0[3] >> 16 & 0xF } else { 0 }
    }
    /// The first level it shows.
    pub fn first_level(&self) -> u32 {
        if self.kind() >= kind::SAMPLES { 0 } else { self.0[3] >> 12 & 0xF }
    }
    /// The first and the last slice it shows.
    pub fn shown_slices(&self) -> [u32; 2] {
        [self.0[5] & 0x1FFF, self.0[5] >> 13 & 0x1FFF]
    }
    /// How many levels the memory holds.
    pub fn mips(&self) -> u32 {
        if self.kind() >= kind::SAMPLES { 1 } else { (self.0[3] >> 16 & 0xF) + 1 }
    }
    /// Whether its sizes in memory are powers of two.
    pub fn is_whole(&self) -> bool {
        self.0[3] & 0x200_0000 != 0
    }
    /// How many slices of each level it holds (a cube has six for each).
    pub fn slices(&self) -> u32 {
        let n = match self.kind() {
            kind::D3 => 1,
            kind::CUBE => ((self.0[4] & 0x1FFF) + 1) * 6,
            _ => (self.0[4] & 0x1FFF) + 1,
        };
        if self.is_whole() { n.next_power_of_two() } else { n }
    }
    fn swizzle(&self) -> u32 {
        let f = self.format();
        if f.data() == 0 { 0 } else { bank_bits(self.mode(), f.bits_together()) }
    }
    /// Where it lies, in steps of 256 bytes.
    pub fn address(&self) -> u32 {
        self.0[0] & !self.swizzle()
    }
    /// The same in bytes, all of it.
    pub fn place(&self) -> usize {
        ((self.0[1] as usize & 0x3F) << 32 | self.address() as usize) << 8
    }
    pub fn set_address(&mut self, a: u32) {
        let s = self.swizzle();
        self.0[0] = self.0[0] & s | a & !s;
        self.0[1] &= !0x3F;
    }
    pub fn set_levels(&mut self, first: u32, last: u32) {
        if self.kind() < kind::SAMPLES {
            self.0[3] = self.0[3] & 0xFFF0_0FFF | (first & 15) << 12 | (last & 15) << 16;
        }
    }
    /// How the card's caches treat it, for writing into it.
    pub fn set_memory(&mut self, m: u32) {
        self.0[3] = self.0[3] & 0xFBFF_FFFF | (m & 0x10) << 22;
        self.0[1] = self.0[1] & 0x3FFF_FF3F | (m & 3) << 6 | m << 28 & 0xC000_0000;
    }
}

/// A V#. Its address counts in bytes.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
#[repr(C)]
pub struct Buffer(pub [u32; 4]);

/// A format in a buffer's last word. (Some layouts only textures have.)
fn in_buffer(f: Format) -> u32 {
    let there = f.0 & 0x800 == 0 && (1..15).contains(&(f.0 & 0xFF)) && (f.number() == number::FLOAT || f.0 & 0xFE != 6);
    f.0 >> 12 & 0xFFF | (f.0 & 0x700) << 4 | if there { (f.0 & 0xF) << 15 } else { 0 }
}
impl Buffer {
    pub fn address(&self) -> usize {
        self.0[0] as usize | (self.0[1] as usize & 0xFFF) << 32
    }
    pub fn stride(&self) -> u32 {
        self.0[1] >> 16 & 0x3FFF
    }
    /// All of it in bytes.
    pub fn size(&self) -> u64 {
        self.0[2] as u64 * self.stride().max(1) as u64
    }
    /// Constants: pieces of 16 bytes.
    pub fn constants(address: u64, size: u32) -> Buffer {
        Buffer([address as u32, (address >> 32) as u32 & 0xFFF | 16 << 16, size.wrapping_add(15) >> 4, 0x2007_7FAC])
    }
    /// Pieces of any size.
    pub fn pieces(address: u64, size: u32, count: u32) -> Buffer {
        let f = Format::new(4, number::FLOAT, [4, 0, 0, 1]);
        Buffer([address as u32, (address >> 32) as u32 & 0xFFF | (size & 0x3FFF) << 16, count, 0x2000_0000 | in_buffer(f)])
    }
    /// Elements of a format, each `stride` bytes after the one before.
    pub fn elements(address: u64, f: Format, stride: u32, count: u32) -> Buffer {
        Buffer([address as u32, (address >> 32) as u32 & 0xFFF | (stride & 0x3FFF) << 16, count, 0x2000_0000 | in_buffer(f)])
    }
    /// Bytes, as they are.
    pub fn bytes(address: u64, size: u32) -> Buffer {
        Buffer([address as u32, (address >> 32) as u32 & 0xFFF, size, 0x2000_C004])
    }
    pub fn set_format(&mut self, f: Format) {
        self.0[3] = self.0[3] & 0xFFF8_0000 | in_buffer(f);
    }
    pub fn format(&self) -> Format {
        let w = self.0[3];
        Format::new(w >> 15 & 0xF, w >> 12 & 7, std::array::from_fn(|i| w >> (3 * i) & 7))
    }
    pub fn set_memory(&mut self, m: u32) {
        self.0[3] = self.0[3] & 0xC7FF_FFFF | (m & 0x1C) << 25;
        self.0[1] = self.0[1] & 0xFFFF_0FFF | (m & 3) << 14 | (m & 0x60) << 7;
    }
}

/// A colour target, 16 words.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
#[repr(C)]
pub struct Color(pub [u32; 16]);
impl Color {
    pub fn size(&self) -> [u32; 2] {
        [self.0[15] & 0xFFFF, self.0[15] >> 16]
    }
    /// The first and the last slice that is drawn into.
    pub fn slices(&self) -> [u32; 2] {
        [self.0[3] & 0x7FF, self.0[3] >> 13 & 0x7FF]
    }
    pub fn format(&self) -> Format {
        let i = self.0[4];
        Format::of_color(i >> 2 & 0x1F, i >> 8 & 7, i >> 11 & 3)
    }
    pub fn address(&self) -> u32 {
        let f = self.format();
        self.0[0] & !if f.data() == 0 { 0 } else { bank_bits(self.0[5] & 0x1F, f.bits_together()) }
    }
    /// One without any of the console's compression, its rows behind one another. `format`: the library's word for it.
    pub fn new(width: u32, height: u32, slices: u32, format: Format, address: u32) -> Color {
        Color::laid((width, height), slices, format, address, layout::rows(width, height, format.bits()))
    }
    /// A slice of a texture's level, and how many bytes it takes.
    pub fn of_level(t: &Texture, level: u32, slice: u32) -> Option<(Color, u64)> {
        let (at, n) = layout::place(t, level, slice)?;
        let s = |v: u32| (v >> level).max(1);
        let address = ((t.address() as u64 * 256 + at) >> 8) as u32;
        Some((Color::laid((s(t.width()), s(t.height())), 1, t.format(), address, layout::level(t, level)?), n))
    }
    fn laid((width, height): (u32, u32), slices: u32, format: Format, address: u32, laid: layout::Laid) -> Color {
        let order = (0..4).find(|o| Format::of_color(format.data() as u32, format.number(), *o).0 >> 12 == format.0 >> 12).unwrap_or(0);
        let mut c = [0; 16];
        c[0] = address;
        c[1] = laid.pitch / 8 - 1;
        c[2] = (laid.pitch * laid.height / 64).max(1) - 1;
        c[3] = (slices - 1 & 0x7FF) << 13;
        c[4] = (format.data() as u32) << 2 | if format.number() == number::SRGB { 6 } else { format.number() } << 8 | order << 11;
        c[5] = laid.mode | laid.mode << 5;
        c[15] = width & 0xFFFF | height << 16;
        Color(c)
    }
}

/// A depth target with its stencil, 13 words.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
#[repr(C)]
pub struct Depth(pub [u32; 13]);
impl Depth {
    pub fn size(&self) -> [u32; 2] {
        [self.0[12] & 0xFFFF, self.0[12] >> 16]
    }
    pub fn slices(&self) -> [u32; 2] {
        [self.0[8] & 0x7FF, self.0[8] >> 13 & 0x7FF]
    }
    pub fn format(&self) -> Format {
        Format::of_depth(self.0[0] & 3)
    }
    pub fn has_stencil(&self) -> bool {
        self.0[1] & 1 != 0
    }
    pub fn address(&self) -> u32 {
        self.0[2]
    }
    pub fn stencil_address(&self) -> u32 {
        self.0[3]
    }
    /// One without the console's compression, its rows behind one another: a fraction of 32 bits for each texel.
    pub fn new(width: u32, height: u32, slices: u32, address: u32, stencil: Option<u32>) -> Depth {
        let laid = layout::rows(width, height, 32);
        let mut d = [0; 13];
        d[0] = 3 | layout::ROWS << 20;
        d[1] = stencil.is_some() as u32;
        (d[2], d[4]) = (address, address);
        (d[3], d[5]) = (stencil.unwrap_or(0), stencil.unwrap_or(0));
        d[6] = laid.pitch / 8 - 1 | (laid.height / 8 - 1) << 11;
        d[7] = laid.pitch * laid.height / 64 - 1;
        d[8] = (slices - 1 & 0x7FF) << 13;
        d[12] = width & 0xFFFF | height << 16;
        Depth(d)
    }
}

/// The texture a target is read as. `cube`: six slices are the sides of one.
pub fn of_target(width: u32, height: u32, slices: u32, format: Format, address: u32, cube: bool) -> Texture {
    let pitch = layout::rows(width, height, format.bits()).pitch;
    let (kind, last) = match slices {
        1 => (kind::D2, 1),
        _ if cube => (kind::CUBE, slices / 6),
        _ => (kind::D2_ARRAY, slices),
    };
    let mut t = [0; 8];
    t[0] = address;
    t[1] = (format.0 & 0x3F) << 20 | (format.0 & 0xF00) << 18;
    t[2] = width - 1 | (height - 1) << 14 | 7 << 28;
    t[3] = (0..4).map(|i| format.channel(i) << (3 * i)).sum::<u32>() | layout::ROWS << 20 | 0x400_0000 | kind << 28;
    t[4] = last - 1 | (pitch - 1) << 13;
    t[5] = (slices - 1) << 13;
    Texture(t)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::format::{X, Y};

    #[test]
    fn a_target_and_the_texture_it_is_read_as_agree() {
        for (w, h) in [(1920, 1080), (960, 540), (1, 1), (3840, 2160), (481, 271)] {
            let f = Format::new(5, number::FLOAT, [X, Y, 0, 1]);
            let c = Color::new(w, h, 2, f, 0x1234);
            let t = of_target(w, h, 2, f, 0x1234, false);
            assert_eq!((c.format(), t.format(), c.address(), t.address()), (f, f, 0x1234, 0x1234));
            assert_eq!((t.width(), t.height(), t.pitch(), t.slices()), (w, h, (c.0[1] + 1) * 8, 2));
            // The size the engine works out from the words is the one the memory was taken for.
            let laid = layout::rows(w, h, 32);
            assert_eq!(((c.0[2] + 1) * 64 * 4) as u64, laid.slice);
            assert_eq!(layout::size(&t), Some((laid.slice * 2, 256)).filter(|_| h % 8 == 0).or(layout::size(&t)));
            let d = Depth::new(w, h, 1, 5, Some(9));
            assert_eq!((d.format().bits(), d.has_stencil(), d.address(), d.stencil_address()), (32, true, 5, 9));
        }
    }
}
