# Other people's work in this port

Kept as things come in: what, whose, version, license, where it is used, how it is shipped. License texts go into `licenses/`. No code from other people's GPL projects.

## In the port
| What | Version | License | Where |
| --- | --- | --- | --- |
| LibAtrac9 (Alex Barney), as a Rust version of the author's | - | MIT, `licenses/libatrac9.txt` goes with every program that contains it | `crates/atrac9` |
| parking_lot, with parking_lot_core, lock_api, scopeguard, smallvec, cfg-if (redox_syscall on no system of ours) | 0.12.5 | MIT or Apache-2.0 | `crates/sync`, `crates/gpu`, `crates/draw` |
| ash (Vulkan's interface in Rust), with libloading | 0.38 | MIT or Apache-2.0; libloading ISC | `crates/gpu` |
| rspirv (writes SPIR-V), with spirv | 0.13 | Apache-2.0 | `crates/shaders` |
| iced-x86, with lazy_static | 1.22.0 | MIT; MIT or Apache-2.0 | `crates/host` |
| sha2, with digest, block-buffer, crypto-common, generic-array, typenum, cpufeatures | 0.10.9 | MIT or Apache-2.0; generic-array MIT | `crates/host` |
| miniz_oxide, with adler2 | 0.8.9 | MIT, Zlib or Apache-2.0; adler2 also 0BSD | `crates/ifl`, `crates/gpu` |
| ruzstd (unpacks zstd) | 0.8.3 | MIT | `crates/gpu` |
| FFmpeg, its H.264 decoder alone (`libavcodec`, `libavutil`), unchanged, built by `tools/video.sh` into a library file of its own with a small door of ours (`crates/video/c/video.c`) | 9.1 | LGPL 2.1 or later; the file can be replaced by another build; FFmpeg's license text and where its source is go with the download | `crates/video` |
| SDL (windows, controllers, sound devices), unchanged, built by `tools/sdl.sh` into its own library file without the parts not used | 3.4.22 | Zlib; its license text goes with the download | `crates/sdl` |
| AMD FidelityFX FSR 1: the formula of its sharpening step (RCAS), written anew | 1.0 | MIT | `crates/upscale/src/own/sharpen.comp` |
| Inter, the launcher's font | 4.1 | SIL Open Font License 1.1, `assets/fonts/Inter-LICENSE.txt` goes with the download | `assets/fonts`, `crates/launcher` |
| ttf-parser (reads the launcher's font), with core_maths, libm | 0.25.1 | MIT or Apache-2.0; core_maths and libm MIT | `crates/canvas` |
| serde_json, with serde_core, itoa, memchr, zmij (GitHub's answer about the newest release) | 1.0.157 | MIT or Apache-2.0; zmij MIT; memchr MIT or Unlicense | `crates/launcher` |
| ed25519-compact (checks a release's signature) | 2.8.0 | MIT | `crates/launcher` |
| windows-sys, with windows-link (Windows); libc, with bitflags (Linux, macOS) | 0.61.2; 0.2.192 | MIT or Apache-2.0 | `crates/sys` |

Fetched by Cargo, versions in `Cargo.lock`. Their license texts are gathered for the first release.

## In the development tools only (never shipped)
| What | Version | License | Where |
| --- | --- | --- | --- |
| iced-x86 (x86 decoder), with lazy_static | 1.22.0, 1.5.1 | MIT; MIT or Apache-2.0 | `tools/xscan`; the Python package in `local/venv` |
| numpy, Pillow | 2.5.5, 13.0.0 | BSD-3-Clause; MIT-CMU | `local/venv` |

The author's own work copied from their other ports is listed in `docs/PROVENANCE.md`.
