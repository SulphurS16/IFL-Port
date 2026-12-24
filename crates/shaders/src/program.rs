//! A shader program taken apart: the machine code, the registers Sony's compiler set for its stage, where its user registers come
//! from, and what it takes and gives.
//!
//! It comes in two pieces. The **header**, which the game hands to the graphics library: two common words (the binary's size with the
//! number of slots above it; how many rows of constants follow it), the stage's registers (the first two hold the code's address),
//! one word of counts, the slots, the semantics. The **binary**, which the card runs: the code, the slots again, `OrbShdr` (28 bytes:
//! kind and length of the code at +8), then the constants embedded in the program. Worked out on the author's other two ports, where
//! both pieces lie together, and checked on this game's programs.

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Stage {
    Vertex,
    Pixel,
    Compute,
}

/// How a slot's descriptor, or a table of them, arrives in the user registers (Sony's numbering).
pub mod usage {
    pub const RESOURCE: u8 = 0x00;
    pub const SAMPLER: u8 = 0x01;
    pub const CONSTANTS: u8 = 0x02;
    pub const RW_RESOURCE: u8 = 0x04;
    /// A counter of the card's shared memory: its place, in one register.
    pub const COUNTER_RANGE: u8 = 0x07;
    /// The few words the caller gives, mostly one pointer to a table of resources ("SRT").
    pub const TABLE_OF_RESOURCES: u8 = 0x0A;
    pub const FETCH_SHADER: u8 = 0x12;
    pub const RESOURCE_TABLE: u8 = 0x13;
    pub const SAMPLER_TABLE: u8 = 0x15;
    pub const CONSTANT_TABLE: u8 = 0x16;
    pub const VERTEX_TABLE: u8 = 0x17;
    pub const RW_TABLE: u8 = 0x19;
    pub const GLOBAL_TABLE: u8 = 0x1A;
    pub const EXTENDED: u8 = 0x1B;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Usage {
    pub kind: u8,
    pub slot: u8,
    /// User register, or 16 + the word of the extended user data.
    pub register: u8,
    /// Bits, as in the file; the lowest two: the description is a texture's (eight words), not a buffer's.
    pub flags: u8,
}

/// A vertex input: where the fetch program leaves it.
#[derive(Clone, Copy, Debug)]
pub struct VertexInput {
    pub semantic: u8,
    pub vgpr: u8,
    pub components: u8,
}

/// A value handed from the vertex to the pixel program. Both name it by its semantic: that is its location.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Parameter {
    pub semantic: u8,
    /// Vertex programs: the parameter's number in the code. Pixel programs: the attribute's.
    pub index: u8,
    pub flat: bool,
    pub linear: bool,
    /// Pixel inputs read raw at each of the triangle's corners.
    pub custom: bool,
    /// Pixel inputs nothing feeds: 0 (0,0,0,0), 1 (0,0,0,1), 2 (1,1,1,0), 3 (1,1,1,1).
    pub default: u8,
}

#[derive(Clone, Debug)]
pub struct Program {
    pub stage: Stage,
    pub code: Vec<u32>,
    /// The stage's registers as in the file's header, after the two common words.
    /// Vertex: PGM_LO, PGM_HI, RSRC1, RSRC2, SPI_VS_OUT_CONFIG, SPI_SHADER_POS_FORMAT, PA_CL_VS_OUT_CNTL.
    /// Pixel: PGM_LO, PGM_HI, RSRC1, RSRC2, SPI_SHADER_Z_FORMAT, SPI_SHADER_COL_FORMAT, SPI_PS_INPUT_ENA, SPI_PS_INPUT_ADDR,
    /// SPI_PS_IN_CONTROL, SPI_BARYC_CNTL, DB_SHADER_CONTROL, CB_SHADER_MASK.
    /// Compute: PGM_LO, PGM_HI, RSRC1, RSRC2, COMPUTE_NUM_THREAD_X, Y, Z.
    pub registers: Vec<u32>,
    pub usage: Vec<Usage>,
    /// Constants compiled into the program, behind its code.
    pub embedded: Vec<u32>,
    /// The program as it lies in memory, code and constants: programs find their constants by the distance from their code.
    pub image: Vec<u32>,
    pub vertex_inputs: Vec<VertexInput>,
    pub exports: Vec<Parameter>,
    pub pixel_inputs: Vec<Parameter>,
}

fn u16_at(d: &[u8], o: usize) -> Option<u16> {
    Some(u16::from_le_bytes(d.get(o..o + 2)?.try_into().ok()?))
}
fn words(d: &[u8]) -> Vec<u32> {
    d.chunks_exact(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect()
}

/// Bytes of `OrbShdr`, the end of a binary.
pub const FOOTER: usize = 28;

impl Program {
    /// The size of the binary a header speaks of, and of the constants behind it, in bytes.
    pub fn sizes(header: &[u8]) -> Option<(usize, usize)> {
        Some((u32::from_le_bytes(header.get(..4)?.try_into().ok()?) as usize & 0x7F_FFFF, u16_at(header, 4)? as usize * 16))
    }
    /// The kind of a program, by the footer of its binary; None: one this game has no use for, or no footer.
    pub fn stage_of(footer: &[u8]) -> Option<Stage> {
        if footer.len() < FOOTER || &footer[..7] != b"OrbShdr" {
            return None;
        }
        Some(match footer[8] >> 2 & 15 {
            0 => Stage::Pixel,
            1 => Stage::Vertex,
            4 => Stage::Compute,
            _ => return None,
        })
    }
    /// A program from its header (what stands behind it doesn't matter) and its binary with the constants. Beside it the bytes the header
    /// takes.
    pub fn read(header: &[u8], binary: &[u8]) -> Option<(Program, usize)> {
        let (size, embedded_bytes) = Self::sizes(header)?;
        let end = size.checked_sub(FOOTER)?;
        let footer = binary.get(end..size)?;
        let stage = Self::stage_of(footer)?;
        let length = u32::from_le_bytes(footer[8..12].try_into().ok()?) as usize >> 8;
        let slots = header[3] as usize;
        // Registers, then the word of counts, whose first two bytes are the numbers of inputs and outputs.
        let registers = match stage {
            Stage::Pixel => 12,
            _ => 7,
        };
        let counts = 8 + registers * 4;
        let mut o = counts + 4;
        let usage: Vec<Usage> = header.get(o..o + slots * 4)?.chunks_exact(4).map(|b| Usage { kind: b[0], slot: b[1], register: b[2], flags: b[3] }).collect();
        // (There are no other kinds: other data that happens to fit isn't a program.)
        if usage.iter().any(|u| u.kind > 30 || u.slot >= 128) {
            return None;
        }
        o += slots * 4;
        let (mut vertex_inputs, mut exports, mut pixel_inputs) = (vec![], vec![], vec![]);
        match stage {
            Stage::Vertex => {
                for _ in 0..*header.get(counts)? {
                    let b = header.get(o..o + 4)?;
                    vertex_inputs.push(VertexInput { semantic: b[0], vgpr: b[1], components: b[2] });
                    o += 4;
                }
                for _ in 0..*header.get(counts + 1)? {
                    let v = u16_at(header, o)?;
                    exports.push(Parameter { semantic: v as u8, index: (v >> 8) as u8 & 31, flat: false, linear: false, custom: false, default: 0 });
                    o += 2;
                }
            }
            Stage::Pixel => {
                for i in 0..*header.get(counts)? {
                    let v = u16_at(header, o)?;
                    pixel_inputs.push(Parameter { semantic: v as u8, index: i, default: (v >> 8) as u8 & 3, flat: v & 0x400 != 0, linear: v & 0x800 != 0, custom: v & 0x1000 != 0 });
                    o += 2;
                }
            }
            Stage::Compute => {}
        }
        let embedded = words(binary.get(size..size + embedded_bytes)?);
        let image = words(&binary[..size + embedded_bytes]);
        let registers = words(header.get(8..counts)?);
        Some((Program { stage, code: words(binary.get(..length)?), registers, usage, embedded, image, vertex_inputs, exports, pixel_inputs }, o))
    }

    pub fn rsrc2(&self) -> u32 {
        self.registers.get(3).copied().unwrap_or(0)
    }
    /// Scalar registers the caller fills.
    pub fn user_registers(&self) -> u16 {
        (self.rsrc2() >> 1 & 0x1F) as u16
    }
    /// A pixel program that leaves some of what it is drawn over open (by its own word for the depth tests: KILL_ENABLE).
    pub fn leaves_out(&self) -> bool {
        self.stage == Stage::Pixel && self.registers.get(10).is_some_and(|r| r >> 6 & 1 != 0)
    }
    /// Vertex programs: the user register a draw's first instance arrives in.
    pub fn instance_register(&self) -> Option<u8> {
        let r = self.registers.get(7).map_or(0, |r| r >> 28);
        (self.stage == Stage::Vertex && r != 0).then_some(r as u8)
    }
    /// The lanes of a compute group by dimension.
    pub fn threads(&self) -> [u32; 3] {
        std::array::from_fn(|i| self.registers.get(4 + i).map_or(1, |r| (r & 0xFFFF).max(1)))
    }
}

/// A program's name for the tools and the logs (`examples/look`): a hash of its code.
pub fn hash(words: &[u32]) -> u64 {
    words.iter().fold(0xcbf2_9ce4_8422_2325, |h, w| w.to_le_bytes().iter().fold(h, |h, b| (h ^ *b as u64).wrapping_mul(0x100_0000_01b3)))
}
