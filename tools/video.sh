#!/usr/bin/env bash
# Builds the port's small library for movies: FFmpeg's H.264 decoder, nothing else of it, behind five functions of ours
# (crates/video/c/video.c). FFmpeg is LGPL 2.1 or later here, so the library stays a file of its own that a player can replace.
#   tools/video.sh [windows]      the result: local/video/<system>/video.dll
# Needs (see docs/TESTING.md): FFmpeg 9.1's source, GNU Make, NASM, and for Windows llvm-mingw. PORT_TOOLS says where they are.
set -eu
cd "$(dirname "$0")/.."
here=$(pwd)
tools="${PORT_TOOLS:-tools-folder}"
system="${1:-windows}"
export PATH="$tools/make-4.4.1-3-msys2/usr/bin:$tools/nasm-2.16.03:$tools/llvm-mingw-20260908-ucrt-x86_64/bin:$PATH"
src="$here/local/ffmpeg/ffmpeg-9.1"
if [ ! -d "$src" ]; then
  mkdir -p local/ffmpeg
  tar -xf "$tools/ffmpeg-9.1-source/ffmpeg-9.1.tar.xz" -C local/ffmpeg
fi
case "$system" in
  windows) cross="--target-os=mingw32 --arch=x86_64 --cross-prefix=x86_64-w64-mingw32- --enable-cross-compile --cc=x86_64-w64-mingw32-clang --enable-w32threads" ;;
  *) echo "not yet: $system" >&2; exit 2 ;;
esac
out="local/video/$system"
mkdir -p "$out/build" "$out/tmp"
export TMPDIR="$here/$out/tmp"   # (the system's own has a name FFmpeg's scripts can't read)
cd "$out/build"
# (Its messages name the files they are in: not by where this PC has them.)
short="-ffile-prefix-map=$(cygpath -m "$src" 2>/dev/null || echo "$src")=ffmpeg -ffile-prefix-map=$src=ffmpeg -ffile-prefix-map=../../../ffmpeg/ffmpeg-9.1=ffmpeg"
if [ ! -f config.h ]; then
  # shellcheck disable=SC2086
  bash ../../../ffmpeg/ffmpeg-9.1/configure $cross --disable-everything --disable-autodetect --disable-programs --disable-doc --disable-debug --disable-network \
    --disable-avdevice --disable-avformat --disable-avfilter --disable-swscale --disable-swresample --enable-decoder=h264 --enable-static --disable-shared --enable-pic --extra-cflags="$short" > configure.txt 2>&1 || { tail -20 configure.txt; exit 1; }
fi
# (What it says of its own making holds the line above, paths and all.)
sed -i 's/^#define FFMPEG_CONFIGURATION .*/#define FFMPEG_CONFIGURATION "the H.264 decoder alone (tools\/video.sh)"/' config.h
make -j 8 libavcodec/libavcodec.a libavutil/libavutil.a > make.txt 2>&1 || { tail -30 make.txt; exit 1; }
# shellcheck disable=SC2086
x86_64-w64-mingw32-clang -O2 $short -shared -s -o ../video.dll "$here/crates/video/c/video.c" -I . -I ../../../ffmpeg/ffmpeg-9.1 libavcodec/libavcodec.a libavutil/libavutil.a -lbcrypt -lole32 -Wl,--no-insert-timestamp
ls -la ../video.dll
