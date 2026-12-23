//! Names the way pipelines are made here by the text of what makes them (`MADE_BY`): what earlier runs kept by names of their own (`draw::store`) holds as
//! long as that is the same.
fn main() {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for f in ["src/lib.rs", "src/format.rs", "src/vk/mod.rs", "src/vk/pipeline.rs", "src/vk/resources.rs"] {
        println!("cargo:rerun-if-changed={f}");
        std::fs::read(f).unwrap().iter().filter(|b| **b != b'\r').for_each(|b| h = (h ^ *b as u64).wrapping_mul(0x100_0000_01b3));
    }
    println!("cargo:rustc-env=MADE_BY={h:016x}");
}
