//! Real worktrees in every state. Only one with nothing to lose may count as finished.
#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

use bb_rules::RuleSet;
use bb_scan::{Progress, Reason, Scanner, Worktree, real_path};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

fn git(folder: &Path, args: &[&str]) {
    let who = [
        "-c",
        "user.name=t",
        "-c",
        "user.email=t@example.com",
        "-c",
        "commit.gpgsign=false",
        "-c",
        "maintenance.auto=false",
        "-c",
        "core.autocrlf=false",
        "-c",
        "protocol.file.allow=always",
    ];
    let out = Command::new("git").arg("-C").arg(folder).args(who).args(args).output().unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
}

struct Setup {
    _temp: tempfile::TempDir,
    base: PathBuf,
    main: PathBuf,
}

impl Setup {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let base = real_path(temp.path()).unwrap();
        let main = base.join("code/app");
        fs::create_dir_all(&main).unwrap();
        fs::create_dir_all(base.join("home")).unwrap();
        git(&main, &["init", "-q", "-b", "main"]);
        fs::write(main.join("Cargo.toml"), "x").unwrap();
        fs::write(main.join("file"), "one\n").unwrap();
        fs::write(main.join(".gitignore"), "target/\n.env*\nnotes/\n*.pyc\n").unwrap();
        git(&main, &["add", "."]);
        git(&main, &["commit", "-qm", "first"]);
        fs::write(main.join(".env"), "SECRET=1").unwrap();
        Self { _temp: temp, base, main }
    }

    /// A worktree on its own branch, outside the folder that is scanned.
    fn tree(&self, name: &str) -> PathBuf {
        let path = self.base.join("trees").join(name);
        git(&self.main, &["worktree", "add", "-q", "-b", name, path.to_str().unwrap()]);
        path
    }

    fn scan(&self) -> Vec<Worktree> {
        let rules = RuleSet::built_in().unwrap();
        Scanner::new(&rules, &self.base.join("home"), "linux", &|_| None).without_docker().scan(&[self.base.join("code")], &Progress::default()).worktrees
    }
}

fn find<'a>(all: &'a [Worktree], name: &str) -> &'a Worktree {
    all.iter().find(|w| w.path.ends_with(name)).unwrap_or_else(|| panic!("{name} not found"))
}

fn expect(tree: &Worktree, reasons: &[Reason]) {
    let sort = |v: &[Reason]| {
        let mut v: Vec<_> = v.iter().map(|r| format!("{r:?}")).collect();
        v.sort();
        v
    };
    assert_eq!(sort(&tree.reasons), sort(reasons), "{tree:?}");
    assert_eq!(tree.finished, reasons.is_empty() && !tree.missing);
}

#[test]
fn only_trees_with_nothing_to_lose_are_finished() {
    let s = Setup::new();

    s.tree("clean");
    let t = s.tree("built");
    fs::create_dir(t.join("target")).unwrap();
    fs::write(t.join("target/CACHEDIR.TAG"), "x").unwrap();
    fs::write(t.join("x.pyc"), "x").unwrap();
    fs::copy(s.main.join(".env"), t.join(".env")).unwrap();

    fs::write(s.tree("changed").join("file"), "two\n").unwrap();
    fs::write(s.tree("new-file").join("idea.md"), "x").unwrap();
    fs::write(s.tree("own-env").join(".env"), "SECRET=2").unwrap();
    let t = s.tree("own-notes");
    fs::create_dir(t.join("notes")).unwrap();
    fs::write(t.join("notes/a"), "x").unwrap();
    // A folder called target that is not a build folder.
    let t = s.tree("odd-target");
    fs::create_dir(t.join("target")).unwrap();
    fs::write(t.join("target/thesis.pdf"), "x").unwrap();

    let t = s.tree("hidden");
    git(&t, &["update-index", "--assume-unchanged", "file"]);
    fs::write(t.join("file"), "two\n").unwrap();

    s.tree("locked");
    git(&s.main, &["worktree", "lock", s.base.join("trees/locked").to_str().unwrap()]);

    let t = s.tree("detached-safe");
    git(&t, &["checkout", "-q", "--detach"]);
    let t = s.tree("detached-lost");
    git(&t, &["checkout", "-q", "--detach"]);
    fs::write(t.join("file"), "three\n").unwrap();
    git(&t, &["commit", "-qam", "only here"]);

    let t = s.tree("merging");
    let own = fs::read_to_string(t.join(".git")).unwrap();
    fs::write(Path::new(own.strip_prefix("gitdir: ").unwrap().trim()).join("MERGE_HEAD"), "x").unwrap();

    fs::remove_dir_all(s.tree("gone")).unwrap();
    // Something else now sits where the worktree was.
    let t = s.tree("replaced");
    fs::remove_dir_all(&t).unwrap();
    fs::create_dir(&t).unwrap();
    fs::write(t.join("work"), "x").unwrap();

    let all = s.scan();
    assert_eq!(all.len(), 14);
    expect(find(&all, "clean"), &[]);
    expect(find(&all, "built"), &[]);
    expect(find(&all, "changed"), &[Reason::Changes]);
    expect(find(&all, "new-file"), &[Reason::NewFiles]);
    expect(find(&all, "own-env"), &[Reason::IgnoredFiles]);
    expect(find(&all, "own-notes"), &[Reason::IgnoredFiles]);
    expect(find(&all, "odd-target"), &[Reason::IgnoredFiles]);
    expect(find(&all, "hidden"), &[Reason::HiddenChanges]);
    expect(find(&all, "locked"), &[Reason::Locked]);
    expect(find(&all, "detached-safe"), &[]);
    expect(find(&all, "detached-lost"), &[Reason::CommitsOnlyHere]);
    expect(find(&all, "gone"), &[]);
    assert!(find(&all, "gone").missing);
    assert!(!find(&all, "replaced").finished);
    assert_eq!(find(&all, "own-env").examples, [".env"]);
    let merging = find(&all, "merging");
    assert!(!merging.finished && merging.reasons.contains(&Reason::Unfinished), "{merging:?}");
}

#[cfg(unix)]
#[test]
fn a_tree_someone_is_working_in_is_not_finished() {
    let s = Setup::new();
    let t = s.tree("open");
    let mut shell = Command::new("sleep").arg("60").current_dir(&t).spawn().unwrap();
    let all = s.scan();
    shell.kill().unwrap();
    shell.wait().unwrap();
    assert_eq!(find(&all, "open").reasons, [Reason::InUse]);
}

/// A repo's own settings can name programs for Git to start. Looking must never start them.
#[cfg(unix)]
#[test]
fn looking_changes_nothing_and_starts_nothing() {
    use std::os::unix::fs::PermissionsExt;
    let s = Setup::new();
    let t = s.tree("trap");
    let trap = s.base.join("trap.sh");
    fs::write(&trap, format!("#!/bin/sh\ntouch '{}'\n", s.base.join("sprung").display())).unwrap();
    fs::set_permissions(&trap, fs::Permissions::from_mode(0o755)).unwrap();
    git(&s.main, &["config", "core.fsmonitor", trap.to_str().unwrap()]);
    let index = |p: &Path| fs::read(p).unwrap();
    let own = PathBuf::from(fs::read_to_string(t.join(".git")).unwrap().strip_prefix("gitdir: ").unwrap().trim());
    let _ = fs::remove_file(s.base.join("sprung"));
    let before = (index(&s.main.join(".git/index")), index(&own.join("index")));
    let modified = fs::metadata(own.join("index")).unwrap().modified().unwrap();
    s.scan();
    assert!(!s.base.join("sprung").exists());
    assert_eq!(before, (index(&s.main.join(".git/index")), index(&own.join("index"))));
    assert_eq!(modified, fs::metadata(own.join("index")).unwrap().modified().unwrap());
}

#[cfg(unix)]
fn trap(s: &Setup) -> String {
    use std::os::unix::fs::PermissionsExt;
    let trap = s.base.join("trap.sh");
    fs::write(&trap, format!("#!/bin/sh\ntouch '{}'\ncat\n", s.base.join("sprung").display())).unwrap();
    fs::set_permissions(&trap, fs::Permissions::from_mode(0o755)).unwrap();
    trap.to_str().unwrap().to_owned()
}

/// To see whether a file changed, Git runs the filter its repo names for it. A repo can come from
/// anywhere, so one that names a filter is not asked, and counts as not finished.
#[cfg(unix)]
#[test]
fn a_filter_of_the_repo_is_never_run() {
    use std::os::unix::fs::PermissionsExt;
    let s = Setup::new();
    let t = s.tree("filtered");
    s.tree("beside");
    let trap = trap(&s);
    git(&s.main, &["config", "filter.trap.clean", &trap]);
    git(&s.main, &["config", "filter.trap.process", &trap]);
    fs::write(t.join(".gitattributes"), "* filter=trap\n").unwrap();
    fs::write(t.join("file"), "two\n").unwrap();
    // A hook is a program of the repo too.
    for hook in ["post-index-change", "reference-transaction", "post-checkout"] {
        let path = s.main.join(".git/hooks").join(hook);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::copy(&trap, &path).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    }
    let all = s.scan();
    assert!(!s.base.join("sprung").exists(), "the scan started a program that the repo names");
    expect(find(&all, "filtered"), &[Reason::Unsure]);
    // The settings are the repo's, so they count for every worktree of it.
    expect(find(&all, "beside"), &[Reason::Unsure]);
}

/// Status goes into submodules, and each has settings of its own. So a worktree with one is not asked.
#[cfg(unix)]
#[test]
fn a_repo_inside_a_worktree_is_never_asked() {
    let s = Setup::new();
    let t = s.tree("nested");
    let inner = t.join("inner");
    fs::create_dir(&inner).unwrap();
    git(&inner, &["init", "-q", "-b", "main"]);
    fs::write(inner.join("file"), "one\n").unwrap();
    git(&inner, &["add", "."]);
    git(&inner, &["commit", "-qm", "first"]);
    git(&t, &["add", "inner"]);
    git(&t, &["commit", "-qm", "with a repo inside"]);
    git(&inner, &["config", "filter.trap.clean", &trap(&s)]);
    fs::write(inner.join(".gitattributes"), "* filter=trap\n").unwrap();
    fs::write(inner.join("file"), "two\n").unwrap();
    let all = s.scan();
    assert!(!s.base.join("sprung").exists(), "the scan started a program that a repo inside names");
    expect(find(&all, "nested"), &[Reason::Submodules]);
}

/// A submodule that nobody fetched is an empty folder. Nothing is in it to lose, and status starts
/// nothing there. With a file in it, status would not show that file, so the worktree stays.
#[test]
fn a_submodule_that_was_never_fetched_holds_nothing() {
    let s = Setup::new();
    let t = s.tree("with-link");
    git(&t, &["update-index", "--add", "--cacheinfo", "160000,1111111111111111111111111111111111111111,vendor/lib"]);
    git(&t, &["commit", "-qm", "a submodule"]);
    git(&s.main, &["merge", "-q", "with-link"]);
    // Git makes this folder in every checkout.
    fs::create_dir_all(t.join("vendor/lib")).unwrap();
    expect(find(&s.scan(), "with-link"), &[]);
    fs::write(t.join("vendor/lib/notes.txt"), "mine\n").unwrap();
    expect(find(&s.scan(), "with-link"), &[Reason::Submodules]);
}
