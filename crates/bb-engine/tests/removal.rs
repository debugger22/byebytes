//! Removing, holding and restoring, on throwaway folders only. The engine is told to refuse
//! anything outside the test's own temporary folder.
#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

use bb_engine::{
    Choice, Engine, Error, Outcome, Plan,
    bb_store::{Keep, Until},
};
use bb_rules::RuleSet;
use bb_scan::{Progress, Report, Scanner, real_path};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, SystemTime},
};

struct Setup {
    _temp: tempfile::TempDir,
    base: PathBuf,
    rules: RuleSet,
}

fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

/// Make every file look old, because things that changed in the last minute are left alone.
fn age(folder: &Path, days: u64) {
    let then = SystemTime::now() - Duration::from_secs(days * 86400);
    for entry in fs::read_dir(folder).unwrap().flatten() {
        let kind = entry.file_type().unwrap();
        if kind.is_dir() {
            age(&entry.path(), days);
        } else if kind.is_file() {
            // Git makes some of its own files read-only. Their age does not matter.
            if let Ok(file) = fs::OpenOptions::new().append(true).open(entry.path()) {
                file.set_modified(then).unwrap();
            }
        }
    }
}

fn git(folder: &Path, args: &[&str]) -> String {
    let who =
        ["-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false", "-c", "maintenance.auto=false", "-c", "core.autocrlf=false"];
    let out = Command::new("git").arg("-C").arg(folder).args(who).args(args).output().unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8(out.stdout).unwrap()
}

/// Everything in a folder: links as links, files with their contents.
fn snapshot(folder: &Path, skip: &[PathBuf]) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut all = BTreeMap::new();
    let mut todo = vec![folder.to_owned()];
    while let Some(next) = todo.pop() {
        for entry in fs::read_dir(&next).unwrap().flatten() {
            let path = entry.path();
            if skip.contains(&path) {
                continue;
            }
            let kind = entry.file_type().unwrap();
            let what = if kind.is_symlink() {
                fs::read_link(&path).unwrap().to_string_lossy().into_owned().into_bytes()
            } else if kind.is_dir() {
                todo.push(path.clone());
                b"folder".to_vec()
            } else {
                fs::read(&path).unwrap()
            };
            all.insert(path, what);
        }
    }
    all
}

impl Setup {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let base = real_path(temp.path()).unwrap();
        fs::create_dir_all(base.join("home")).unwrap();
        fs::create_dir_all(base.join("code")).unwrap();
        Self { _temp: temp, base, rules: RuleSet::built_in().unwrap() }
    }

    fn code(&self, path: &str) -> PathBuf {
        self.base.join("code").join(path)
    }

    /// A Rust project in Git, with a build folder.
    fn project(&self, name: &str) -> PathBuf {
        let app = self.code(name);
        write(&app.join("Cargo.toml"), "[package]");
        write(&app.join("src/main.rs"), "fn main() {}");
        write(&app.join(".gitignore"), "target/\n");
        git(&app, &["init", "-q", "-b", "main"]);
        git(&app, &["add", "."]);
        git(&app, &["commit", "-qm", "first"]);
        self.build(&app);
        app
    }

    fn build(&self, app: &Path) {
        write(&app.join("target/CACHEDIR.TAG"), "Signature: 8a477f597d28d172789f06886806bc55");
        write(&app.join("target/debug/app"), "a program");
        age(&app.join("target"), 5);
    }

    fn engine(&self) -> Engine {
        Engine::open(&self.base.join("data"), &self.base.join("home"), Some(self.base.clone())).unwrap()
    }

    fn with_scanner<T>(&self, work: impl FnOnce(&Scanner<'_>) -> T) -> T {
        work(&Scanner::new(&self.rules, &self.base.join("home"), bb_platform::SYSTEM, &|_| None).without_docker())
    }

    fn scan(&self) -> Report {
        self.with_scanner(|s| s.scan(&[self.base.join("code")], &Progress::default()))
    }

    fn choice(&self) -> Choice {
        Choice { inside: vec![self.base.clone()], downloads: true, ..Choice::default() }
    }

    fn plan(&self, engine: &Engine, choice: &Choice) -> Plan {
        let report = self.scan();
        self.with_scanner(|s| engine.plan(&report, choice, s)).unwrap()
    }

    fn run(&self, engine: &mut Engine, plan: &Plan) -> Vec<(PathBuf, Outcome)> {
        let mut told = vec![];
        self.with_scanner(|s| engine.run(plan, s, |p, o| told.push((p.target.path().to_owned(), o.clone())))).unwrap();
        told
    }

    fn clean(&self, engine: &mut Engine, choice: &Choice) -> Vec<(PathBuf, Outcome)> {
        let plan = self.plan(engine, choice);
        self.run(engine, &plan)
    }

    fn holding_is_empty(&self) -> bool {
        let folder = self.base.join("data/.byebytes-held");
        !folder.exists() || fs::read_dir(folder).unwrap().next().is_none()
    }
}

fn skipped(outcome: &Outcome) -> &str {
    match outcome {
        Outcome::Skipped { reason } => reason,
        other => panic!("not skipped: {other:?}"),
    }
}

#[test]
fn build_files_go_and_nothing_else_does() {
    let s = Setup::new();
    let app = s.project("app");
    let before = snapshot(&s.base.join("code"), &[app.join("target")]);
    let mut engine = s.engine();
    let done = s.clean(&mut engine, &s.choice());
    assert_eq!(done.len(), 1);
    assert!(matches!(&done[0], (path, Outcome::Removed { frees }) if *path == app.join("target") && *frees > 0), "{done:?}");
    assert_eq!(snapshot(&s.base.join("code"), &[]), before);
    assert!(s.holding_is_empty());
    assert_eq!(engine.store().totals().unwrap().removed, 1);
    assert!(s.clean(&mut engine, &s.choice()).is_empty());
}

#[test]
fn what_was_held_comes_back_the_same() {
    let s = Setup::new();
    let app = s.project("app");
    let before = snapshot(&s.base.join("code"), &[]);
    let mut engine = s.engine();
    let done = s.clean(&mut engine, &Choice { hold_all: true, ..s.choice() });
    let Outcome::Held { id, .. } = done[0].1 else { panic!("{done:?}") };
    assert!(!app.join("target").exists());
    assert_eq!(engine.held().unwrap().len(), 1);
    assert!(engine.expired().unwrap().is_empty());

    // Something new is in its place, so it must not be replaced.
    write(&app.join("target/new"), "new");
    assert!(matches!(engine.restore(id), Err(Error::Refused(_))));
    assert_eq!(fs::read_to_string(app.join("target/new")).unwrap(), "new");
    fs::remove_dir_all(app.join("target")).unwrap();

    assert_eq!(engine.restore(id).unwrap(), app.join("target"));
    assert_eq!(snapshot(&s.base.join("code"), &[]), before);
    assert!(s.holding_is_empty());
    assert!(matches!(engine.restore(id), Err(Error::Refused(_))));
    assert!(matches!(engine.remove_held(id), Err(Error::Refused(_))));
}

#[test]
fn a_hold_ends_unless_it_is_kept() {
    let s = Setup::new();
    let app = s.project("app");
    let mut engine = s.engine();
    let done = s.clean(&mut engine, &Choice { hold_all: true, hold_days: 0, ..s.choice() });
    let Outcome::Held { id, .. } = done[0].1 else { panic!("{done:?}") };
    assert_eq!(engine.expired().unwrap().len(), 1);
    let keep = Keep::Path(app.clone());
    engine.store().keep(&keep, Until::Forever).unwrap();
    assert!(engine.expired().unwrap().is_empty());
    assert!(matches!(engine.remove_held(id), Err(Error::Refused(_))));
    engine.store().stop_keeping(&keep).unwrap();
    assert!(matches!(engine.remove_held(id).unwrap(), Outcome::Removed { .. }));
    assert!(s.holding_is_empty() && app.join("src/main.rs").exists());
}

#[test]
fn keep_always_wins() {
    let s = Setup::new();
    let (app, other) = (s.project("app"), s.project("other"));
    let mut engine = s.engine();
    for keep in [Keep::Path(app.clone()), Keep::Path(app.join("target")), Keep::Path(app.join("target/debug"))] {
        engine.store().keep(&keep, Until::Forever).unwrap();
        let plan = s.plan(&engine, &s.choice());
        assert_eq!(plan.kept, [app.join("target")], "{keep:?}");
        assert_eq!(plan.entries.len(), 1);
        engine.store().stop_keeping(&keep).unwrap();
    }
    // A file in the project keeps it too, so a whole team can share the choice.
    write(&app.join(bb_engine::KEEP_FILE), "");
    assert_eq!(s.plan(&engine, &s.choice()).kept, [app.join("target")]);
    fs::remove_file(app.join(bb_engine::KEEP_FILE)).unwrap();
    // Kept after the plan was made.
    let plan = s.plan(&engine, &s.choice());
    assert_eq!(plan.entries.len(), 2);
    engine.store().keep(&Keep::Path(app.clone()), Until::Forever).unwrap();
    for (path, outcome) in s.run(&mut engine, &plan) {
        if path.starts_with(&app) {
            assert!(skipped(&outcome).contains("Keep"));
        }
    }
    assert!(app.join("target/debug/app").exists() && !other.join("target").exists());
    engine.store().keep(&Keep::Rule("rust-target".into()), Until::Forever).unwrap();
    s.build(&other);
    assert!(s.plan(&engine, &s.choice()).entries.is_empty());
}

#[test]
fn patterns_and_end_dates_are_honoured() {
    let s = Setup::new();
    let (app, other) = (s.project("app"), s.project("other"));
    let mut engine = s.engine();
    let pattern = |text: &str| bb_engine::keep::read(text, Path::new("/home/me")).unwrap();
    engine.store().keep(&pattern("**/app/target"), Until::Forever).unwrap();
    assert_eq!(s.plan(&engine, &s.choice()).kept, [app.join("target")]);
    engine.store().stop_keeping(&pattern("**/app/target")).unwrap();

    // It was built long before this was added, so it stays. A later build ends that.
    let next = Keep::Path(app.join("target"));
    engine.store().keep(&next, Until::NextBuild).unwrap();
    assert_eq!(s.plan(&engine, &s.choice()).kept, [app.join("target")]);
    let mut items = s.scan().items;
    items.iter_mut().for_each(|i| i.size.changed = Some(bb_engine::bb_store::now() + 60));
    let keeps = engine.store().keeps().unwrap();
    assert!(items.iter().all(|i| !bb_engine::is_item_kept(&keeps, i)));
    engine.store().stop_keeping(&next).unwrap();

    // A kept file deep inside something keeps all of it.
    write(&app.join("target/debug/data.sqlite"), "rows");
    age(&app.join("target"), 5);
    engine.store().keep(&pattern("**/*.sqlite"), Until::Forever).unwrap();
    for (path, outcome) in s.clean(&mut engine, &s.choice()) {
        if path.starts_with(&app) {
            assert!(skipped(&outcome).contains("data.sqlite"), "{outcome:?}");
        }
    }
    assert!(app.join("target/debug/data.sqlite").exists() && !other.join("target").exists());

    let asked = Choice { not_rules: vec!["rust-target".into()], ..s.choice() };
    engine.store().stop_keeping(&pattern("**/*.sqlite")).unwrap();
    assert!(s.plan(&engine, &asked).entries.is_empty() && s.plan(&engine, &s.choice()).entries.len() == 1);
}

#[test]
fn anything_that_changed_since_the_plan_is_left() {
    let s = Setup::new();
    let names = ["replaced", "written", "no-longer-a-project", "now-tracked", "gone", "linked"];
    let apps: Vec<PathBuf> = names.iter().map(|n| s.project(n)).collect();
    let mut engine = s.engine();
    let plan = s.plan(&engine, &s.choice());
    assert_eq!(plan.entries.len(), names.len());

    fs::rename(apps[0].join("target"), s.code("moved")).unwrap();
    s.build(&apps[0]);
    write(&apps[1].join("target/debug/new"), "written just now");
    fs::remove_file(apps[2].join("Cargo.toml")).unwrap();
    git(&apps[3], &["add", "-f", "target/debug/app"]);
    fs::remove_dir_all(apps[4].join("target")).unwrap();
    #[cfg(unix)]
    {
        fs::rename(apps[5].join("target"), s.code("elsewhere")).unwrap();
        std::os::unix::fs::symlink(s.code("elsewhere"), apps[5].join("target")).unwrap();
    }
    #[cfg(windows)]
    write(&apps[5].join("target/debug/new"), "written just now");

    let before = snapshot(&s.base.join("code"), &[]);
    for (path, outcome) in s.run(&mut engine, &plan) {
        assert!(!skipped(&outcome).is_empty(), "{}", path.display());
    }
    assert_eq!(snapshot(&s.base.join("code"), &[]), before);
    assert!(s.holding_is_empty());
}

#[test]
fn a_folder_in_use_is_left() {
    let s = Setup::new();
    let app = s.project("app");
    let mut engine = s.engine();
    let plan = s.plan(&engine, &s.choice());
    // A program working in the build folder. `git` waits for input, on every system.
    let mut user =
        Command::new("git").args(["hash-object", "--stdin"]).current_dir(app.join("target/debug")).stdin(std::process::Stdio::piped()).spawn().unwrap();
    std::thread::sleep(Duration::from_millis(300));
    let done = s.run(&mut engine, &plan);
    assert!(user.try_wait().unwrap().is_none(), "the program ended too early");
    user.kill().unwrap();
    user.wait().unwrap();
    assert!(skipped(&done[0].1).contains("git"), "{done:?}");
    assert!(app.join("target/debug/app").exists());
    assert!(matches!(s.run(&mut engine, &plan)[0].1, Outcome::Removed { .. }));
}

#[test]
fn choices_are_followed() {
    let s = Setup::new();
    let (app, other) = (s.project("app"), s.project("other"));
    write(&s.code("web/package.json"), "{}");
    write(&s.code("web/package-lock.json"), "{}");
    write(&s.code("web/.gitignore"), "node_modules\n");
    write(&s.code("web/node_modules/.package-lock.json"), "{}");
    git(&s.code("web"), &["init", "-q"]);
    git(&s.code("web"), &["add", ".gitignore"]);
    git(&s.code("web"), &["commit", "-qm", "first"]);
    quiet(&s.code("web"), 20);
    let engine = s.engine();
    let paths = |choice: &Choice| {
        let mut all: Vec<PathBuf> = s.plan(&engine, choice).entries.iter().map(|e| e.target.path().to_owned()).collect();
        all.sort();
        all
    };
    let (a, o, n) = (app.join("target"), other.join("target"), s.code("web/node_modules"));
    assert_eq!(paths(&s.choice()), [a.clone(), o.clone(), n.clone()]);
    assert_eq!(paths(&Choice { downloads: false, ..s.choice() }), [a.clone(), o]);
    assert_eq!(paths(&Choice { inside: vec![app], ..s.choice() }), std::slice::from_ref(&a));
    assert_eq!(paths(&Choice { unused_days: 10, ..s.choice() }), std::slice::from_ref(&n));
    assert_eq!(paths(&Choice { rules: vec!["node-modules".into()], ..s.choice() }), [n]);
}

/// Make a project look as if nobody worked on it, Git's own files included.
fn quiet(app: &Path, days: u64) {
    age(app, days);
    let then = SystemTime::now() - Duration::from_secs(days * 86400);
    for name in [".git/index", ".git/HEAD", ".git/logs/HEAD"] {
        fs::OpenOptions::new().append(true).open(app.join(name)).unwrap().set_modified(then).unwrap();
    }
    // `cargo` comes with the project here, so the test does not depend on this computer.
    write(&app.join(if cfg!(windows) { "cargo.exe" } else { "cargo" }), "");
    age(app, days);
}

fn set_time(file: &Path, days: u64) {
    let then = SystemTime::now() - Duration::from_secs(days * 86400);
    fs::OpenOptions::new().append(true).open(file).unwrap().set_modified(then).unwrap();
}

/// What a schedule with these days would take.
fn unused(s: &Setup, unused_days: u64) -> Vec<PathBuf> {
    let choice = Choice { unused_days, worktrees: true, ..s.choice() };
    let mut all: Vec<_> = s.plan(&s.engine(), &choice).entries.iter().map(|e| e.target.path().to_owned()).collect();
    all.sort();
    all
}

#[test]
fn the_age_of_a_shared_download_says_nothing() {
    let s = Setup::new();
    let version = s.base.join("home/.gradle/wrapper/dists/gradle-9.6.0-bin");
    write(&version.join("abc/gradle-9.6.0/bin/gradle"), "a program");
    age(&version, 90);
    assert_eq!(unused(&s, 14), Vec::<PathBuf>::new(), "a project may have used it an hour ago");
    assert_eq!(unused(&s, 0), [version], "a person can still choose it");
}

#[test]
fn work_in_a_worktree_is_work_on_the_project() {
    let s = Setup::new();
    let app = s.project("app");
    let (busy, idle) = (s.code("app-busy"), s.code("app-idle"));
    for (tree, branch) in [(&busy, "busy"), (&idle, "idle")] {
        git(&app, &["worktree", "add", "-q", "-b", branch, tree.to_str().unwrap()]);
        s.build(tree);
        age(tree, 20);
    }
    quiet(&app, 20);
    let signs = |name: &str| ["index", "HEAD", "logs/HEAD"].map(|f| app.join(".git/worktrees").join(name).join(f));
    for file in signs("app-busy").iter().chain(&signs("app-idle")) {
        set_time(file, 20);
    }
    let build = |tree: &Path| tree.join("target");
    assert_eq!(unused(&s, 14), [build(&app), busy.clone(), build(&busy), idle.clone(), build(&idle)]);
    // A commit in one worktree. Its files did not change, only what Git wrote down about it.
    set_time(&signs("app-busy")[2], 1);
    assert_eq!(unused(&s, 14), [idle.clone(), build(&idle)]);
}

#[test]
fn one_click_takes_only_what_is_surely_idle() {
    let s = Setup::new();
    let idle = s.project("idle");
    let (busy_build, busy_project, no_tool) = (s.project("busy-build"), s.project("busy-project"), s.project("no-tool"));
    for app in [&idle, &busy_build, &busy_project, &no_tool] {
        quiet(app, 20);
    }
    age(&busy_build.join("target"), 5);
    write(&busy_project.join("notes.txt"), "today");
    write(&s.code("web/package.json"), "{}");
    let mut engine = s.engine();
    let sure = Choice { sure: true, ..s.choice() };
    let paths = |plan: &Plan| {
        let mut all: Vec<_> = plan.entries.iter().map(|e| e.target.path().to_owned()).collect();
        all.sort();
        all
    };
    assert_eq!(paths(&s.plan(&engine, &sure)), [idle.join("target"), no_tool.join("target")]);

    // Only what was offered, even when more has become idle since.
    let offered = Choice { only: Some([idle.join("target")].into()), ..sure.clone() };
    let plan = s.plan(&engine, &offered);
    assert_eq!(paths(&plan), [idle.join("target")]);
    // Someone starts to work on it between the offer and the click.
    write(&idle.join("src/new.rs"), "");
    write(&idle.join("todo"), "");
    assert!(skipped(&s.run(&mut engine, &plan)[0].1).contains("worked on"));
    fs::remove_file(idle.join("todo")).unwrap();
    assert!(matches!(s.run(&mut engine, &plan)[0].1, Outcome::Removed { .. }));

    // It comes back at once, so it is in use, however old its files say they are.
    s.build(&idle);
    age(&idle.join("target"), 20);
    assert_eq!(paths(&s.plan(&engine, &sure)), [no_tool.join("target")]);
}

#[test]
fn making_room_stops_when_there_is_enough() {
    let s = Setup::new();
    for (name, days) in [("new", 3), ("oldest", 30), ("old", 20)] {
        let app = s.project(name);
        write(&app.join("target/debug/big"), &"x".repeat(200_000));
        age(&app.join("target"), days);
    }
    let engine = s.engine();
    let names = |enough| {
        let plan = s.plan(&engine, &Choice { enough: Some(enough), ..s.choice() });
        plan.entries.iter().map(|e| e.target.path().parent().unwrap().file_name().unwrap().to_string_lossy().into_owned()).collect::<Vec<_>>()
    };
    assert_eq!(names(1), ["oldest"]);
    assert_eq!(names(300_000), ["oldest", "old"]);
    assert_eq!(names(u64::MAX), ["oldest", "old", "new"]);
    assert!(names(0).is_empty());
}

#[test]
fn a_finished_worktree_can_be_held_restored_and_removed() {
    let s = Setup::new();
    let app = s.project("app");
    let tree = s.code("trees/done");
    git(&app, &["worktree", "add", "-q", "-b", "done", tree.to_str().unwrap()]);
    s.build(&tree);
    age(&tree, 5);
    let choice = Choice { worktrees: true, ..s.choice() };
    let only_tree = Choice { rules: vec![bb_engine::WORKTREE.into()], ..choice.clone() };
    let before = snapshot(&s.base.join("code"), &[app.join(".git/worktrees")]);
    let mut engine = s.engine();
    assert!(s.plan(&engine, &s.choice()).entries.iter().all(|e| e.target.path() != tree));

    let done = s.clean(&mut engine, &only_tree);
    let Outcome::Held { id, .. } = done[0].1 else { panic!("{done:?}") };
    assert!(!tree.exists());
    // Git still knows it, and does not forget it when told to tidy up.
    git(&app, &["worktree", "prune", "--expire=now"]);
    assert!(git(&app, &["worktree", "list"]).contains(".byebytes-held"));
    assert!(s.scan().worktrees.is_empty(), "a held worktree is not offered again");

    engine.restore(id).unwrap();
    assert_eq!(snapshot(&s.base.join("code"), &[app.join(".git/worktrees")]), before);
    assert_eq!(git(&tree, &["status", "--porcelain"]), "");
    assert!(!git(&app, &["worktree", "list", "--porcelain"]).contains("locked"));

    // One that was restored a moment ago is left alone, because Git just wrote to it.
    assert!(skipped(&s.clean(&mut engine, &only_tree)[0].1).contains("last minute"));
    fs::OpenOptions::new().append(true).open(tree.join(".git")).unwrap().set_modified(SystemTime::now() - Duration::from_secs(3600)).unwrap();

    // Its build files go first and are not held, then the rest is.
    let done = s.clean(&mut engine, &choice);
    assert_eq!(done.len(), 3, "{done:?}");
    let Outcome::Held { id, .. } = done.last().unwrap().1 else { panic!("{done:?}") };
    let place = engine.held().unwrap()[0].place.clone();
    // Someone works in it while it is on hold.
    write(&place.join("notes"), "an idea");
    assert!(matches!(engine.remove_held(id), Err(Error::Refused(why)) if why.contains("changed while it was on hold")));
    fs::remove_file(place.join("notes")).unwrap();
    assert!(matches!(engine.remove_held(id).unwrap(), Outcome::Removed { .. }));
    assert_eq!(git(&app, &["worktree", "list"]).lines().count(), 1);
    assert!(git(&app, &["branch"]).contains("done"), "the branch stays");
    assert!(s.holding_is_empty());
}

/// A repo with a submodule that nobody fetched has an empty folder for it in every worktree. Such a
/// worktree can be finished, and what is on hold can still be deleted.
#[test]
fn a_held_worktree_with_an_empty_submodule_can_go() {
    let s = Setup::new();
    let app = s.project("app");
    git(&app, &["update-index", "--add", "--cacheinfo", "160000,1111111111111111111111111111111111111111,vendor/lib"]);
    git(&app, &["commit", "-qm", "a submodule"]);
    fs::create_dir_all(app.join("vendor/lib")).unwrap();
    let tree = s.code("trees/done");
    git(&app, &["worktree", "add", "-q", "-b", "done", tree.to_str().unwrap()]);
    fs::create_dir_all(tree.join("vendor/lib")).unwrap();
    age(&tree, 5);
    let mut engine = s.engine();
    let done = s.clean(&mut engine, &Choice { worktrees: true, rules: vec![bb_engine::WORKTREE.into()], ..s.choice() });
    let Outcome::Held { id, .. } = done[0].1 else { panic!("{done:?}") };
    let place = engine.held().unwrap()[0].place.clone();
    // Status would not show a file in the folder of a submodule, so nobody can say that nothing changed.
    write(&place.join("vendor/lib/notes"), "an idea");
    assert!(matches!(engine.remove_held(id), Err(Error::Refused(why)) if why.contains("repo inside")));
    fs::remove_file(place.join("vendor/lib/notes")).unwrap();
    assert!(matches!(engine.remove_held(id).unwrap(), Outcome::Removed { .. }));
    assert!(s.holding_is_empty());
}

#[test]
fn a_worktree_with_new_work_is_left() {
    let s = Setup::new();
    let app = s.project("app");
    let tree = s.code("trees/done");
    git(&app, &["worktree", "add", "-q", "-b", "done", tree.to_str().unwrap()]);
    age(&tree, 5);
    let mut engine = s.engine();
    let plan = s.plan(&engine, &Choice { worktrees: true, rules: vec![bb_engine::WORKTREE.into()], ..s.choice() });
    assert_eq!(plan.entries.len(), 1);
    write(&tree.join("idea.txt"), "new");
    age(&tree, 5);
    let done = s.run(&mut engine, &plan);
    assert!(!skipped(&done[0].1).is_empty());
    assert_eq!(fs::read_to_string(tree.join("idea.txt")).unwrap(), "new");
}

#[test]
fn only_one_cleanup_runs_at_a_time() {
    let s = Setup::new();
    let engine = s.engine();
    let again = || Engine::open(&s.base.join("data"), &s.base.join("home"), None);
    assert!(matches!(again(), Err(Error::Busy)));
    drop(engine);
    assert!(again().is_ok());
}

/// Links to precious files, second names, odd names and read-only folders, in random places. Only
/// what was planned may change.
#[test]
fn random_folders_lose_nothing_outside_the_plan() {
    let mut seed = 0x2545_f491_4f6c_dd1d_u64;
    let mut random = move |n: u64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed % n
    };
    let names = ["a", "target", "ünïcode", "with space", "node_modules", ".hidden", "-rf", "build", "[id]", "$(x)"];
    for round in 0..12 {
        let s = Setup::new();
        let precious = s.base.join("precious");
        write(&precious.join("photo"), "irreplaceable");
        for project in 0..1 + random(3) {
            let app = s.project(&format!("p{project}"));
            for _ in 0..random(25) {
                let mut folder = if random(3) == 0 { app.clone() } else { app.join("target") };
                for _ in 0..random(4) {
                    folder.push(names[random(names.len() as u64) as usize]);
                }
                if folder.is_file() || fs::create_dir_all(&folder).is_err() {
                    continue;
                }
                let new = folder.join(format!("f{}", random(1000)));
                match random(4) {
                    0 => drop(fs::hard_link(precious.join("photo"), &new)),
                    #[cfg(unix)]
                    1 => drop(std::os::unix::fs::symlink(&precious, &new)),
                    #[cfg(unix)]
                    2 => {
                        use std::os::unix::fs::PermissionsExt;
                        write(&new.join("locked"), "x");
                        fs::set_permissions(&new, fs::Permissions::from_mode(0o555)).unwrap();
                    }
                    _ => drop(fs::write(&new, "x")),
                }
            }
        }
        age(&s.base, 5);
        let mut engine = s.engine();
        let choice = Choice { look: true, hold_all: round % 3 == 0, ..s.choice() };
        let plan = s.plan(&engine, &choice);
        let mut skip: Vec<PathBuf> = plan.entries.iter().map(|e| e.target.path().to_owned()).collect();
        skip.push(s.base.join("data"));
        let (outside, everything) = (snapshot(&s.base, &skip), snapshot(&s.base, &[s.base.join("data")]));
        let done = s.run(&mut engine, &plan);
        assert!(!done.is_empty());
        for (path, outcome) in &done {
            assert!(!matches!(outcome, Outcome::Unfinished { .. }), "round {round}, {}: {outcome:?}", path.display());
            assert_eq!(path.exists(), matches!(outcome, Outcome::Skipped { .. }), "round {round}, {}: {outcome:?}", path.display());
        }
        assert_eq!(snapshot(&s.base, &skip), outside, "round {round}");
        if choice.hold_all {
            for held in engine.held().unwrap().into_iter().rev() {
                engine.restore(held.id).unwrap();
            }
            assert_eq!(snapshot(&s.base, &[s.base.join("data")]), everything, "round {round}");
        }
    }
}

/// A folder can only go as a whole. So one with a keep file somewhere inside, or with something that
/// cannot be opened, is not offered, and a list made earlier that names it is refused.
#[test]
fn what_cannot_go_as_a_whole_is_not_offered() {
    let s = Setup::new();
    let (app, other, third) = (s.project("app"), s.project("other"), s.project("third"));
    let mut engine = s.engine();
    let old_plan = s.plan(&engine, &s.choice());
    assert_eq!(old_plan.entries.len(), 3);

    let marker = app.join("target/debug/signed").join(bb_engine::KEEP_FILE);
    write(&marker, "");
    let locked = third.join("target/debug/locked");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::create_dir_all(&locked).unwrap();
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
    }
    age(&app.join("target"), 5);
    let is_root = cfg!(unix) && fs::read_dir(&locked).is_ok();

    let report = s.scan();
    let why = |path: &Path| report.left_alone.iter().find(|l| l.path == path).map(|l| l.reason.as_str());
    assert_eq!(why(&app.join("target")), Some("It has a .byebyteskeep file inside, which keeps it"));
    assert!(report.items.iter().any(|i| i.path == other.join("target")));
    assert!(!report.items.iter().any(|i| i.path == app.join("target")));
    if cfg!(unix) && !is_root {
        assert_eq!(why(&third.join("target")), Some("It has something inside that could not be opened"));
        assert_eq!(report.items.len(), 1);
    }

    for (path, outcome) in s.run(&mut engine, &old_plan) {
        if path.starts_with(&app) {
            assert_eq!(skipped(&outcome), "has a .byebyteskeep file inside, which keeps it");
        }
    }
    assert!(marker.exists() && !other.join("target").exists());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o700)).unwrap();
    }
}
