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
mod said;
pub mod slots;
pub use emit::{CORNER_WORDS, Class, Shape};
pub use program::{Parameter, Program, Stage};
pub use said::{TRANSLATOR, TRANSLATOR_CODE};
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
/// A sampler's number in its slot takes so many bits; behind it the one of the same sampler for reads whose level the card picks (`images::sampler_at`).
pub const SAMPLER_BITS: u32 = 12;
/// Bytes of a constant buffer a program can reach.
pub const CONSTANT_BYTES: u32 = 64 << 10;

/// Compute programs that move things (a game's particles), by their slots: the list a thing is read from, the list it is written to (those
/// born in this step are read from there too), and the records for the draws it is appended to. A thing and a record both begin with three
/// floats, their place. Such a program notes beside each record how far its thing went (`Kind::Moves`); one that only copies records from
/// place to place within `into` takes that along.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Moves {
    pub before: u8,
    pub now: u8,
    pub into: u8,
}

/// What a card can do, and what is wanted of all programs.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Options {
    /// Pixel programs can read a triangle's corners (VK_KHR_fragment_shader_barycentric).
    pub barycentric: bool,
    /// The card blends between a triangle's corners as the console does, to the last bit: AMD's do, whose chip the console has. Then it does all of that itself. (Reading the corners and blending in the
    /// program, as for the others, makes up to five times as many instructions of a program on the RX 7000 and 9000, where each corner comes by way of a neighbouring pixel: 2,232 for 453. Found in the
    /// other ports of the author's, 2027-01-01.)
    pub blends: bool,
    /// Lanes of a subgroup in compute programs.
    pub subgroup_size: u32,
    /// VK_KHR_shader_maximal_reconvergence.
    pub max_reconverge: bool,
    /// Pixel programs can ask the other three pixels of their block of 2x2 (the quad operations of Vulkan 1.1, in that stage).
    pub quads: bool,
    /// Tiny floats can be taken as zero, as the console does.
    pub denorm_flush32: bool,
    /// Programs say that numbers may be infinite or none (else a driver may take it that they never are; NVIDIA's for the RTX 20 to 40 keeps to it all the same, others don't: the
    /// other ports of the author's, where RTX 50 cards drew a tunnel black until every program said so).
    pub keep_nan: bool,
    /// Bytes of group memory a compute program may have.
    pub group_memory: u32,
    /// The programs that move things.
    pub moves: Option<Moves>,
}

/// As it always was written down, for what was made before `blends` was there (the store of programs goes by it): that is only named where it is on.
impl std::fmt::Debug for Options {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        let mut s = f.debug_struct("Options");
        s.field("barycentric", &self.barycentric).field("subgroup_size", &self.subgroup_size).field("max_reconverge", &self.max_reconverge).field("quads", &self.quads);
        s.field("denorm_flush32", &self.denorm_flush32).field("keep_nan", &self.keep_nan).field("group_memory", &self.group_memory).field("moves", &self.moves);
        if self.blends {
            s.field("blends", &true);
        }
        s.finish()
    }
}

impl Default for Options {
    fn default() -> Self {
        Options { barycentric: true, blends: false, subgroup_size: 32, max_reconverge: true, quads: true, denorm_flush32: true, keep_nan: true, group_memory: 48 << 10, moves: None }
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
    /// Vertex programs: what they draw is cut by a plane in the picture's space (PA_CL_UCP_0), which is in the record (`Kind::Plane`).
    pub cut: bool,
    /// Vertex programs: made a compute program that leaves only where the corners of a draw's triangles come to lie, three floats each (`emit::corners`).
    pub corners: bool,
    /// Compute programs: many small runs done as one (`emit::many`).
    pub many: bool,
}

pub use emit::ImageUse;
pub use emit::many::{WORDS as MANY_WORDS, row as many_row};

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
    pub warnings: Vec<String>,
}

impl Program {
    /// For the offline checks: how many instructions read or write buffers the lanes hand each other something through, and how many buffers
    /// are read behind a write without a loop around both (`emit::handed`).
    pub fn handed(&self) -> Result<(usize, usize), String> {
        emit::handed_of(self)
    }
    pub fn translate(&self, o: &Options, v: &Variant) -> Result<Shader, String> {
        emit::translate(self, o, v)
    }
}
