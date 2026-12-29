#!/bin/bash
# Gives GitHub what it needs to sign Mac releases. Run it yourself, on the Mac that has the certificate.
#
#   packaging/macos/add-signing-secrets.sh certificate
#   packaging/macos/add-signing-secrets.sh api-key ~/Downloads/AuthKey_XXXXXXXXXX.p8
#
# Secrets go straight to the protected "release" environment. They are never shown or saved to disk.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
repo=${REPO:-debugger22/byebytes}

save() { # name, with the value on standard input
  gh secret set "$1" --env release --repo "$repo"
}

case "${1:-}" in
  certificate)
    # A new random password each time. Only GitHub needs it, because the key itself stays in your keychain.
    P12_PASSWORD=$(openssl rand -hex 32)
    export P12_PASSWORD
    echo "macOS will ask for your login password, to let the key be copied."
    file=$(swift -suppress-warnings "$here/export-identity.swift" | base64)
    [ -n "$file" ] || { echo "Nothing was exported, so nothing was sent." >&2; exit 1; }
    printf '%s' "$file" | save APPLE_CERTIFICATE_P12
    printf '%s' "$P12_PASSWORD" | save APPLE_CERTIFICATE_PASSWORD
    ;;
  api-key)
    key=${2:?Give the path of the AuthKey_XXXXXXXXXX.p8 file}
    id=$(basename "$key" .p8)
    id=${id#AuthKey_}
    [[ "$id" =~ ^[A-Z0-9]{8,12}$ ]] || { echo "The file should still have its first name, such as AuthKey_AB12CD34EF.p8" >&2; exit 1; }
    grep -q "BEGIN PRIVATE KEY" "$key" || { echo "$key is not a key file" >&2; exit 1; }
    read -r -p "Issuer ID, shown above the list of keys: " issuer
    [[ "$issuer" =~ ^[0-9a-fA-F]{8}(-[0-9a-fA-F]{4}){3}-[0-9a-fA-F]{12}$ ]] || { echo "That does not look like an issuer ID" >&2; exit 1; }
    echo "Asking Apple whether the key works..."
    xcrun notarytool history --key "$key" --key-id "$id" --issuer "$issuer" > /dev/null
    save APPLE_API_KEY_P8 < "$key"
    printf '%s' "$id" | save APPLE_API_KEY_ID
    printf '%s' "$issuer" | save APPLE_API_ISSUER
    ;;
  *)
    sed -n '2,8s/^# \{0,1\}//p' "$0"
    exit 1
    ;;
esac
echo "Done. GitHub now has:"
gh secret list --env release --repo "$repo"
