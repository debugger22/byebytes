//! Numbers for people who like numbers. Nothing here changes the history.

use crate::{Found, Result, Store, number};
use rusqlite::{Connection, OpenFlags, OptionalExtension, params, types::ValueRef};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::mpsc,
    time::Duration,
};

const DAY: u64 = 24 * 60 * 60;
/// How many rows one question may return, and how long it may take.
const ROWS: usize = 200;
const PATIENCE: Duration = Duration::from_secs(3);

/// The least that counts as growth.
const GROWTH: u64 = 1_000_000;

/// What takes more space than at an earlier moment.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Growth {
    /// The two scans that were compared.
    pub from: u64,
    pub to: u64,
    /// How much less is free, if it is less and both scans wrote it down.
    pub lost: Option<u64>,
    /// How much more the folders take, all together.
    pub more: u64,
    /// The largest first.
    pub folders: Vec<Grown>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Grown {
    pub path: PathBuf,
    pub rule: String,
    pub name: String,
    pub more: u64,
}

/// What takes more than before, largest first.
fn compare(before: &[Found], after: Vec<Found>) -> Vec<Grown> {
    let old: HashMap<&Path, u64> = before.iter().map(|f| (f.path.as_path(), f.used)).collect();
    let mut all: Vec<Grown> = after
        .into_iter()
        .map(|f| Grown { more: f.used.saturating_sub(old.get(f.path.as_path()).copied().unwrap_or(0)), path: f.path, rule: f.rule, name: f.name })
        .filter(|g| g.more >= GROWTH)
        .collect();
    all.sort_by(|a, b| b.more.cmp(&a.more).then_with(|| a.path.cmp(&b.path)));
    all
}

/// What one rule removed in one hour.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Removed {
    pub time: u64,
    pub rule: String,
    pub frees: u64,
}

/// How free space changed in one cleanup.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Cleanup {
    pub time: u64,
    pub before: u64,
    pub after: u64,
    pub freed: u64,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Records {
    /// The folder, its size, and when it went.
    pub biggest: Option<(PathBuf, u64, u64)>,
    /// How many files, in how many folders, and when.
    pub most_files: Option<(u64, u64, u64)>,
    /// The folder that was removed most often, and how often.
    pub repeat: Option<(PathBuf, u64)>,
}

/// The answer to a question in SQL.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Table {
    pub columns: Vec<String>,
    pub rows: Vec<Vec<String>>,
    /// There were more rows than fit.
    pub more: bool,
}

/// Easier names than the ones inside, and these stay the same when the insides change.
const VIEWS: &str = "
    CREATE TEMP VIEW removed AS
        SELECT rule AS kind, name, path, frees AS bytes, files, datetime(changed, 'unixepoch', 'localtime') AS removed_at
        FROM main.removals WHERE state = 'removed';
    CREATE TEMP VIEW found AS
        SELECT rule AS kind, name, path, used AS bytes, datetime(changed, 'unixepoch', 'localtime') AS changed_at
        FROM main.items WHERE scan = (SELECT max(id) FROM main.scans);
    CREATE TEMP VIEW free_space AS
        SELECT datetime(time, 'unixepoch', 'localtime') AS at, free AS bytes, total FROM main.disk_samples;
";

/// Write every removal to a CSV file.
pub fn export(file: &Path, to: &Path) -> std::result::Result<(), String> {
    use std::io::Write;
    let text = |e: rusqlite::Error| e.to_string();
    let db = Connection::open_with_flags(file, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX).map_err(text)?;
    db.execute_batch(VIEWS).map_err(text)?;
    let mut asked = db.prepare("SELECT removed_at, kind, name, path, bytes, files FROM removed ORDER BY removed_at").map_err(text)?;
    let mut rows = asked.query([]).map_err(text)?;
    let mut out = std::io::BufWriter::new(std::fs::File::create(to).map_err(|e| e.to_string())?);
    writeln!(out, "removed_at,kind,name,path,bytes,files").map_err(|e| e.to_string())?;
    while let Some(row) = rows.next().map_err(text)? {
        let quoted = |i: usize| row.get::<_, String>(i).map(|t| format!("\"{}\"", t.replace('"', "\"\"")));
        let number = |i: usize| row.get::<_, i64>(i);
        let line = (|| Ok(format!("{},{},{},{},{},{}", quoted(0)?, quoted(1)?, quoted(2)?, quoted(3)?, number(4)?, number(5)?)))().map_err(text)?;
        writeln!(out, "{line}").map_err(|e| e.to_string())?;
    }
    out.flush().map_err(|e| e.to_string())
}

/// Answer a question in SQL. The file is opened for reading only, so no question can change it.
pub fn ask(file: &Path, question: &str) -> std::result::Result<Table, String> {
    let words = |e: rusqlite::Error| match e {
        rusqlite::Error::SqliteFailure(e, _) if e.code == rusqlite::ErrorCode::OperationInterrupted => "That took too long.".to_owned(),
        rusqlite::Error::SqlInputError { msg, .. } | rusqlite::Error::SqliteFailure(_, Some(msg)) => msg,
        rusqlite::Error::MultipleStatement => "Ask one question at a time.".into(),
        e => e.to_string(),
    };
    let db = Connection::open_with_flags(file, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX).map_err(words)?;
    db.busy_timeout(PATIENCE).map_err(words)?;
    db.execute_batch(VIEWS).map_err(words)?;
    let first = question.trim_start().get(..7).unwrap_or_default().to_uppercase();
    if !matches!(first.trim_end(), "SELECT" | "WITH" | "EXPLAIN") && !first.starts_with("WITH ") {
        return Err("Start with SELECT.".into());
    }
    let (done, wait) = mpsc::channel::<()>();
    let stop = db.get_interrupt_handle();
    std::thread::spawn(move || {
        if wait.recv_timeout(PATIENCE) == Err(mpsc::RecvTimeoutError::Timeout) {
            stop.interrupt();
        }
    });
    let mut asked = db.prepare(question.trim().trim_end_matches(';')).map_err(words)?;
    let mut table = Table { columns: asked.column_names().map(str::to_owned).collect(), ..Table::default() };
    let mut rows = asked.query([]).map_err(words)?;
    while let Some(row) = rows.next().map_err(words)? {
        if table.rows.len() == ROWS {
            table.more = true;
            break;
        }
        let one = (0..table.columns.len()).map(|i| {
            Ok(match row.get_ref(i)? {
                ValueRef::Null => String::new(),
                ValueRef::Integer(n) => n.to_string(),
                ValueRef::Real(n) => n.to_string(),
                ValueRef::Text(t) => String::from_utf8_lossy(t).into_owned(),
                ValueRef::Blob(b) => format!("{} bytes", b.len()),
            })
        });
        table.rows.push(one.collect::<rusqlite::Result<_>>().map_err(words)?);
    }
    drop(done);
    Ok(table)
}

fn count(n: i64) -> u64 {
    u64::try_from(n).unwrap_or(0)
}

impl Store {
    /// What was removed since a time, by rule and hour, oldest first.
    pub fn removed_since(&self, time: u64) -> Result<Vec<Removed>> {
        let mut ask = self.db.prepare(
            "SELECT changed / 3600 * 3600 AS hour, rule, sum(frees) FROM removals WHERE state = 'removed' AND changed >= ? GROUP BY hour, rule ORDER BY hour",
        )?;
        let rows = ask.query_map([number(time)], |r| Ok(Removed { time: count(r.get(0)?), rule: r.get(1)?, frees: count(r.get(2)?) }))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Cleanups that removed something since a time, oldest first.
    pub fn cleanups_since(&self, time: u64) -> Result<Vec<Cleanup>> {
        let mut ask = self.db.prepare(
            "SELECT c.started, c.free_before, c.free_after, sum(r.frees) FROM cleanups c JOIN removals r ON r.cleanup = c.id AND r.state = 'removed'
             WHERE c.started >= ? AND c.free_before IS NOT NULL AND c.free_after IS NOT NULL GROUP BY c.id ORDER BY c.started",
        )?;
        let rows = ask.query_map([number(time)], |r| {
            Ok(Cleanup { time: count(r.get(0)?), before: count(r.get(1)?), after: count(r.get(2)?), freed: count(r.get(3)?) })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn records(&self) -> Result<Records> {
        let path = |r: &rusqlite::Row<'_>| r.get::<_, String>(0).map(PathBuf::from);
        Ok(Records {
            biggest: self
                .db
                .query_row("SELECT path, frees, changed FROM removals WHERE state = 'removed' ORDER BY frees DESC, id LIMIT 1", [], |r| {
                    Ok((path(r)?, count(r.get(1)?), count(r.get(2)?)))
                })
                .optional()?,
            most_files: self
                .db
                .query_row(
                    "SELECT sum(files) AS n, count(*), max(changed) FROM removals WHERE state = 'removed' GROUP BY cleanup ORDER BY n DESC LIMIT 1",
                    [],
                    |r| Ok((count(r.get(0)?), count(r.get(1)?), count(r.get(2)?))),
                )
                .optional()?,
            repeat: self
                .db
                .query_row(
                    "SELECT path, count(*) AS n FROM removals WHERE state = 'removed' GROUP BY path HAVING n > 1 ORDER BY n DESC, max(changed) DESC LIMIT 1",
                    [],
                    |r| Ok((path(r)?, count(r.get(1)?))),
                )
                .optional()?,
        })
    }

    /// What takes more now than at that moment, or than in the oldest scan. `None` until there are two scans.
    pub fn grown_since(&self, time: u64) -> Result<Option<Growth>> {
        let (Some(last), Some(before)) = (self.last_scan()?, self.scan_before(time)?) else { return Ok(None) };
        if last.id == before.id {
            return Ok(None);
        }
        let folders = compare(&self.found(before.id)?, self.found(last.id)?);
        let lost = before.free.zip(last.free).and_then(|(a, b)| a.checked_sub(b)).filter(|n| *n > 0);
        Ok(Some(Growth { from: before.time, to: last.time, lost, more: folders.iter().map(|g| g.more).sum(), folders }))
    }

    /// How much each rule's folders grow in a day, largest first. Empty until there is a day to
    /// compare.
    pub fn grows_back(&self, since: u64) -> Result<Vec<(String, u64)>> {
        let mut ask = self.db.prepare(
            "SELECT s.id, s.time, i.rule, sum(i.used) FROM scans s LEFT JOIN items i ON i.scan = s.id WHERE s.time >= ? GROUP BY s.id, i.rule ORDER BY s.time, s.id",
        )?;
        let rows = ask.query_map(params![number(since)], |r| {
            Ok((r.get::<_, i64>(0)?, count(r.get(1)?), r.get::<_, Option<String>>(2)?, count(r.get::<_, Option<i64>>(3)?.unwrap_or(0))))
        })?;
        let mut scans: Vec<(i64, u64, HashMap<String, u64>)> = vec![];
        for row in rows {
            let (id, time, rule, used) = row?;
            if scans.last().is_none_or(|s| s.0 != id) {
                scans.push((id, time, HashMap::new()));
            }
            if let (Some(scan), Some(rule)) = (scans.last_mut(), rule) {
                scan.2.insert(rule, used);
            }
        }
        let (Some(first), Some(last)) = (scans.first(), scans.last()) else { return Ok(vec![]) };
        let took = last.1.saturating_sub(first.1);
        if took < DAY {
            return Ok(vec![]);
        }
        let mut grown: HashMap<&str, u64> = HashMap::new();
        for (before, after) in scans.iter().zip(scans.iter().skip(1)) {
            for (rule, used) in &after.2 {
                *grown.entry(rule).or_default() += used.saturating_sub(before.2.get(rule).copied().unwrap_or(0));
            }
        }
        let a_day = |bytes: u64| (bytes as f64 / took as f64 * DAY as f64) as u64;
        let mut all: Vec<_> = grown.into_iter().map(|(rule, bytes)| (rule.to_owned(), a_day(bytes))).filter(|(_, n)| *n > 0).collect();
        all.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        Ok(all)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Found, NewRemoval, State};

    fn store() -> (tempfile::TempDir, Store, PathBuf) {
        let temp = tempfile::tempdir().unwrap();
        let file = temp.path().join("history.db");
        (temp, Store::open(&file).unwrap(), file)
    }

    fn remove(store: &mut Store, cleanup: i64, path: &str, files: u64, frees: u64) {
        let what =
            NewRemoval { rule: "rust-target".into(), name: "x".into(), path: path.into(), repo: None, device: 1, number: 2, files, frees, hold_until: None };
        let id = store.plan_removal(cleanup, &what, |_| "/held/x".into()).unwrap().id;
        store.set_state(id, State::Removed, None).unwrap();
    }

    #[test]
    fn sums_and_records() {
        let (_temp, mut store, _) = store();
        assert_eq!(store.records().unwrap(), Records::default());
        assert!(store.removed_since(0).unwrap().is_empty() && store.cleanups_since(0).unwrap().is_empty());
        let one = store.start_cleanup(Some(100)).unwrap();
        remove(&mut store, one, "/a", 5, 700);
        remove(&mut store, one, "/b", 6, 200);
        store.finish_cleanup(one, Some(1000)).unwrap();
        let two = store.start_cleanup(Some(50)).unwrap();
        remove(&mut store, two, "/b", 9, 300);
        // One that never finished, and one that removed nothing.
        store.start_cleanup(None).unwrap();
        let nothing = store.start_cleanup(Some(1)).unwrap();
        store.finish_cleanup(nothing, Some(1)).unwrap();

        let records = store.records().unwrap();
        assert_eq!(records.biggest.map(|b| (b.0, b.1)), Some(("/a".into(), 700)));
        assert_eq!(records.most_files.map(|m| (m.0, m.1)), Some((11, 2)));
        assert_eq!(records.repeat, Some(("/b".into(), 2)));
        assert_eq!(store.removed_since(0).unwrap().iter().map(|r| r.frees).sum::<u64>(), 1200);
        let cleanups = store.cleanups_since(0).unwrap();
        assert_eq!(cleanups.iter().map(|c| (c.before, c.after, c.freed)).collect::<Vec<_>>(), [(100, 1000, 900)]);
    }

    #[test]
    fn growth_counts_only_what_came_back() {
        let (_temp, mut store, _) = store();
        let found = |used| Found { path: "/a".into(), rule: "r".into(), name: "x".into(), used, frees: used, changed: None, sure: false };
        store.add_scan(1000, 1, 1, None, &[found(100)]).unwrap();
        assert!(store.grows_back(0).unwrap().is_empty());
        // It was cleaned in between, then came back.
        store.add_scan(1000 + DAY, 1, 1, None, &[]).unwrap();
        store.add_scan(1000 + 2 * DAY, 1, 1, None, &[found(60)]).unwrap();
        store.add_scan(1000 + 3 * DAY, 1, 1, None, &[found(90)]).unwrap();
        assert_eq!(store.grows_back(0).unwrap(), [("r".into(), 30)]);
    }

    #[test]
    fn growth_is_listed_largest_first() {
        const MB: u64 = 1_000_000;
        let (_temp, mut store, _) = store();
        let one = |path: &str, used| Found { path: path.into(), rule: "r".into(), name: "x".into(), used, frees: 0, changed: None, sure: false };
        assert_eq!(store.grown_since(0).unwrap(), None);
        store.add_scan(1000, 1, 1, Some(500 * MB), &[one("/a", 5 * MB), one("/b", 9 * MB), one("/gone", 9 * MB)]).unwrap();
        assert_eq!(store.grown_since(0).unwrap(), None, "one scan has nothing to be compared with");
        store.add_scan(2000, 1, 1, Some(380 * MB), &[one("/a", 25 * MB), one("/b", 3 * MB), one("/new", 90 * MB), one("/tiny", 10)]).unwrap();
        let grown = store.grown_since(0).unwrap().unwrap();
        assert_eq!((grown.from, grown.to, grown.lost, grown.more), (1000, 2000, Some(120 * MB), 110 * MB));
        assert_eq!(grown.folders.iter().map(|g| (g.path.to_str().unwrap(), g.more)).collect::<Vec<_>>(), [("/new", 90 * MB), ("/a", 20 * MB)]);
        assert_eq!(store.grown_since(2000).unwrap(), None);
    }

    #[test]
    fn questions_can_only_read() {
        let (_temp, mut store, file) = store();
        let one = store.start_cleanup(None).unwrap();
        remove(&mut store, one, "/a", 5, 700);
        let table = ask(&file, "SELECT kind, sum(bytes) AS b, NULL FROM removed WHERE removed_at > '2020-01-01' GROUP BY kind;").unwrap();
        assert_eq!((table.columns.len(), table.rows, table.more), (3, vec![vec!["rust-target".into(), "700".into(), String::new()]], false));
        assert!(ask(&file, "with t as (select 1 as x) select x from t").is_ok());
        assert!(ask(&file, "SELECT * FROM found, free_space").unwrap().rows.is_empty());
        let many = "WITH RECURSIVE n(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM n) SELECT x FROM n";
        let table = ask(&file, many).unwrap();
        assert!(table.more && table.rows.len() == ROWS);
        for bad in [
            "",
            "DELETE FROM removals",
            "SELECT 1; DELETE FROM removals",
            "WITH x AS (SELECT 1) DELETE FROM removals",
            "ATTACH 'other.db' AS other",
            "PRAGMA user_version = 9",
            "SELECT nothing FROM nowhere",
            "é SELECT",
        ] {
            assert!(ask(&file, bad).is_err(), "{bad}");
        }
        assert_eq!(store.totals().unwrap().removed, 1);
        let csv = file.with_extension("csv");
        remove(&mut store, one, "/with \"quotes\", and commas", 1, 2);
        export(&file, &csv).unwrap();
        let text = std::fs::read_to_string(csv).unwrap();
        assert!(text.lines().count() == 3 && text.contains(r#""/with ""quotes"", and commas",2,1"#), "{text}");
        assert_eq!(ask(&file, &format!("SELECT count(*) FROM ({many})")), Err("That took too long.".into()));
    }
}
