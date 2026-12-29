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
/// The game's steps, by their pixel programs. (The occlusion's reads how far off everything is, and the surfaces' directions: what is drawn into those is what its rays meet. The sun's come once for
/// each of its rounds.)
const OCCLUSION: [&str; 1] = ["7b8aa6e8a2f18761"];
const SUN: [&str; 2] = ["2c44f560a1223418", "7a54514d8792b142"];
/// The sun's rounds, near, middle and far.
const ROUNDS: usize = 3;
/// What sends rays in the place of which steps: preparing makes these too (`prepare`). another port of the author's made them at their first use, and the first frame with rays waited 66 ms for one,
/// once on every PC (its d515399).
pub fn ahead() -> [(&'static [&'static str], Vec<u32>); 2] {
    [(&OCCLUSION, words(include_bytes!("own/occlusion.frag.spv"))), (&SUN, words(include_bytes!("own/sun.frag.spv")))]
}
pub fn occlusion(on: bool) -> Result<(), String> {
    // (Sixteen neighbours' rays go into each point in the end.)
    let [(steps, program), _] = ahead();
    put(0, on.then(|| Places { steps: steps.to_vec(), of: Of::Picture(1), most: 1, program, rays: 8 }))
}
/// `off`, `near`, `on`. (The far round has most of all triangles, and so costs as much of the work: with `near` it stays the game's. After another port of the author's.)
pub fn shadows(how: &str) -> Result<(), String> {
    let [_, (steps, program)] = ahead();
    put(1, (how != "off").then(|| Places { steps: steps.to_vec(), of: Of::Map(0), most: if how == "near" { ROUNDS - 1 } else { ROUNDS }, program, rays: 4 }))
}
