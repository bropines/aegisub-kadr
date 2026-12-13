#!/usr/bin/env bash
# Cross-build on Debian 13 WSL. Use a fresh Linux directory for the dependencies.
set -euo pipefail
repo=$(cd "$(dirname "$0")/.." && pwd)
scripts="$repo/windows"
dest="$repo/outputs/aegisub-kadr-0.7.0-windows-x64"
work=$(mktemp -d "$HOME/ak-win.XXXXXXXX")
echo "Building under $work"
cd "$work"
mkdir pkg out
git clone --quiet https://github.com/TypesettingTools/Aegisub.git a
git -C a checkout -q 1069b14b002317f0b95a8eeb71dddf8325e7e060
bash "$repo/native/install.sh" "$work/a"
git clone --quiet https://github.com/LuaJIT/LuaJIT.git luajit
git -C luajit checkout -q b82d612fe6d4d9901e63cb9fb9d7ddd201b03180
make -C luajit -j6 HOST_CC=gcc CROSS=x86_64-w64-mingw32- TARGET_SYS=Windows XCFLAGS=-DLUAJIT_ENABLE_LUA52COMPAT
while read -r hash file; do
  if [[ "$file" == ffms.7z ]]; then
    url=https://github.com/FFMS/ffms2/releases/download/5.0/ffms2-5.0-msvc.7z
  else
    url="https://repo.msys2.org/mingw/mingw64/$(basename "$file")"
  fi
  curl -fsSL --retry 3 "$url" -o "$file"
  echo "$hash  $file" | sha256sum -c
  if [[ "$file" != ffms.7z ]]; then tar xf "$file" mingw64; fi
done < "$scripts/SHA256SUMS"
7z x -offms -y ffms.7z
cp ffms/*/x64/ffms2.lib mingw64/lib/libffms2.dll.a
cp -r /usr/include/nlohmann mingw64/include/
for h in Windows Shlobj Shellapi DbgHelp Winver; do
  ln -s "/usr/x86_64-w64-mingw32/include/$(echo "$h"|tr A-Z a-z).h" "mingw64/include/$h.h"
done
sed "s|@WORK@|$work|g" "$scripts/cross.in" > cross
sed "s|@WORK@|$work|g" "$scripts/mingw.patch" | patch -d a -p1
meson setup b a --cross-file cross --buildtype=plain -Denable_update_checker=false
ninja -C b -j8
x86_64-w64-mingw32-strip -o out/aegisub.exe b/aegisub.exe
for f in libstdc++-6.dll libgcc_s_seh-1.dll; do
  cp "$(x86_64-w64-mingw32-g++-posix -print-file-name="$f")" out/
  x86_64-w64-mingw32-strip "out/$f"
done
bash "$scripts/collect-dll.sh"
bash "$scripts/check-imports.sh" > missing
if test -s missing; then cat missing; exit 1; fi
mkdir -p out/{licenses,locale/ru}
cp -r mingw64/share/licenses/. out/licenses/
cp a/LICENCE out/licenses/Aegisub.txt
cp luajit/COPYRIGHT out/licenses/LuaJIT.txt
cp ffms/*/COPYING.GPLv3 out/licenses/FFMS2.GPLv3
msgfmt a/po/ru.po -o out/locale/ru/aegisub.mo
cp -r a/automation out/
cd "$repo"
rustup target add x86_64-pc-windows-gnu
export CARGO_TARGET_DIR="$work/target"
cargo test --locked
cargo build --locked --release --target x86_64-pc-windows-gnu
mkdir -p "$dest"/{Aegisub,Automation}
cp -r "$work/out/." "$dest/Aegisub/"
if ! test -e "$dest/Aegisub/config.json"; then cp windows/config.json "$dest/Aegisub/"; fi
cp "$CARGO_TARGET_DIR/x86_64-pc-windows-gnu/release/aegisub-kadr.exe" "$dest/"
bash gui/build.sh "$dest/aegisub-kadr-gui.exe"
cp windows/*.cmd windows/START.md "$dest/"
cp automation/kadr.lua "$dest/Automation/"
cp gui/README.md "$dest/GUI.md"
cp gui/NOTICE.txt "$dest/NOTICE-json.txt"
cargo build --manifest-path studio/Cargo.toml --release --locked --target x86_64-pc-windows-gnu
cp "$CARGO_TARGET_DIR/x86_64-pc-windows-gnu/release/kadr-studio.exe" "$dest/"
bash windows/build-whisper.sh "$dest"
