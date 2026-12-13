#!/usr/bin/env bash
# Debian 13 / WSL, x86_64 MinGW-w64 POSIX. Does not require a Windows SDK.
set -euo pipefail
repo=$(cd "$(dirname "$0")/.." && pwd)
dest=$(realpath -m "${1:-$repo/work/whisper-win}")
work=$(mktemp -d "$HOME/kadr-whisper.XXXXXXXX")
echo "Whisper build directory $work"
cd "$work"
rev=c331e9ca30b539cb5104150cabd654b6d6cd011c
git init -q source
git -C source fetch -q --depth=1 https://github.com/ggml-org/whisper.cpp.git "$rev"
git -C source checkout --detach -q "$rev"
test "$(git -C source rev-parse HEAD)" = "$rev"
mkdir -p package/licenses

# Keep speech detection usable offline, including its upstream license.
vad=ggml-silero-v6.2.0.bin
curl -fsSL --retry 3 "https://huggingface.co/ggml-org/whisper-vad/resolve/main/$vad" -o "package/$vad"
curl -fsSL --retry 3 https://raw.githubusercontent.com/snakers4/silero-vad/v6.2/LICENSE -o package/licenses/Silero-VAD.txt
# Verify both the models and their licenses before packaging.
model=ggml-tiny-q5_1.bin
curl -fsSL --retry 3 "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/$model" -o "package/$model"
curl -fsSL --retry 3 https://raw.githubusercontent.com/openai/whisper/86098128c0b4f24f0e2aa2994de830614b474227/LICENSE -o package/licenses/OpenAI-Whisper.txt
sha256sum --check <<'HASHES'
2aa269b785eeb53a82983a20501ddf7c1d9c48e33ab63a41391ac6c9f7fb6987  package/ggml-silero-v6.2.0.bin
2e63e9a38b6e8fc0c7bc37ce174caca1862870856c6daf5697cfb785e925520b  package/licenses/Silero-VAD.txt
818710568da3ca15689e31a743197b520007872ff9576237bda97bd1b469c3d7  package/ggml-tiny-q5_1.bin
b5d65a59060e68c4ff940e1eddfa6f94b2d68fdf58ed7f4dd57721c997e35e9d  package/licenses/OpenAI-Whisper.txt
HASHES

cp source/LICENSE package/licenses/whisper.cpp.txt
sed -n '/^This software is available as a choice of the following licenses/,$p' source/examples/miniaudio.h > package/licenses/miniaudio.txt
test -s package/licenses/miniaudio.txt
cp /usr/share/doc/mingw-w64-common/copyright package/licenses/mingw-w64.txt
cp /usr/share/doc/gcc-mingw-w64-x86-64-posix/copyright package/licenses/gcc-runtime.txt
cp "$repo/docs/whisper.md" package/README-Whisper.md
configure() {
cmake -S source -B "$1" -G Ninja -DCMAKE_SYSTEM_NAME=Windows \
  -DCMAKE_C_COMPILER=x86_64-w64-mingw32-gcc-posix \
  -DCMAKE_CXX_COMPILER=x86_64-w64-mingw32-g++-posix \
  -DCMAKE_RC_COMPILER=x86_64-w64-mingw32-windres \
  -DCMAKE_EXE_LINKER_FLAGS="-static -static-libgcc -static-libstdc++ -Wl,--no-insert-timestamp" \
  -DCMAKE_BUILD_TYPE=Release -DWHISPER_BUILD_TESTS=OFF -DGGML_NATIVE=OFF \
  -DGGML_OPENMP=OFF -DBUILD_SHARED_LIBS=OFF -DGGML_AVX2=OFF \
  -DGGML_AVX=OFF -DGGML_FMA=OFF -DGGML_F16C=OFF -DGGML_SSE42=OFF -DGGML_BMI2=OFF "${@:2}"
}
configure win
cmake --build win --target whisper-cli -j"${JOBS:-4}"
x86_64-w64-mingw32-strip -o package/whisper-cli.exe win/bin/whisper-cli.exe
x86_64-w64-mingw32-objdump -p package/whisper-cli.exe | awk '/DLL Name:/{ print tolower($3) }' > dependencies.txt
test -s dependencies.txt
if grep -Ev '^(advapi32|kernel32|msvcrt)\.dll$' dependencies.txt; then
    echo 'Unexpected DLL dependency' >&2
    exit 1
fi
# Separate executable so systems with no Vulkan loader still run the CPU build.
patch -d source -p1 < "$repo/windows/whisper-vulkan.patch"
mkdir vksdk
(
  cd vksdk
  apt-get download glslc libshaderc1 spirv-headers
  for deb in *.deb; do dpkg-deb -x "$deb" .; done
)
sdk=$PWD/vksdk
export LD_LIBRARY_PATH=$sdk/usr/lib/x86_64-linux-gnu
cp -r /usr/include/{vulkan,vk_video} "$sdk/usr/include/"
{ echo "LIBRARY vulkan-1.dll"; echo EXPORTS; grep -hoE 'VKAPI_CALL vk[A-Za-z0-9_]+\(' /usr/include/vulkan/vulkan*.h |cut -d' ' -f2 |tr -d '(' |sort -u; } > "$sdk/vulkan.def"
x86_64-w64-mingw32-dlltool -d "$sdk/vulkan.def" -l "$sdk/libvulkan-1.a"
configure winvk -DGGML_VULKAN=ON -DVulkan_INCLUDE_DIR="$sdk/usr/include" -DVulkan_LIBRARY="$sdk/libvulkan-1.a" -DVulkan_GLSLC_EXECUTABLE="$sdk/usr/bin/glslc" -DSPIRV-Headers_DIR="$sdk/usr/share/cmake/SPIRV-Headers"
cmake --build winvk --target whisper-cli -j"${JOBS:-4}"
x86_64-w64-mingw32-strip -o package/whisper-vulkan.exe winvk/bin/whisper-cli.exe
x86_64-w64-mingw32-objdump -p package/whisper-vulkan.exe | awk '/DLL Name:/{ print tolower($3) }' > dependencies-vk.txt
grep -qxF vulkan-1.dll dependencies-vk.txt
if grep -Ev '^(advapi32|kernel32|msvcrt|vulkan-1)\.dll$' dependencies-vk.txt; then
    echo 'Unexpected Vulkan DLL dependency' >&2
    exit 1
fi
cp /usr/share/doc/libvulkan-dev/copyright package/licenses/Vulkan-Headers.txt
cp vksdk/usr/share/doc/spirv-headers/copyright package/licenses/SPIRV-Headers.txt
(cd package && sha256sum whisper-cli.exe whisper-vulkan.exe "$model" "$vad" > SHA256SUMS)
mkdir -p "$dest"
cp -r package/. "$dest/"
(cd "$dest" && sha256sum --check SHA256SUMS)
echo "Whisper package $dest"
echo "Test audio $(wslpath -w "$work/source/samples/jfk.wav")"
