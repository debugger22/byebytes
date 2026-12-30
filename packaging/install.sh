#!/bin/sh
# Install or update Byebytes on macOS or Linux, for the person who runs this.
#
#     curl -fsSL https://byebytes.app/install.sh | sh
#
# It downloads one file from the release, checks it, and puts it in its place. It never asks for a
# password, starts nothing, and changes no settings. To undo it, delete what it says it installed.
#
# For trying it before a release:
#   BYEBYTES_FROM       where the files are, instead of the release on GitHub
#   BYEBYTES_UNSIGNED   set to 1 to accept a build that Apple has not checked
#   BYEBYTES_APPS       the folder for Byebytes.app, instead of /Applications
#
# Byebytes runs this script itself to update, and then sets:
#   BYEBYTES_LINK       set to no to add no command for the terminal, where there was none before
set -eu

# Each release has a copy of this file with its own version in it.
version='@VERSION@'
site=https://github.com/debugger22/byebytes
work='' new='' old='' place=''

say() { printf '%s\n' "$*"; }
stop() {
  printf 'Byebytes was not installed: %s\n' "$*" >&2
  exit 1
}

# Whatever happens, there is one whole Byebytes afterwards: the new one or the old one.
tidy() {
  if [ -n "$old" ] && [ -e "$old" ]; then
    if [ -e "$place" ]; then rm -rf "$old"; else mv "$old" "$place"; fi
  fi
  if [ -n "$new" ]; then rm -rf "$new"; fi
  if [ -n "$work" ]; then rm -rf "$work"; fi
}

sum_of() {
  if command -v sha256sum > /dev/null; then sha256sum "$1"; else shasum -a 256 "$1"; fi | cut -d ' ' -f 1
}

# fetch <file>: download it from the release, and make sure that it is the one the release lists.
fetch() {
  from=${BYEBYTES_FROM:-$site/releases/download/v$version}
  curl -fsSL "$from/SHA256SUMS" -o "$work/SHA256SUMS" || stop "could not download the list of files from $from."
  want=$(awk -v file="$1" '$2 == file { print $1 }' "$work/SHA256SUMS")
  [ -n "$want" ] || stop "this release has no $1."
  say "Downloading Byebytes $version"
  if [ -t 2 ]; then quiet=--progress-bar; else quiet=-sS; fi
  curl -fL "$quiet" "$from/$1" -o "$work/$1" || stop "could not download $1."
  [ "$(sum_of "$work/$1")" = "$want" ] || stop "$1 was damaged on the way. Try again."
}

# swap <new> <place>: put the new one where the old one was. Both are on the same disk, so this takes
# no time, and nobody ever finds half of it.
swap() {
  new=$1 place=$2
  old=$(dirname "$place")/.$(basename "$place").old
  rm -rf "$old"
  if [ -e "$place" ]; then mv "$place" "$old"; fi
  mv "$new" "$place"
  rm -rf "$old"
  new='' old=''
}

# link <program> <name>: a command for the terminal. Something else with that name is left alone.
link() {
  if [ "${BYEBYTES_LINK:-}" = no ]; then return; fi
  bin=$HOME/.local/bin
  mkdir -p "$bin"
  if [ -e "$bin/$2" ] && [ ! -L "$bin/$2" ]; then
    say "There is already another $bin/$2, so that one was left alone."
    return
  fi
  ln -sf "$1" "$bin/$2"
}

on_a_mac() {
  major=$(sw_vers -productVersion | cut -d . -f 1)
  [ "$major" -ge 12 ] || stop "it needs macOS 12 or newer."
  name=byebytes-$version-macos
  fetch "$name.zip"
  ditto -x -k "$work/$name.zip" "$work"
  app=$work/$name/Byebytes.app
  codesign --verify --deep --strict "$app" 2> /dev/null || stop "its signature is not right."
  if [ "${BYEBYTES_UNSIGNED:-}" != 1 ]; then
    # A file from curl is not checked by macOS when it is opened, so that happens here.
    spctl --assess --type execute "$app" 2> /dev/null || stop "Apple has not checked this build."
  fi
  apps=${BYEBYTES_APPS:-/Applications}
  if [ ! -w "$apps" ]; then
    apps=$HOME/Applications
    mkdir -p "$apps"
  fi
  new=$apps/.Byebytes-$$.app
  ditto "$app" "$new"
  swap "$new" "$apps/Byebytes.app"
  link "$apps/Byebytes.app/Contents/MacOS/byebytes" byebytes
  say "Byebytes $version is in $apps."
  open="open \"$apps/Byebytes.app\""
}

on_linux() {
  case $(uname -m) in
    x86_64 | amd64) kind=x64 ;;
    aarch64 | arm64) kind=arm64 ;;
    *) stop "there is no build for $(uname -m) yet." ;;
  esac
  name=byebytes-$version-linux-$kind
  fetch "$name.tar.gz"
  # The folder in ~/.local/share is for its data, so that a new version never touches it.
  lib=$HOME/.local/lib share=${XDG_DATA_HOME:-$HOME/.local/share}
  mkdir -p "$lib"
  new=$lib/.byebytes-$$
  mkdir "$new"
  tar -xzf "$work/$name.tar.gz" -C "$new" --strip-components=1
  swap "$new" "$lib/byebytes"
  link "$lib/byebytes/byebytes" byebytes
  link "$lib/byebytes/byebytes-app" byebytes-app
  (cd "$lib/byebytes/share" && find . -type f) | while read -r file; do
    mkdir -p "$share/$(dirname "$file")"
    cp "$lib/byebytes/share/$file" "$share/$file"
  done
  # The menu of the desktop does not always know ~/.local/bin.
  menu=$share/applications/dev.byebytes.app.desktop
  sed "s|^Exec=byebytes-app|Exec=\"$lib/byebytes/byebytes-app\"|" "$lib/byebytes/share/applications/dev.byebytes.app.desktop" > "$menu"
  say "Byebytes $version is in $lib/byebytes."
  open=byebytes-app
}

# All of it is read before any of it runs, so a download that breaks off does nothing.
main() {
  case $version in @*) stop "this copy belongs to no release. Get it from https://byebytes.app/install.sh" ;; esac
  [ -n "${HOME:-}" ] || stop "there is no home folder."
  command -v curl > /dev/null || stop "it needs curl."
  trap tidy EXIT
  trap 'exit 1' HUP INT TERM
  work=$(mktemp -d)
  case $(uname -s) in
    Darwin) on_a_mac ;;
    Linux) on_linux ;;
    *) stop "on Windows, use the installer from $site/releases" ;;
  esac
  case :$PATH:${BYEBYTES_LINK:-} in
    *":$HOME/.local/bin:"* | *:no) say "Open it with: $open" ;;
    *)
      if [ "$open" = byebytes-app ]; then open=$HOME/.local/bin/byebytes-app; fi
      say "Open it with: $open"
      # shellcheck disable=SC2016 # The person's shell fills that in, not this one.
      say 'For the byebytes command, add this to your shell settings: export PATH="$HOME/.local/bin:$PATH"'
      ;;
  esac
  say "It removes nothing until you say so."
}

main "$@"
