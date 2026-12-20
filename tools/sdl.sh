#!/usr/bin/env bash
# Builds SDL 3 (windows, controllers, sound devices) from its official source, without the parts the port has no use for. The port loads
# the library when it starts, so nothing else has to be built against it.
#   tools/sdl.sh [windows]      the result: local/sdl/<system>/SDL3.dll
# Needs (see docs/TESTING.md): SDL 3.4.22's source, CMake, Ninja, and for Windows llvm-mingw. PORT_TOOLS says where they are.
set -eu
cd "$(dirname "$0")/.."
here=$(pwd -W 2>/dev/null || pwd)
tools="${PORT_TOOLS:-tools-folder}"
system="${1:-windows}"
export PATH="$tools/cmake-4.4.3-windows-x86_64/bin:$tools/ninja-1.13.2:$tools/llvm-mingw-20260908-ucrt-x86_64/bin:$PATH"
src="local/sdl/SDL3-3.4.22"
if [ ! -d "$src" ]; then
  mkdir -p local/sdl
  tar -xf "$tools/sdl3-3.4.22-source/SDL3-3.4.22.tar.gz" -C local/sdl
fi
case "$system" in
  windows) cross="-DCMAKE_SYSTEM_NAME=Windows -DCMAKE_SYSTEM_PROCESSOR=x86_64 -DCMAKE_C_COMPILER=x86_64-w64-mingw32-clang -DCMAKE_CXX_COMPILER=x86_64-w64-mingw32-clang++ -DCMAKE_RC_COMPILER=x86_64-w64-mingw32-windres" ;;
  *) echo "not yet: $system" >&2; exit 2 ;;
esac
out="local/sdl/$system"
mkdir -p "$out"
# shellcheck disable=SC2086
cmake -S "$here/$src" -B "$here/$out/build" -G Ninja $cross -DCMAKE_BUILD_TYPE=Release -DSDL_SHARED=ON -DSDL_STATIC=OFF -DSDL_TESTS=OFF -DSDL_TEST_LIBRARY=OFF -DSDL_EXAMPLES=OFF \
  -DSDL_INSTALL=OFF -DSDL_GPU=OFF -DSDL_RENDER=OFF -DSDL_CAMERA=OFF -DSDL_TRAY=OFF -DSDL_OPENGL=OFF -DSDL_OPENGLES=OFF -DCMAKE_SHARED_LINKER_FLAGS="-s -Wl,--no-insert-timestamp" > "$out/configure.txt" 2>&1 || { tail -30 "$out/configure.txt"; exit 1; }
ninja -C "$here/$out/build" > "$out/make.txt" 2>&1 || { tail -30 "$out/make.txt"; exit 1; }
cp "$out/build/SDL3.dll" "$out/SDL3.dll"
ls -la "$out/SDL3.dll"
