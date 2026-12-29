#!/bin/bash
# Open the window for a few seconds with an empty home folder, and check that it stays open.
#
#     packaging/open-window.sh target/release/byebytes-app
set -euo pipefail
home=$(mktemp -d)
HOME=$home USERPROFILE=$home "$1" > "$home/said.txt" 2>&1 &
window=$!
for _ in 1 2 3 4 5 6 7 8; do
  sleep 1
  if ! kill -0 "$window" 2>/dev/null; then
    echo "The window did not stay open. It said:"
    cat "$home/said.txt"
    exit 1
  fi
done
kill "$window"
echo "The window opened and stayed open."
cat "$home/said.txt"
