//! Which rules this computer has met. A rule that is new, or goes further than it did, waits until
//! someone allows it.

use crate::{Result, Store};
use rusqlite::params;
use std::collections::BTreeMap;

/// One rule, and what it can reach, in words only the rules understand.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Met {
    pub rule: String,
    pub reach: String,
    pub waits: bool,
}

impl Store {
    /// What each rule could reach when it was last seen.
    pub fn met(&self) -> Result<BTreeMap<String, String>> {
        let mut ask = self.db.prepare("SELECT rule, reach FROM met")?;
        let rows = ask.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Write down all of these at once. A rule that waits keeps waiting.
    pub fn meet(&self, rules: &[Met]) -> Result<()> {
        let change = self.db.unchecked_transaction()?;
        for met in rules {
            change.execute(
                "INSERT INTO met (rule, reach, waits) VALUES (?, ?, ?)
                 ON CONFLICT (rule) DO UPDATE SET reach = excluded.reach, waits = max(waits, excluded.waits)",
                params![met.rule, met.reach, met.waits],
            )?;
        }
        Ok(change.commit()?)
    }

    /// The rules that wait until someone allows them.
    pub fn waiting(&self) -> Result<Vec<String>> {
        let mut ask = self.db.prepare("SELECT rule FROM met WHERE waits ORDER BY rule")?;
        let rows = ask.query_map([], |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Someone decided about these, whatever they chose.
    pub fn stop_waiting(&self, rules: &[String]) -> Result<()> {
        for rule in rules {
            self.db.execute("UPDATE met SET waits = 0 WHERE rule = ?", [rule])?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Settings;

    #[test]
    fn a_rule_waits_until_someone_decides() {
        let temp = tempfile::tempdir().unwrap();
        let store = Store::open(&temp.path().join("history.db")).unwrap();
        let met = |rule: &str, reach: &str, waits| Met { rule: rule.into(), reach: reach.into(), waits };
        store.save_settings(&Settings { ask: vec!["mine".into()], ..Settings::default() }).unwrap();
        store.meet(&[met("a", "1", false), met("b", "1", true)]).unwrap();
        assert_eq!(store.settings().unwrap().ask, ["mine", "b"]);
        // Seen again without a change, and settings saved by a window that knew nothing of it.
        store.meet(&[met("b", "2", false)]).unwrap();
        store.save_settings(&Settings::default()).unwrap();
        assert_eq!(store.settings().unwrap().ask, ["b"]);
        assert_eq!(store.met().unwrap()["b"], "2");
        store.stop_waiting(&["b".into()]).unwrap();
        assert!(store.settings().unwrap().ask.is_empty() && store.waiting().unwrap().is_empty());
    }
}
