//! The first start: what suits the device (`config::first`) goes by what is asked for here.

pub use config::first::{Device, choose, said};
use config::device::Can;

/// A device, by what its graphics card says of itself and how quick it is, for a picture of this size. (Takes about a third of a second; nobody else may
/// use the card meanwhile.)
pub fn of(g: &'static gpu::Gpu, picture: [u32; 2]) -> Device {
    let c = &g.caps;
    let step = draw::speed::measure(g).map_err(|e| crate::say!("how quick the card is can't be told: {e}")).ok();
    let upscaler = ["dlss", "fsr", "xess"].into_iter().find(|m| able(g).can(m));
    Device { card: c.name.clone(), discrete: c.discrete, video: c.video_memory >> 20, memory: sys::memory::installed() >> 20, threads: std::thread::available_parallelism().map_or(4, |n| n.get()), picture, step, upscaler }
}
/// What the card of this device can do, asked for once (`config::device`).
fn able(g: &'static gpu::Gpu) -> &'static Can {
    static CAN: std::sync::OnceLock<Can> = std::sync::OnceLock::new();
    CAN.get_or_init(|| {
        // (Whether NVIDIA's can be had goes by the card.)
        upscale::attach(g);
        // (One the device couldn't be made with this time stands in the lists all the same: `upscaler::left_out`.)
        let left = |m| upscale::lack(m) == Some(upscale::Lack::Start);
        let is = |m| upscale::available(m).is_ok() || left(m);
        // (NVIDIA's own file for it isn't part of the download.)
        let dlss = is(upscale::Method::Dlss) && upscale::has_dlss_file();
        Can { dlss, dlss_file: !dlss && (dlss_lacks_its_file() || left(upscale::Method::Dlss)), fsr: is(upscale::Method::Fsr), xess: is(upscale::Method::Xess), rays: g.caps.rays, reflex: g.caps.reflex, anti_lag: g.caps.anti_lag }
    })
}
/// Whether this one can do what a setting offers (`config::shown::Here`); as long as there is no card, everything.
pub fn can(what: &str) -> bool {
    draw::card().is_none_or(|k| able(k.g).can(what))
}
/// NVIDIA's own file for DLSS is all that DLSS lacks here (`fetch`): asked anew, it may have come since.
pub fn dlss_lacks_its_file() -> bool {
    upscale::lack(upscale::Method::Dlss) == Some(upscale::Lack::File)
}
/// Whether DLSS is to stand in the list: it can run, or could with that file, which the page offers to fetch.
pub fn has_dlss() -> bool {
    draw::card().is_none_or(|k| able(k.g).dlss || able(k.g).dlss_file)
}
/// What the launcher offers goes by what the game found: written down for it.
pub fn write_down(g: &'static gpu::Gpu, made: &std::path::Path) {
    let (f, t) = (made.join(config::device::FILE), able(g).text());
    if std::fs::read_to_string(&f).is_ok_and(|was| was == t) {
        // (As old as the program at least: the launcher asks again where another version could say more.)
        let _ = std::fs::File::options().write(true).open(&f).and_then(|f| f.set_modified(std::time::SystemTime::now()));
        return;
    }
    let _ = std::fs::create_dir_all(made);
    if let Err(e) = std::fs::write(&f, t) {
        crate::say!("what this PC can do isn't written down for the launcher: {e}");
    }
}
/// This one, once the card is there.
pub fn here(picture: [u32; 2]) -> Option<Device> {
    Some(of(draw::card()?.g, picture))
}
