//! Notices when this program was replaced by another version, or removed, while it runs. Then the
//! new version should take over, or nothing should be left behind that starts at login.

use bb_platform::FileId;
use std::{
    fs, io,
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime},
};

/// A copy can take a moment, so wait until the new file stays the same.
const SETTLED: Duration = Duration::from_secs(30);
/// An installer may take the old file away long before the new one arrives.
const GONE: Duration = Duration::from_secs(10 * 60);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Fate {
    Same,
    Replaced,
    Gone,
}

type Stamp = (Option<FileId>, u64, Option<SystemTime>);

pub struct Own {
    path: PathBuf,
    first: Option<Stamp>,
    /// Something else that was there last time, and since when. `None` for no file.
    other: Option<(Option<Stamp>, Instant)>,
}

fn stamp(path: &Path) -> io::Result<Stamp> {
    let meta = fs::metadata(path)?;
    Ok((bb_platform::identity(path), meta.len(), meta.modified().ok()))
}

impl Own {
    pub fn new(path: &Path) -> Self {
        Self { path: path.into(), first: stamp(path).ok(), other: None }
    }

    pub fn fate(&mut self, now: Instant) -> Fate {
        let found = match stamp(&self.path) {
            Ok(found) => Some(found),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(_) => return Fate::Same,
        };
        if self.first.is_none() || found == self.first {
            self.other = None;
            return Fate::Same;
        }
        let since = match self.other {
            Some((before, since)) if before == found => since,
            _ => {
                self.other = Some((found, now));
                now
            }
        };
        match (found, now.saturating_duration_since(since)) {
            (Some(_), waited) if waited >= SETTLED => Fate::Replaced,
            (None, waited) if waited >= GONE => Fate::Gone,
            _ => Fate::Same,
        }
    }
}

/// Take away what starts `program` at login, unless it starts another copy by now. Windows
/// removes its own entry when Byebytes is uninstalled.
pub fn forget(home: &Path, program: &Path) {
    if let Some(file) = bb_platform::login_file(home) {
        forget_in(&file, program);
    }
}

fn forget_in(file: &Path, program: &Path) {
    let names_us = |text: &str| program.to_str().is_some_and(|p| text.contains(p));
    if fs::read_to_string(file).is_ok_and(|t| names_us(&t)) {
        let _ = fs::remove_file(file);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_version_and_an_empty_place_are_noticed() {
        let temp = tempfile::tempdir().unwrap();
        let program = temp.path().join("byebytes-agent");
        fs::write(&program, "old").unwrap();
        let mut own = Own::new(&program);
        let start = Instant::now();
        let at = |seconds| start + Duration::from_secs(seconds);
        assert_eq!(own.fate(at(0)), Fate::Same);

        fs::remove_file(&program).unwrap();
        assert_eq!(own.fate(at(60)), Fate::Same);
        assert_eq!(own.fate(at(120)), Fate::Same);
        fs::write(&program, "half of the new").unwrap();
        assert_eq!(own.fate(at(180)), Fate::Same);
        fs::write(&program, "all of the new version").unwrap();
        assert_eq!(own.fate(at(240)), Fate::Same, "it is still being copied");
        assert_eq!(own.fate(at(300)), Fate::Replaced);

        let mut own = Own::new(&program);
        fs::remove_file(&program).unwrap();
        assert_eq!(own.fate(at(300)), Fate::Same);
        assert_eq!(own.fate(at(800)), Fate::Same);
        assert_eq!(own.fate(at(900)), Fate::Gone);
        assert_eq!(Own::new(&program).fate(at(9999)), Fate::Same, "it was never there, so nothing is known");
    }

    #[test]
    fn only_its_own_login_entry_goes() {
        let temp = tempfile::tempdir().unwrap();
        let file = temp.path().join("entry");
        let ours = Path::new("/apps/one/byebytes-agent");
        fs::write(&file, "<string>/apps/two/byebytes-agent</string>").unwrap();
        forget_in(&file, ours);
        assert!(file.exists());
        fs::write(&file, "<string>/apps/one/byebytes-agent</string>").unwrap();
        forget_in(&file, ours);
        assert!(!file.exists());
    }
}
