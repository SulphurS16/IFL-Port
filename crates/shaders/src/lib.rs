//! PS4 shader programs to SPIR-V, one translation per program: nothing depends on a draw. The programs name what they need by
//! numbered slots; the renderer knows what lies in which slot and hands it over by these.
//!
//! What a program finds on the card:
//! - set 0, one for the whole game: binding 0 `IMAGES`, every texture that is read, of whatever shape (one entry for each first
//!   level it may be read from); 1 `STORAGE`, the levels that are written; 2 `SAMPLERS`; 3 `IMAGES_ARRAYS` and 4 `STORAGE_ARRAYS`,
//!   the same numbers once more, seen as arrays: the console's programs read one layer of an array without saying that it is one;
//! - set 1, given with each draw or run: a stage's **record** (`Shader::record`) at `first_binding`, then its constant buffers
//!   (`Shader::constants`). The record is a small uniform buffer: four words for the whole (`HEAD`), then for each other slot what the
//!   program needs: the number of a texture or sampler, or a buffer's description with the card's address in it.
//!
//! A vertex program fetches its vertices itself, by the descriptions of the vertex buffers in its record. Values handed from the
//! vertex to the pixel program have the program's own semantics as locations, so any vertex program fits any pixel program.

mod emit;
pub mod program;
pub mod slots;
pub use emit::{Class, Shape};
pub use program::{Parameter, Program, Stage};
pub use slots::{Constants, Entry, Kind};

pub const SET_TABLES: u32 = 0;
pub const SET_DRAW: u32 = 1;
pub const IMAGES_BINDING: u32 = 0;
pub const STORAGE_BINDING: u32 = 1;
pub const SAMPLERS_BINDING: u32 = 2;
pub const IMAGES_ARRAYS_BINDING: u32 = 3;
pub const STORAGE_ARRAYS_BINDING: u32 = 4;

/// Bindings of set 1 a stage has: its record, then constant buffers.
pub const STAGE_BINDINGS: u32 = 9;
/// The first of a stage's bindings in set 1: those of a draw's two stages never overlap.
pub const fn first_binding(stage: Stage) -> u32 {
    if matches!(stage, Stage::Pixel) { STAGE_BINDINGS } else { 0 }
}
/// Words at the beginning of every record: the card's address of at least 16 bytes of zeros (two words); the last entry of the image
/// tables; what to add to the level of detail of textures (a float).
pub const HEAD: u32 = 4;
/// In a vertex buffer's description (its last word): an element for each instance, not for each vertex.
pub const BY_INSTANCE: u32 = 1 << 31;
/// In a sampler's word of a record: what it reads has the curve of sRGB taken off, whatever the texture's format says. Such a look at a
/// texture is the entry behind its own (every texture that is read has two).
pub const DEGAMMA: u32 = 1 << 31;
/// Bytes of a constant buffer a program can reach.
pub const CONSTANT_BYTES: u32 = 64 << 10;

/// What a card can do.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Options {
    /// Pixel programs can read a triangle's corners (VK_KHR_fragment_shader_barycentric).
    pub barycentric: bool,
    /// Lanes of a subgroup in compute programs.
    pub subgroup_size: u32,
    /// VK_KHR_shader_maximal_reconvergence.
    pub max_reconverge: bool,
    /// Tiny floats can be taken as zero, as the console does.
    pub denorm_flush32: bool,
    /// Bytes of group memory a compute program may have.
    pub group_memory: u32,
}

impl Default for Options {
    fn default() -> Self {
        Options { barycentric: true, subgroup_size: 32, max_reconverge: true, denorm_flush32: true, group_memory: 48 << 10 }
    }
}

/// What a program's file doesn't say and its use does; nothing set for nearly all programs.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Variant {
    /// Pixel programs: semantics the vertex program drawn with doesn't hand over.
    pub missing_inputs: u32,
    /// Pixel programs: targets whose kind of number is the other one than the export format suggests.
    pub flip_targets: u8,
    /// Pixel programs: the first target blends with a second colour, the one the program exports to the second target.
    pub dual: bool,
    /// Images that are something else than their use suggests (resource number, shape, kind of number).
    pub images: Vec<(u32, Shape, Class)>,
    /// Vertex programs: the card's vertex input reads the elements of the vertex buffers (the program's `n`th input is attribute `n`,
    /// read as whole numbers without a sign in channels as wide as the element's, `vertex_format`), not the program itself.
    pub vertex_input: bool,
}

/// The format the card's vertex input reads an element of a vertex buffer in for `Variant::vertex_input`, by the data format of its
/// description (bits 15 to 18 of its last word): channels and their bits, as whole numbers without a sign. Elements of 10, 11 or
/// 2 bits a channel are read as one word. None: no element (format 0) or one the console doesn't have.
pub fn vertex_format(dfmt: u32) -> Option<(u8, u8)> {
    Some(match dfmt {
        1 => (1, 8),
        2 => (1, 16),
        3 => (2, 8),
        4 => (1, 32),
        5 => (2, 16),
        6..=9 => (1, 32),
        10 => (4, 8),
        11 => (2, 32),
        12 => (4, 16),
        13 => (3, 32),
        14 => (4, 32),
        _ => return None,
    })
}

pub use emit::ImageUse;

/// A translated program.
#[derive(Clone, Debug)]
pub struct Shader {
    pub spirv: Vec<u32>,
    pub stage: Stage,
    /// What its record holds, and how many words that is in all.
    pub record: Vec<Entry>,
    pub record_words: u32,
    pub constants: Vec<Constants>,
    /// Pixel: the targets written, and which of them take whole numbers.
    pub targets: u8,
    pub whole_targets: u8,
    pub writes_depth: bool,
    /// Writes buffers or images.
    pub writes_memory: bool,
    /// Semantics handed on (vertex) or taken (pixel).
    pub outputs: u32,
    pub inputs: u32,
    /// Compute: its lanes look at each other and run as one group of 64; `wave64`: right only where 64 lanes run together.
    pub wave: bool,
    pub wave64: bool,
    pub subgroups: bool,
    /// Its control flow is selections and loops (else a loop over a switch).
    pub structured: bool,
    /// What each of its images was taken for, with the slot it lies in.
    pub images: Vec<(u8, ImageUse)>,
    /// For each of its specialization constants, in their order: the record word whose value it may be given (a format word).
    pub formats: Vec<u32>,
    /// Vertex programs: for each input, in the order of their attributes, where its vertex buffer's description lies in the record.
    pub vertex_inputs: Vec<u32>,
    pub warnings: Vec<String>,
}

impl Program {
    pub fn translate(&self, o: &Options, v: &Variant) -> Result<Shader, String> {
        emit::translate(self, o, v)
    }
}
