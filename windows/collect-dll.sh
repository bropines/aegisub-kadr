#!/bin/bash
set -eu
mkdir -p out
cp ffms/*/x64/ffms2.dll luajit/src/lua51.dll out/
declare -A done
shopt -s nocasematch
walk(){
 local lib src
 while read -r lib;do
 if [[ -v done[$lib] ]];then continue;fi
 done[$lib]=yes
 if [[ -f out/$lib ]];then continue;fi
 src=$(find mingw64/bin -iname "$lib" -print -quit)
 if [[ -n "$src" ]];then cp "$src" out/; walk "$src";elif [[ ! -f /mnt/c/Windows/System32/$lib ]] && [[ "$lib" != api-ms-* ]];then echo missing:$lib;exit 1;fi
 done < <(x86_64-w64-mingw32-objdump -p "$1"|awk '/DLL Name:/{print $3}')
}
for exe in out/*;do walk "$exe";done
