//! Whether a newer version of Byebytes is out.

use crate::{Result, Store};
use rusqlite::OptionalExtension;
use semver::Version;

/// Where a version can be read about and downloaded. Made here, so nothing a server says ever
/// becomes an address.
pub fn page(version: &Version) -> String {
    format!("https://github.com/debugger22/byebytes/releases/tag/v{version}")
}

impl Store {
    /// Remember the newest version there is.
    pub fn set_newest(&self, version: &Version) -> Result<()> {
        self.db.execute("INSERT INTO newest (id, version) VALUES (1, ?) ON CONFLICT (id) DO UPDATE SET version = excluded.version", [version.to_string()])?;
        Ok(())
    }

    /// The newest version, if it is newer than this one.
    pub fn newer_than(&self, own: &str) -> Result<Option<Version>> {
        let newest: Option<String> = self.db.query_row("SELECT version FROM newest", [], |r| r.get(0)).optional()?;
        let newest = newest.and_then(|v| Version::parse(&v).ok());
        Ok(newest.filter(|n| Version::parse(own).is_ok_and(|own| *n > own)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_newer_version_counts() {
        let temp = tempfile::tempdir().unwrap();
        let store = Store::open(&temp.path().join("history.db")).unwrap();
        assert_eq!(store.newer_than("0.1.0").unwrap(), None);
        store.set_newest(&Version::new(0, 9, 0)).unwrap();
        store.set_newest(&Version::parse("0.2.0-beta.10").unwrap()).unwrap();
        for (own, newer) in [("0.1.9", true), ("0.2.0-alpha.11", true), ("0.2.0-beta.9", true), ("0.2.0-beta.10", false), ("0.2.0", false), ("odd", false)] {
            assert_eq!(store.newer_than(own).unwrap().is_some(), newer, "{own}");
        }
    }
}
