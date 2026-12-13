#!/usr/bin/env bash
set -eu
here=$(cd "$(dirname "$0")" && pwd)
cd "$1"
test "$(git rev-parse HEAD)" = 2cdf00436027383d0c7680e79890af13ef60f935 || { echo "Unsupported Aegisub revision"; exit 1; }
cp "$here/kadr_bridge.cpp" src/
if ! grep -q kadr_bridge.cpp src/meson.build; then
  sed -i "/'frame_main.cpp',/a\\    'kadr_bridge.cpp'," src/meson.build
  sed -i '/std::unique_ptr<agi::Context> context;/a\    std::shared_ptr<void> kadr_bridge;' src/frame_main.h
  sed -i '/^FrameMain::FrameMain()/i std::shared_ptr<void> StartKadr(agi::Context *);' src/frame_main.cpp
  sed -i '/StartupLog("Leaving FrameMain constructor");/i\    kadr_bridge = StartKadr(context.get());' src/frame_main.cpp
  sed -i '/^FrameMain::~FrameMain () {/a\    kadr_bridge.reset();' src/frame_main.cpp
fi
