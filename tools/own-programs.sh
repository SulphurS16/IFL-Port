#!/usr/bin/env bash
# Compiles the port's own programs for the card (crates/*/src/own/*.comp, .vert, .frag) beside their sources, with glslang 16.7 of the
# tools folder. What comes out is kept in Git, so building the port needs no such tool.
set -eu
cd "$(dirname "$0")/.."
G=$(find tools-folder/glslang-16.7.0-windows-x86_64 -name 'glslang.exe' -o -name 'glslangValidator.exe' | head -1)
V=$(find tools-folder/spirv-tools-20261120 -name 'spirv-val.exe' | head -1)
for f in crates/*/src/own/*.comp crates/*/src/own/*.vert crates/*/src/own/*.frag; do
  [ -f "$f" ] || continue
  "$G" -V --target-env vulkan1.3 --quiet "$f" -o "$f.spv"
  "$V" --target-env vulkan1.3 "$f.spv"
  echo "$f: $(stat -c %s "$f.spv") bytes"
done
