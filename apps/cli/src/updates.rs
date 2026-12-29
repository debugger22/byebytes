//! Asks GitHub which versions of Byebytes are out. This is the only thing the app itself uses the
//! internet for. It sends nothing about this computer, and it never downloads or installs anything.

use crate::clean::{Var, data};
use bb_store::{Store, now, page};
use semver::Version;
use serde::Deserialize;
use std::{
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};

const ADDRESS: &str = "https://api.github.com/repos/debugger22/byebytes/releases?per_page=30";
const OWN: &str = env!("CARGO_PKG_VERSION");

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
}

/// The newest version someone with `own` would want. Test versions are only for those who already
/// have one.
fn newest(own: &Version, releases: &[u8]) -> Result<Option<Version>, String> {
    let all: Vec<Release> = serde_json::from_slice(releases).map_err(|_| "GitHub's answer could not be read")?;
    let wanted = all.iter().filter(|r| !r.draft && (!own.pre.is_empty() || !r.prerelease));
    let versions = wanted.filter_map(|r| Version::parse(r.tag_name.strip_prefix('v')?).ok());
    Ok(versions.filter(|v| v.build.is_empty() && (!own.pre.is_empty() || v.pre.is_empty())).max())
}

/// Every system brings its own `curl`, which knows about proxies and certificates.
fn curl() -> PathBuf {
    if cfg!(target_os = "macos") {
        "/usr/bin/curl".into()
    } else if cfg!(windows) {
        std::env::var_os("SystemRoot").map_or_else(|| "C:\\Windows".into(), PathBuf::from).join("System32").join("curl.exe")
    } else {
        "curl".into()
    }
}

fn releases() -> Result<Vec<u8>, String> {
    // Development builds, and so all tests, stay off the internet.
    if cfg!(debug_assertions) {
        let file = std::env::var_os("BYEBYTES_RELEASES").ok_or("a development build does not look for new versions")?;
        return std::fs::read(file).map_err(|e| e.to_string());
    }
    let mut command = Command::new(curl());
    // `--disable` has to come first. It ignores the settings someone has for their own use.
    command.args(["--disable", "--silent", "--fail", "--location", "--proto", "=https", "--max-time", "20", "--max-filesize", "4000000"]);
    command.args(["--user-agent", "byebytes", "--header", "Accept: application/vnd.github+json", ADDRESS]);
    match bb_platform::run(&mut command, None, Duration::from_secs(30)) {
        Some((0, answer)) => Ok(answer),
        Some((code, _)) => Err(format!("GitHub could not be reached (curl said {code})")),
        None => Err("`curl` is missing, or took too long".into()),
    }
}

/// Look, and remember the answer for the window and the menu.
pub fn look(store: &Store) -> Result<Option<Version>, String> {
    // Written down first, so a computer without internet does not ask over and over.
    store.set_mark("update", now()).map_err(|e| e.to_string())?;
    let own = Version::parse(OWN).map_err(|e| e.to_string())?;
    if let Some(newest) = newest(&own, &releases()?)? {
        store.set_newest(&newest).map_err(|e| e.to_string())?;
    }
    store.newer_than(OWN).map_err(|e| e.to_string())
}

pub fn update(home: &Path, var: Var<'_>, daily: Option<bool>) -> Result<String, String> {
    let folder = data(home, var);
    bb_platform::create_private(&folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    let store = Store::open(&folder.join("history.db")).map_err(|e| e.to_string())?;
    if let Some(daily) = daily {
        let mut settings = store.settings().map_err(|e| e.to_string())?;
        settings.updates = daily;
        store.save_settings(&settings).map_err(|e| e.to_string())?;
        let text = if daily {
            "The background agent asks GitHub once a day whether there is a newer version.\n"
        } else {
            "Byebytes no longer looks for newer versions by itself.\n"
        };
        return Ok(text.into());
    }
    Ok(match look(&store)? {
        Some(newer) => format!("Byebytes {newer} is out, and you have {OWN}. Read about it and get it here:\n{}\n", page(&newer)),
        None => format!("You have the newest version, {OWN}.\n"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_right_version_is_offered() {
        let releases = br#"[
            {"tag_name":"v0.3.0","draft":true},
            {"tag_name":"v0.2.0-beta.2","prerelease":true},
            {"tag_name":"v0.2.0-beta.10","prerelease":true},
            {"tag_name":"v0.1.2","prerelease":false,"body":"text"},
            {"tag_name":"v0.1.10"},
            {"tag_name":"v0.1.11","prerelease":true},
            {"tag_name":"nightly"},
            {"tag_name":"v9.0.0/../../../elsewhere"}
        ]"#;
        let newest = |own: &str| newest(&Version::parse(own).unwrap(), releases).unwrap().unwrap().to_string();
        assert_eq!(newest("0.1.0"), "0.1.10");
        assert_eq!(newest("0.1.0-alpha.3"), "0.2.0-beta.10");
        let own = Version::new(0, 1, 0);
        assert_eq!(super::newest(&own, b"[]"), Ok(None));
        assert!(super::newest(&own, b"{\"message\":\"API rate limit exceeded\"}").is_err());
    }
}
