# Releasing

1. Change `version` in `Cargo.toml`, run `cargo check` to update `Cargo.lock`, and commit both.
2. Push the commit to `master`, then tag it and push the tag: `git tag v0.1.0 && git push origin v0.1.0`.
3. GitHub waits for that commit's tests to pass, builds for macOS, Windows and Linux, signs the macOS build, and has Apple check it. It signs the list of files, installs the release on each system, and lets it update itself.
4. Open the draft on the [releases page](https://github.com/debugger22/byebytes/releases), read it, and publish it. Nothing is public before that.

## The install command

`curl -fsSL https://byebytes.app/install.sh | sh` leads to `install.sh` of the newest release that is not marked as a pre-release. The workflow writes the version into [packaging/install.sh](../packaging/install.sh) and tries it on macOS and Linux before it makes the draft. To try it here, with files from a run of the workflow:

```sh
BYEBYTES_UNSIGNED=1 packaging/try-install.sh files/install.sh files 0.1.0
```

## Updates

Once a release is public, the copies of Byebytes that people have install it by themselves within a day. So a release that should not reach everyone has to stay a draft. A copy never installs an older version, so a bad release is fixed with a newer one, and not by removing it.

A copy installs only a release whose `SHA256SUMS` is signed by a key in [apps/cli/update.pub](../apps/cli/update.pub). The workflow signs it with the secret half, which is the secret `UPDATE_KEY` of the `release` environment. One command makes the key and stores both halves. Run it yourself, once:

```sh
packaging/add-update-key.sh ~/byebytes-update-key.txt
```

Then commit `apps/cli/update.pub`, move the file into your password manager, and delete it. If the key is lost, people have to install the next version by hand. To replace a key, first add the public half of the new one as a second line and release with the old secret, so that every copy learns the new key. Only then change the secret, and later remove the old line.

To try a release before it is public, download its files into a folder and run `byebytes update --from <folder>` with a copy that is installed. The signature is checked all the same.

## Package managers

Each run of the workflow keeps a file called `list`, with what the package managers need. Their links work only once the release is public.

- **Homebrew:** copy `homebrew/Casks/byebytes.rb` to a repository called `homebrew-tap`. People install it with `brew install debugger22/tap/byebytes`.
- **winget:** open a pull request at [microsoft/winget-pkgs](https://github.com/microsoft/winget-pkgs) with the three files, in `manifests/b/Byebytes/Byebytes/<version>`.
- **Arch:** push `PKGBUILD` and `.SRCINFO` to `byebytes-bin` in the [user repository](https://aur.archlinux.org). It needs an account there.

## Trying it

To try the builds without releasing, start the Release workflow by hand from the Actions tab.

If the macOS ARM64 test fails with "not acquired by Runner", GitHub had no Apple silicon machine free. Re-run that job, then the release if it had already given up.

## macOS signing

The workflow reads these secrets from the `release` environment, which only version tags can use.

| Secret | What it is |
|---|---|
| `APPLE_CERTIFICATE_P12` | A Developer ID Application certificate with its private key, exported from Keychain Access as `.p12`, in base64 |
| `APPLE_CERTIFICATE_PASSWORD` | The password chosen for that export |
| `APPLE_API_KEY_P8` | An App Store Connect API key file with the Developer role |
| `APPLE_API_KEY_ID` | The ID of that key |
| `APPLE_API_ISSUER` | The issuer ID shown above the list of keys |
| `UPDATE_KEY` | The secret half of the key that signs the list of files. See [Updates](#updates) |

Two commands set all five. Run them yourself, on the Mac that has the certificate. Neither shows or saves a secret.

```sh
packaging/macos/add-signing-secrets.sh certificate
packaging/macos/add-signing-secrets.sh api-key ~/Downloads/AuthKey_XXXXXXXXXX.p8
```

The first needs a Developer ID Application certificate in your keychain, which only the Account Holder can [create](https://developer.apple.com/account/resources/certificates/add). Choose the G2 type. The second needs a team key with the Developer role, from Users and Access, then Integrations, in [App Store Connect](https://appstoreconnect.apple.com/access/integrations/api). Apple lets you download that file only once.

`packaging/macos/bundle.sh` makes `Byebytes.app`. The agent is a small app of its own inside it, because macOS shows notifications only for apps. To try it here, build with `cargo build --release` and run `packaging/macos/bundle.sh target/release dist`.

Windows builds are not signed yet, so Windows may warn people the first time they run one.
