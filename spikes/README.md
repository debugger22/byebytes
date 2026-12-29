# Phase 0 tests

Small throwaway programs that answer the risky questions in [PLAN.md](../PLAN.md) before anything depends on them. None of this code goes into the app, and none of it deletes files.

| Program | Question |
|---|---|
| `map` | Can GPUI animate 512 glowing blocks smoothly, and how fast does a small panel open? |
| `agent` | How much memory does a tray icon use without GPUI, and how long from click to panel? |
| `signals` | Which low-space signals does macOS send, and at what point? |
| `notify` | Can a small program without GPUI show a macOS notification with buttons? |

```
cargo run --release -p spike-map            # the block map, for 8 seconds
SPIKE_MODE=panel cargo run --release -p spike-map   # time to open the tray panel
spikes/notify/run.sh send                  # a notification with two buttons (macOS asks you to allow it)
```
