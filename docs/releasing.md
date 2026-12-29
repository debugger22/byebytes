# Releasing

1. Change `version` in `Cargo.toml`, run `cargo check` to update `Cargo.lock`, and commit both.
2. Tag it and push the tag: `git tag v0.1.0 && git push origin v0.1.0`.
3. GitHub runs every test, builds for macOS, Windows and Linux, signs the macOS build, and has Apple check it.
4. Open the draft on the [releases page](https://github.com/debugger22/byebytes/releases), read it, and publish it. Nothing is public before that.

To try the builds without releasing, start the Release workflow by hand from the Actions tab.

If the macOS ARM64 test fails with "not acquired by Runner", GitHub had no Apple silicon machine free. Re-run that job.

## macOS signing

The workflow reads these secrets from the `release` environment, which only version tags can use.

| Secret | What it is |
|---|---|
| `APPLE_CERTIFICATE_P12` | A Developer ID Application certificate with its private key, exported from Keychain Access as `.p12`, in base64 |
| `APPLE_CERTIFICATE_PASSWORD` | The password chosen for that export |
| `APPLE_API_KEY_P8` | An App Store Connect API key file with the Developer role |
| `APPLE_API_KEY_ID` | The ID of that key |
| `APPLE_API_ISSUER` | The issuer ID shown above the list of keys |

Set each one with `gh secret set <name> --env release --repo debugger22/byebytes`, which asks for the value without showing it. For the two files:

```sh
base64 -i certificate.p12 | gh secret set APPLE_CERTIFICATE_P12 --env release --repo debugger22/byebytes
gh secret set APPLE_API_KEY_P8 --env release --repo debugger22/byebytes < AuthKey_XXXXXXXXXX.p8
```

Windows builds are not signed yet, so Windows may warn people the first time they run one.
