#!/bin/bash
# Make an AppImage from an unpacked Linux archive.
#
#     packaging/linux/appimage.sh byebytes-1.0.0-linux-x64
#
# Needs squashfs-tools and curl. An AppImage is a small program that opens a disk image, followed by
# that image.
set -euo pipefail

from=$(cd "$1" && pwd)
out=$PWD/$(basename "$1").AppImage
machine=$(uname -m)
case "$machine" in
  x86_64) sum=2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d ;;
  aarch64) sum=00cbdfcf917cc6c0ff6d3347d59e0ca1f7f45a6df1a428a0d6d8a78664d87444 ;;
  *) echo "There is no AppImage for $machine" >&2; exit 1 ;;
esac
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

curl -fsSL -o "$work/runtime" "https://github.com/AppImage/type2-runtime/releases/download/20251108/runtime-$machine"
echo "$sum  $work/runtime" | sha256sum --check --quiet

root=$work/root
install -D -m 755 -t "$root/usr/bin" "$from"/byebytes{,-agent,-app}
cp -R "$from/share" "$root/usr/share"
install -m 755 "$(dirname "$0")/AppRun" "$root/AppRun"
# These three have to be at the top.
cp "$from/share/applications/dev.byebytes.app.desktop" "$from/share/icons/hicolor/256x256/apps/dev.byebytes.app.png" "$root/"
ln -s dev.byebytes.app.png "$root/.DirIcon"
mksquashfs "$root" "$work/image" -quiet -no-progress -root-owned -noappend -comp zstd -b 1M
cat "$work/runtime" "$work/image" > "$out"
chmod +x "$out"
ls -l "$out"
