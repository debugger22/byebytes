#!/bin/bash
# Make a .deb and an .rpm from an unpacked Linux archive.
#
#     packaging/linux/packages.sh byebytes-1.0.0-linux-x64 1.0.0
#
# Needs dpkg-dev and rpm. Neither package runs a script when it is installed or removed.
set -euo pipefail

from=$(cd "$1" && pwd) version=$2
out=$PWD/$(basename "$1")
# A version with ~ sorts before the one without, so 1.0.0 replaces 1.0.0-beta.1.
order=${version/-/\~}
arch=$(dpkg --print-architecture)
about="Get back the disk space your tools are holding on to"
site=https://github.com/debugger22/byebytes
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

root=$work/root
install -D -m 755 -t "$root/usr/bin" "$from"/byebytes{,-agent,-app}
mkdir -p "$root/usr/share"
cp -R "$from/share/." "$root/usr/share/"
install -D -m 644 "$from/LICENSE" "$root/usr/share/doc/byebytes/copyright"

# The libraries the window is linked to, as Debian names them. Vulkan is loaded later, so it is
# not among them.
mkdir -p "$work/debian" && touch "$work/debian/control"
libraries=$(cd "$work" && dpkg-shlibdeps -O "$root/usr/bin/byebytes-app" 2> /dev/null | sed -n 's/^shlibs:Depends=//p')
[ -n "$libraries" ] || { echo "Could not find out which libraries the window needs" >&2; exit 1; }
mkdir "$root/DEBIAN"
cat > "$root/DEBIAN/control" <<CONTROL
Package: byebytes
Version: $order
Architecture: $arch
Maintainer: Byebytes contributors <debugger22@users.noreply.github.com>
Installed-Size: $(du -sk "$root/usr" | cut -f1)
Depends: $libraries, libvulkan1, git
Recommends: mesa-vulkan-drivers
Section: utils
Priority: optional
Homepage: $site
Description: $about
 Byebytes finds build files, caches and old worktrees that can be made again,
 shows exactly what they are, and removes the ones you choose.
CONTROL
dpkg-deb --root-owner-group --build "$root" "$out.deb"
rm -r "$root/DEBIAN"

cat > "$work/byebytes.spec" <<SPEC
Name: byebytes
Version: $order
Release: 1
Summary: $about
License: MIT
URL: $site
Requires: git, vulkan-loader
Recommends: mesa-vulkan-drivers
%global debug_package %{nil}
%global __strip /bin/true
%description
Byebytes finds build files, caches and old worktrees that can be made again,
shows exactly what they are, and removes the ones you choose.
%install
cp -R $root/. %{buildroot}
%files
/usr/bin/byebytes*
/usr/share/applications/*
/usr/share/icons/hicolor/*/apps/*
/usr/share/doc/byebytes
SPEC
rpmbuild -bb --quiet --define "_topdir $work/rpm" "$work/byebytes.spec"
mv "$work"/rpm/RPMS/*/*.rpm "$out.rpm"
ls -l "$out".{deb,rpm}
