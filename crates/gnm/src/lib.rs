//! The PS4's graphics library (Gnm), answered natively. A game tells it what it wants in the console's own words: descriptions of
//! textures, buffers and targets, and where in memory things lie. Those words are made and read here, and what is to be drawn is
//! written down as lists (`record`).
//!
//! Nothing here knows a certain game: where its calls come from and what its own objects look like is the port's part.

pub mod arena;
pub mod format;
pub mod layout;
pub mod nobody;
pub mod record;
pub mod tiling;
pub mod words;

pub use arena::Arena;
pub use format::Format;
pub use record::{Context, Stage};
pub use words::{Buffer, Color, Depth, Texture};
