//! The real program, on throwaway folders. It gets its own home folder and none of this computer's
//! settings, and is told to refuse anything outside.
#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

use bb_engine::bb_store::{self, AlertKind, Store};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, SystemTime},
};

struct Setup {
    _temp: tempfile::TempDir,
    base: PathBuf,
}

fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
    make_old(path, 1);
}

fn make_old(path: &Path, days: u64) {
    let old = SystemTime::now() - Duration::from_secs(days * 86400);
    fs::OpenOptions::new().append(true).open(path).unwrap().set_modified(old).unwrap();
}

fn git(folder: &Path, args: &[&str]) -> String {
    let who =
        ["-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false", "-c", "maintenance.auto=false", "-c", "core.autocrlf=false"];
    let out = Command::new("git").arg("-C").arg(folder).args(who).args(args).output().unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8(out.stdout).unwrap()
}

impl Setup {
    /// One project with a build folder, and one finished worktree.
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let base = bb_scan::real_path(temp.path()).unwrap();
        let s = Self { _temp: temp, base };
        write(&s.app().join("Cargo.toml"), "[package]");
        write(&s.app().join(".gitignore"), "target/\n");
        git(&s.app(), &["init", "-q", "-b", "main"]);
        git(&s.app(), &["add", "."]);
        git(&s.app(), &["commit", "-qm", "first"]);
        git(&s.app(), &["worktree", "add", "-q", "-b", "done", s.tree().to_str().unwrap()]);
        for file in [".git", "Cargo.toml", ".gitignore"] {
            let text = fs::read_to_string(s.tree().join(file)).unwrap();
            write(&s.tree().join(file), &text);
        }
        s.build();
        s
    }

    fn app(&self) -> PathBuf {
        self.base.join("home/code/app")
    }

    fn tree(&self) -> PathBuf {
        self.base.join("home/code/trees/done")
    }

    fn build(&self) {
        write(&self.app().join("target/CACHEDIR.TAG"), "Signature: 8a477f597d28d172789f06886806bc55");
        write(&self.app().join("target/debug/app"), "a program");
    }

    /// Run it, and stop it dead at one step if there is a name for it. Returns its exit code.
    fn run(&self, stop_at: &str, args: &[&str]) -> (i32, String) {
        self.run_with(stop_at, args, None)
    }

    fn command(&self, stop_at: &str, args: &[&str]) -> Command {
        let home = self.base.join("home");
        let mut command = Command::new(env!("CARGO_BIN_EXE_byebytes"));
        command.args(args).env_clear().current_dir(&self.base);
        // Windows needs these to start anything at all.
        for name in ["PATH", "SystemRoot", "SYSTEMDRIVE", "TEMP", "TMP", "PATHEXT"] {
            if let Some(value) = std::env::var_os(name) {
                command.env(name, value);
            }
        }
        // Made-up programs come first, so no test ever starts a real package manager.
        let path = std::env::var_os("PATH").unwrap_or_default();
        command.env("PATH", std::env::join_paths(std::iter::once(self.base.join("bin")).chain(std::env::split_paths(&path))).unwrap());
        command.env("HOME", &home).env("USERPROFILE", &home).env("BYEBYTES_ONLY_INSIDE", &self.base).env("BYEBYTES_STOP_AT", stop_at);
        command
    }

    fn run_with(&self, stop_at: &str, args: &[&str], input: Option<&str>) -> (i32, String) {
        let mut command = self.command(stop_at, args);
        if let Some(text) = input {
            use std::io::Write;
            let mut child =
                command.stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).spawn().unwrap();
            child.stdin.take().unwrap().write_all(text.as_bytes()).unwrap();
            let out = child.wait_with_output().unwrap();
            return (out.status.code().unwrap_or(-1), String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr));
        }
        let out = command.output().unwrap();
        let text = String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
        (out.status.code().unwrap_or(-1), text)
    }

    fn ok(&self, args: &[&str]) -> String {
        let (code, text) = self.run("", args);
        assert_eq!(code, 0, "{args:?}: {text}");
        text
    }

    fn clean(&self, more: &[&str]) -> Vec<String> {
        ["clean", self.base.join("home/code").to_str().unwrap()].iter().chain(more).map(|a| (*a).to_owned()).collect()
    }

    fn held(&self) -> Vec<PathBuf> {
        let mut found = vec![];
        let mut todo = vec![self.base.join("home")];
        while let Some(folder) = todo.pop() {
            for entry in fs::read_dir(folder).unwrap().flatten().filter(|e| e.file_type().unwrap().is_dir()) {
                if entry.file_name() == ".byebytes-held" {
                    found.extend(fs::read_dir(entry.path()).unwrap().flatten().map(|e| e.path()));
                } else {
                    todo.push(entry.path());
                }
            }
        }
        found
    }

    /// The source files and the repo are whole, whatever happened.
    fn check_project(&self) {
        assert_eq!(fs::read_to_string(self.app().join("Cargo.toml")).unwrap(), "[package]");
        git(&self.app(), &["fsck", "--strict"]);
    }
}

#[test]
fn nothing_happens_without_a_yes() {
    let s = Setup::new();
    for more in [&[][..], &["--dry-run"]] {
        let args = s.clean(more);
        let text = s.ok(&args.iter().map(String::as_str).collect::<Vec<_>>());
        assert!(text.contains("target") && text.contains("Nothing was changed"), "{text}");
    }
    assert!(s.app().join("target/debug/app").exists());
    assert_ne!(s.run("", &["clean", "--dry-run", "--yes"]).0, 0);
    assert_ne!(s.run("", &["clean", "--only", "no-such-rule"]).0, 0);
    assert_ne!(s.run("", &["restore", "5"]).0, 0);
}

#[test]
fn the_commands_work_together() {
    let s = Setup::new();
    let app = s.app();
    let app = app.to_str().unwrap();
    assert!(s.ok(&["keep"]).contains("Nothing"));
    s.ok(&["keep", app]);
    assert!(s.ok(&["keep"]).contains("app"));
    let args = s.clean(&["--yes"]);
    let args: Vec<_> = args.iter().map(String::as_str).collect();
    assert!(s.ok(&args).contains("Keep list"));
    assert!(s.app().join("target").exists());
    s.ok(&["keep", "--stop", app]);

    let hold: Vec<_> = args.iter().copied().chain(["--hold"]).collect();
    assert!(s.ok(&hold).contains("on hold until"));
    assert!(s.ok(&["held"]).contains("target"));
    s.ok(&["restore", "1"]);
    assert_eq!(fs::read_to_string(s.app().join("target/debug/app")).unwrap(), "a program");
    s.ok(&hold);
    assert!(s.ok(&["drop", "2"]).contains("Nothing was changed"));
    assert!(s.ok(&["drop", "2", "--yes"]).contains("Deleted"));
    assert!(s.ok(&["held"]).contains("Nothing"));
    let history = s.ok(&["history"]);
    assert!(history.contains("deleted") && history.contains("put back"), "{history}");
    assert!(s.held().is_empty());
    s.check_project();
}

/// Stopped dead at every step of deleting, then started again.
#[test]
fn a_stop_while_deleting_is_sorted_out() {
    for step in ["written", "moved", "settled", "removing", "removed"] {
        let s = Setup::new();
        let args = s.clean(&["--yes"]);
        let args: Vec<_> = args.iter().map(String::as_str).collect();
        assert_eq!(s.run(step, &args).0, 99, "{step}");
        s.check_project();
        // It is whole in one of the two places until deleting starts.
        let in_place = s.app().join("target/debug/app").exists();
        let aside = s.held().iter().any(|f| f.join("target/debug/app").exists());
        assert_eq!(in_place as u8 + aside as u8, u8::from(step != "removed"), "{step}");
        // Any command sorts it out. A second stop at the same step does no harm either.
        s.run(step, &["held"]);
        s.ok(&["held"]);
        assert_eq!(s.app().join("target").exists(), step == "written", "{step}");
        assert!(s.held().is_empty(), "{step}");
        s.build();
        s.ok(&args);
        assert!(!s.app().join("target").exists() && s.held().is_empty());
        s.check_project();
    }
}

/// The same for a worktree that is held, put back, held again and deleted.
#[test]
fn a_stop_while_holding_a_worktree_is_sorted_out() {
    let s = Setup::new();
    let hold = s.clean(&["--yes", "--only", "worktree"]);
    let hold: Vec<_> = hold.iter().map(String::as_str).collect();
    let mut number = 0;
    let whole = |folder: &Path| {
        assert_eq!(git(folder, &["status", "--porcelain"]), "");
        assert_eq!(git(&s.app(), &["worktree", "list"]).lines().count(), 2);
        s.check_project();
    };
    let old = || {
        let text = fs::read_to_string(s.tree().join(".git")).unwrap();
        write(&s.tree().join(".git"), &text);
    };
    for step in ["written", "moved", "settled"] {
        assert_eq!(s.run(step, &hold).0, 99, "{step}");
        number += 1;
        s.run(step, &["held"]);
        s.ok(&["held"]);
        if step == "written" {
            whole(&s.tree());
            continue;
        }
        assert!(!s.tree().exists(), "{step}");
        whole(&s.held()[0].join("done"));
        let n = number.to_string();
        for back in ["restoring", "put back"] {
            assert_eq!(s.run(back, &["restore", &n]).0, 99, "{step}, {back}");
            s.run(back, &["held"]);
            if s.ok(&["held"]).contains("done") {
                assert_eq!(back, "restoring");
                whole(&s.held()[0].join("done"));
            }
        }
        whole(&s.tree());
        assert!(s.held().is_empty());
        old();
    }
    for step in ["removing", "removed"] {
        s.ok(&hold);
        number += 1;
        assert_eq!(s.run(step, &["drop", &number.to_string(), "--yes"]).0, 99, "{step}");
        if step == "removing" {
            // As if it stopped when half of the files were gone.
            fs::remove_file(s.held()[0].join("done/.git")).unwrap();
        }
        s.ok(&["held"]);
        assert!(s.held().is_empty() && !s.tree().exists(), "{step}");
        assert_eq!(git(&s.app(), &["worktree", "list"]).lines().count(), 1, "{step}");
        assert!(git(&s.app(), &["branch"]).contains("done"));
        s.check_project();
        git(&s.app(), &["worktree", "add", "-q", s.tree().to_str().unwrap(), "done"]);
        for file in ["Cargo.toml", ".gitignore"] {
            let text = fs::read_to_string(s.tree().join(file)).unwrap();
            write(&s.tree().join(file), &text);
        }
        old();
    }
}

/// A project that nobody worked on for a month, with a build folder of `size` bytes.
fn idle_project(s: &Setup, name: &str, size: usize) -> PathBuf {
    let app = s.base.join("home/code").join(name);
    write(&app.join("Cargo.toml"), "[package]");
    write(&app.join(".gitignore"), "target/\n");
    git(&app, &["init", "-q", "-b", "main"]);
    git(&app, &["add", "."]);
    git(&app, &["commit", "-qm", "first"]);
    write(&app.join("target/CACHEDIR.TAG"), "Signature: 8a477f597d28d172789f06886806bc55");
    write(&app.join("target/debug/app"), &"x".repeat(size));
    write(&app.join(if cfg!(windows) { "cargo.exe" } else { "cargo" }), "");
    for file in ["Cargo.toml", ".gitignore", "cargo", "cargo.exe", ".git/index", ".git/HEAD", ".git/logs/HEAD", "target/CACHEDIR.TAG", "target/debug/app"] {
        if app.join(file).exists() {
            make_old(&app.join(file), 30);
        }
    }
    app
}

impl Setup {
    fn store(&self) -> Store {
        let var = |name: &str| (name == "LOCALAPPDATA").then(|| self.base.join("home/AppData/Local").to_string_lossy().into_owned());
        Store::open(&bb_platform::data_folder(&self.base.join("home"), &var).join("history.db")).unwrap()
    }
}

/// The agent's jobs: look, offer, clean exactly that, keep a goal, and end what was held.
#[test]
fn the_agents_work_stays_within_what_was_agreed() {
    let s = Setup::new();
    let (small, large) = (idle_project(&s, "small", 300_000), idle_project(&s, "large", 900_000));
    let text = s.ok(&["work", "scan"]);
    let store = s.store();
    let scan = store.last_scan().unwrap().unwrap();
    let sure: Vec<_> = store.found(scan.id).unwrap().into_iter().filter(|f| f.sure).collect();
    assert_eq!(sure.iter().map(|f| f.path.clone()).collect::<Vec<_>>(), [large.join("target"), small.join("target")]);
    assert!(text.contains(&sure.iter().map(|f| f.frees).sum::<u64>().to_string()), "{text}");
    drop(store);

    // The offer had only one of them in it.
    let alert = s.store().add_alert(bb_store::now(), AlertKind::BuiltUp, &sure[1..]).unwrap();
    let old = s.store().add_alert(bb_store::now() - 2 * 86400, AlertKind::BuiltUp, &sure).unwrap();
    assert_ne!(s.run("", &["work", "offer", &old.id.to_string()]).0, 0, "an old offer is refused");
    assert_ne!(s.run("", &["work", "offer", "99"]).0, 0);
    assert!(large.join("target").exists() && small.join("target").exists());
    s.ok(&["work", "offer", &alert.id.to_string()]);
    assert!(large.join("target").exists() && !small.join("target").exists() && s.app().join("target").exists());

    // Nothing is missing from the goal, so nothing goes. Then a goal that cannot be met.
    s.ok(&["work", "make-room"]);
    assert!(large.join("target").exists());
    assert!(s.ok(&["schedule", "--keep-free", "9999T"]).contains("agent on"));
    s.ok(&["work", "make-room"]);
    assert!(!large.join("target").exists(), "this one is surely idle");
    assert!(s.app().join("target").exists(), "this one was used yesterday");

    // The scheduled cleanup skips it too, until someone allows newer projects.
    assert!(s.ok(&["schedule", "weekly", "--keep-free", "off"]).contains("Sundays"));
    s.ok(&["work", "clean"]);
    assert!(s.app().join("target").exists());
    s.ok(&["schedule", "--unused", "0"]);
    s.ok(&["work", "clean"]);
    assert!(!s.app().join("target").exists());
    assert!(s.tree().exists(), "a schedule never takes worktrees");
    assert!(s.held().is_empty());
    s.check_project();
}

#[test]
fn a_hold_ends_by_itself_only_when_it_is_over() {
    let s = Setup::new();
    let args = s.clean(&["--yes", "--hold"]);
    s.ok(&args.iter().map(String::as_str).collect::<Vec<_>>());
    s.ok(&["work", "end-holds"]);
    assert_eq!(s.held().len(), 1);
    s.store().end_hold_for_test(1);
    s.ok(&["work", "end-holds"]);
    assert!(s.held().is_empty());
}

#[test]
fn growth_shows_up() {
    let s = Setup::new();
    assert!(s.ok(&["grew"]).contains("nothing to compare"));
    s.ok(&["work", "scan"]);
    assert!(s.ok(&["grew"]).contains("only one scan"));
    write(&s.app().join("target/debug/big"), &"x".repeat(5_000_000));
    s.ok(&["work", "scan"]);
    let text = s.ok(&["grew"]);
    assert!(text.contains("target") && text.contains("+5."), "{text}");
}

/// What the window does: look, then clean exactly what is ticked.
#[test]
fn the_window_gets_what_it_ticked() {
    let s = Setup::new();
    let text = s.ok(&["work", "look"]);
    assert!(text.lines().next().unwrap().contains("progress"));
    let mut report = serde_json::from_str::<serde_json::Value>(text.lines().last().unwrap()).unwrap()["report"].take();
    assert_eq!((report["items"].as_array().unwrap().len(), report["worktrees"].as_array().unwrap().len()), (1, 1), "{report}");
    assert!(s.store().last_scan().unwrap().is_some());

    let nothing = s.run_with("", &["work", "chosen"], Some("{\"items\":[],\"worktrees\":[]}"));
    assert_eq!((nothing.0, nothing.1.as_str()), (0, ""));
    assert_ne!(s.run_with("", &["work", "chosen"], Some("nonsense")).0, 0);
    // Something that is not what the report says it is.
    let mut wrong = report["items"][0].clone();
    wrong["path"] = s.app().to_string_lossy().into();
    let (code, text) = s.run_with("", &["work", "chosen"], Some(&serde_json::json!({ "items": [wrong], "worktrees": [] }).to_string()));
    assert!(code == 0 && text.contains("left") && s.app().join("Cargo.toml").exists(), "{text}");

    let ticked = serde_json::json!({ "items": report["items"].take(), "worktrees": report["worktrees"].take() }).to_string();
    let (code, text) = s.run_with("", &["work", "chosen"], Some(&ticked));
    assert_eq!(code, 0, "{text}");
    let lines: Vec<serde_json::Value> = text.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    assert!(lines.len() == 2 && lines[0]["removed"]["frees"].as_u64().unwrap() > 0 && lines[1]["held"].is_object(), "{text}");
    assert!(!s.app().join("target").exists() && !s.tree().exists());
    s.check_project();
}

/// What a coding agent calls when it is finished.
#[test]
fn an_agent_can_only_give_up_a_worktree_without_work() {
    let s = Setup::new();
    let tree = s.tree();
    let done = |more: &[&str]| s.run("", &[&["worktree", "done", tree.to_str().unwrap()][..], more].concat());
    let stays = |why: &str| {
        let before = git(&tree, &["status", "--porcelain", "--ignored"]);
        let (code, text) = done(&[]);
        assert!(code != 0 && text.contains("left alone") && text.contains(why), "{why}: {text}");
        assert_eq!(git(&tree, &["status", "--porcelain", "--ignored"]), before);
        assert!(s.held().is_empty());
    };
    write(&tree.join("target/CACHEDIR.TAG"), "Signature: 8a477f597d28d172789f06886806bc55");
    write(&tree.join("target/debug/app"), "a program");

    // Work of every kind keeps it, and nothing in it is touched, not even the build files.
    fs::write(tree.join("idea.txt"), "new").unwrap();
    stays("new files that are not in Git: idea.txt");
    git(&tree, &["add", "."]);
    stays("uncommitted changes: idea.txt");
    git(&tree, &["commit", "-qm", "an idea"]);
    fs::write(tree.join(".gitignore"), "target/\n.env\n").unwrap();
    git(&tree, &["commit", "-qam", "ignore it"]);
    fs::write(tree.join(".env"), "SECRET=1").unwrap();
    stays("ignored files that may matter: .env");
    fs::remove_file(tree.join(".env")).unwrap();
    git(&tree, &["checkout", "-q", "--detach"]);
    git(&tree, &["commit", "-q", "--allow-empty", "-m", "only here"]);
    stays("commits that are nowhere else");
    git(&tree, &["checkout", "-q", "done"]);
    s.ok(&["keep", tree.to_str().unwrap()]);
    stays("Keep list");
    s.ok(&["keep", "--stop", tree.to_str().unwrap()]);
    let mut open = Command::new("git").arg("-C").arg(&tree).args(["cat-file", "--batch"]).stdin(std::process::Stdio::piped()).spawn().unwrap();
    std::thread::sleep(Duration::from_millis(300));
    stays("run this from somewhere else");
    open.kill().unwrap();
    open.wait().unwrap();

    // The repo itself is never a worktree.
    let (code, text) = s.run("", &["worktree", "done", s.app().to_str().unwrap()]);
    assert!(code != 0 && text.contains("is not a worktree"), "{text}");

    // The commits a moment ago do not matter once everything is committed.
    assert!(done(&["--dry-run"]).1.contains("is finished"));
    assert!(tree.join("target/debug/app").exists());
    let (code, text) = done(&[]);
    assert!(code == 0 && text.contains("on hold until") && text.contains("build files"), "{text}");
    assert!(!tree.exists());
    s.ok(&["restore", text.split("restore ").nth(1).unwrap().split('`').next().unwrap()]);
    assert_eq!(fs::read_to_string(tree.join("idea.txt")).unwrap(), "new");
    assert!(!tree.join("target").exists());
    s.check_project();
}

/// Strip a project to its source, then bring it back with a made-up `npm`.
#[test]
fn a_project_sleeps_and_wakes() {
    let s = Setup::new();
    let app = s.app();
    let name = app.to_str().unwrap();
    let npm = s.base.join(if cfg!(windows) { "bin/npm.cmd" } else { "bin/npm" });
    let script = if cfg!(windows) {
        "@if not \"%1\"==\"ci\" exit /b 3\r\n@if exist broken exit /b 4\r\n@mkdir node_modules\r\n@echo {}> node_modules\\.package-lock.json\r\n"
    } else {
        "#!/bin/sh\n[ \"$*\" = ci ] || exit 3\n[ ! -e broken ] || exit 4\nmkdir node_modules && echo '{}' > node_modules/.package-lock.json\n"
    };
    write(&npm, script);
    #[cfg(unix)]
    fs::set_permissions(&npm, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let installed = app.join("node_modules/.package-lock.json");
    write(&app.join("package.json"), "{}");
    write(&app.join("package-lock.json"), "{}");
    write(&app.join(".gitignore"), "target/\nnode_modules/\nbroken\n");
    git(&app, &["add", "."]);
    git(&app, &["commit", "-qm", "an npm project"]);
    write(&installed, "{}");
    let source = git(&app, &["ls-files", "-s"]);

    assert!(s.ok(&["sleep"]).contains("No project is asleep"));
    let text = s.ok(&["sleep", name]);
    assert!(text.contains("node_modules") && text.contains("target") && text.contains("Nothing was changed"), "{text}");
    assert!(installed.exists());
    for not_a_project in [s.base.join("home"), s.base.join("home/code"), s.base.clone()] {
        assert_ne!(s.run("", &["sleep", not_a_project.to_str().unwrap(), "--yes"]).0, 0, "{}", not_a_project.display());
    }

    let text = s.ok(&["sleep", name, "--yes"]);
    assert!(text.contains("is asleep"), "{text}");
    assert!(!app.join("node_modules").exists() && !app.join("target").exists());
    assert_eq!(git(&app, &["ls-files", "-s"]), source);
    assert_eq!(git(&app, &["status", "--porcelain", "--ignored"]), "");
    assert!(s.ok(&["sleep"]).contains("app"));

    // The first time it only shows what it would run.
    let text = s.ok(&["wake", name]);
    assert!(text.contains("npm ci") && text.contains("Nothing was changed"), "{text}");
    assert!(!app.join("node_modules").exists());
    // An install that fails leaves it asleep.
    write(&app.join("broken"), "");
    let (code, text) = s.run("", &["wake", name, "--yes"]);
    assert!(code != 0 && text.contains("did not work"), "{text}");
    assert!(s.ok(&["sleep"]).contains("app"));
    fs::remove_file(app.join("broken")).unwrap();
    // The same command was agreed to, so there is no question any more.
    assert!(s.ok(&["wake", name]).contains("is awake"));
    assert!(installed.exists());
    assert!(s.ok(&["sleep"]).contains("No project is asleep"));
    assert!(s.ok(&["wake", name]).contains("needs no downloads"));

    // Another package manager is another question.
    make_old(&installed, 1);
    s.ok(&["sleep", name, "--yes"]);
    fs::rename(app.join("package-lock.json"), app.join("yarn.lock")).unwrap();
    let text = s.ok(&["wake", name]);
    assert!(text.contains("yarn install") && text.contains("Nothing was changed"), "{text}");
    // Someone who installs it by hand wakes it too.
    write(&installed, "{}");
    assert!(s.ok(&["sleep"]).contains("No project is asleep"));
}

/// Running a build you are working on, by hand, cannot remove anything of yours.
#[test]
fn a_development_build_stays_in_the_temporary_folder() {
    let s = Setup::new();
    let (home, elsewhere) = (s.base.join("home"), s.base.join("elsewhere"));
    fs::create_dir_all(&elsewhere).unwrap();
    let clean = |temp: &Path| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_byebytes"));
        command.arg("clean").arg(home.join("code")).arg("--yes").current_dir(&s.base).env_remove("BYEBYTES_ONLY_INSIDE").env_remove("BYEBYTES_DATA");
        for name in ["TMPDIR", "TEMP", "TMP"] {
            command.env(name, temp);
        }
        let out = command.env("HOME", &home).env("USERPROFILE", &home).env("LOCALAPPDATA", home.join("local")).env("XDG_DATA_HOME", home.join("data")).output();
        String::from_utf8_lossy(&out.unwrap().stdout).into_owned()
    };
    let text = clean(&elsewhere);
    assert!(text.contains("Left ") && text.contains("Freed 0 B"), "{text}");
    assert!(s.app().join("target/debug/app").exists());
    // The same command, where the project is in the temporary folder.
    clean(&s.base);
    assert!(!s.app().join("target").exists());
}

#[test]
fn a_newer_version_is_only_told_about() {
    let s = Setup::new();
    // A test never uses the internet, and says so.
    let (code, text) = s.run("", &["update"]);
    assert!(code == 1 && text.contains("development build"), "{text}");
    let answer = s.base.join("releases.json");
    fs::write(&answer, r#"[{"tag_name":"v99.1.0"},{"tag_name":"v99.0.0"}]"#).unwrap();
    let ask = |args: &[&str]| {
        let out = s.command("", args).env("BYEBYTES_RELEASES", &answer).output().unwrap();
        String::from_utf8(out.stdout).unwrap()
    };
    let text = ask(&["update"]);
    assert!(text.contains("Byebytes 99.1.0 is out") && text.contains("https://github.com/debugger22/byebytes/releases/tag/v99.1.0"), "{text}");
    assert_eq!(ask(&["work", "update"]), "{\"newer\":\"99.1.0\"}\n");
    fs::write(&answer, "[]").unwrap();
    assert!(ask(&["update"]).contains("99.1.0"), "it stays known until it is installed");
    assert!(s.store().settings().unwrap().updates);
    ask(&["update", "--daily", "no"]);
    assert!(!s.store().settings().unwrap().updates);
}

#[test]
fn a_rule_from_an_update_waits_for_a_person() {
    let s = Setup::new();
    let target = s.app().join("target");
    let clean = s.clean(&["--yes"]);
    let clean: Vec<&str> = clean.iter().map(String::as_str).collect();
    let rules = || s.ok(&["rules"]);
    assert!(!rules().contains("waits for you"));
    s.ok(&clean);
    assert!(!target.exists());

    // As if the version before this one had looked for something else.
    s.build();
    let met = |reach: &str| bb_store::Met { rule: "rust-target".into(), reach: reach.into(), waits: false };
    s.store().meet(&[met(r#"{"group":"look","folder":["target"]}"#)]).unwrap();
    let text = s.ok(&clean);
    assert!(target.exists() && text.contains("wait for you: rust-target"), "{text}");
    assert!(rules().contains("byebytes rules --allow rust-target"));
    s.store().save_settings(&bb_store::Settings { clean: bb_store::Every::Day, unused_days: 0, ..Default::default() }).unwrap();
    s.ok(&["work", "clean"]);
    assert!(target.exists(), "a schedule leaves it too");

    s.ok(&["rules", "--allow", "rust-target"]);
    assert!(!rules().contains("waits for you"));
    s.ok(&clean);
    assert!(!target.exists());

    s.build();
    assert!(s.ok(&["rules", "--ask", "rust-target"]).contains("only when you choose it"));
    s.ok(&clean);
    assert!(target.exists());
    s.ok(&[&clean[..], &["--only", "rust-target"]].concat());
    assert!(!target.exists(), "naming it is choosing it");
    assert!(s.run("", &["rules", "--allow", "nonsense"]).1.contains("no rule called nonsense"));
}
