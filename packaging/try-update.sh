#!/bin/bash
# Update Byebytes the way it updates itself: a copy that is installed gets a release from a folder,
# proves where it is from, and puts it in its own place. With a new home folder, so nothing outside
# a temporary folder changes.
#
#     packaging/try-update.sh <folder with the files of a release> <version>
#
# The release has to be signed, and the programs in it have to know the key. So this works for the
# files of a version tag, and for nothing else.
set -euo pipefail
files=$(cd "$1" && pwd) version=$2
temp=$(cd "$(mktemp -d)" && pwd -P)
trap 'rm -rf "$temp"' EXIT
# A space in it, because the data folder on a Mac has one too.
export HOME="$temp/a home" BYEBYTES_APPS="$temp/Applications"
unset XDG_DATA_HOME
mkdir -p "$HOME" "$BYEBYTES_APPS"

fail() { echo "FAILED: $*" >&2; cat "$temp/said" >&2; exit 1; }
BYEBYTES_FROM="file://$files" sh "$files/install.sh" > "$temp/said" 2>&1 || fail "the install before it"
if [ "$(uname -s)" = Darwin ]; then
  place=$BYEBYTES_APPS/Byebytes.app program=$place/Contents/MacOS/byebytes file=macos.zip
else
  place=$HOME/.local/lib/byebytes program=$place/byebytes file=tar.gz
fi
# From here on it knows only what it finds out itself.
unset BYEBYTES_APPS

echo old > "$place/left-over"
"$program" update --from "$files" > "$temp/said" 2>&1 || fail "the update"
grep -q "Byebytes $version is installed again" "$temp/said" || fail "it does not say that it is installed"
[ ! -e "$place/left-over" ] || fail "the old copy is still there"
[ "$("$program" --version)" = "byebytes $version" ] || fail "the new copy does not work"

# What is not proven changes nothing.
echo old > "$place/still-here"
refused() {
  if "$program" update --from "$temp/other" > "$temp/said" 2>&1; then fail "it installs $1"; fi
  grep -q "$2" "$temp/said" || fail "it does not say why it leaves $1"
  [ -e "$place/still-here" ] || fail "$1 changed something"
  rm -rf "$temp/other"
}
cp -R "$files" "$temp/other"
for changed in "$temp/other"/byebytes-*"$file"; do echo x >> "$changed"; done
refused "a changed file" "is not the file that the release lists"
cp -R "$files" "$temp/other"
echo "0000000000000000000000000000000000000000000000000000000000000000  more" >> "$temp/other/SHA256SUMS"
refused "a changed list" "not signed by the key of Byebytes"
cp -R "$files" "$temp/other"
rm "$temp/other/SHA256SUMS.minisig"
refused "a release without a signature" "is missing"

[ -z "$(find "$temp" -maxdepth 6 \( -name '.*yebytes*' -o -name update \) -not -name '.byebytes-held' -print -quit 2> /dev/null)" ] || fail "something was left behind"
echo "Byebytes updates itself"
