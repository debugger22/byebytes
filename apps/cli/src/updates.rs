//! Asks GitHub which versions of Byebytes are out, and gets a newer one. These are the only things
//! the app itself uses the internet for. It sends nothing about this computer.

use crate::{
    clean::{Var, data},
    install::{Done, From, Here, Request, Way},
};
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
pub fn curl() -> PathBuf {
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

/// What `byebytes update` was asked to do.
#[derive(Default)]
pub struct Asked {
    pub daily: Option<bool>,
    pub auto: Option<bool>,
    pub install: bool,
    pub from: Option<PathBuf>,
}

fn open_store(home: &Path, var: Var<'_>) -> Result<(PathBuf, Store), String> {
    let folder = data(home, var);
    bb_platform::create_private(&folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    let store = Store::open(&folder.join("history.db")).map_err(|e| e.to_string())?;
    Ok((folder, store))
}

/// A folder with a release, from a test or from someone trying a release before it is public.
fn source(var: Var<'_>, from: Option<&Path>) -> From {
    let test = if cfg!(debug_assertions) { var("BYEBYTES_UPDATE_FROM").map(PathBuf::from) } else { None };
    from.map(Path::to_owned).or(test).map_or(From::Site, From::Folder)
}

/// Whether the window is open. The installer on Windows has to close it, and nobody likes that.
fn window_is_open(folder: &Path) -> bool {
    let lock = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(folder.join("window.lock"));
    lock.is_ok_and(|lock| lock.try_lock().is_err())
}

/// Get a version and put it in the place of this one. `version` is the one to get from the site.
pub fn install(home: &Path, var: Var<'_>, version: Option<bb_store::Version>, from: Option<&Path>, reopen: bool) -> Result<Done, String> {
    let program = std::env::current_exe().map_err(|e| e.to_string())?;
    let folder = data(home, var);
    let from = source(var, from);
    let version = if matches!(from, From::Site) { version } else { None };
    let request = Request { here: Here::now(&program, home), data: &folder, from, version, reopen };
    // No cleanup starts while the programs change, and none is cut off by it.
    let hold = || {
        crate::clean::open(home, var)
            .map_err(|e| if e == bb_engine::Error::Busy.to_string() { "a cleanup is running. Try again when it is done".into() } else { e })
    };
    crate::install::install(&request, var, hold)
}

fn told(done: &Done) -> String {
    match done {
        Done::Installed(version) if version.to_string() == OWN => format!("Byebytes {version} is installed again.\n"),
        Done::Installed(version) => format!("Byebytes {version} is installed. You had {OWN}.\n"),
        Done::Started(version) => format!("The installer for Byebytes {version} is running. It closes Byebytes, and takes a few seconds.\n"),
    }
}

pub fn update(home: &Path, var: Var<'_>, asked: &Asked) -> Result<String, String> {
    let (_, store) = open_store(home, var)?;
    if asked.daily.is_some() || asked.auto.is_some() {
        let mut settings = store.settings().map_err(|e| e.to_string())?;
        settings.updates = asked.daily.unwrap_or(settings.updates);
        settings.install = asked.auto.unwrap_or(settings.install);
        store.save_settings(&settings).map_err(|e| e.to_string())?;
        let text = match (settings.updates, settings.install) {
            (false, _) => "Byebytes no longer looks for newer versions by itself.\n",
            (true, true) => "The background agent asks GitHub once a day whether there is a newer version, and installs it.\n",
            (true, false) => "The background agent asks GitHub once a day whether there is a newer version, and only tells you.\n",
        };
        return Ok(text.into());
    }
    if let Some(folder) = &asked.from {
        drop(store);
        return install(home, var, None, Some(folder), false).map(|done| told(&done));
    }
    let Some(newer) = look(&store)? else { return Ok(format!("You have the newest version, {OWN}.\n")) };
    let program = std::env::current_exe().map_err(|e| e.to_string())?;
    let way = Here::now(&program, home).way();
    let by_hand = |why: &str| format!("Byebytes {newer} is out, and you have {OWN}. This copy cannot install it: {why}.\n{}\n", page(&newer));
    match way {
        Way::ByHand(why) => Ok(by_hand(&why)),
        _ if !crate::install::can_check(var) => Ok(by_hand("it cannot prove where a download is from")),
        _ if asked.install => {
            drop(store);
            install(home, var, Some(newer), None, false).map(|done| told(&done))
        }
        _ => Ok(format!("Byebytes {newer} is out, and you have {OWN}. Install it with: byebytes update --install\n{}\n", page(&newer))),
    }
}

/// The daily look of the agent. One line of JSON says what it found, and what came of it.
pub fn look_and_install(home: &Path, var: Var<'_>) -> Result<String, String> {
    let (folder, store) = open_store(home, var)?;
    let Some(newer) = look(&store)? else { return Ok("{\"newer\":null}\n".into()) };
    let settings = store.settings().map_err(|e| e.to_string())?;
    let program = std::env::current_exe().map_err(|e| e.to_string())?;
    let can = settings.install && crate::install::can_check(var) && !matches!(Here::now(&program, home).way(), Way::ByHand(_));
    // With the window open, the window offers it. Its programs are not changed under it.
    if !can || window_is_open(&folder) {
        return Ok(format!("{{\"newer\":\"{newer}\"}}\n"));
    }
    drop(store);
    let answer = match install(home, var, Some(newer.clone()), None, false) {
        Ok(Done::Installed(_)) => serde_json::json!({ "newer": newer.to_string(), "installed": true }),
        Ok(Done::Started(_)) => serde_json::json!({ "newer": newer.to_string(), "started": true }),
        Err(why) => serde_json::json!({ "newer": newer.to_string(), "problem": why }),
    };
    Ok(format!("{answer}\n"))
}

/// For the window and the menu of the icon, after a click. One line of JSON.
pub fn install_after_click(home: &Path, var: Var<'_>, reopen: bool) -> Result<String, String> {
    let (_, store) = open_store(home, var)?;
    let newer = match store.newer_than(OWN).map_err(|e| e.to_string())? {
        Some(newer) => newer,
        None => look(&store)?.ok_or_else(|| format!("{OWN} is the newest version"))?,
    };
    drop(store);
    Ok(match install(home, var, Some(newer), None, reopen)? {
        Done::Installed(version) => format!("{{\"installed\":\"{version}\"}}\n"),
        Done::Started(version) => format!("{{\"started\":\"{version}\"}}\n"),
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
