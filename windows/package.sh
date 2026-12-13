#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
dest=outputs/aegisub-kadr-windows-x64
mini=outputs/aegisub-kadr-lua-x64
test -x "$dest/Aegisub/aegisub.exe"
test -x "$dest/aegisub-kadr.exe"
test -x "$dest/aegisub-kadr-gui.exe"
mkdir -p "$mini/Automation"
cp windows/Start-Editor.cmd "$dest/"
cp windows/START.md "$dest/"
cp "$dest"/{aegisub-kadr.exe,aegisub-kadr-gui.exe,Install-Lua.cmd,Start-Lua.cmd,GUI.md,START.md,NOTICE-json.txt} "$mini/"
cp "$dest/Automation/kadr.lua" "$mini/Automation/"
cd outputs
for folder in aegisub-kadr-windows-x64 aegisub-kadr-lua-x64; do
  # Only ship the application and bundled assets, never a used portable profile.
  archive="$folder.zip"
  (
    cd "$folder"
    zip -q -1 -FS "../$archive" *.exe *.cmd *.md NOTICE-json.txt Automation/kadr.lua
    if test -d Aegisub; then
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
