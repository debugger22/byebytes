# Byebytes build plan

Byebytes finds developer files that can be made or downloaded again, shows exactly what they are, and removes them by hand or on a schedule. It runs on macOS, Windows and Linux.

- What it will clean, stack by stack: [docs/rules-catalog.md](docs/rules-catalog.md)
- What the first tests found: [spikes/RESULTS.md](spikes/RESULTS.md)
- Written 29 December 2026. Byebytes is at an early stage and cannot clean anything yet.

## 1. Decisions

| Topic | Decision |
|---|---|
| Look | A map of tiles, one for each folder that can go, as large as the space it takes. It replaced a grid of 512 blocks, which was mostly grey and could not name a folder. Funnel Sans. Muted colours on graphite, easy to look at in the evening. Dark unless someone picks light, or the same as the computer |
| Language | Rust throughout, with GPUI for the window |
| "Look first" items | Held for 7 days, then removed |
| Rules | Part of the code, and updated only with a release. They need evidence, not a name alone. New rules only report until turned on |
| First version includes | Command line tool, project sleep and restore, cleanup hook for coding agents, "What ate my disk?", "Make room" and a space goal |
| AI chat histories | Size is shown. They are never cleaned |
| Price and licence | The app is free and fully open source, under the MIT licence |
| App icon | "The one that leaves": three blocks stay, one waves goodbye. |
| Watching | Checks every hour, listens to the system, and offers a one-click cleanup of the safest items (section 8) |

## 2. What testing changed

Measured on one developer's Mac, read-only apart from throwaway test projects.

| Finding | Effect on the plan |
|---|---|
| Dozens of coding-agent worktrees used tens of gigabytes, and more than a third held uncommitted or unpushed work | Worktrees move to Phase 2, ahead of most stacks |
| Some worktrees that looked finished still contained ignored local files, such as `.env` | "Merged and committed" is not a safe test. See rule 9 in section 4 |
| `git worktree remove`, without `--force`, silently deletes an ignored `.env` | Byebytes must check ignored files itself. Git will not warn |
| Cargo can be set to build every project into one shared folder | Looking for `target` beside `Cargo.toml` is not enough. Rules must read tool settings |
| `du` reported 40 MB for one 20 MB file plus a hard link and an APFS clone | Folder sizes overstate what cleaning frees. See section 6 |
| macOS's own change log listed everything that changed in the last hour in 0.85 seconds. Walking one folder of projects took 15 seconds | Hourly checks read the change log, not the disk |
| The same log for the last 24 hours had over 325,000 entries and was not finished after 20 seconds | After a long gap, do one normal scan instead |
| A GPUI tray app on Linux keeps about 80 MB after its window closes ([gpui #375](https://github.com/zed-industries/gpui/issues/375), still open) | The background part must not load GPUI |

## 3. How it is put together

Three programs share one engine and one history file:

```
byebytes-app (window, GPUI) ──┐
                              ├── starts ──► byebytes ──► engine ──► disk
byebytes-agent (tray, timer) ─┘                             └──► history.db (SQLite)
```

- **Only `byebytes` removes anything.** If the window or the agent crashes or is closed, a cleanup finishes or stops cleanly.
- **The window and the agent are clients.** They read the history file and start `byebytes`. They never delete anything.
- **Only one cleanup runs at a time,** because the engine holds a lock while it works. The command line works on servers and machines with no graphics.
- **The agent stays small.** A scan needs a lot of memory, and all of it is given back when that program ends.

| Crate | Job |
|---|---|
| `bb-rules` | Reads, checks and matches rules |
| `bb-scan` | Walks disks in parallel, measures sizes, collects evidence |
| `bb-engine` | Builds the plan, applies Keep, runs removal, holds and restores |
| `bb-platform` | Everything specific to one OS: files in use, power and idle state, free space |
| `bb-store` | SQLite history, settings, journal and format changes |
| `byebytes`, `byebytes-agent`, `byebytes-app` | The three programs |

### Folders

The app is one repo. The landing page has its own.

```
byebytes/
├── apps/        desktop (window), agent, cli
├── crates/      bb-rules, bb-scan, bb-engine, bb-platform, bb-store
├── rules/       cleaning rules and their test folders, open source
├── assets/      the icons the app needs to build
├── packaging/   installers and signing for each system
├── spikes/      small tests from Phase 0, removed once they have done their job
└── docs/
```

**Main libraries** (current versions checked today): `gpui` 0.3.0, `rusqlite` 0.44, `tray-icon` 0.29 on macOS and Windows, `ksni` 0.4 on Linux, where it uses 4 MB instead of 79. The few controls the window needs are its own, so that each one works with the keyboard and a screen reader.

## 4. Safety rules

These are enforced in the engine, below the window and the command line, and each has its own tests.

1. **A name is never enough.** Every rule needs at least two independent pieces of evidence, such as a marker file beside it and Git ignoring it.
2. **Some places are off limits in code.** `.git`, `.ssh`, keychains, cloud-sync folders, home and disk roots, and database volumes cannot be matched by any rule, including ours.
3. **Rules cannot run commands.** A rule can only name an action already built into the app, such as "prune the Docker build cache".
4. **Keep always wins.** It is checked when the plan is made and again just before each removal.
5. **Everything is re-checked at the last moment:** same folder, same evidence, not in use, not kept. Anything that changed is skipped and reported.
6. **Links are never followed,** and removal never crosses onto another disk.
7. **In use means skipped.** Open files, tool lock files and running builds, editors and agents all count.
8. **Written down first.** Each removal is recorded before it starts, so a power cut or crash leaves a clear state to resume from.
9. **A worktree is finished only if all of these are true:**
   - nothing is uncommitted or untracked
   - its commits are on a remote, merged, or still on a local branch. A detached HEAD does not count, because its commits can be lost
   - every ignored file is explained by a cleaning rule. An unexplained one, such as `.env`, means it still holds work
   - no agent, editor or terminal is using it
10. **Never as root.** If something needs that, Byebytes says so and leaves it. On Windows, where many developers work as administrator, it runs but never asks for more rights.
11. **When unsure, report.** A failed check never falls through to removal.

### The 7-day hold
Held items move to a holding folder on the same disk, which is instant. Git is told where each worktree went and asked to lock it, so it still knows them and restoring works.

Holding does not free space until it ends, so the app says "frees 12 GB on 5 January" and never counts it as free today. "Remove now" is always available. Items a tool manages itself, such as Ollama models, cannot be held; the app says that before you confirm.

## 5. Rules

Rules live in [`rules/`](rules) and are built into the program. They change only with a release, so what runs on a computer is exactly what was reviewed and tested here. The app never downloads rules.

```toml
[[rule]]
id = "rust-target"
name = "Rust target folders"
group = "rebuild"
folder = ["target"]
beside = ["Cargo.toml"]
contains = ["CACHEDIR.TAG", ".rustc_info.json"]
git_ignored = true
restore = "cargo build"            # shown to people, never run
```

- **Matching:** exact names, and `*` for any characters. There is no regex, so no pattern can hang a scan.
- **Checked when built and tested:** a rule without two kinds of evidence, or one that names a protected folder, is refused.
- **New or widened rules wait** after an update, until you allow them. Schedules, notifications and `clean --yes` leave out what they find. An update never starts cleaning something new by itself.
- **Fixing a bad rule means a new release,** so releases have to be quick to make and easy to install.
- **Every rule ships with test folders.** Each piece of evidence is taken away in turn, and the match must stop. Known look-alikes must never match.

## 6. Telling the truth about space

The number on the button must match what the disk gains.

| Cause | What Byebytes does |
|---|---|
| Hard links (pnpm, uv) | Counts a file only when every link to it is being removed |
| Copy-on-write clones (APFS, Btrfs, XFS, ReFS) | Uses private size where the OS reports it, otherwise says "up to" |
| Docker and WSL disks on Windows | Pruning frees space inside the virtual disk but does not shrink the file. The app says so and guides you through compacting. It will not turn on WSL sparse mode, which has reports of corruption |
| Time Machine and other snapshots | Explains when a snapshot is still holding the space |

After each cleanup the app compares free space before and after, and stores both the estimate and the real figure.

## 7. History and stats

One SQLite file on your computer. The agent is the only writer.

| Table | Holds |
|---|---|
| `scans`, `items` | What each scan found, with size, evidence and last use |
| `cleanups`, `removals` | Each run, and one row for every folder removed: kind, path, bytes, files, time, reason |
| `holds` | What is on hold, where from, and when it ends |
| `keeps`, `kinds` | Your Keep list, and Clean, Ask or Never for each kind |
| `alerts` | Each notification, what it offered and what you chose |
| `disk_samples` | Free space over time, for the chart and the "full by" date |
| `rule_state`, `schedules` | Which rules are on, and when cleanups run |

The "Ask the database" box opens the file read-only with a time limit, so no query can damage your history. Nothing is uploaded. Crash reports are off unless you turn them on, and have paths removed.

## 8. Watching and quick cleanup

### What runs, and when

| Check | When | Cost |
|---|---|---|
| Free space | Every minute, and at once if macOS sends a warning | Too small to measure |
| Full scan | Every hour when plugged in, once a day on battery, and never more than 1% of the time | About 40 seconds for 4 million files, at the lowest priority |

Checks wait while a build is running or low-power mode is on. A missed check runs once, later.

### System signals

| Signal | What Byebytes does |
|---|---|
| Disk is low | Offers a quick cleanup. The one-minute check finds this on every system. macOS also sends an early warning of its own, but testing showed it cannot be relied on for the lowest levels |
| Woke up, went idle, or plugged in | Runs whatever was missed |
| A disk was connected or removed | Adds it, or leaves its folders alone |
| Low power, full screen or screen sharing | Stays quiet |
| Xcode or another toolchain was updated | Lists the versions it replaced, for you to look at |

### When it notifies you

| Reason | Default | Example |
|---|---|---|
| Space is low | Under 10% or 25 GB free, whichever is less | "18 GB left. 31 GB can go, and all of it rebuilds itself." |
| It has built up | 10 GB or more of the safest items | "31 GB of old build files can go." |
| Space is dropping fast | 20 GB lost in an hour | "You lost 24 GB in the last hour. Most of it is in relay/target." |

The buttons are **Clean 31 GB** and **Look inside**. At most one notification a day, unless space is low, and "it has built up" at most once a week. With a schedule that one is off, because it cleans by itself. If you dismiss "it has built up" twice, it waits until there is twice as much. Every limit can be changed or turned off.

### What counts as highest confidence
One click means no review, so all of these must be true:

1. It is in the **Rebuild** group. Nothing that needs a download, nothing from "Look first", and never a worktree.
2. Every piece of evidence in its rule passed.
3. The project has not been touched for 14 days, and nothing has it open.
4. The tool that rebuilds it is installed.
5. It did not come back within 7 days of the last cleanup. If it did, you are still using it.

The Clean button covers only what the notification counted. Everything is checked again first, so it can remove less than it said, but never something new. It expires after 24 hours.

### Does this make an SSD last longer?
Partly. With more free space, a drive [moves less data around internally](https://arxiv.org/pdf/1706.08642), which means less wear. But rebuilding 30 GB you just deleted writes 30 GB again. That is why points 3 and 5 exist, and why Byebytes cleans what is idle rather than everything it can.

There is no good measured figure for how much longer a drive lasts, so the app will not promise one. It can say that free space gives the drive room to work, and Stats can show how much your computer writes each day.

### Built on the hourly checks

| Feature | The pain it solves |
|---|---|
| **What ate my disk?** A day-by-day list of what grew, by project and tool | "I had 80 GB yesterday. Where did it go?" |
| **Make room.** Ask for an amount, such as `byebytes need 40G`, and it frees just enough, safest and oldest first | An Xcode update that will not fit, or a build that dies with "No space left on device" |
| **Space goal.** "Always keep 100 GB free." It cleans the safest items only until the goal is met | You never have to think about it, and it avoids needless rebuilds |

### Needs proving in Phase 0
- **macOS** shows notification buttons only for a signed app, so tests need a development certificate.
- **Windows** has a change log too, but Microsoft's documentation says reading it needs administrator rights. The fallback is to watch folders while the agent runs, plus the daily scan.
- **Linux** has no change log for normal users, and some desktops do not show buttons. There, clicking the notification opens the window.

## 9. Phases

Each phase ends with something that runs, and does not close until its checks pass.

### Phase 0: Prove the risky parts
Small throwaway programs, to find problems before anything depends on them.

- 512 glowing blocks animating in GPUI
- Tray icon that opens the small panel, on all three systems
- Builds for x64 and ARM64 on all three systems
- GPUI on Linux with no graphics card
- Notification buttons and change logs on all three systems

**Done when:** the map holds 60 frames a second, the panel opens in under 300 ms, and each gap has a decided fallback.

**So far:** done on macOS and mostly on Linux. The window opens on Windows and Linux machines without a graphics card. Still to test: machines with one, and the notification buttons. See [the results](spikes/RESULTS.md).

### Phase 1: Scan, read-only
Scanner, rule engine, honest sizes, and `byebytes scan`. The code that deletes does not exist yet.

**Stacks:** Rust, Apple, Android and JVM, JavaScript, Python, Docker, Git worktrees.

**Done when:** people agree with every item it lists on their own computer, a full scan takes under a minute, and none of the look-alike folders match.

**So far:** the scanner and `byebytes scan` work, and every rule is tested on six systems. A scan covering 4.2 million files took 36 seconds. Docker was checked against real copies on Linux and Windows.

### Phase 2: Remove safely, worktrees first
Plan, Keep, last-moment checks, journal, 7-day hold, restore, and `byebytes clean`.

**Done when:** all of section 4 is tested, including being killed at every step of a removal, and real worktrees are sorted correctly before any are removed.

**So far:** the engine and the commands `clean`, `held`, `restore`, `drop`, `keep` and `history` work, and are killed at every step in tests. Simulators and Android emulators are shown but not removed, because Xcode and Android Studio keep their own lists of them. The Docker build cache is not removed yet either.

### Phase 3: Agent, watching and history
Background agent, start at login, daily, weekly and monthly runs, hourly checks, system signals, quick-cleanup notifications, "What ate my disk?", "Make room", space goal, tray, SQLite.

**Done when:** it idles under 25 MB of memory with no measurable CPU use, and a missed run (asleep or switched off) happens once, later, not several times. In a simulated month, notifications stay within their limits and the Clean button never removes anything the notification did not count.

**So far:** the agent, its schedule, the space goal, the notifications and the commands `schedule`, `need`, `grew` and `agent` work. It idles at 14 MB on macOS with no measurable processor use, and simulated months are part of the tests. Still to do: try the notifications and login start by hand on each system, and use the change logs instead of a full scan every hour.

### Phase 4: The app
Every designed screen in GPUI: Clean up, Look inside, Keep, Worktrees, Stats, Schedule, Rules, and the tray panel.

**Done when:** it matches the design in dark and light, works fully by keyboard and screen reader, opens in under half a second, and stays smooth listing 100,000 items.

**So far:** every page and the tray panel work, in dark and light. Cmd+K, or Ctrl+K, goes to any page, project or kind by typing. The long list can be sorted by project, to see all that one of them takes. Stats says when the disk will be full and which folders grew since yesterday, last week or last month, and has a few questions ready to ask the history. Tests use the window only through the keyboard and what a screen reader is told, including a real cleanup of made-up folders. On a Mac it opens in 0.15 seconds, or 1.8 with 100,000 folders in the list, and then draws a frame in under a millisecond. The map has a tile for each large folder, and can be used with the arrow keys and Space. On Linux the tray icon has a menu but no panel, because a program there can not say where its window goes. Still to do: a try by hand with VoiceOver, Narrator and Orca, and on Windows and Linux computers with a graphics card. Not built, though designed: unticking single parts of a folder, Docker in the window, and the keep options for uncommitted work and the newest versions.

### Phase 5: Extras and the remaining stacks
- **Sleep and restore:** strip a project to its source, then bring it back in one click. Restoring runs the project's own install scripts, so it asks the first time.
- **Agent hook:** `byebytes worktree done <path>`, for coding agents to call when they finish. It applies the same worktree test, so an agent cannot remove unsaved work.
- **The rest of the catalog:** Go, .NET, C and C++, Flutter, Ruby, PHP, Elixir, game engines and others.

**Done when:** every rule in the catalog has been checked against the real tool.

**So far:** projects sleep and wake, on the command line and in the window. Waking shows the commands and asks once per project, and again when they change. `byebytes worktree done` works. 110 rules cover the catalog, apart from the places it lists as left out. [`rules/real`](rules/real) makes a project with each real tool, removes what it left, and makes it again, on GitHub's machines for all three systems.

### Phase 6: Ship
Signing, installers, app updates, landing page, and a beta long enough for at least two weekly cleanups on real computers.

**Done when:** no beta tester has lost a file they wanted, and at least 99.9% of sessions are crash-free.

**So far:** the release workflow makes a `.dmg`, `.msi`, `.deb`, `.rpm` and `.AppImage`, and installs, opens and removes each one on GitHub's machines. The same goes for `install.sh`, which `curl -fsSL https://byebytes.app/install.sh | sh` runs. Alpha 3 was the first public release, on 29 December 2026. The workflow also writes the entries for Homebrew, winget and the Arch user repository, which are not submitted yet. Byebytes updates itself once a day, from a release whose list of files is signed, where the install command, the disk image or the Windows installer put it. Other copies are told. Still to do: sign the Windows files, and the beta.

## 10. Platforms and distribution

| | macOS | Windows | Linux |
|---|---|---|---|
| Processors | Apple silicon, Intel | x64, ARM64 | x64, ARM64 |
| Oldest version (to confirm in Phase 0) | 13 | 10 22H2 | Ubuntu 22.04 or similar |
| Runs in the background with | Login item | Per-user startup task | systemd user service, or autostart |
| Installers | DMG, Homebrew | MSI, winget | deb, rpm, AppImage, AUR |
| Signing | Developer ID and notarization | See below | Signed checksums |

- **No Mac App Store, Flatpak or Snap at first.** Their sandboxes block access to the folders Byebytes cleans.
- **macOS asks for Full Disk Access** for a few places, such as Docker's data. The app works without it and shows what it could not see.
- **Tray on Linux varies.** Stock GNOME hides tray icons without an extension, so everything in the panel is also in the window.
- **Windows signing:** [SignPath Foundation](https://signpath.org/terms) signs for free, but only if the whole project is open source, and it appears as the publisher. Microsoft's own service is listed at [$9.99 a month](https://azure.microsoft.com/en-us/products/artifact-signing), but sign-up for individuals [appears to be paused](https://learn.microsoft.com/en-us/answers/questions/5810735/cant-create-a-new-trusted-signing-individual-ident). That second point comes from a forum answer, so check it before relying on it.

## 11. "Flawless, never crashing"

No one can promise zero crashes. This is the standard:

- **Losing a wanted file is the one unacceptable bug.** Any such report stops all other work until a release without that rule is out.
- **Every push runs on six targets:** three systems, each on x64 and ARM64.
- **Random folder trees** with links, odd names, missing permissions and files changing mid-scan are thrown at the engine, with one check: nothing outside the plan is ever touched.
- **Killed on purpose** at every step of removal, hold and restore.
- **Malformed input:** rule files, settings and messages are fuzzed.
- **Errors are shown, not fatal.** One unreadable folder never stops a scan.

## 12. Main risks

| Risk | Plan |
|---|---|
| GPUI is pre-1.0 and changes between releases | Pin versions and keep all logic outside the window, so only `byebytes-app` is exposed |
| Linux without a usable graphics driver | The window still opens, and draws more slowly. The command line and agent work without the window |
| A tool changes where it keeps files | A new release, prompted by a weekly automated check against new tool releases |
| A bad rule reaches everyone | New rules only report, every rule is tested against look-alikes, and a fixed release goes out at once. Until people install it, the 7-day hold and Keep are what protect them |
| Paths such as `node_modules` exceed Windows' old length limit | Long-path handling from the first commit, with tests |

## 13. Design changes still to make

The plan needs a few things the canvas does not show yet:

- An **On hold** list, with restore and "remove now"
- A **new worktree state**: "Has local files that are not in Git"
- **Sleep and restore** for a project
- **AI chat histories**, shown with their size and no checkbox
- **What ate my disk?** in Stats, and the **space goal** on the Schedule screen
- The **quick-cleanup notification** on each system, and its limits on the Schedule screen
- App headings change from Funnel Display to **Funnel Sans**. In Display, the letter "b" has a spur that reads like a full stop before it

## 14. Not in the first version

Team reports, cleaning remote or CI machines, duplicate-file finding, uninstalling apps, general system cleaning, and phone apps.
