#!/bin/sh
# Build "Byebytes Test.app" and check or send a test notification.
#   spikes/notify/run.sh check   reads the permission only
#   spikes/notify/run.sh send    asks for permission, then shows a notification with two buttons
#
# Without a certificate, macOS may refuse or ask late. If it reads "denied", allow "Byebytes Test" in
# System Settings > Notifications. A free Apple Development certificate should make this reliable.
set -eu
if [ "${1:-check}" = send ] && [ -z "${SIGN_AS:-}" ]; then
  echo "No certificate given, so macOS may refuse. To use one, set SIGN_AS to a code from:" >&2
  echo "  security find-identity -v -p codesigning" >&2
fi
cd "$(dirname "$0")/.."
cargo build --release -q -p spike-notify
out=$(cargo metadata --format-version 1 --no-deps | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')
app="$out/Byebytes Test.app/Contents"
mkdir -p "$app/MacOS" "$app/Resources"
cp "$out/release/spike-notify" "$app/MacOS/"
cp ../assets/icons/Byebytes.icns "$app/Resources/"
cat > "$app/Info.plist" <<'P'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>dev.byebytes.phase0</string>
<key>CFBundleName</key><string>Byebytes Test</string>
<key>CFBundleExecutable</key><string>spike-notify</string>
<key>CFBundleIconFile</key><string>Byebytes</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>LSUIElement</key><true/>
</dict></plist>
P
codesign --force --sign "${SIGN_AS:--}" "$out/Byebytes Test.app" 2>/dev/null
log=$(mktemp)
open -n -W --stdout "$log" --stderr "$log" "$out/Byebytes Test.app" --args "${1:-check}"
cat "$log"; rm -f "$log"
