# Rules

Each file describes what one stack leaves behind and how to be sure of it. A rule is data, and removing something never runs anything.

```toml
[[rule]]
id = "rust-target"                 # short and permanent
name = "Rust target folders"       # what people see
group = "rebuild"                  # rebuild, download, look or report
folder = ["target"]                # folder names inside projects, or use `at` for fixed places
beside = ["Cargo.toml"]            # evidence: one of these sits beside it
contains = ["CACHEDIR.TAG"]        # evidence: one of these is inside it
git_ignored = true                 # evidence: Git ignores it and tracks nothing in it
restore = "cargo build"            # shown to people, never run
```

- **At least two kinds of evidence.** A folder's name does not count. The app refuses a rule without them.
- **All evidence that can be checked must pass.**
- **`without_git`** says what happens when Git has no opinion about the folder: there is no repo, or it ignores the whole project, as with a package someone downloaded into `tools/`. By default the item moves to "look". Write `"sure"` only if nothing but the tool itself, on this computer, leaves what `contains` asks for. Write `"no"` if the other evidence would fit any folder, as with `dist`.
- **`pinned_by`** lists lockfiles. Without one, versions could change, so the item moves to "look".
- **`options_in`** lists files that hold the options a build was made with. Without one beside it, removing the folder would lose them, so the item moves to "look".
- **`look_if`** lists things inside that someone may want to keep, such as a release build. Finding one also moves the item to "look".
- **`made_by`** names programs that make it again. A "rebuild" item is offered in one click only if one of them is installed.
- **`wake`** says how a person who wakes a sleeping project gets it back: the lockfile to look for, and the package manager to run. Only names on a short list in the code can be used, no shell reads them, and people see them first.
- **`tool_only`** is for things whose own tool keeps a list of them, such as simulators. Byebytes shows them and never moves them itself.
- **A rule that is new, or goes further than it did, waits after an update** until its user allows it. The app works that out by itself, by comparing with what the rule could reach before. Making a rule stricter does not make it wait.
- **`report`** means the size is shown and nothing is ever removed.

## Tests

Every rule needs a case in [`tests/`](tests) that it must find, listing only the files it needs. The tests then take each file away in turn, stop Git ignoring the folder, and track a file in it, and expect the match to stop every time. Add a look-alike case for any trap you know of. `cargo test` fails if a rule has no case.

A made-up case only shows that a rule does what you meant. [`real/`](real) checks that you meant the right thing: it makes a project with the real tool, lets Byebytes remove what the tool left, and lets the tool make it again. Add a `tool_` and a `left_` function for a new rule. GitHub runs them once a week, and whenever a rule changes. A rule nobody could check this way belongs in the group "report".
