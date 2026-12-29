#!/bin/bash
# Put Byebytes.app into a disk image, beside a link to the Applications folder.
#
#     packaging/macos/image.sh dist/Byebytes.app byebytes.dmg [identity]
set -euo pipefail

app=$1 image=$2 identity=${3:-}
folder=$(mktemp -d)
trap 'rm -rf "$folder"' EXIT
ditto "$app" "$folder/Byebytes.app"
ln -s /Applications "$folder/Applications"
hdiutil create -quiet -volname Byebytes -srcfolder "$folder" -fs HFS+ -format ULFO -ov "$image"
[ -z "$identity" ] || codesign --timestamp --sign "$identity" "$image"
hdiutil verify -quiet "$image"
ls -l "$image"
