#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
dest=outputs/aegisub-kadr-0.8.0-windows-x64
mini=outputs/aegisub-kadr-lua-x64
test -x "$dest/Aegisub/aegisub.exe"
test -x "$dest/aegisub-kadr.exe"
test -x "$dest/aegisub-kadr-gui.exe"
test -x "$dest/kadr-studio.exe"
test -x "$dest/whisper-cli.exe"
test -x "$dest/whisper-vulkan.exe"
(cd "$dest" && sha256sum -c SHA256SUMS)
mkdir -p "$mini/Automation"
cp windows/Start-Editor.cmd "$dest/"
cp windows/START.md "$dest/"
cp studio/README.md "$dest/STUDIO.md"
cp docs/whisper.md "$dest/README-Whisper.md"
cp "$dest"/{aegisub-kadr.exe,aegisub-kadr-gui.exe,Install-Lua.cmd,Start-Lua.cmd,GUI.md,START.md,NOTICE-json.txt} "$mini/"
cp "$dest/Automation/kadr.lua" "$mini/Automation/"
cd outputs
for folder in aegisub-kadr-0.8.0-windows-x64 aegisub-kadr-lua-x64; do
  # Only ship the application and bundled assets, never a used portable profile.
  archive="$folder.zip"
  (
    cd "$folder"
    zip -q -1 -FS "../$archive" aegisub-kadr.exe aegisub-kadr-gui.exe Install-Lua.cmd Start-Lua.cmd START.md GUI.md NOTICE-json.txt Automation/kadr.lua
    if test -d Aegisub; then
      zip -q -1 -r "../$archive" ggml-tiny-q5_1.bin ggml-silero-v6.2.0.bin licenses SHA256SUMS kadr-studio.exe whisper-cli.exe whisper-vulkan.exe Start-Editor.cmd STUDIO.md README-Whisper.md
      zip -q -1 -r "../$archive" Aegisub/*.dll Aegisub/aegisub.exe Aegisub/automation Aegisub/locale Aegisub/licenses
      stage=$(mktemp -d)
      mkdir "$stage/Aegisub"
      cp ../../windows/config.json "$stage/Aegisub/"
      file=$(realpath "../$archive")
      (cd "$stage" && zip -q -1 "$file" Aegisub/config.json)
    fi
  )
  unzip -tq "$archive"
done
