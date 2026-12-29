# Rules catalog

What Byebytes looks for, and the trap to avoid in each place. The [rules](../rules) are the exact version of this list, and `byebytes rules` prints them.

[`rules/real`](../rules/real) checks them against the real tools. What cannot be checked that way is only shown, never removed: Unity, Unreal, JetBrains programs, LM Studio and virtual machines. The [last part](#left-out) lists what has no rule yet, and why.

**Groups**
- **Rebuild:** your next build makes it again
- **Download:** a tool fetches it again
- **Look:** never automatic. You tick it, and it is held for 7 days where possible
- **Report:** size only. Never removed

**Removed by**
- **Delete:** Byebytes removes the folder itself
- **Tool:** the owning tool does it through a built-in action, because deleting by hand would break its records

## Git and coding agents

| What | Where | Group | By | Watch out for |
|---|---|---|---|---|
| Finished worktrees | `git worktree list` for every repo, including `.claude/worktrees`, `.cursor/worktrees`, `.codex/worktrees` | Look | Tool | Ignored files such as `.env` are deleted without warning. Commits on a detached HEAD can be lost |
| Worktree records with no folder | `.git/worktrees` | Rebuild | Tool | A folder on an unplugged disk looks missing. Respect locked worktrees |
| Build output inside worktrees | Any rule below | Its own group | Its own way | Safe to clean even when the worktree must stay |
| Agent chat histories | `~/.claude/projects`, `~/.codex/sessions` and similar | Report | None | Cannot be made again |

## Rust

| What | Where | Group | By | Watch out for |
|---|---|---|---|---|
| Build output | `target`, or wherever `build.target-dir`, `build.build-dir` or `CARGO_TARGET_DIR` points | Rebuild | Delete | A shared folder serves many projects. Release binaries may be in use |
| Registry and Git sources | `~/.cargo/registry`, `~/.cargo/git` | Download | Delete | Never touch `~/.cargo/bin` or `credentials.toml` |
| Old toolchains | `rustup toolchain list` | Look | Tool | Keep the default and any named in a `rust-toolchain.toml` |
| sccache | Its configured cache folder | Rebuild | Delete | May be a shared or remote cache |

## Apple

| What | Where | Group | By | Watch out for |
|---|---|---|---|---|
| DerivedData | `~/Library/Developer/Xcode/DerivedData`, or the custom location in Xcode settings | Rebuild | Delete | Skip while Xcode is building |
| Device support | `iOS DeviceSupport` and the watchOS and tvOS versions | Download | Delete | Returns only when that device is connected again |
| Simulator runtimes | `xcrun simctl runtime` | Download | Tool | Keep the newest two. Has its own dry run |
| Unavailable simulators | `xcrun simctl delete unavailable` | Download | Tool | None known |
| Simulators with app data | `CoreSimulator/Devices` | Look | Tool | Test data inside cannot be made again |
| Archives | `Xcode/Archives` | Report | None | Holds the symbols needed to read crash reports from shipped apps |
| SwiftPM | `.build` beside `Package.swift`, plus its global cache | Rebuild | Delete | None known |
| CocoaPods and Carthage | Global caches, `Pods`, `Carthage/Build` | Download | Delete | Many teams commit `Pods`. Clean only if Git ignores it |

## Android, Java and Kotlin

| What | Where | Group | By | Watch out for |
|---|---|---|---|---|
| Gradle caches | `~/.gradle/caches`, or `GRADLE_USER_HOME` | Rebuild | Delete | Stop if a daemon is active. Never touch `gradle.properties`, which can hold secrets |
| Old Gradle versions | `~/.gradle/wrapper/dists` | Download | Delete | Keep versions named by a project's wrapper |
| Project output | `build`, `.gradle`, `.cxx`, `.kotlin` beside a Gradle file | Rebuild | Delete | `build` is a common name for real source. Git must ignore it |
| Maven repository | `~/.m2/repository` | Download | Delete | Packages installed locally cannot be downloaded. Keep those. Never touch `settings.xml` |
| Kotlin/Native | `~/.konan` | Download | Delete | None known |
| SDK parts | Old NDKs, system images, build tools | Look | Tool | Keep versions named by a project |
| Emulators | `~/.android/avd` | Look | Delete | App data inside is lost |
| Scala | `target`, Coursier and Ivy caches | Rebuild, Download | Delete | Ivy can also hold locally published packages |

## JavaScript and TypeScript

| What | Where | Group | By | Watch out for |
|---|---|---|---|---|
| Dependencies | `node_modules` beside a lockfile | Download | Delete | No lockfile means versions could change, so it becomes Look. Hand-edited packages are lost |
| Framework output | `.next`, `.nuxt`, `.output`, `.svelte-kit`, `.astro`, `.angular/cache`, `.parcel-cache`, `.expo` | Rebuild | Delete | Skip while a dev server is running |
| Build caches | `.turbo`, `.nx/cache`, `node_modules/.cache`, `node_modules/.vite` | Rebuild | Delete | None known |
| `dist`, `build`, `out` | Beside `package.json` | Rebuild | Delete | Often committed or hand-written. Needs Git to ignore it and a build script to exist |
| npm, Yarn, Bun, Deno | Their global caches | Download | Delete | Never touch `.yarn/cache` in a repo that commits it |
| pnpm store | `pnpm store path` | Download | Tool | Hard-linked into projects, so pruning frees less than it seems |
| Test browsers | Playwright, Puppeteer, Cypress | Download | Delete | Keep versions named by a project |
| Old Node versions | nvm, fnm, Volta, asdf, mise | Look | Tool | Global packages go with them. Keep versions named by a project |

## Python, data and AI

| What | Where | Group | By | Watch out for |
|---|---|---|---|---|
| Virtual environments | Any folder with `pyvenv.cfg` | Download | Delete | Without a lockfile or requirements file it becomes Look |
| Tool caches | `__pycache__`, `.pytest_cache`, `.mypy_cache`, `.ruff_cache`, `.tox`, `.nox` | Rebuild | Delete | None known |
| pip, uv, Poetry | Their global caches | Download | Tool | uv links files into environments, so sizes overstate |
| Conda packages | `conda clean` | Download | Tool | Conda environments themselves are Look |
| Ollama and LM Studio | Model folders | Look | Tool | Models share files. Fine-tuned or imported models cannot be downloaded |
| Hugging Face, PyTorch Hub | Their caches | Look | Tool | Some models need approved access to download again |

## Containers and infrastructure

| What | Where | Group | By | Watch out for |
|---|---|---|---|---|
| Docker and Podman build cache | Through the engine | Rebuild | Tool | On Windows the disk file does not shrink by itself |
| Untagged images | Through the engine | Download | Tool | Locally built images cannot be pulled |
| Volumes | Through the engine | Report | None | Databases live here |
| Terraform | `.terraform/providers` | Download | Delete | Never touch state files. Local state may sit beside it |
| Virtual machines | Minikube, kind, Colima, Lima, Vagrant | Look | Tool | Work may live inside |

## Go, .NET, C and C++

| What | Where | Group | By | Watch out for |
|---|---|---|---|---|
| Go build cache | `go env GOCACHE` | Rebuild | Tool | None known |
| Go modules | `go env GOMODCACHE` | Download | Tool | Files are read-only by design, so deleting by hand fails part-way |
| .NET output | `bin` and `obj` beside a project file | Rebuild | Delete | `bin` is a common name for scripts. Needs Git to ignore it |
| NuGet | `dotnet nuget locals` | Download | Tool | None known |
| Visual Studio | `.vs` | Rebuild | Delete | Holds window layout and some local settings |
| CMake and Meson | Any folder with `CMakeCache.txt` or `meson-private` | Rebuild | Delete | Builds made inside the source folder must never match |
| ccache, Conan, vcpkg | Their caches and `buildtrees` | Rebuild, Download | Tool | None known |
| Bazel | Its output folder | Rebuild | Tool | Stop the server first |

## Flutter, Ruby, PHP, Elixir and others

| What | Where | Group | By | Watch out for |
|---|---|---|---|---|
| Flutter and Dart | `.dart_tool`, `build` | Rebuild | Delete | None known |
| Pub cache | `~/.pub-cache` | Download | Tool | Globally installed tools live inside it |
| Ruby | `vendor/bundle`, `tmp/cache` | Download, Rebuild | Delete | `vendor` may be committed |
| PHP | `vendor` beside `composer.lock`, Composer cache | Download | Delete | Same |
| Elixir and Erlang | `_build`, `deps` | Rebuild, Download | Delete | Local path dependencies |
| Haskell | `.stack-work`, `dist-newstyle` | Rebuild | Delete | None known |
| OCaml, Zig, Elm, Clojure, Julia | `_build`, `.zig-cache`, `elm-stuff`, `.cpcache`, compiled cache | Rebuild | Delete | `_build` is shared with Elixir and Sphinx, so the marker file decides |
| Nix | `nix-collect-garbage` | Download | Tool | Never delete from the store by hand |

## Game engines

| What | Where | Group | By | Watch out for |
|---|---|---|---|---|
| Unity | `Library` beside `Assets` and `ProjectSettings` | Rebuild | Delete | Importing a large project again can take hours. Say so |
| Unreal | `Intermediate`, `DerivedDataCache` | Rebuild | Delete | Leave `Saved`. It can hold autosaves and settings |
| Godot | `.godot/imported` | Rebuild | Delete | None known |

## Editors and system package managers

| What | Where | Group | By | Watch out for |
|---|---|---|---|---|
| JetBrains and Android Studio | Caches of versions no longer installed | Rebuild | Delete | Local History lives beside the caches and cannot be made again |
| VS Code and forks | Cached data and old extension downloads | Download | Delete | Leave `workspaceStorage` and backups. They can hold chats and unsaved files |
| Homebrew | `brew cleanup` | Download | Tool | None known |
| Scoop and Chocolatey | Download caches | Download | Tool | None known |

## Left out

| What | Why |
|---|---|
| Nix store | Only `nix-collect-garbage` can know what is still used |
| Docker and Podman | Docker is measured and shown. Removing its build cache through the engine is not built yet, and Podman is not looked at |
| Simulators, runtimes and emulators | Shown. Xcode and Android Studio keep their own lists, so only they may remove one |
| `__pycache__` | Too small and too many to be worth a line each. They go with the worktree or environment around them |
| `.nx/cache` in old versions, `node_modules/.cache` | Inside `node_modules`, so they go with it |
| Carthage, Volta, asdf, rustup components, Android build tools | No rule yet |
| Ivy, Gradle and Maven packages you published yourself | They look like downloads but exist nowhere else. The Maven rule leaves the whole folder to you for this reason |
| Vagrant, kind, Chocolatey | No rule yet |
