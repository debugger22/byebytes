//! A newer version installs itself: the real program, a made-up release in a folder, and a made-up
//! home. The release is signed with a key that exists only for the test.
#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

use bb_engine::bb_store::Store;
use std::{fs, path::PathBuf, process::Command};

const NEW: &str = "99.1.0";

struct Setup {
    _temp: tempfile::TempDir,
    base: PathBuf,
    key: minisign::KeyPair,
}

/// The file of a release for the computer the test runs on.
fn file_name(version: &str) -> String {
    let chip = if cfg!(target_arch = "aarch64") { "arm64" } else { "x64" };
    if cfg!(target_os = "macos") {
        format!("byebytes-{version}-macos.zip")
    } else if cfg!(windows) {
        format!("byebytes-{version}-windows-{chip}.msi")
    } else {
        format!("byebytes-{version}-linux-{chip}.tar.gz")
    }
}

fn sum(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

impl Setup {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let base = bb_scan::real_path(temp.path()).unwrap();
        let key = minisign::KeyPair::generate_unencrypted_keypair(minisign::KeyAlgorithm::Ed25519).unwrap();
        let s = Self { _temp: temp, base, key };
        fs::create_dir_all(s.program().parent().unwrap()).unwrap();
        fs::copy(env!("CARGO_BIN_EXE_byebytes"), s.program()).unwrap();
        fs::create_dir_all(s.data()).unwrap();
        fs::create_dir_all(s.home()).unwrap();
        fs::write(s.base.join("releases.json"), format!(r#"[{{"tag_name":"v{NEW}"}}]"#)).unwrap();
        s.release(NEW);
        s
    }

    fn home(&self) -> PathBuf {
        self.base.join("home")
    }

    /// A space in it, as on a Mac.
    fn data(&self) -> PathBuf {
        self.base.join("Application Support/Byebytes")
    }

    fn files(&self) -> PathBuf {
        self.base.join("release")
    }

    /// Where an installer puts the program on this system.
    fn program(&self) -> PathBuf {
        if cfg!(target_os = "macos") {
            self.base.join("Applications/Byebytes.app/Contents/MacOS/byebytes")
        } else if cfg!(windows) {
            self.base.join("AppData/Local/Programs/Byebytes/byebytes.exe")
        } else {
            self.home().join(".local/lib/byebytes/byebytes")
        }
    }

    /// Write a release into the folder. Its install script puts a program there that says the new
    /// version, and writes down what it was told.
    fn release(&self, version: &str) {
        let files = self.files();
        let _ = fs::remove_dir_all(&files);
        fs::create_dir_all(&files).unwrap();
        let script = format!(
            r#"#!/bin/sh
version='{version}'
set -eu
work=$(mktemp -d)
curl -fsS "$BYEBYTES_FROM/SHA256SUMS" -o "$work/list"
curl -fsS "$BYEBYTES_FROM/{file}" -o "$work/file"
printf 'apps=%s link=%s\n' "${{BYEBYTES_APPS:-}}" "${{BYEBYTES_LINK:-}}" > "$HOME/script-ran"
cat "$work/file" >> "$HOME/script-ran"
printf '#!/bin/sh\necho "byebytes {version}"\n' > "$work/new"
chmod +x "$work/new"
mv "$work/new" '{program}'
rm -rf "$work"
"#,
            file = file_name(version),
            program = self.program().display()
        );
        fs::write(files.join("install.sh"), script).unwrap();
        fs::write(files.join(file_name(version)), "the new programs\n").unwrap();
        self.list_and_sign();
    }

    /// The list of what is in the folder now, and its signature.
    fn list_and_sign(&self) {
        let files = self.files();
        let mut list = String::new();
        for name in ["install.sh".to_owned(), file_name(NEW), file_name("0.0.1")] {
            if let Ok(bytes) = fs::read(files.join(&name)) {
                list += &format!("{}  {name}\n", sum(&bytes));
            }
        }
        fs::write(files.join("SHA256SUMS"), &list).unwrap();
        self.sign(&self.key);
    }

    fn sign(&self, key: &minisign::KeyPair) {
        let list = fs::read(self.files().join("SHA256SUMS")).unwrap();
        let signature = minisign::sign(None, &key.sk, std::io::Cursor::new(list), Some("a test release"), None).unwrap();
        fs::write(self.files().join("SHA256SUMS.minisig"), signature.into_string()).unwrap();
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(self.program());
        command.args(args).env_clear().current_dir(&self.base);
        for name in ["PATH", "SystemRoot", "SYSTEMDRIVE", "TEMP", "TMP", "TMPDIR", "PATHEXT"] {
            command.envs(std::env::var_os(name).map(|value| (name, value)));
        }
        command.env("HOME", self.home()).env("USERPROFILE", self.home()).env("LOCALAPPDATA", self.base.join("AppData/Local"));
        command.env("BYEBYTES_DATA", self.data()).env("BYEBYTES_ONLY_INSIDE", &self.base);
        command.env("BYEBYTES_RELEASES", self.base.join("releases.json")).env("BYEBYTES_UPDATE_FROM", self.files());
        command.env("BYEBYTES_UPDATE_KEY", self.key.pk.to_base64());
        command
    }

    fn run(&self, args: &[&str]) -> (i32, String) {
        let out = self.command(args).output().unwrap();
        (out.status.code().unwrap_or(-1), String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr))
    }

    /// The version the program at the installed place says it is.
    fn installed(&self) -> String {
        let out = Command::new(self.program()).arg("--version").output().unwrap();
        String::from_utf8_lossy(&out.stdout).trim().trim_start_matches("byebytes ").to_owned()
    }

    fn store(&self) -> Store {
        Store::open(&self.data().join("history.db")).unwrap()
    }

    /// Nothing was started, nothing was replaced, and nothing was left lying around.
    #[track_caller]
    fn nothing_changed(&self) {
        assert!(!self.home().join("script-ran").exists(), "the install script ran");
        assert_eq!(self.installed(), env!("CARGO_PKG_VERSION"));
        assert!(!self.data().join("update").exists(), "the download was left behind");
    }
}

#[cfg(unix)]
#[test]
fn a_newer_version_installs_itself() {
    let s = Setup::new();
    let (code, text) = s.run(&["update"]);
    assert!(code == 0 && text.contains("Install it with: byebytes update --install"), "{text}");
    s.nothing_changed();

    let (code, text) = s.run(&["update", "--install"]);
    assert!(code == 0 && text.contains(&format!("Byebytes {NEW} is installed")), "{text}");
    assert_eq!(s.installed(), NEW);
    // The script got the files through an address, was told where the app is, and to add no command
    // for the terminal where there was none.
    let ran = fs::read_to_string(s.home().join("script-ran")).unwrap();
    let apps = if cfg!(target_os = "macos") { s.base.join("Applications").display().to_string() } else { String::new() };
    assert_eq!(ran, format!("apps={apps} link=no\nthe new programs\n"));
    assert!(!s.data().join("update").exists(), "the download was left behind");
}

#[cfg(unix)]
#[test]
fn only_a_release_that_is_proven_is_installed() {
    let s = Setup::new();
    let refused = |what: &str, why: &str| {
        let (code, text) = s.run(&["update", "--install"]);
        assert!(code == 1 && text.contains(why), "{what}: {text}");
        s.nothing_changed();
    };
    let files = s.files();

    // Signed by someone else.
    s.sign(&minisign::KeyPair::generate_unencrypted_keypair(minisign::KeyAlgorithm::Ed25519).unwrap());
    refused("another key", "not signed by the key of Byebytes");
    fs::remove_file(files.join("SHA256SUMS.minisig")).unwrap();
    refused("no signature", "SHA256SUMS.minisig is missing");
    fs::write(files.join("SHA256SUMS.minisig"), "not a signature").unwrap();
    refused("a broken signature", "cannot be read");

    // The list was changed after it was signed, to fit other files.
    s.release(NEW);
    fs::write(files.join(file_name(NEW)), "other programs\n").unwrap();
    let list = fs::read_to_string(files.join("SHA256SUMS")).unwrap();
    let changed: String = list
        .lines()
        .map(|l| if l.ends_with(&file_name(NEW)) { format!("{}  {}\n", sum(b"other programs\n"), file_name(NEW)) } else { format!("{l}\n") })
        .collect();
    fs::write(files.join("SHA256SUMS"), changed).unwrap();
    refused("a changed list", "not signed by the key of Byebytes");

    // The list is right, and a file is not the one it names.
    s.release(NEW);
    fs::write(files.join(file_name(NEW)), "other programs\n").unwrap();
    refused("a changed file", "is not the file that the release lists");
    s.release(NEW);
    fs::OpenOptions::new().append(true).open(files.join("install.sh")).unwrap().set_len(10).unwrap();
    refused("a changed script", "install.sh is not the file that the release lists");

    // A real release of an older version, offered as the newest.
    s.release("0.0.1");
    refused("an older version", "0.0.1 is not newer");
    let (code, text) = s.run(&["update", "--from", files.to_str().unwrap()]);
    assert!(code == 1 && text.contains("0.0.1 is not newer"), "{text}");
    s.nothing_changed();

    // A release without a file for this computer.
    s.release(NEW);
    fs::remove_file(files.join(file_name(NEW))).unwrap();
    s.list_and_sign();
    refused("no file for this computer", "the release has no byebytes-99.1.0-");

    // A script that fails says why, and that is passed on.
    s.release(NEW);
    fs::write(files.join("install.sh"), "version='99.1.0'\necho 'Byebytes was not installed: it needs more room.' >&2\nexit 1\n").unwrap();
    s.list_and_sign();
    refused("a script that fails", "it needs more room.");

    // And then the real one goes through.
    s.release(NEW);
    assert_eq!(s.run(&["update", "--install"]).0, 0);
    assert_eq!(s.installed(), NEW);
}

#[cfg(unix)]
#[test]
fn nothing_is_installed_during_a_cleanup() {
    let s = Setup::new();
    let lock = fs::OpenOptions::new().create(true).truncate(false).write(true).open(s.data().join("lock")).unwrap();
    lock.try_lock().unwrap();
    let (code, text) = s.run(&["update", "--install"]);
    assert!(code == 1 && text.contains("a cleanup is running"), "{text}");
    s.nothing_changed();
}

#[cfg(unix)]
#[test]
fn the_agent_installs_when_it_may() {
    let s = Setup::new();
    let ask = || s.run(&["work", "update"]).1;
    let only_told = format!("{{\"newer\":\"{NEW}\"}}\n");

    // Someone has the window open. It offers the update itself.
    let window = fs::OpenOptions::new().create(true).truncate(false).write(true).open(s.data().join("window.lock")).unwrap();
    window.try_lock().unwrap();
    assert_eq!(ask(), only_told);
    s.nothing_changed();
    drop(window);

    assert_eq!(s.run(&["update", "--auto", "no"]).0, 0);
    assert!(!s.store().settings().unwrap().install);
    assert_eq!(ask(), only_told);
    s.nothing_changed();

    let (_, text) = s.run(&["update", "--auto", "yes"]);
    assert!(text.contains("and installs it"), "{text}");
    // A problem is written down for the agent's log, and is no reason to stop the agent's work.
    fs::remove_file(s.files().join("SHA256SUMS.minisig")).unwrap();
    let (code, text) = s.run(&["work", "update"]);
    assert!(code == 0 && text.contains("\"problem\":") && text.contains("is missing"), "{text}");
    s.nothing_changed();

    s.release(NEW);
    let answer: serde_json::Value = serde_json::from_str(&ask()).unwrap();
    assert_eq!(answer, serde_json::json!({ "newer": NEW, "installed": true }));
    assert_eq!(s.installed(), NEW);
}

#[cfg(unix)]
#[test]
fn the_window_gets_one_line_back() {
    let s = Setup::new();
    assert_eq!(s.run(&["work", "install"]), (0, format!("{{\"installed\":\"{NEW}\"}}\n")));
    assert_eq!(s.installed(), NEW);
}

/// The copy that `cargo` built was put there by nobody's installer.
#[test]
fn a_copy_from_elsewhere_only_tells() {
    let s = Setup::new();
    let command = s.command(&["update", "--install"]);
    let mut built = Command::new(env!("CARGO_BIN_EXE_byebytes"));
    built.args(command.get_args()).env_clear().envs(command.get_envs().filter_map(|(name, value)| Some((name, value?))));
    let out = built.output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success() && text.contains(&format!("Byebytes {NEW} is out")) && text.contains("This copy cannot install it"), "{text}");
    assert!(!s.home().join("script-ran").exists());
    let (code, text) = s.run(&["update", "--from", "nowhere"]);
    assert!(code == 1 && !text.is_empty());
}

/// Windows cannot replace a program that runs. So the program proves the download, starts the
/// installer, and ends. This installer is not a real one, and does nothing.
#[cfg(windows)]
#[test]
fn on_windows_the_installer_takes_over() {
    let s = Setup::new();
    fs::write(s.files().join(file_name(NEW)), "other programs\n").unwrap();
    let (code, text) = s.run(&["update", "--install"]);
    assert!(code == 1 && text.contains("is not the file that the release lists"), "{text}");
    s.nothing_changed();

    assert_eq!(s.run(&["update", "--auto", "no"]).0, 0);
    assert!(!s.store().settings().unwrap().install);
    assert_eq!(s.run(&["work", "update"]).1, format!("{{\"newer\":\"{NEW}\"}}\n"));
    s.nothing_changed();

    s.release(NEW);
    assert_eq!(s.run(&["work", "install"]), (0, format!("{{\"started\":\"{NEW}\"}}\n")));
    assert!(s.data().join("update").join(file_name(NEW)).exists(), "the installer needs its file after the program has ended");
}
