# Building from source

[Back to the main page](../README.md)

You need Windows, [Rust](https://rustup.rs) 1.96 or newer and the C++ build tools of Visual Studio 2022.

```
cargo build --release -p ifl -p ifl-launcher
```

The programs are then in `target/release`. They also need these files beside them. Take them from the [latest release](https://github.com/SulphurS16/IFL-Port/releases/latest) or build them yourself.

| File | What it is |
| --- | --- |
| `SDL3.dll` | SDL, built from [its release 3.4.22](https://github.com/libsdl-org/SDL/releases/tag/release-3.4.22) with `tools/sdl.sh` |
| `video.dll` | FFmpeg's H.264 decoder alone, built from [FFmpeg 9.1](https://ffmpeg.org/releases/ffmpeg-9.1.tar.xz) with `tools/video.sh` |
| `upscalers` | AMD's and Intel's libraries for FSR and XeSS |

No game files, game code or keys are in the sources or needed to build them.
