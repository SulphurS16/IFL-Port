//! A thin layer of our own over the system's graphics interface: memory, images, buffers, one table of resources, pipelines,
//! recording, submitting, presenting. Vulkan 1.3 is its first implementation (`vk`); what the rest of the renderer sees is
//! named here in no graphics interface's terms, so another one (Metal) is another implementation and not another renderer.
//!
//! The base path uses only what AMD, Intel, NVIDIA and Mesa drivers all offer. Anything beyond is in `Caps`, asked for by
//! feature and never by maker, and can be switched off (`GPU_WITHOUT`) to try its fallback.

mod format;
pub mod guard;
/// What makes pipelines here, sixteen digits: changes with it (`build.rs`).
pub const MADE_BY: &str = env!("MADE_BY");
/// The same without what `same.txt` says.
pub const MADE_BY_CODE: &str = env!("MADE_BY_CODE");
mod vk;

pub use format::{Format, FormatClass};
pub use vk::{
    Buffer, Commands, Extras, Gpu, Image, LagStep, Lane, MappedRange, Mark, Memory, Module, Part, Keeper, Pass, Pipeline, Present, Refusal, Query, Raw, Semaphore, Slots, Submission, SPARING, Surface, Swapchain, Tree, TreeSize, Triangles, View, Wide, place, blocks_asked, broken, joined_stretches, left_out, owed,
};

/// What NVIDIA's driver is to do for frames that begin late (`Swapchain::reflex`): say when they begin; keep the device's clocks up. (A card with little to do goes down and up again every few
/// seconds, each time with a new speed of its link to the PC and a new clock of its memory.)
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Late {
    pub says: bool,
    pub boost: bool,
}

/// Uniform buffers a draw or run brings along (`Commands::uniforms`).
pub const UNIFORMS: u32 = 18;

/// What a device can do beyond the base path.
#[derive(Clone, Debug, Default)]
pub struct Caps {
    pub name: String,
    pub driver: String,
    pub dual_source: bool,
    pub wide_fill: bool,
    pub anisotropy: f32,
    pub storage_read_any: bool,
    pub flush_denormals: bool,
    /// Programs can say that numbers may be infinite or none, and that zero has a sign (`SignedZeroInfNanPreserve` for floats of 32 bits). Only then does Vulkan promise it.
    pub keeps_nan: bool,
    pub custom_border: bool,
    /// Reads outside buffers give zero, and an index may point to nothing.
    pub robust: bool,
    /// How many points an image can have each way.
    pub max_image: u32,
    pub uniform_align: u64,
    pub storage_align: u64,
    /// Bytes of video memory the processor can write directly.
    pub direct_memory: u64,
    pub video_memory: u64,
    /// The largest single piece of memory, and the largest buffer, the driver is asked for in one.
    pub largest: u64,
    /// A card of its own, not part of the processor.
    pub discrete: bool,
    pub timestamps_ns: f64,
    /// Counts of samples are exact, not just whether there were any.
    pub exact_samples: bool,
    /// Pipelines can be joined from parts made ahead, at once (`Gpu::join`).
    pub parts: bool,
    /// Whether depth is clamped instead of clipped is set while recording (`Commands::clamp_depth`), not in the pipeline.
    pub dynamic_clamp: bool,
    /// Pixels can be left out by the depth that lies there already (`RasterState::depth_bounds`).
    pub depth_bounds: bool,
    /// Pixel programs can read a triangle's three corners.
    pub barycentric: bool,
    /// It blends between them as the console's card does, to the last bit: AMD's (`GPU_BLENDS=0|1` to force it). Others can be off by one there, which matters where a whole number comes that way.
    pub blends: bool,
    /// Pixel programs can run once for a block of pixels, as large as each triangle says and no larger than an image says of each tile of the picture (`PipelineDesc::coarse`, `Commands::rate`): how many points wide and high such a
    /// tile is. Nought: they can't.
    pub coarse: u32,
    /// What the system knows the card by (its `LUID`), where it has such a number.
    pub number: Option<[u8; 8]>,
    /// The fewest and most lanes a compute program's subgroup can be asked to have, and how many it has unasked.
    pub lanes: (u32, u32),
    pub usual_lanes: u32,
    /// Pixel programs can ask the other pixels of their block of 2x2.
    pub quads: bool,
    /// Lanes that went apart meet again where the program's structure says so.
    pub reconverge: bool,
    /// Bytes of group memory of a compute program.
    pub group_memory: u32,
    /// What the address and size of the process's own memory must be multiples of for `Gpu::import`; 0: it can't.
    pub import: u64,
    /// Images may stay in one layout for every use at no cost.
    pub one_layout: bool,
    /// Draws may read what their own pass draws to, by Vulkan's rules too, from images made for it (`usage::OWN`). Without it they do so all the same, and what
    /// a card then gives is its maker's own affair. (Where images can't stay in one layout for that, these stay in the one made for it: `Image::apart`.)
    pub loops: bool,
    /// Each draw is told whether it does (`Commands::reads_own`); else every pipeline is made as if.
    pub loops_told: bool,
    /// Buffers may have memory behind some of their pages only, and reads of the others give zeros (`Gpu::wide`).
    pub sparse: bool,
    /// The card waits for the window's images, not the processor (`vk::swapchain`).
    pub window_by_card: bool,
    /// It can be told when a picture handed to the window is on the screen (`Swapchain::on_screen`).
    pub present_wait: bool,
    /// Its driver says when a frame is to begin, and keeps the device's clocks up if told to: NVIDIA's Reflex (`Swapchain::reflex`). AMD's Anti-Lag 2 (`Gpu::anti_lag`).
    pub reflex: bool,
    pub anti_lag: bool,
    /// Triangles can be sorted for rays and rays sent from programs (`Gpu::tree`, `Commands::build`), and what the memory a build works in must be a
    /// multiple of.
    pub rays: bool,
    pub scratch_align: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ImageKind {
    D2,
    D3,
}

/// What an image is used for.
pub mod usage {
    pub const SAMPLED: u32 = 1;
    pub const STORAGE: u32 = 2;
    pub const COLOR: u32 = 4;
    pub const DEPTH: u32 = 8;
    /// Read by draws that draw to it (only with `Caps::loops`; some cards keep such an image unpacked).
    pub const OWN: u32 = 16;
    /// Says for each tile of a picture how large the blocks are its pixel programs run for (only with `Caps::coarse`).
    pub const RATE: u32 = 32;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ImageDesc {
    pub kind: ImageKind,
    pub format: Format,
    pub width: u32,
    pub height: u32,
    pub depth: u32,
    pub layers: u32,
    pub mips: u32,
    pub samples: u32,
    pub usage: u32,
    pub cube: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ViewKind {
    D2,
    D2Array,
    Cube,
    CubeArray,
    D3,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ViewDesc {
    pub kind: ViewKind,
    pub format: Format,
    pub mip: u32,
    pub mips: u32,
    pub layer: u32,
    pub layers: u32,
    /// Seen as depth (or stencil) and not as colour.
    pub stencil: bool,
    /// Which channel each component reads: 0-3, 4 zero, 5 one.
    pub swizzle: [u8; 4],
    pub usage: u32,
}

pub const IDENTITY: [u8; 4] = [0, 1, 2, 3];

/// What an access needs to have happened before it, and leaves behind it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Access {
    /// Contents that don't matter (a new image, or one written whole next).
    #[default]
    Nothing,
    /// Read by shaders of any stage.
    Read,
    /// Read and written by shaders.
    Storage,
    Color,
    Depth,
    /// Tested against, and read by shaders, at once.
    DepthRead,
    CopyFrom,
    CopyTo,
    Present,
    /// Indices, constants, indirect arguments.
    Input,
    /// Everything compute programs do: read and write; and small writes among them. (Not their groups counted by the card: `Arguments`.)
    Compute,
    /// Numbers of draws and runs that the card reads from memory. A barrier that names them costs NVIDIA's cards about nine times one that names anything else (8.4 to 8.9
    /// microseconds instead of 0.9, and 40 to 70 while other programs draw: measured by two other ports of the author's), so only those name them that have to.
    Arguments,
    /// All the work there is but for those: a full stop between what comes before and what comes after. (On the queue for drawing.)
    Work,
    /// Read by the processor.
    Host,
    /// Triangles are sorted for rays: read, and the trees written.
    Build,
    /// Rays are sent, by programs of any stage.
    Trace,
    /// The card reads how large the blocks are its pixel programs run for (`usage::RATE`).
    Rate,
    /// Everything: a full stop between all that comes before and all that comes after.
    All,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Filter {
    Nearest,
    Linear,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Wrap {
    Repeat,
    Mirror,
    Clamp,
    Border,
    MirrorOnce,
}

/// Comparisons, in the order every interface numbers them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Compare {
    Never,
    Less,
    Equal,
    LessEqual,
    Greater,
    NotEqual,
    GreaterEqual,
    Always,
}

impl Compare {
    pub fn from_index(i: u32) -> Compare {
        use Compare::*;
        [Never, Less, Equal, LessEqual, Greater, NotEqual, GreaterEqual, Always][i as usize & 7]
    }
}

/// A sampler (floats by their bits, so that it can be a key).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SamplerDesc {
    pub min: Filter,
    pub mag: Filter,
    pub mip: Filter,
    pub wrap: [Wrap; 3],
    pub anisotropy: u8,
    pub compare: Option<Compare>,
    pub bias: u32,
    pub min_lod: u32,
    pub max_lod: u32,
    pub border: [u32; 4],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct Blend {
    pub enable: bool,
    /// Direct3D 11's numbers of the factors and operations: source, destination, operation; then for alpha.
    pub color: [u8; 3],
    pub alpha: [u8; 3],
    pub mask: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Topology {
    Points,
    Lines,
    LineStrip,
    #[default]
    Triangles,
    TriangleStrip,
    TriangleFan,
}
impl Topology {
    /// All of them, by their numbers.
    pub const ALL: [Topology; 6] = [Topology::Points, Topology::Lines, Topology::LineStrip, Topology::Triangles, Topology::TriangleStrip, Topology::TriangleFan];
}

/// All that is fixed in a pipeline. What isn't here is set while recording: viewport, scissor, culling, winding, depth and
/// stencil tests, depth bias, blend constants, the topology within its class.
#[derive(Clone, Default)]
pub struct PipelineDesc<'a> {
    pub vertex: Option<&'a Module>,
    pub pixel: Option<&'a Module>,
    pub topology: Topology,
    pub blend: [Blend; 8],
    pub colors: [Format; 8],
    pub depth: Format,
    pub samples: u8,
    pub wireframe: bool,
    pub clamp_depth: bool,
    pub alpha_to_coverage: bool,
    /// Nothing goes on to the rasterizer: for programs that only write buffers.
    pub undrawn: bool,
    /// Its pixel program runs once for a block of pixels where the vertex program says so of a triangle and the pass's image of rates lets it (`Caps::coarse`, `Commands::rate`).
    pub coarse: bool,
    /// Values for the programs' specialization constants, numbered from 0 (none: they keep their own).
    pub vertex_constants: &'a [u32],
    pub pixel_constants: &'a [u32],
}

/// The system's steady clock, to relate the device's times to (`Gpu::calibrated`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HostClock {
    PerformanceCounter,
    MonotonicRaw,
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Viewport {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub min: f32,
    pub max: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct StencilFace {
    /// Direct3D 11's numbers, less one: fail, depth fail, pass.
    pub ops: [u8; 3],
    pub compare: u8,
}

/// The state set while recording.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RasterState {
    pub cull_front: bool,
    pub cull_back: bool,
    pub front_ccw: bool,
    pub bias: [f32; 3],
    pub depth_test: bool,
    pub depth_write: bool,
    pub depth_compare: Compare,
    pub stencil: bool,
    pub stencil_read: u8,
    pub stencil_write: u8,
    pub front: StencilFace,
    pub back: StencilFace,
    pub stencil_ref: u8,
    /// Only where the depth already there lies within these (the depth bounds test); None: everywhere.
    pub depth_bounds: Option<[f32; 2]>,
}

/// What happens to a target when a pass begins.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Load {
    Keep,
    Discard,
    Clear([f32; 4]),
}

/// A part of an image a copy touches.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Region {
    pub mip: u32,
    pub layer: u32,
    pub layers: u32,
    pub offset: [i32; 3],
    pub size: [u32; 3],
}

/// Where messages of this crate go.
pub type Log = fn(level: u8, text: &str);
static LOG: std::sync::OnceLock<Log> = std::sync::OnceLock::new();
pub fn set_log(f: Log) {
    LOG.set(f).ok();
}
/// Writes a message the way this crate's own go (0 a note, 1 a warning, 2 an error).
pub fn say(level: u8, text: &str) {
    log(level, format_args!("{text}"));
}
pub(crate) fn log(level: u8, text: std::fmt::Arguments) {
    match LOG.get() {
        Some(f) => f(level, &text.to_string()),
        None => eprintln!("gpu: {text}"),
    }
}
#[macro_export]
#[doc(hidden)]
macro_rules! gpu_log {
    ($l:expr, $($a:tt)*) => { $crate::log($l, format_args!($($a)*)) };
}
