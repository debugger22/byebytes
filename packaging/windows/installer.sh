#!/bin/bash
# Make an .msi from a folder with the three programs.
#
#     packaging/windows/installer.sh byebytes-1.0.0-windows-x64 1.0.0 x64
#
# Needs WiX 3.14, in the folder that $WIX names.
set -euo pipefail

files=$1 version=$2 arch=$3

# Windows compares three plain numbers, so a test version gets a number below its release:
# 0.2.1-beta.4 is 0.2.1304 and 0.2.1 is 0.2.1999.
IFS=. read -r major minor patch <<< "${version%%-*}"
case "$version" in
  *-alpha.*) early=${version##*.} ;;
  *-beta.*) early=$((300 + ${version##*.})) ;;
  *-rc.*) early=$((600 + ${version##*.})) ;;
  *-*) echo "$version: write test versions as alpha.1, beta.1 or rc.1" >&2; exit 1 ;;
  *) early=999 ;;
esac
number=$major.$minor.$((patch * 1000 + early))

tools=$(cygpath -u "$WIX")
[ -x "$tools/candle.exe" ] || tools=$tools/bin
# Git's shell would take /x for a path, and these programs also take -x.
"$tools/candle.exe" -nologo -arch "$arch" -ext WixUtilExtension "-dNumber=$number" "-dVersion=$version" "-dFiles=$files" -out byebytes.wixobj packaging/windows/byebytes.wxs
"$tools/light.exe" -nologo -ext WixUtilExtension -spdb -out "$files.msi" byebytes.wixobj
rm byebytes.wixobj
ls -l "$files.msi"
