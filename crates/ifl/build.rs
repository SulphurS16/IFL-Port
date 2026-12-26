include!("../../res/resources.rs");

fn main() {
    // (The build that counts what the program does most: `tools/package.py --count`.)
    println!("cargo::rustc-check-cfg=cfg(ifl_counted)");
    embed_resources("inFAMOUS First Light (unofficial port)");
}
