#!/bin/bash
# Try install.sh the way people use it, with a new home folder each time.
#
#     packaging/try-install.sh <install.sh of a release> <folder with its files> <version>
#
# Nothing outside a temporary folder changes, unless BYEBYTES_APPS says so.
set -euo pipefail
script=$(cd "$(dirname "$1")" && pwd)/$(basename "$1") files=$(cd "$2" && pwd) version=$3
temp=$(cd "$(mktemp -d)" && pwd -P)
trap 'rm -rf "$temp"' EXIT
export BYEBYTES_FROM="file://$files" BYEBYTES_APPS="${BYEBYTES_APPS:-$temp/Applications}"
unset XDG_DATA_HOME
mkdir -p "$BYEBYTES_APPS"

fail() { echo "FAILED: $*" >&2; cat "$temp/said" >&2; exit 1; }
# in_home <name> [variable=value...]: pipe the script into sh, as the command on the website does.
in_home() {
  export HOME="$temp/$1"
  mkdir -p "$HOME"
  env "${@:2}" sh < "$script" > "$temp/said" 2>&1
}
if [ "$(uname -s)" = Darwin ]; then place=$BYEBYTES_APPS/Byebytes.app; else place=$temp/one/.local/lib/byebytes; fi

in_home one || fail "a new install"
command=$temp/one/.local/bin/byebytes
[ "$("$command" --version)" = "byebytes $version" ] || fail "the command does not work"
grep -q "Open it with" "$temp/said" || fail "it does not say what to do next"

echo old > "$place/left-over"
in_home one || fail "an update"
[ ! -e "$place/left-over" ] || fail "an update leaves the old one behind"
[ "$("$command" --version)" = "byebytes $version" ] || fail "the command does not work after an update"

echo "theirs" > "$temp/theirs"
rm "$command" && cp "$temp/theirs" "$command"
in_home one || fail "an install beside another byebytes"
cmp -s "$temp/theirs" "$command" || fail "it replaced a file of someone else"

# What goes wrong, goes wrong before anything is replaced.
echo old > "$place/still-here"
cp -R "$files" "$temp/damaged"
for file in "$temp/damaged"/byebytes-*{.zip,.tar.gz}; do [ ! -e "$file" ] || echo x >> "$file"; done
if in_home one BYEBYTES_FROM="file://$temp/damaged"; then fail "it takes a damaged file"; fi
grep -q "damaged on the way" "$temp/said" || fail "it does not say that the file is damaged"
if in_home one BYEBYTES_FROM="file://$temp/nowhere"; then fail "it works without a release"; fi
[ -e "$place/still-here" ] || fail "a failed update changed something"

# A download that breaks off anywhere does nothing at all.
lines=$(wc -l < "$script")
for part in 4 2 1; do
  head -n $((lines - lines / (part * 4))) "$script" > "$temp/part.sh"
  mkdir -p "$temp/part"
  HOME="$temp/part" sh "$temp/part.sh" > "$temp/said" 2>&1 || true
  [ -z "$(ls -A "$temp/part")" ] || fail "part of the script did something"
done

# An update that Byebytes runs itself adds no command where there was none.
in_home "no command" BYEBYTES_LINK=no || fail "an install without the command"
[ ! -e "$temp/no command/.local/bin" ] || fail "it added a command that nobody asked for"
if grep -q "add this to your shell settings" "$temp/said"; then fail "it talks about a command that it did not add"; fi

in_home "a home with spaces" || fail "a home folder with spaces"
[ -z "$(find "$temp" "$BYEBYTES_APPS" -maxdepth 4 \( -name '.*yebytes*' \) -print -quit 2> /dev/null)" ] || fail "something was left behind"
if [ "$(uname -s)" = Linux ]; then
  desktop-file-validate "$HOME/.local/share/applications/dev.byebytes.app.desktop" || fail "the menu entry"
  "$HOME/.local/bin/byebytes" --version > /dev/null
fi
echo "install.sh works"
