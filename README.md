<p align="center"><img src="docs/images/hero.webp" width="1280" alt="Byebytes: get your disk space back. Small colourful blocks wave goodbye as they leave a grid."></p>

<p align="center">
  <a href="https://github.com/debugger22/byebytes/actions/workflows/ci.yml"><img src="https://github.com/debugger22/byebytes/actions/workflows/ci.yml/badge.svg" alt="Tests"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/licence-MIT-7B6DFF" alt="MIT licence"></a>
</p>

Byebytes finds the build files, caches, simulators and old worktrees that fill a developer's disk, shows exactly what they are, and removes the ones that can be made again. It runs on macOS, Windows and Linux, and is written in Rust.

> **Status: early.** The window, the command line and the background agent work and are tested on six systems, but this is an alpha, and few people have used it on a real disk yet. Nothing is removed before you have seen the list.

<p align="center"><img src="docs/images/window.webp" width="900" alt="The Byebytes window. 157 GB can go. Every folder is a tile as large as the space it takes, coloured by how it comes back, beside a list of what can be cleaned."></p>

<p align="center"><sub>The real window, with a made-up disk.</sub></p>

- **Look before you clean.** Open any folder on the list to see what is in it, why it is there, and which command brings it back. Keep it, and it stays off the list.
- **One project at a time.** See everything a project takes, from its build folder to its worktrees, and put it to sleep until you need it again.
- **Where did it go?** Stats shows what grew since yesterday, last week or last month, and when the disk will be full. The history is a SQLite file on your computer, and you can ask it anything in SQL.
- **Hands on the keyboard.** <kbd>⌘K</kbd>, or <kbd>Ctrl K</kbd>, goes to any page, project or kind.

<p align="center"><img src="docs/images/scan.svg" width="900" alt="Example output of byebytes scan: 40.7 GB your next build makes again, 3.5 GB your tools fetch again, and which worktrees are finished"></p>

<p align="center"><sub>The real output, with sample folders.</sub></p>

## Install

On macOS or Linux:

```sh
curl -fsSL https://byebytes.app/install.sh | sh
```

[The script](packaging/install.sh) checks the download, puts the app in its place and adds the `byebytes` command. It asks for no password and starts nothing. After that, Byebytes [updates itself](docs/installing.md#updating), and proves where each update is from before it installs it.

For Windows, and for a `.dmg`, `.deb`, `.rpm` or `.AppImage`, see the [releases page](https://github.com/debugger22/byebytes/releases/latest). [Installing](docs/installing.md) has the details, also on how to remove it.

## Use

Open Byebytes from your applications. The command line can do the same:

```sh
byebytes scan ~/code            # what could be cleaned
byebytes why ~/code/app/target  # what one folder is, and how it knows
byebytes clean ~/code           # shows the list, and asks before it removes anything
```

Without a folder, `scan` looks through your whole home folder. Add `--all` to list everything, or `--json` for scripts.

`clean` takes only what your next build makes again. Add `--downloads`, `--worktrees` or `--look` for more. Worktrees, and anything that needs a look first, go on hold for 7 days: `held` lists them and `restore` puts one back. `keep` protects a folder for good.

To let it work by itself, turn on the background agent, on the Schedule page or here. It sits in the menu bar or tray, warns you before the disk is full, and cleans only if you give it a schedule:

```sh
byebytes agent on
byebytes schedule weekly     # or daily, monthly, off
byebytes need 40G            # make room for something now
byebytes grew                # what grew since yesterday
```

A project you will not touch for a while can sleep. That strips it to its source, and waking it runs the project's own package manager. You see the commands before they run the first time:

```sh
byebytes sleep ~/code/app    # shows the list, and asks
byebytes wake ~/code/app     # npm ci, bundle install, or whatever it needs
```

Coding agents leave worktrees behind. Tell yours to run this when it is finished, from outside the worktree. It asks nothing, puts the worktree on hold for 7 days, and refuses if anything in it would be lost:

```sh
byebytes worktree done ~/code/app/.claude/worktrees/fix-login
```

## How it stays safe

<table>
  <tr>
    <td align="center" width="33%"><img src="docs/images/look.webp" width="140" alt="A block looking through a magnifying glass"></td>
    <td align="center" width="33%"><img src="docs/images/keep.webp" width="140" alt="A block hugging another block that has a lock on it"></td>
    <td align="center" width="33%"><img src="docs/images/sleep.webp" width="140" alt="A block asleep"></td>
  </tr>
  <tr>
    <td valign="top"><b>A name is never enough.</b> A folder called <code>target</code> counts only if <code>Cargo.toml</code> is beside it, Cargo's own marker is inside it, and Git ignores it.</td>
    <td valign="top"><b>Work is kept.</b> A worktree is finished only when it has no changes, no commits that exist nowhere else, and no stray files such as <code>.env</code>.</td>
    <td valign="top"><b>When unsure, it does nothing.</b> If a check fails or cannot run, the folder is left alone.</td>
  </tr>
</table>

It also counts honestly. Files shared with something that stays, such as hard links and macOS clones, are not counted as space you would get back.

## What it knows

| | |
|---|---|
| **Rust** | `target` folders, shared target folders, Cargo downloads, toolchains |
| **Apple** | DerivedData, device support, simulators, Swift packages, CocoaPods |
| **Android and JVM** | Gradle builds and caches, Kotlin/Native, Maven, emulators, SDK parts |
| **JavaScript** | `node_modules`, Next.js and other framework output, npm, Yarn, pnpm and Bun caches, test browsers |
| **Python** | virtual environments, tool caches, pip and uv caches |
| **Go, .NET, C and C++** | build caches and modules, `bin` and `obj`, NuGet, CMake, Meson, Bazel, ccache, vcpkg, Conan |
| **Flutter, Ruby, PHP, Elixir** | build folders, bundles, `vendor`, `deps` and the caches they share |
| **Haskell, OCaml, Zig, Elm, Clojure, Scala, Julia** | build folders and package caches |
| **Game engines** | Godot imports. Unity and Unreal are only shown |
| **Cloud and AI** | Docker, Terraform, Pulumi, Helm, Minikube, CDK, and models from Ollama, Hugging Face and PyTorch |
| **Editors and package managers** | caches of VS Code and its forks, Homebrew, Scoop |
| **Git** | finished worktrees |

The [rules catalog](docs/rules-catalog.md) says what to watch out for in each place. Each rule is a [few lines of text](rules), with test folders it must match and look-alikes it must leave alone. New ones are welcome.

## What it uses the internet for

Once a day it asks GitHub whether a newer version is out, and installs it from there, after proving that it is a release of Byebytes. You can [turn that off](docs/installing.md#updating), or only be told. Waking a project runs that project's own package manager. There is nothing else: no account, and nothing about you or your projects is sent anywhere.

## What comes next

A beta on real computers, signed files for Windows, and Homebrew, winget and the Arch user repository. The [plan](PLAN.md) has the details. If Byebytes gets something wrong, please [open an issue](https://github.com/debugger22/byebytes/issues).

## Build it yourself

You need [Rust](https://rustup.rs) and Git.

```sh
git clone https://github.com/debugger22/byebytes
cd byebytes
cargo build --release
target/release/byebytes-app
```

On Linux, the window needs a few packages to build. [ci.yml](.github/workflows/ci.yml) has the list.

## Licence

[MIT](LICENSE)
