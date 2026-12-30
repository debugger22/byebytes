//! What the background agent remembers: settings, free space over time, what each scan found, and
//! which notifications were shown.

use crate::{Result, Store, number, text};
use rusqlite::{OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

const DAY: u64 = 24 * 60 * 60;

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Every {
    /// Only by hand.
    #[default]
    Off,
    Day,
    /// On Sundays.
    Week,
    /// On the last Sunday.
    Month,
}

/// How the window looks.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Shade {
    #[default]
    Dark,
    Light,
    /// Whatever the computer uses.
    Computer,
}

/// What people can change. A setting this version does not know is ignored, and one that is missing
/// gets its default, so older and newer versions can share a file.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct Settings {
    pub clean: Every,
    /// The hour it is due, by the clock on the wall.
    pub hour: u8,
    /// Scheduled cleanups may also remove what tools download again.
    pub downloads: bool,
    /// Scheduled cleanups skip what was used in the last days.
    pub unused_days: u64,
    /// Clean the safest things when less than this is free.
    pub keep_free: Option<u64>,
    pub warn_low: bool,
    pub warn_built_up: bool,
    pub warn_dropping: bool,
    /// Folders to scan. Empty means the home folder.
    pub folders: Vec<PathBuf>,
    /// Rules that wait for a person. Nothing they find goes by itself. When read, it also has the
    /// rules that an update brought and nobody has decided about.
    pub ask: Vec<String>,
    /// Look once a day whether a newer version is out.
    pub updates: bool,
    /// Install a newer version without asking, when the daily look finds one.
    pub install: bool,
    pub shade: Shade,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            clean: Every::Off,
            hour: 9,
            downloads: false,
            unused_days: 14,
            keep_free: None,
            warn_low: true,
            warn_built_up: true,
            warn_dropping: true,
            folders: vec![],
            ask: vec![],
            updates: true,
            install: true,
            shade: Shade::Dark,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Scan {
    pub id: i64,
    pub time: u64,
    pub took_ms: u64,
    pub free: Option<u64>,
}

/// One thing a scan found.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Found {
    pub path: PathBuf,
    pub rule: String,
    pub name: String,
    pub used: u64,
    pub frees: u64,
    pub changed: Option<u64>,
    /// Safe enough to offer in one click.
    pub sure: bool,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum AlertKind {
    Low,
    BuiltUp,
    Dropping,
    /// Not a notification: someone chose it from the menu.
    Asked,
}

impl AlertKind {
    const ALL: [Self; 4] = [Self::Low, Self::BuiltUp, Self::Dropping, Self::Asked];

    fn name(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::BuiltUp => "built-up",
            Self::Dropping => "dropping",
            Self::Asked => "asked",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Alert {
    pub id: i64,
    pub time: u64,
    pub kind: AlertKind,
    pub offered: u64,
    /// `clean`, `look` or `dismiss`, once someone has answered.
    pub answer: Option<String>,
}

fn count(r: &Row<'_>, name: &str) -> rusqlite::Result<u64> {
    r.get::<_, i64>(name).map(|n| u64::try_from(n).unwrap_or(0))
}

impl Store {
    pub fn settings(&self) -> Result<Settings> {
        let found: Option<String> = self.db.query_row("SELECT value FROM settings", [], |r| r.get(0)).optional()?;
        let mut settings: Settings = found.and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        // These are kept apart, so that a window which was open during an update cannot lose them.
        for rule in self.waiting()? {
            if !settings.ask.contains(&rule) {
                settings.ask.push(rule);
            }
        }
        Ok(settings)
    }

    pub fn save_settings(&self, settings: &Settings) -> Result<()> {
        let value = serde_json::to_string(settings).map_err(|e| rusqlite::Error::ToSqlConversionFailure(e.into()))?;
        self.db.execute("INSERT INTO settings (id, value) VALUES (1, ?) ON CONFLICT (id) DO UPDATE SET value = excluded.value", [value])?;
        Ok(())
    }

    /// When something last happened.
    pub fn mark(&self, name: &str) -> Result<Option<u64>> {
        Ok(self.db.query_row("SELECT time FROM marks WHERE name = ?", [name], |r| count(r, "time")).optional()?)
    }

    pub fn set_mark(&self, name: &str, time: u64) -> Result<()> {
        self.db.execute("INSERT INTO marks (name, time) VALUES (?, ?) ON CONFLICT (name) DO UPDATE SET time = excluded.time", params![name, number(time)])?;
        Ok(())
    }

    /// Remember how much is free. Every sample is kept for two days, then one an hour.
    pub fn add_sample(&self, time: u64, free: u64, total: u64) -> Result<()> {
        self.db.execute("INSERT OR REPLACE INTO disk_samples (time, free, total) VALUES (?, ?, ?)", params![number(time), number(free), number(total)])?;
        if time % 3600 < 60 {
            self.db.execute(
                "DELETE FROM disk_samples WHERE time < ?1 AND time NOT IN (SELECT min(time) FROM disk_samples WHERE time < ?1 GROUP BY time / 3600)",
                [number(time.saturating_sub(2 * DAY))],
            )?;
        }
        Ok(())
    }

    /// Free space over time, oldest first.
    pub fn samples(&self, since: u64) -> Result<Vec<(u64, u64)>> {
        let mut ask = self.db.prepare("SELECT time, free FROM disk_samples WHERE time >= ? ORDER BY time")?;
        let rows = ask.query_map([number(since)], |r| Ok((count(r, "time")?, count(r, "free")?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Remember what a scan found. The latest is kept, and the first of each day for 90 days.
    pub fn add_scan(&mut self, time: u64, took_ms: u64, folders: u64, free: Option<u64>, found: &[Found]) -> Result<i64> {
        let change = self.db.transaction()?;
        change.execute(
            "INSERT INTO scans (time, took_ms, folders, free) VALUES (?, ?, ?, ?)",
            params![number(time), number(took_ms), number(folders), free.map(number)],
        )?;
        let id = change.last_insert_rowid();
        {
            let mut add = change.prepare("INSERT OR IGNORE INTO items (scan, path, rule, name, used, frees, changed, sure) VALUES (?, ?, ?, ?, ?, ?, ?, ?)")?;
            // A name that is not text cannot be written down, so it is left out here.
            for f in found.iter().filter(|f| f.path.to_str().is_some()) {
                add.execute(params![id, text(&f.path)?, f.rule, f.name, number(f.used), number(f.frees), f.changed.map(number), f.sure])?;
            }
        }
        change.execute(
            "DELETE FROM scans WHERE time < ?1 OR (id != ?2 AND id NOT IN (SELECT min(id) FROM scans GROUP BY time / 86400))",
            params![number(time.saturating_sub(90 * DAY)), id],
        )?;
        change.commit()?;
        Ok(id)
    }

    pub fn last_scan(&self) -> Result<Option<Scan>> {
        self.scan_where("1 ORDER BY id DESC", 0)
    }

    /// The latest scan from before a moment, or else the oldest one there is.
    pub fn scan_before(&self, time: u64) -> Result<Option<Scan>> {
        let before = self.scan_where("time <= ? ORDER BY id DESC", time)?;
        if before.is_some() { Ok(before) } else { self.scan_where("1 ORDER BY id", 0) }
    }

    fn scan_where(&self, which: &str, time: u64) -> Result<Option<Scan>> {
        let mut ask = self.db.prepare(&format!("SELECT id, time, took_ms, free FROM scans WHERE {which} LIMIT 1"))?;
        let read = |r: &Row<'_>| {
            let free = r.get::<_, Option<i64>>("free")?.and_then(|n| u64::try_from(n).ok());
            Ok(Scan { id: r.get("id")?, time: count(r, "time")?, took_ms: count(r, "took_ms")?, free })
        };
        Ok(if ask.parameter_count() == 1 { ask.query_row([number(time)], read) } else { ask.query_row([], read) }.optional()?)
    }

    pub fn found(&self, scan: i64) -> Result<Vec<Found>> {
        let mut ask = self.db.prepare("SELECT * FROM items WHERE scan = ? ORDER BY frees DESC, path")?;
        let rows = ask.query_map([scan], |r| {
            Ok(Found {
                path: r.get::<_, String>("path")?.into(),
                rule: r.get("rule")?,
                name: r.get("name")?,
                used: count(r, "used")?,
                frees: count(r, "frees")?,
                changed: r.get::<_, Option<i64>>("changed")?.and_then(|n| u64::try_from(n).ok()),
                sure: r.get("sure")?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// When something was last removed, held or put back.
    pub fn last_change(&self) -> Result<Option<u64>> {
        let time: Option<i64> = self.db.query_row("SELECT max(changed) FROM removals WHERE state != 'skipped'", [], |r| r.get(0))?;
        Ok(time.and_then(|t| u64::try_from(t).ok()))
    }

    /// When this folder was last removed for good.
    pub fn last_removed(&self, path: &std::path::Path) -> Result<Option<u64>> {
        let time: Option<i64> = self.db.query_row("SELECT max(changed) FROM removals WHERE path = ? AND state = 'removed'", [text(path)?], |r| r.get(0))?;
        Ok(time.and_then(|t| u64::try_from(t).ok()))
    }

    /// Write down a notification and exactly what it offers, before it is shown.
    pub fn add_alert(&mut self, time: u64, kind: AlertKind, offer: &[Found]) -> Result<Alert> {
        let offered = offer.iter().map(|f| f.frees).sum();
        let change = self.db.transaction()?;
        change.execute("INSERT INTO alerts (time, kind, offered) VALUES (?, ?, ?)", params![number(time), kind.name(), number(offered)])?;
        let id = change.last_insert_rowid();
        for f in offer {
            change.execute("INSERT INTO offers (alert, path) VALUES (?, ?)", params![id, text(&f.path)?])?;
        }
        change.commit()?;
        Ok(Alert { id, time, kind, offered, answer: None })
    }

    pub fn answer_alert(&self, id: i64, answer: &str) -> Result<()> {
        self.db.execute("UPDATE alerts SET answer = ? WHERE id = ?", params![answer, id])?;
        Ok(())
    }

    /// Notifications since a moment, oldest first.
    pub fn alerts(&self, since: u64) -> Result<Vec<Alert>> {
        let mut ask = self.db.prepare("SELECT id, time, kind, offered, answer FROM alerts WHERE time >= ? ORDER BY id")?;
        let rows = ask.query_map([number(since)], |r| {
            let kind: String = r.get("kind")?;
            let kind = AlertKind::ALL.into_iter().find(|k| k.name() == kind).ok_or_else(|| rusqlite::Error::InvalidColumnName("kind".into()))?;
            Ok(Alert { id: r.get("id")?, time: count(r, "time")?, kind, offered: count(r, "offered")?, answer: r.get("answer")? })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// What one notification offered.
    pub fn offer(&self, alert: i64) -> Result<Vec<PathBuf>> {
        let mut ask = self.db.prepare("SELECT path FROM offers WHERE alert = ?")?;
        let rows = ask.query_map([alert], |r| r.get::<_, String>(0).map(PathBuf::from))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> (tempfile::TempDir, Store) {
        let temp = tempfile::tempdir().unwrap();
        let store = Store::open(&temp.path().join("history.db")).unwrap();
        (temp, store)
    }

    fn found(path: &str, frees: u64) -> Found {
        Found { path: path.into(), rule: "r".into(), name: "R".into(), used: frees, frees, changed: Some(1), sure: true }
    }

    #[test]
    fn settings_survive_other_versions() {
        let (_temp, store) = store();
        assert_eq!(store.settings().unwrap(), Settings::default());
        assert_eq!(Settings::default().clean, Every::Off, "nothing is cleaned until someone chooses it");
        let changed = Settings { clean: Every::Week, keep_free: Some(5), ..Settings::default() };
        store.save_settings(&changed).unwrap();
        assert_eq!(store.settings().unwrap(), changed);
        store.db.execute("UPDATE settings SET value = '{\"clean\":\"day\",\"from-the-future\":1}'", []).unwrap();
        assert_eq!(store.settings().unwrap(), Settings { clean: Every::Day, ..Settings::default() });
        store.db.execute("UPDATE settings SET value = 'broken'", []).unwrap();
        assert_eq!(store.settings().unwrap(), Settings::default());
    }

    #[test]
    fn old_samples_and_scans_are_thinned() {
        let (_temp, mut store) = store();
        // Thousands of writes, and this test does not cut the power.
        store.db.pragma_update(None, "synchronous", "OFF").unwrap();
        for minute in 0..4 * 24 * 60 {
            if minute % 5 == 0 {
                store.add_sample(minute * 60, minute, 9).unwrap();
            }
        }
        let kept = store.samples(0).unwrap();
        assert!((600..700).contains(&kept.len()), "{}", kept.len());
        for hour in 0..100 * 24 {
            store.add_scan(hour * 3600, 5, 1, Some(hour), &[found("/a", hour), found("/b", 1)]).unwrap();
        }
        let scans: i64 = store.db.query_row("SELECT count(*) FROM scans", [], |r| r.get(0)).unwrap();
        let items: i64 = store.db.query_row("SELECT count(*) FROM items", [], |r| r.get(0)).unwrap();
        assert!((88..=93).contains(&scans) && items == scans * 2, "{scans} {items}");
        let last = store.last_scan().unwrap().unwrap();
        assert_eq!(last.free, Some(2399));
        assert_eq!(store.found(last.id).unwrap()[0], found("/a", 2399));
        assert!(store.scan_before(50 * 86400).unwrap().unwrap().time <= 50 * 86400);
        assert!(store.scan_before(0).unwrap().is_some());
    }

    #[test]
    fn an_alert_remembers_its_offer() {
        let (_temp, mut store) = store();
        let alert = store.add_alert(7, AlertKind::BuiltUp, &[found("/a", 3), found("/b", 4)]).unwrap();
        assert_eq!(alert.offered, 7);
        store.answer_alert(alert.id, "clean").unwrap();
        assert_eq!(store.alerts(7).unwrap(), [Alert { answer: Some("clean".into()), ..alert.clone() }]);
        assert!(store.alerts(8).unwrap().is_empty());
        assert_eq!(store.offer(alert.id).unwrap(), [PathBuf::from("/a"), "/b".into()]);
        assert_eq!(store.mark("x").unwrap(), None);
        store.set_mark("x", 5).unwrap();
        store.set_mark("x", 6).unwrap();
        assert_eq!(store.mark("x").unwrap(), Some(6));
    }

    #[test]
    fn two_programs_can_open_a_new_file_at_once() {
        let temp = tempfile::tempdir().unwrap();
        let file = temp.path().join("history.db");
        std::thread::scope(|s| {
            for _ in 0..8 {
                s.spawn(|| Store::open(&file).unwrap().settings().unwrap());
            }
        });
    }
}
