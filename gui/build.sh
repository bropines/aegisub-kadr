#!/usr/bin/env bash
# Cross-build a standalone Windows GUI with MinGW-w64 and nlohmann-json3-dev.
set -euo pipefail
out=${1:-outputs/aegisub-kadr-gui.exe}
mkdir -p "$(dirname "$out")"
here=$(cd "$(dirname "$0")" && pwd)
inc=$(mktemp -d)
trap 'unlink "$inc/nlohmann"; rmdir "$inc"' EXIT
ln -s /usr/include/nlohmann "$inc/nlohmann"
x86_64-w64-mingw32-g++ -Wall -Wextra -std=c++17 -O2 -s -static -mwindows -municode -I"$inc" \
    "$here/main.cpp" -o "$out" -lcomdlg32 -lgdiplus -lshlwapi -lcrypt32 -lshell32 -lgdi32 -lole32 -luuid
