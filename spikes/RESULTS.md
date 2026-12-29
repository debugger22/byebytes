# Phase 0 results

29 December 2026.

## macOS

Measured on an Apple silicon Mac with macOS 26.7 and a 60 Hz display.

| Question | Target | Result |
|---|---|---|
| Can GPUI animate 512 glowing blocks? | 60 frames a second | **Pass.** 60, with no slow frames in 7 seconds. Under 5% of one core, 61 MB of memory |
| How fast does the panel open after a click? | Under 300 ms | **Pass, with a catch.** Usually 96 to 121 ms. The first launch of a new build, or one not used for a few minutes, took 434 to 1,258 ms |
| How much memory does the tray program use without GPUI? | Under 25 MB | **Pass.** 13 MB footprint, almost no processor time |
| Does macOS warn about low space? | At three levels | **Partly.** It warned at about 9% free and again when space came back. The two lower levels never arrived, even on a full test disk |
| Can a small program without GPUI use notifications? | Yes | **Not settled.** An app without a certificate was refused at first, then macOS showed something late, and the permission now reads "denied". It needs a test with a certificate, and the buttons still have to be clicked |

Outside an app bundle, asking macOS about notifications crashes the program at once.

## Linux

Ubuntu 22.04 on ARM64, in a container with a virtual display and no graphics card.

| Question | Target | Result |
|---|---|---|
| Does GPUI open a window with no graphics card? | Yes | **Pass.** It draws with the processor instead, and reports that it is doing so |
| Is the block map smooth there? | 60 frames a second | **Fail.** 4 to 26 frames a second, using almost five cores |
| How fast does the panel open? | Under 300 ms | **Just passes.** 289 to 300 ms |
| How much memory does the tray program use? | Under 25 MB | **Pass with `ksni`:** 4 MB. `tray-icon` loads GTK and used 79 MB |
| What if the desktop has no tray? | Carries on | **Pass.** It says so and keeps running |

## Real machines on GitHub

None of these have a graphics card, so the frame rates are for drawing with the processor alone.

| System | Panel opens in | Block map |
|---|---|---|
| Windows x64 | 37 ms | 36 frames a second |
| Windows ARM64 | 54 ms | 31 frames a second |
| Linux x64 | 215 ms | 9 frames a second |
| Linux ARM64 | 917 ms | 7 frames a second |
| macOS x64 | 2,633 ms, first launch on a virtual Mac | 30 frames a second |

GPUI builds and runs on all of them. Still to test: Windows and Linux with a real graphics card, and by a person.

On Windows, GPUI reports `software only: false` for "Microsoft Basic Render Driver", which is software. The app has to check for that name.

## What this changes

- The panel needs to stay ready in the background, or be warmed up now and then, so the slow launch is never seen.
- With no graphics card, the app shows a still map with no glow.
- On Linux the tray uses `ksni`, not `tray-icon`.
- The command line tool never calls the notification system. Only the signed app does.
- Reading free space once a minute is the main check on every system. The macOS signal is a bonus.
- GPUI limits unfocused windows to 30 frames a second by default. That is right for the app, and good to know when measuring.
- GPUI 0.3 needs Rust 1.100. The `runtime_shaders` option avoids needing Apple's separate Metal compiler.
