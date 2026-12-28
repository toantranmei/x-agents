#!/bin/bash
# Dịch lại phần vẽ của GPUI cho Windows. Chỉ cần khi đổi bản GPUI hoặc sửa shaders.hlsl.
# Cần: mingw-w64, wine, và d3dcompiler_47.dll thật của Microsoft đặt cạnh fxc.exe (bản của Wine chưa đủ).
set -e
cd "$(dirname "$0")"; to=../../vendor/gpui-pre-windows/src
x86_64-w64-mingw32-gcc -o fxc.exe fxc.c
export WINEDLLOVERRIDES=d3dcompiler_47=n
for name in quad opaque_quad shadow path_tile underline monochrome_sprite subpixel_sprite polychrome_sprite; do
  wine fxc.exe $to/shaders.hlsl ${name}_vertex vs_4_1 $to/shaders/${name}_vs.bin
  wine fxc.exe $to/shaders.hlsl ${name}_fragment ps_4_1 $to/shaders/${name}_ps.bin
done
