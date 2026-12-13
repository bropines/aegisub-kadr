#!/bin/bash
cd out
for f in *.exe *.dll; do echo "FILE $f"; x86_64-w64-mingw32-objdump -p "$f"; done | awk '
/^FILE / {from=tolower($2); files[from]=1;dll=""}
/DLL Name:/ {dll=tolower($3)}
/<none>/ && dll!="" {imp[from" "dll" "$4]=1}
/\+base\[/ {exports[from" "$NF]=1}
END {for(i in imp){split(i,p," ");if(files[p[2]]&&!exports[p[2]" "p[3]])print i}}'
