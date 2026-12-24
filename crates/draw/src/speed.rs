//! How quick the graphics card is, measured: for the settings of the first start. (After another port of the author's, `crates/runtime/src/hwprobe.rs`.)

use gpu::{Access, Filter, Format, Gpu, IDENTITY, Image, ImageDesc, ImageKind, Query, SamplerDesc, Slots, View, ViewDesc, ViewKind, Wrap, usage};
use std::time::Instant;

/// Steps in one piece of work, and for how long at most (after the first few, which wake the card).
const STEPS: usize = 4;
const LONG: u128 = 330;

struct Own {
    image: Image,
    _view: View,
    slot: Slots,
}
fn image(g: &'static Gpu, width: u32, height: u32, format: u8) -> Result<Own, String> {
    let (format, usage) = (Format(format), usage::SAMPLED | usage::STORAGE);
    let image = g.image(&ImageDesc { kind: ImageKind::D2, format, width, height, depth: 1, layers: 1, mips: 1, samples: 1, usage, cube: false })?;
    let view = g.view(&image, &ViewDesc { kind: ViewKind::D2, format, mip: 0, mips: 1, layer: 0, layers: 1, stencil: false, swizzle: IDENTITY, usage })?;
    let slot = g.slots(1)?;
    g.put(&[(slot.first, &view, false), (slot.first, &view, true)]);
    Ok(Own { image, _view: view, slot })
}

/// Milliseconds the card takes for one step of work of the kind a frame is made of (`own/speed.comp`): the shortest of many small ones, so that other programs
/// on it and its waking up don't count. Takes about a third of a second, and nobody else may use the card meanwhile.
pub fn measure(g: &'static Gpu) -> Result<f64, String> {
    let words: Vec<u32> = include_bytes!("own/speed.comp.spv").chunks_exact(4).map(|w| u32::from_le_bytes(w.try_into().unwrap())).collect();
    let program = g.compute(&g.module(&words)?, 0)?;
    // (R8G8B8A8; R16G16B16A16 in floats.)
    let (grain, picture) = (image(g, 1024, 1024, 28)?, image(g, 1920, 1080, 10)?);
    let smoothed = g.sampler(&SamplerDesc {
        min: Filter::Linear,
        mag: Filter::Linear,
        mip: Filter::Nearest,
        wrap: [Wrap::Repeat; 3],
        anisotropy: 0,
        compare: None,
        bias: 0,
        min_lod: 0,
        max_lod: 0,
        border: [0; 4],
    })?;
    let (begun, mut best) = (Instant::now(), f64::MAX);
    for turn in 0.. {
        if turn >= 4 && begun.elapsed().as_millis() > LONG {
            break;
        }
        let mut c = g.commands()?;
        let words = |fill: u32| [grain.slot.first, picture.slot.first, smoothed, fill];
        if turn == 0 {
            c.image(&grain.image, Access::Nothing, Access::Storage);
            c.image(&picture.image, Access::Nothing, Access::Storage);
            c.barriers();
            c.compute(&program, &words(1), 128, 128, 1);
            c.image(&grain.image, Access::Storage, Access::Read);
            c.barriers();
        }
        let times: Vec<u32> = (0..=STEPS).filter_map(|_| g.query(Query::Time)).collect();
        for (i, t) in times.iter().enumerate() {
            if i > 0 {
                c.compute(&program, &words(0), 240, 135, 1);
                c.image(&picture.image, Access::Storage, Access::Storage);
                c.barriers();
            }
            c.note_time(*t);
        }
        let n = g.submit(vec![c.finish()], &[], None)?;
        if !g.wait(n) {
            return Err("the card doesn't answer".into());
        }
        let at: Vec<u64> = times.iter().filter_map(|t| g.answer(Query::Time, *t)).collect();
        for w in at.windows(2) {
            let ms = w[1].saturating_sub(w[0]) as f64 * g.caps.timestamps_ns / 1e6;
            if ms > 0.0 {
                best = best.min(ms);
            }
        }
    }
    if best == f64::MAX { Err("the card doesn't tell the time".into()) } else { Ok(best) }
}
