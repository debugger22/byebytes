#!/bin/bash
# Write what Homebrew, winget and the Arch user repository need to know about one version.
#
#     packaging/managers.sh 1.0.0 SHA256SUMS managers
#
# It only writes files. docs/releasing.md says where they go.
set -euo pipefail

version=$1 sums=$2 out=$3
about="Get back the disk space your tools are holding on to"
site=https://github.com/debugger22/byebytes
files=$site/releases/download/v$version
sum() {
  local found
  found=$(awk -v file="byebytes-$version-$1" '$2 == file { print $1 }' "$sums")
  [ -n "$found" ] || { echo "$sums does not name byebytes-$version-$1" >&2; exit 1; }
  echo "$found"
}
mac=$(sum macos.dmg)
win=$(sum windows-x64.msi | tr a-f A-F) win_arm=$(sum windows-arm64.msi | tr a-f A-F)
linux=$(sum linux-x64.tar.gz) linux_arm=$(sum linux-arm64.tar.gz)
mkdir -p "$out/homebrew/Casks" "$out/winget" "$out/aur"

# The agent makes room for a new version by itself, and leaves when the app is gone. So nothing is
# stopped here, because Homebrew would do that before every update as well.
cat > "$out/homebrew/Casks/byebytes.rb" <<CASK
cask "byebytes" do
  version "$version"
  sha256 "$mac"

  url "$site/releases/download/v#{version}/byebytes-#{version}-macos.dmg"
  name "Byebytes"
  desc "Reclaims the disk space that build files and caches take"
  homepage "$site"

  auto_updates true
  depends_on macos: :monterey

  app "Byebytes.app"
  binary "#{appdir}/Byebytes.app/Contents/MacOS/byebytes"

  zap launchctl: "dev.byebytes.agent",
      trash:     "~/Library/Application Support/Byebytes"
end
CASK

id=Byebytes.Byebytes schema=1.10.0
# shellcheck disable=SC2016 # The dollar sign is meant as it is.
head() { printf '# yaml-language-server: $schema=https://aka.ms/winget-manifest.%s.%s.schema.json\n\nPackageIdentifier: %s\nPackageVersion: %s\n' "$1" $schema $id "$version"; }
{
  head version
  printf 'DefaultLocale: en-US\nManifestType: version\nManifestVersion: %s\n' $schema
} > "$out/winget/$id.yaml"
{
  head installer
  cat <<YAML
InstallerType: wix
Scope: user
UpgradeBehavior: install
Commands:
- byebytes
Installers:
- Architecture: x64
  InstallerUrl: $files/byebytes-$version-windows-x64.msi
  InstallerSha256: $win
- Architecture: arm64
  InstallerUrl: $files/byebytes-$version-windows-arm64.msi
  InstallerSha256: $win_arm
ManifestType: installer
ManifestVersion: $schema
YAML
} > "$out/winget/$id.installer.yaml"
{
  head defaultLocale
  cat <<YAML
PackageLocale: en-US
Publisher: Byebytes contributors
PublisherUrl: $site
PublisherSupportUrl: $site/issues
PackageName: Byebytes
PackageUrl: $site
License: MIT
LicenseUrl: $site/blob/v$version/LICENSE
ShortDescription: $about
Moniker: byebytes
Tags:
- cleanup
- developer-tools
- disk-space
- node-modules
ReleaseNotesUrl: $site/releases/tag/v$version
ManifestType: defaultLocale
ManifestVersion: $schema
YAML
} > "$out/winget/$id.locale.en-US.yaml"

# Arch allows no hyphen in a version, and counts 1.0.0beta.1 as older than 1.0.0.
cat > "$out/aur/PKGBUILD" <<PKGBUILD
# Maintainer: Byebytes contributors
pkgname=byebytes-bin
_version=$version
pkgver=\${_version//-/}
pkgrel=1
pkgdesc="$about"
arch=('x86_64' 'aarch64')
url="$site"
license=('MIT')
depends=('fontconfig' 'gcc-libs' 'git' 'glibc' 'libxcb' 'libxkbcommon' 'libxkbcommon-x11' 'vulkan-icd-loader' 'wayland')
provides=('byebytes')
conflicts=('byebytes')
options=('!strip' '!debug')
source_x86_64=("\$url/releases/download/v\$_version/byebytes-\$_version-linux-x64.tar.gz")
source_aarch64=("\$url/releases/download/v\$_version/byebytes-\$_version-linux-arm64.tar.gz")
sha256sums_x86_64=('$linux')
sha256sums_aarch64=('$linux_arm')

package() {
  cd byebytes-"\$_version"-linux-*
  install -Dm755 -t "\$pkgdir/usr/bin" byebytes byebytes-agent byebytes-app
  install -Dm644 LICENSE "\$pkgdir/usr/share/licenses/\$pkgname/LICENSE"
  cp -r share "\$pkgdir/usr/"
}
PKGBUILD
