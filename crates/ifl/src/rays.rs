//! Ray tracing in the place of some of the game's own steps (`draw::rays`), where the card can.
//!
//! **Ambient occlusion** (`graphics.ray_traced_occlusion`): how open each point is, asked of the triangles themselves instead of the picture. The game's step works at
//! half the picture's size, and its smoothing after that stays, as does its use of the result.
//!
//! **The sun's shadows** (`graphics.ray_traced_shadows`): the game has three maps of what stands in the sun's way, for near and far, and a step for each that puts
//! its share into one picture of what the sun sees. Rays take those steps' place; the maps are drawn all the same, as particles and hair look at the last one.

use draw::rays::{Of, Places};

/// Whether the card can.
pub fn can() -> bool {
    draw::card().is_some_and(|k| k.g.caps.rays)
}
fn words(b: &[u8]) -> Vec<u32> {
    b.chunks_exact(4).map(|w| u32::from_le_bytes(w.try_into().unwrap())).collect()
}
fn put(which: usize, places: Option<Places>) -> Result<(), String> {
    let Some(k) = draw::card() else { return Ok(()) };
    if places.is_some() && !can() {
        return Err("the graphics card or its driver has no ray tracing".into());
    }
    k.send_rays(which, places)
}
pub fn occlusion(on: bool) -> Result<(), String> {
    // (The step reads how far off everything is, and the surfaces' directions: what is drawn into those is what its rays meet. Sixteen neighbours' rays go into
    // each point in the end.)
    put(0, on.then(|| Places { steps: vec!["7b8aa6e8a2f18761"], of: Of::Picture(1), program: words(include_bytes!("own/occlusion.frag.spv")), rays: 8 }))
}
pub fn shadows(on: bool) -> Result<(), String> {
    put(1, on.then(|| Places { steps: vec!["2c44f560a1223418", "7a54514d8792b142"], of: Of::Map(0), program: words(include_bytes!("own/sun.frag.spv")), rays: 4 }))
}
