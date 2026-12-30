#!/bin/bash
# Make the key that signs a release's list of files, so that Byebytes can update itself. Run it
# once, yourself.
#
#   packaging/add-update-key.sh <a new file for your own copy of the secret half>
#
# The secret half goes straight to the protected "release" environment on GitHub, and into the file
# you name. It is never shown. Move that file into your password manager and delete it here: if
# the key is ever lost, the copies of Byebytes that people have can no longer update themselves.
# The public half is added to apps/cli/update.pub, which you then commit.
set -euo pipefail
here=$(cd "$(dirname "$0")/.." && pwd)
repo=${REPO:-debugger22/byebytes}
keys=$here/apps/cli/update.pub

copy=${1:-}
if [ -z "$copy" ]; then
  sed -n '2,10s/^# \{0,1\}//p' "$0"
  exit 1
fi
[ ! -e "$copy" ] || { echo "$copy is there already. Name a new file." >&2; exit 1; }
if grep -qv -e '^#' -e '^[[:space:]]*$' "$keys"; then
  echo "There is a key in apps/cli/update.pub already. docs/releasing.md says how one is replaced." >&2
  exit 1
fi
gh auth status > /dev/null 2>&1 || { echo "Sign in first: gh auth login" >&2; exit 1; }

public=$(cargo run --quiet --manifest-path "$here/Cargo.toml" --package byebytes --example update-key -- new "$copy")
gh secret set UPDATE_KEY --env release --repo "$repo" < "$copy"
echo "$public" >> "$keys"

echo "GitHub has the secret half, and so does $copy."
echo "Move that file into your password manager, and delete it here."
echo "The public half is in apps/cli/update.pub. Commit it, and the next release is signed."
