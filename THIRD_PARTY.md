# Other people's work in this port

The port's own code is under the GNU General Public License, version 3 or (at your option) any later version ([LICENSE](LICENSE)), with an added permission for DLSS and XeSS (`docs/license.md`, in the download `licenses/LICENSE-PERMISSION.txt`).

What others made keeps its own license and is listed here as it comes in: what, whose, version, license, where it is used, how it is shipped. License texts go into `licenses/`. All of these licenses allow their use in a program under the GPL version 3, but for Intel's and NVIDIA's own ones, which the added permission is for. No code from other people's GPL projects.

## In the two programs
| What | Version | License | Where |
| --- | --- | --- | --- |
| LibAtrac9 (Alex Barney), as a Rust version of the author's | - | MIT, `licenses/libatrac9.txt` goes with every program that contains it | `crates/atrac9` |
| parking_lot, with parking_lot_core, lock_api, scopeguard, smallvec, cfg-if (redox_syscall on no system of ours) | 0.12.5 | MIT or Apache-2.0 | `crates/sync`, `crates/gpu`, `crates/draw` |
| ash (Vulkan's interface in Rust), with libloading | 0.38 | MIT or Apache-2.0; libloading ISC | `crates/gpu` |
| rspirv (writes SPIR-V), with spirv, rustc-hash | 0.13 | Apache-2.0; rustc-hash MIT or Apache-2.0 | `crates/shaders` |
| iced-x86, with lazy_static | 1.22.0 | MIT; MIT or Apache-2.0 | `crates/host` |
| sha2, with digest, block-buffer, crypto-common, generic-array, typenum, cpufeatures (version_check while building) | 0.10.9 | MIT or Apache-2.0; generic-array MIT | `crates/host` |
| miniz_oxide, with adler2 | 0.8.9 | MIT, Zlib or Apache-2.0; adler2 also 0BSD | `crates/ifl`, `crates/gpu` |
| ruzstd (unpacks zstd) | 0.8.3 | MIT | `crates/gpu` |
| AMD FidelityFX FSR 1: the formula of its sharpening step (RCAS), written anew | 1.0 | MIT | `crates/upscale/src/own/sharpen.comp` |
| SplitMix64 (Sebastiano Vigna), its last steps | - | public domain | `crates/draw/src/quick.rs` |
| Inter, the launcher's font | 4.1 | SIL Open Font License 1.1, `assets/fonts/Inter-LICENSE.txt` goes with the download | `assets/fonts`, `crates/launcher` |
| ttf-parser (reads the launcher's font) | 0.25.1 | MIT or Apache-2.0 | `crates/canvas` |
| serde_json, with serde_core, itoa, memchr, zmij (GitHub's answer about the newest release) | 1.0.157 | MIT or Apache-2.0; zmij MIT; memchr MIT or Unlicense | `crates/launcher` |
| ed25519-compact (checks a release's signature) | 2.8.0 | MIT | `crates/launcher` |
| windows-sys, with windows-link (Windows); libc, with bitflags (Linux, macOS) | 0.61.2; 0.2.192 | MIT or Apache-2.0 | `crates/sys` |
| Rust's standard library | 1.96 | MIT or Apache-2.0 | both programs |
| Microsoft's C runtime, which the compiler links into both programs | Visual Studio 2022 | Microsoft's, which lets it be passed on with them | both programs |

The crates are fetched by Cargo, their versions stand in `Cargo.lock`. Their license texts, and those of Rust's standard library, are gathered into the download's `licenses/NOTICES.txt` by `tools/notices.py`.

## Beside the programs, each a file of its own
| What | Version | License | Where |
| --- | --- | --- | --- |
| SDL (windows, controllers, sound devices), unchanged, built by `tools/sdl.sh` from [its release](https://github.com/libsdl-org/SDL/releases/tag/release-3.4.22) into its own library file without the parts not used | 3.4.22 | Zlib (`licenses/sdl.txt`); hidapi in it BSD (`licenses/hidapi.txt`); both texts go with the download | `SDL3.dll`, `crates/sdl` |
| FFmpeg, its H.264 decoder alone (`libavcodec`, `libavutil`), unchanged, built by `tools/video.sh` from [its release](https://ffmpeg.org/releases/ffmpeg-9.1.tar.xz) into a library file of its own with a small door of ours (`crates/video/c/video.c`) | 9.1 | LGPL 2.1 or later, built without its GPL parts; the file can be replaced by another build; FFmpeg's license text and where its source is go with the download | `video.dll`, `crates/video` |
| MinGW-w64's runtime and pieces of LLVM's, which the compiler links into these two | llvm-mingw 20260908 | several like BSD's and MIT (`licenses/mingw-w64-runtime.txt`, goes with the download); LLVM's Apache-2.0 with its exception | `SDL3.dll`, `video.dll` |
| AMD FidelityFX SDK, its two libraries for FSR, unchanged | 2.4.0 | MIT: AMD's license file lists both under it and goes with them | `upscalers/amd_fidelityfx_loader_vk.dll`, `upscalers/amd_fidelityfx_upscaler_vk.dll`, `crates/upscale` |
| Intel XeSS, its library, unchanged | 3.0.2 | Intel Simplified Software License, not under the GPL (the added permission); its text and those of what is in it go with it | `upscalers/libxess.dll`, `crates/upscale` |

Not in the download: NVIDIA's library for DLSS (`nvngx_dlss.dll`), under NVIDIA's own license. A player who wants it has the launcher or the game fetch it from NVIDIA's own repository after accepting that license. The added permission is for it too.

## In the development tools only (never shipped)
| What | Version | License | Where |
| --- | --- | --- | --- |
| iced-x86 (x86 decoder), with lazy_static | 1.22.0, 1.5.1 | MIT; MIT or Apache-2.0 | `tools/xscan`; the Python package in `local/venv` |
| numpy, Pillow | 2.5.5, 13.0.0 | BSD-3-Clause; MIT-CMU | `local/venv` |
