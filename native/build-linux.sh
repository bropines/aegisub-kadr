#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
tree=$(realpath "$1")
prefix="$HOME/.local/opt/kadr"
bash native/install.sh "$tree"
if [[ ! -e "$tree/build/build.ninja" ]]; then
    meson setup "$tree/build" "$tree" --prefix="$prefix" -Dbuildtype=release \
      -Davisynth=disabled -Dbestsource=disabled -Dvapoursynth=disabled -Dcsri=disabled -Dffms2=enabled
else
    meson configure "$tree/build" --prefix="$prefix"
fi
ninja -C "$tree/build" -j"${JOBS:-6}"
meson install --no-rebuild -C "$tree/build"
mkdir -p "$prefix/lib"
for library in "$tree"/build/subprojects/{hunspell*/src/hunspell/libhunspell,uchardet*/src/libuchardet}.so; do
    if [[ -f "$library" ]]; then install -m755 "$library" "$prefix/lib/"; fi
done
bash build.sh
install -m755 target/release/aegisub-kadr "$prefix/bin/aegisub-kadr"
install -m755 native/run.sh "$prefix/bin/aegisub-kadr-editor"
mkdir -p -m700 "$HOME/.local/state/kadr/bridge"
