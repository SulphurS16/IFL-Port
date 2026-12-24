//! The first start: what suits the device (`config::first`) goes by what is asked for here.

pub use config::first::{Device, choose, said};

/// A device, by what its graphics card says of itself and how quick it is, for a picture of this size. (Takes about a third of a second; nobody else may
/// use the card meanwhile.)
pub fn of(g: &'static gpu::Gpu, picture: [u32; 2]) -> Device {
    let c = &g.caps;
    let step = draw::speed::measure(g).map_err(|e| crate::say!("how quick the card is can't be told: {e}")).ok();
    let upscaler = [("dlss", upscale::Method::Dlss), ("fsr", upscale::Method::Fsr), ("xess", upscale::Method::Xess)].into_iter().find(|m| upscale::available(m.1).is_ok()).map(|m| m.0);
    Device { card: c.name.clone(), discrete: c.discrete, video: c.video_memory >> 20, memory: sys::memory::installed() >> 20, threads: std::thread::available_parallelism().map_or(4, |n| n.get()), picture, step, upscaler }
}
/// This one, once the card is there.
pub fn here(picture: [u32; 2]) -> Option<Device> {
    Some(of(draw::card()?.g, picture))
}
