# Byebytes

Byebytes finds the build files, caches, simulators and old worktrees that fill a developer's disk, shows exactly what they are, and removes the ones that can be made again. It is being built for macOS, Windows and Linux, in Rust.

**Status: early.** The first technical tests are under way. There is nothing to install yet, and no code here deletes anything.

## How it will work

- **You see everything first.** Every folder on the list says why it is there and how to get it back.
- **You decide what stays.** Keep a folder, a project, a pattern or a whole kind of file, and it is never touched.
- **A name is never enough.** A folder called `target` is only cleaned if it really is Cargo's.
- **It runs quietly.** Daily, weekly or monthly, with a small background program and no account.

## Read more

- [Build plan](PLAN.md): how it is put together, the safety rules, and the order of work
- [Rules catalog](docs/rules-catalog.md): what it will clean for each language and tool, and the trap to avoid in each
- [Phase 0 tests](spikes/README.md): the small programs that check the risky parts

## Licence

[MIT](LICENSE)
