# Phase 0 results

Measured on an Apple silicon Mac with macOS 26.7 and a 60 Hz display, 29 December 2026.

| Question | Target | Result |
|---|---|---|
| Can GPUI animate 512 glowing blocks? | 60 frames a second | **Pass.** 60, with no slow frames in 7 seconds. Under 5% of one core, 61 MB of memory |
| How fast does the panel open after a click? | Under 300 ms | **Pass, with a catch.** 96 to 121 ms. The first launch of a new build took 434 and 855 ms, while macOS checks it |
| How much memory does the tray program use without GPUI? | Under 25 MB | **Pass.** 13 MB footprint, almost no processor time |
| Does macOS warn about low space? | At three levels | **Partly.** It warned at about 9% free and again when space came back. The two lower levels never arrived, even on a full test disk |

## What this changes

- The tray program should open the panel once, hidden, after each install or update, so the slow first launch is never seen.
- Reading free space once a minute is the main check on every system. The macOS signal is a bonus.
- GPUI limits unfocused windows to 30 frames a second by default. That is right for the app, and good to know when measuring.
- GPUI 0.3 needs Rust 1.100. The `runtime_shaders` option avoids needing Apple's separate Metal compiler.
