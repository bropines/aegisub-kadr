#!/usr/bin/env bash
set -eu
here=$(cd "$(dirname "$0")" && pwd)
cd "$1"
test "$(git rev-parse HEAD)" = 1069b14b002317f0b95a8eeb71dddf8325e7e060 || { echo "Unsupported Aegisub revision"; exit 1; }
if ! grep -q autosave_lifetime src/subs_controller.h; then patch -p1 < "$here/autosave.patch"; fi
cp "$here/kadr_bridge.cpp" src/
if ! grep -q kadr_bridge.cpp src/meson.build; then
  sed -i "/'frame_main.cpp',/a\\    'kadr_bridge.cpp'," src/meson.build
  sed -i '/std::unique_ptr<agi::Context> context;/a\    std::shared_ptr<void> kadr_bridge;' src/frame_main.h
  sed -i '/^FrameMain::FrameMain()/i std::shared_ptr<void> StartKadr(agi::Context *);' src/frame_main.cpp
  sed -i '/StartupLog("Leaving FrameMain constructor");/i\    kadr_bridge = StartKadr(context.get());' src/frame_main.cpp
  sed -i '/^FrameMain::~FrameMain () {/a\    kadr_bridge.reset();' src/frame_main.cpp
fi
cp "$here/studio_host.h" src/
if ! grep -q 'bool KadrHosted();' src/frame_main.cpp; then
  sed -i '/^std::shared_ptr<void> StartKadr/i bool KadrHosted();
    s/if (OPT_GET("App\/Maximized")->GetBool())/if (!KadrHosted() \&\& OPT_GET("App\/Maximized")->GetBool())/
    s/^\([[:space:]]*\)Show();$/\1if (!KadrHosted()) Show();/' src/frame_main.cpp
fi
