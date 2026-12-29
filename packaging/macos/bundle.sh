#!/bin/bash
# Make Byebytes.app from the three programs, and sign it if a signing identity is given.
#
#     packaging/macos/bundle.sh target/release dist [identity]
#
# The agent is a small app of its own inside the big one, because macOS shows notifications only
# for apps, and it has to know which of the two someone answered.
set -euo pipefail

programs=$1 to=$2 identity=${3:-}
here=$(cd "$(dirname "$0")/../.." && pwd)
version=$(sed -n '/^\[workspace.package\]/,/^\[/s/^version = "\(.*\)"/\1/p' "$here/Cargo.toml")
[ -n "$version" ] || { echo "No version in Cargo.toml" >&2; exit 1; }
app=$to/Byebytes.app
agent="$app/Contents/Helpers/Byebytes Agent.app"

rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" "$agent/Contents/MacOS" "$agent/Contents/Resources"
cp "$programs/byebytes-app" "$programs/byebytes" "$app/Contents/MacOS/"
cp "$programs/byebytes-agent" "$agent/Contents/MacOS/"
for bundle in "$app" "$agent"; do cp "$here/assets/icons/Byebytes.icns" "$bundle/Contents/Resources/"; done
cp "$here/LICENSE" "$app/Contents/Resources/"

# info <bundle> <identifier> <program> <more keys>
info() {
  local why="Byebytes looks here for build files and caches that can be made again."
  cat > "$1/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>$2</string>
<key>CFBundleExecutable</key><string>$3</string>
<key>CFBundleName</key><string>Byebytes</string>
<key>CFBundleDisplayName</key><string>Byebytes</string>
<key>CFBundleIconFile</key><string>Byebytes</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
<key>CFBundleShortVersionString</key><string>$version</string>
<key>CFBundleVersion</key><string>${version%%-*}</string>
<key>LSMinimumSystemVersion</key><string>12.0</string>
<key>LSApplicationCategoryType</key><string>public.app-category.developer-tools</string>
<key>NSHighResolutionCapable</key><true/>
<key>NSDesktopFolderUsageDescription</key><string>$why</string>
<key>NSDocumentsFolderUsageDescription</key><string>$why</string>
<key>NSDownloadsFolderUsageDescription</key><string>$why</string>
<key>NSRemovableVolumesUsageDescription</key><string>$why</string>
$4
</dict></plist>
PLIST
  plutil -lint -s "$1/Contents/Info.plist"
}
info "$app" dev.byebytes.app byebytes-app ""
info "$agent" dev.byebytes.agent byebytes-agent "<key>LSUIElement</key><true/>"

if [ -n "$identity" ]; then
  sign() { codesign --force --options runtime --timestamp --sign "$identity" "$@"; }
else
  # Good for this Mac only. Apple silicon runs nothing without some signature.
  sign() { codesign --force --sign - "$@"; }
fi
# From the inside out, because each signature covers what is inside.
sign "$agent"
sign --identifier dev.byebytes.cli "$app/Contents/MacOS/byebytes"
sign "$app"
codesign --verify --deep --strict "$app"
echo "$app"
