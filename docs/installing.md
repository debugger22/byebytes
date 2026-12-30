# Installing, updating and removing

On macOS or Linux, one command installs the newest version:

```sh
curl -fsSL https://byebytes.app/install.sh | sh
```

It puts `Byebytes.app` in Applications, or on Linux the programs in `~/.local/lib/byebytes`, and adds the `byebytes` command in `~/.local/bin`. Before that, it checks that the download is complete and, on a Mac, that Apple has checked the app. It asks for no password, starts nothing and changes no settings. You can [read it](../packaging/install.sh) first.

All other downloads are on the [releases page](https://github.com/debugger22/byebytes/releases). Every file was built on GitHub's machines from the code of that version, and you can check that yourself:

```sh
gh attestation verify <file> -R debugger22/byebytes
```

| | File | Notes |
|---|---|---|
| **macOS** 12 or newer | `macos.dmg` | Signed, and checked by Apple. For Apple silicon and Intel. Drag Byebytes to Applications before you open it |
| **Windows** 10 or 11 | `windows-x64.msi`, `windows-arm64.msi` | Installs for you alone, without an administrator. Not signed yet, so Windows warns you: choose "More info", then "Run anyway" |
| **Debian, Ubuntu** | `.deb` | `sudo apt install ./byebytes-….deb`. Ubuntu 22.04 or newer |
| **Fedora, openSUSE** | `.rpm` | `sudo dnf install ./byebytes-….rpm` |
| **Other Linux** | `.AppImage` | One file. Make it executable and open it. With arguments it is the command: `./byebytes-….AppImage scan` |
| **Only the command line** | `linux-….tar.gz` | `byebytes` and `byebytes-agent` run on any Linux, also without a desktop |

The `.zip` and `.tar.gz` files hold the same programs without an installer.

## Updating

Once a day, the background agent looks whether a newer version is out, and installs it. It waits while the window is open or a cleanup runs. The window and the menu of the icon say when a newer version is out, and install it with one click. So does `byebytes update --install`.

| | |
|---|---|
| **Updates itself** | The app in Applications on a Mac, what the install command put on Linux, and what the Windows installer installed |
| **Tells you only** | A `.deb` or `.rpm` package, an AppImage, a copy in a folder that needs an administrator, and any other copy. Install the new version the way you installed the old one |

Before anything is installed, Byebytes proves where it is from. Every release has a list of its files, signed with a key that only the release workflow holds. A copy of Byebytes takes only a list that fits the key it was built with, only a file that the list names, and never an older version than itself. Then it runs the same [install script](../packaging/install.sh) as the install command, or on Windows the installer. On a Mac, that script also checks that Apple has checked the app.

To only be told, without installing: untick "Install them by itself" on the Schedule page, or run `byebytes update --auto no`. You can always update by hand: install the new version over the old one, or run the install command again. Either way the background agent notices, and starts again as the new version within a few minutes.

New rules come only with a new version. A rule that is new, or finds more than before, waits until you allow it: on the Keep page, or with `byebytes rules --allow <rule>`. Until then, no schedule, notification or `--yes` touches what it finds.

`byebytes update` looks now, and `byebytes update --daily no` stops the daily look, and with it the installing.

## What it uses the internet for

- **Once a day, it asks GitHub which versions are out, and downloads a newer one from there.** GitHub sees your internet address, as with any page you open. Nothing about your computer or your projects is sent.
- **Waking a project** runs that project's own package manager, which downloads what the project needs. You see the commands first.

There is nothing else: no account, no statistics sent home, no crash reports.

## Removing

First see whether anything is still on hold: `byebytes held`. Those folders stay on your disk when Byebytes is gone, in folders called `.byebytes-held`. Put them back or drop them.

| | |
|---|---|
| **macOS** | Move the app to the Trash. The agent notices within a few minutes and no longer starts at login. After the install command, also delete `~/.local/bin/byebytes` |
| **Windows** | Settings, Apps, Installed apps, Byebytes. That turns the agent off as well |
| **Linux** | `byebytes agent off`, then remove the package or the file. After the install command, delete `~/.local/lib/byebytes`, `~/.local/bin/byebytes`, `~/.local/bin/byebytes-app` and `~/.local/share/applications/dev.byebytes.app.desktop` |

The history stays, in case you come back. To remove that too, delete this folder:

| | |
|---|---|
| **macOS** | `~/Library/Application Support/Byebytes` |
| **Windows** | `%LOCALAPPDATA%\Byebytes` |
| **Linux** | `~/.local/share/byebytes` |
