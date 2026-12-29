#!/bin/bash
# Check the rules against the real tools. For each tool: make a small project with it, see that
# Byebytes knows the folders it left, let Byebytes remove them, and let the tool make them again.
#
#     rules/real/check.sh path/to/byebytes go cmake
#
# It downloads a lot, and removes the shared caches of these tools for real. It is meant for the
# throwaway machines at GitHub, and refuses to start anywhere else.
set -uo pipefail

[ "${BYEBYTES_THROWAWAY:-}" = yes ] || { echo "This removes real caches. Read the top of this file first." >&2; exit 2; }
[ "${GITHUB_ACTIONS:-}" = true ] || { echo "This runs only on GitHub's machines, never on someone's own computer." >&2; exit 2; }
[ $# -ge 2 ] || { echo "Which tools?" >&2; exit 2; }
program=$(cd "$(dirname "$1")" && pwd)/$(basename "$1")
shift
work=$HOME/byebytes-real
list=$work/list.txt problems=$work/problems.txt
rm -rf "$work"
mkdir -p "$work/bin" && touch "$list" "$problems"
# A copy, because it will find the folder it was built in, and remove that too.
byebytes=$work/bin/byebytes
[ -f "$program" ] && cp "$program" "$byebytes" || cp "$program.exe" "$byebytes.exe" || exit 2
export PATH="$work/bin:$PATH" CI=1 DO_NOT_TRACK=1
case "$(uname -s)" in Darwin) system=macos ;; Linux) system=linux ;; *) system=windows ;; esac
# Some machines have Go, but not on the path.
command -v go > /dev/null || for go in "${AGENT_TOOLSDIRECTORY:-/none}"/go/*/*/bin; do [ ! -x "$go/go" ] || export PATH="$go:$PATH"; done
local_data=$([ $system = windows ] && cygpath -u "$LOCALAPPDATA")
cache=$([ $system = macos ] && echo "$HOME/Library/Caches" || echo "$HOME/.cache")

# project <name> <ignored folders>: an empty repo, and go there
project() {
  mkdir -p "$work/$1" && cd "$work/$1" || return
  [ -d .git ] && return
  git init -q
  shift
  printf '%s\n' "$@" > .gitignore
}

# has <rule> <folder>: the tool left this, and Byebytes knows what it is
has() {
  if [ ! -d "$2" ]; then
    echo "$tool: there is no $2" | tee -a "$problems"
  elif ! "$byebytes" why "$2" > "$work/why.txt" 2>&1 || ! grep -qF "($1): yes" "$work/why.txt"; then
    echo "$tool: $1 does not know $2" | tee -a "$problems"
    cat "$work/why.txt"
    find "$2" -maxdepth 4 | head -20
  else
    echo "  $1 knows $2"
    echo "$1|$(cd "$2" && pwd)" >> "$list"
  fi
}

# get <address> <file>
get() { curl --proto '=https' --retry 3 -fsSL "$1" -o "$2"; }

# Python programs, away from the system's own Python
py() {
  [ -d "$work/py" ] || python3 -m venv "$work/py" 2> /dev/null || python -m venv "$work/py"
  local bin="$work/py/bin"
  [ $system = windows ] && bin="$work/py/Scripts"
  export PATH="$bin:$PATH"
  python -m pip install -q --disable-pip-version-check "$@"
}

. "$(dirname "${BASH_SOURCE[0]}")/tools.sh"

make_all() {
  for tool in "$@"; do
    echo "== $tool"
    # In its own shell, so one tool can not change the folder or stop the others.
    # Bash forgets `set -e` inside anything that is followed by `||`.
    ( set -e; "tool_$tool" ) > "$work/$tool.log" 2>&1 &
    local run=$!
    # One that hangs must not keep the others from being checked.
    ( sleep 900; echo "It was stopped after 15 minutes"; kill $run ) >> "$work/$tool.log" 2>&1 &
    local limit=$!
    disown $limit # So that Bash says nothing when it ends.
    if wait $run; then
      kill $limit
    else
      kill $limit 2> /dev/null
      echo "$tool: did not work" | tee -a "$problems"
      tail -25 "$work/$tool.log"
    fi
    ( cd "$work/$tool" 2> /dev/null || cd "$work"; "left_$tool" )
  done
}

echo "---- Make everything"
make_all "$@"
cp "$list" "$work/first.txt"

echo "---- Remove it with Byebytes"
# Gradle, Kotlin and sbt leave a helper running, and Byebytes leaves what a program is using.
[ $system = windows ] || pkill java || true
# It also leaves anything that changed in the last minute.
sleep 65
only=()
for rule in $(cut -d'|' -f1 "$list" | sort -u); do only+=(--only "$rule"); done
"$byebytes" clean --yes --downloads --look "${only[@]}" | tail -40
while IFS='|' read -r rule folder; do
  [ ! -e "$folder" ] || echo "$rule: Byebytes did not remove $folder" | tee -a "$problems"
done < "$work/first.txt"

echo "---- Make everything again"
: > "$list"
make_all "$@"

echo
if [ -s "$problems" ]; then
  echo "Problems:"
  cat "$problems"
  exit 1
fi
echo "All $(sort -u "$list" | wc -l | tr -d ' ') folders were known, removed, and made again."
