//! The real program, on throwaway folders. It gets its own home folder and none of this computer's
//! settings, and is told to refuse anything outside.
#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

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
    let old = SystemTime::now() - Duration::from_secs(86400);
    fs::OpenOptions::new().append(true).open(path).unwrap().set_modified(old).unwrap();
}

fn git(folder: &Path, args: &[&str]) -> String {
    let who = ["-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false", "-c", "core.autocrlf=false"];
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
        let home = self.base.join("home");
        let mut command = Command::new(env!("CARGO_BIN_EXE_byebytes"));
        command.args(args).env_clear().current_dir(&self.base);
        // Windows needs these to start anything at all.
        for name in ["PATH", "SystemRoot", "SYSTEMDRIVE", "TEMP", "TMP", "PATHEXT"] {
            if let Some(value) = std::env::var_os(name) {
                command.env(name, value);
            }
        }
        command.env("HOME", &home).env("USERPROFILE", &home).env("BYEBYTES_ONLY_INSIDE", &self.base).env("BYEBYTES_STOP_AT", stop_at);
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
