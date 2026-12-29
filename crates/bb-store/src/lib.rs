//! One SQLite file with the history of every cleanup, what is on hold, and what to keep.
//!
//! It is also the journal. A row is written, and on the disk, before the folder it describes is
//! touched, so whatever happens next, the file says where everything is.

mod asleep;
mod due;
mod met;
mod newest;
mod stats;
mod watch;

use rusqlite::{Connection, ErrorCode, OptionalExtension, Row, TransactionBehavior, params};
use std::{
    fmt,
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

pub use asleep::Asleep;
pub use due::{last_due, next_cleanup, next_due};
pub use met::Met;
pub use newest::page;
pub use semver::Version;
pub use stats::{Cleanup, Grown, Growth, Records, Removed, Table, ask, export};
pub use watch::{Alert, AlertKind, Every, Found, Scan, Settings, Shade};

/// Where one removal has got to.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum State {
    /// About to be moved out of its place. It may be in either place.
    Moving,
    /// In the holding folder, and can be put back.
    Held,
    /// On its way back. It may be in either place.
    Restoring,
    /// Out of its place and being deleted. It cannot be put back.
    Removing,
    Removed,
    Restored,
    /// Left where it was.
    Skipped,
}

impl State {
    const ALL: [Self; 7] = [Self::Moving, Self::Held, Self::Restoring, Self::Removing, Self::Removed, Self::Restored, Self::Skipped];

    fn name(self) -> &'static str {
        match self {
            Self::Moving => "moving",
            Self::Held => "held",
            Self::Restoring => "restoring",
            Self::Removing => "removing",
            Self::Removed => "removed",
            Self::Restored => "restored",
            Self::Skipped => "skipped",
        }
    }
}

/// What is about to be removed.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NewRemoval {
    pub rule: String,
    pub name: String,
    pub path: PathBuf,
    /// The main folder of the repo, for a worktree.
    pub repo: Option<PathBuf>,
    /// Which folder it is, so another one with the same name is never mistaken for it.
    pub device: u64,
    pub number: u128,
    pub files: u64,
    pub frees: u64,
    /// When it may be deleted, in seconds since 1970. `None` means at once.
    pub hold_until: Option<u64>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Removal {
    pub id: i64,
    pub cleanup: i64,
    pub what: NewRemoval,
    pub state: State,
    /// Where it is while held or being deleted.
    pub place: PathBuf,
    pub reason: Option<String>,
    pub changed: u64,
}

/// Something that must never be removed.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Keep {
    /// This folder, everything in it, and every folder around it.
    Path(PathBuf),
    /// Everything one rule finds.
    Rule(String),
    /// Everything that matches, such as `**/*.sqlite`.
    Pattern(String),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Until {
    Forever,
    /// Until it changes, which means that someone built it again.
    NextBuild,
    Time(u64),
}

/// One line of the Keep list.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Kept {
    pub keep: Keep,
    pub added: u64,
    pub until: Until,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Totals {
    pub cleanups: u64,
    pub removed: u64,
    pub freed: u64,
}

#[derive(Debug)]
pub enum Error {
    Database(rusqlite::Error),
    /// The file was written by a newer version of Byebytes.
    TooNew(i64),
    /// The name cannot be written down exactly, so it could not be found again.
    NotText(PathBuf),
}

/// How long to wait for another program that is using the file.
const PATIENCE: Duration = Duration::from_secs(5);

impl Error {
    fn is_busy(&self) -> bool {
        matches!(self, Self::Database(e) if matches!(e.sqlite_error_code(), Some(ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked)))
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Database(e) => write!(f, "the history file has a problem: {e}"),
            Self::TooNew(v) => write!(f, "the history file is from a newer version of Byebytes (format {v})"),
            Self::NotText(p) => write!(f, "{} has a name that is not valid text", p.display()),
        }
    }
}

impl std::error::Error for Error {}

impl From<rusqlite::Error> for Error {
    fn from(e: rusqlite::Error) -> Self {
        Self::Database(e)
    }
}

pub type Result<T> = std::result::Result<T, Error>;

/// Each entry takes the file from one format to the next. Never change one that has been released.
const FORMATS: &[&str] = &[
    "
    CREATE TABLE cleanups (
        id INTEGER PRIMARY KEY,
        started INTEGER NOT NULL,
        finished INTEGER,
        free_before INTEGER,
        free_after INTEGER
    ) STRICT;
    CREATE TABLE removals (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        cleanup INTEGER NOT NULL REFERENCES cleanups(id),
        rule TEXT NOT NULL,
        name TEXT NOT NULL,
        path TEXT NOT NULL,
        repo TEXT,
        device TEXT NOT NULL,
        number TEXT NOT NULL,
        files INTEGER NOT NULL,
        frees INTEGER NOT NULL,
        hold_until INTEGER,
        state TEXT NOT NULL,
        place TEXT NOT NULL,
        reason TEXT,
        changed INTEGER NOT NULL
    ) STRICT;
    CREATE INDEX removals_by_state ON removals(state);
    CREATE TABLE keeps (
        kind TEXT NOT NULL,
        value TEXT NOT NULL,
        added INTEGER NOT NULL,
        PRIMARY KEY (kind, value)
    ) STRICT;
",
    "
    CREATE TABLE settings (id INTEGER PRIMARY KEY CHECK (id = 1), value TEXT NOT NULL) STRICT;
    CREATE TABLE marks (name TEXT PRIMARY KEY, time INTEGER NOT NULL) STRICT;
    CREATE TABLE disk_samples (time INTEGER PRIMARY KEY, free INTEGER NOT NULL, total INTEGER NOT NULL) STRICT;
    CREATE TABLE scans (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        time INTEGER NOT NULL,
        took_ms INTEGER NOT NULL,
        folders INTEGER NOT NULL,
        free INTEGER
    ) STRICT;
    CREATE TABLE items (
        scan INTEGER NOT NULL REFERENCES scans(id) ON DELETE CASCADE,
        path TEXT NOT NULL,
        rule TEXT NOT NULL,
        name TEXT NOT NULL,
        used INTEGER NOT NULL,
        frees INTEGER NOT NULL,
        changed INTEGER,
        sure INTEGER NOT NULL,
        PRIMARY KEY (scan, path)
    ) STRICT, WITHOUT ROWID;
    CREATE TABLE alerts (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        time INTEGER NOT NULL,
        kind TEXT NOT NULL,
        offered INTEGER NOT NULL,
        answer TEXT
    ) STRICT;
    CREATE TABLE offers (
        alert INTEGER NOT NULL REFERENCES alerts(id) ON DELETE CASCADE,
        path TEXT NOT NULL,
        PRIMARY KEY (alert, path)
    ) STRICT, WITHOUT ROWID;
    CREATE INDEX removals_by_path ON removals(path);
",
    "
    -- NULL is forever, 0 is until the next build, anything else is a time.
    ALTER TABLE keeps ADD COLUMN until INTEGER;
",
    "
    CREATE TABLE asleep (project TEXT PRIMARY KEY, cleanup INTEGER NOT NULL REFERENCES cleanups(id)) STRICT;
    -- The commands someone allowed to run in a project, one on each line.
    CREATE TABLE agreed (project TEXT PRIMARY KEY, commands TEXT NOT NULL) STRICT;
",
    "
    CREATE TABLE newest (id INTEGER PRIMARY KEY CHECK (id = 1), version TEXT NOT NULL) STRICT;
    CREATE TABLE met (rule TEXT PRIMARY KEY, reach TEXT NOT NULL, waits INTEGER NOT NULL) STRICT;
",
];

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn text(path: &Path) -> Result<&str> {
    path.to_str().ok_or_else(|| Error::NotText(path.to_owned()))
}

/// SQLite numbers are signed. No real size or time comes near the limit.
fn number(n: u64) -> i64 {
    i64::try_from(n).unwrap_or(i64::MAX)
}

pub struct Store {
    db: Connection,
}

impl Store {
    pub fn open(file: &Path) -> Result<Self> {
        let start = Instant::now();
        loop {
            match Self::open_once(file) {
                // SQLite does not wait by itself while another program is setting up a new file.
                Err(e) if e.is_busy() && start.elapsed() < PATIENCE => std::thread::sleep(Duration::from_millis(20)),
                done => return done,
            }
        }
    }

    fn open_once(file: &Path) -> Result<Self> {
        let mut db = Connection::open(file)?;
        db.busy_timeout(PATIENCE)?;
        db.pragma_update(None, "journal_mode", "WAL")?;
        // Every change is on the disk before the next step starts, even if the power goes.
        db.pragma_update(None, "synchronous", "FULL")?;
        db.pragma_update(None, "fullfsync", true)?;
        db.pragma_update(None, "foreign_keys", true)?;
        let format = |db: &Connection| -> Result<usize> {
            let have: i64 = db.query_row("PRAGMA user_version", [], |r| r.get(0))?;
            usize::try_from(have).ok().filter(|v| *v <= FORMATS.len()).ok_or(Error::TooNew(have))
        };
        if format(&db)? < FORMATS.len() {
            // Another program may be opening it at the same moment, so look again once it is our turn.
            let change = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let at = format(&change)?;
            for step in FORMATS.iter().skip(at) {
                change.execute_batch(step)?;
            }
            change.pragma_update(None, "user_version", FORMATS.len() as i64)?;
            change.commit()?;
        }
        Ok(Self { db })
    }

    pub fn start_cleanup(&self, free: Option<u64>) -> Result<i64> {
        self.db.execute("INSERT INTO cleanups (started, free_before) VALUES (?, ?)", params![number(now()), free.map(number)])?;
        Ok(self.db.last_insert_rowid())
    }

    pub fn finish_cleanup(&self, id: i64, free: Option<u64>) -> Result<()> {
        self.db.execute("UPDATE cleanups SET finished = ?, free_after = ? WHERE id = ?", params![number(now()), free.map(number), id])?;
        Ok(())
    }

    /// Write down a removal before it starts. `place` gets the new number, and says where the
    /// folder will go.
    pub fn plan_removal(&mut self, cleanup: i64, what: &NewRemoval, place: impl FnOnce(i64) -> PathBuf) -> Result<Removal> {
        let change = self.db.transaction()?;
        change.execute(
            "INSERT INTO removals (cleanup, rule, name, path, repo, device, number, files, frees, hold_until, state, place, changed)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, '', ?)",
            params![
                cleanup,
                what.rule,
                what.name,
                text(&what.path)?,
                what.repo.as_deref().map(text).transpose()?,
                what.device.to_string(),
                what.number.to_string(),
                number(what.files),
                number(what.frees),
                what.hold_until.map(number),
                State::Moving.name(),
                number(now())
            ],
        )?;
        let id = change.last_insert_rowid();
        let place = place(id);
        change.execute("UPDATE removals SET place = ? WHERE id = ?", params![text(&place)?, id])?;
        change.commit()?;
        Ok(Removal { id, cleanup, what: what.clone(), state: State::Moving, place, reason: None, changed: now() })
    }

    pub fn set_state(&self, id: i64, state: State, reason: Option<&str>) -> Result<()> {
        self.db.execute("UPDATE removals SET state = ?, reason = ?, changed = ? WHERE id = ?", params![state.name(), reason, number(now()), id])?;
        Ok(())
    }

    /// Only for tests, which cannot wait a week.
    #[doc(hidden)]
    pub fn end_hold_for_test(&self, id: i64) {
        let _ = self.db.execute("UPDATE removals SET hold_until = 1 WHERE id = ? AND state = 'held'", [id]);
    }

    pub fn removal(&self, id: i64) -> Result<Option<Removal>> {
        Ok(self.db.query_row("SELECT * FROM removals WHERE id = ?", [id], read_removal).optional()?)
    }

    pub fn in_state(&self, state: State) -> Result<Vec<Removal>> {
        let mut ask = self.db.prepare("SELECT * FROM removals WHERE state = ? ORDER BY id")?;
        let rows = ask.query_map([state.name()], read_removal)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The latest removals, newest first.
    pub fn history(&self, limit: u32) -> Result<Vec<Removal>> {
        let mut ask = self.db.prepare("SELECT * FROM removals WHERE state != 'skipped' ORDER BY id DESC LIMIT ?")?;
        let rows = ask.query_map([limit], read_removal)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn totals(&self) -> Result<Totals> {
        let count = |sql: &str| self.db.query_row(sql, [], |r| r.get::<_, i64>(0)).map(|n| u64::try_from(n).unwrap_or(0));
        Ok(Totals {
            cleanups: count("SELECT count(DISTINCT cleanup) FROM removals WHERE state = 'removed'")?,
            removed: count("SELECT count(*) FROM removals WHERE state = 'removed'")?,
            freed: count("SELECT coalesce(sum(frees), 0) FROM removals WHERE state = 'removed'")?,
        })
    }

    /// The Keep list, without what has ended.
    pub fn keeps(&self) -> Result<Vec<Kept>> {
        let mut ask = self.db.prepare("SELECT kind, value, added, until FROM keeps WHERE until IS NULL OR until = 0 OR until > ? ORDER BY kind, value")?;
        let rows = ask.query_map([number(now())], |r| {
            let value: String = r.get(1)?;
            let keep = match r.get::<_, String>(0)?.as_str() {
                "rule" => Keep::Rule(value),
                "pattern" => Keep::Pattern(value),
                _ => Keep::Path(value.into()),
            };
            let time = |n: i64| u64::try_from(n).unwrap_or(0);
            let until = r.get::<_, Option<i64>>(3)?.map_or(Until::Forever, |t| if t == 0 { Until::NextBuild } else { Until::Time(time(t)) });
            Ok(Kept { keep, added: time(r.get(2)?), until })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Returns whether this was new. Something already on the list gets the new end.
    pub fn keep(&self, keep: &Keep, until: Until) -> Result<bool> {
        let is_new = !self.keeps()?.iter().any(|k| k.keep == *keep);
        let (kind, value) = keep_text(keep)?;
        let until = match until {
            Until::Forever => None,
            Until::NextBuild => Some(0),
            Until::Time(t) => Some(number(t.max(1))),
        };
        self.db.execute(
            "INSERT INTO keeps (kind, value, added, until) VALUES (?, ?, ?, ?)
             ON CONFLICT (kind, value) DO UPDATE SET added = excluded.added, until = excluded.until",
            params![kind, value, number(now()), until],
        )?;
        Ok(is_new)
    }

    /// Returns whether it was there.
    pub fn stop_keeping(&self, keep: &Keep) -> Result<bool> {
        let (kind, value) = keep_text(keep)?;
        Ok(self.db.execute("DELETE FROM keeps WHERE kind = ? AND value = ?", params![kind, value])? > 0)
    }
}

fn keep_text(keep: &Keep) -> Result<(&'static str, &str)> {
    match keep {
        Keep::Path(p) => Ok(("path", text(p)?)),
        Keep::Rule(r) => Ok(("rule", r)),
        Keep::Pattern(p) => Ok(("pattern", p)),
    }
}

fn read_removal(r: &Row<'_>) -> rusqlite::Result<Removal> {
    let count = |name: &str| r.get::<_, i64>(name).map(|n| u64::try_from(n).unwrap_or(0));
    let broken = |name: &str| rusqlite::Error::InvalidColumnName(name.into());
    let state: String = r.get("state")?;
    Ok(Removal {
        id: r.get("id")?,
        cleanup: r.get("cleanup")?,
        what: NewRemoval {
            rule: r.get("rule")?,
            name: r.get("name")?,
            path: r.get::<_, String>("path")?.into(),
            repo: r.get::<_, Option<String>>("repo")?.map(Into::into),
            device: r.get::<_, String>("device")?.parse().map_err(|_| broken("device"))?,
            number: r.get::<_, String>("number")?.parse().map_err(|_| broken("number"))?,
            files: count("files")?,
            frees: count("frees")?,
            hold_until: r.get::<_, Option<i64>>("hold_until")?.and_then(|t| u64::try_from(t).ok()),
        },
        state: State::ALL.into_iter().find(|s| s.name() == state).ok_or_else(|| broken("state"))?,
        place: r.get::<_, String>("place")?.into(),
        reason: r.get("reason")?,
        changed: count("changed")?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn what(path: &str) -> NewRemoval {
        NewRemoval {
            rule: "rust-target".into(),
            name: "Rust target folders".into(),
            path: path.into(),
            repo: Some("/code/app".into()),
            device: u64::MAX,
            number: u128::MAX,
            files: 3,
            frees: 4096,
            hold_until: Some(99),
        }
    }

    #[test]
    fn everything_comes_back_after_reopening() {
        let temp = tempfile::tempdir().unwrap();
        let file = temp.path().join("history.db");
        let mut store = Store::open(&file).unwrap();
        let cleanup = store.start_cleanup(Some(5)).unwrap();
        let made = store.plan_removal(cleanup, &what("/code/app/target"), |id| format!("/held/{id}/target").into()).unwrap();
        assert_eq!(made.place, Path::new("/held/1/target"));
        drop(store);
        let store = Store::open(&file).unwrap();
        let read = store.removal(made.id).unwrap().unwrap();
        assert_eq!((read.what.clone(), read.state, read.place), (made.what, State::Moving, made.place));
        for state in State::ALL {
            store.set_state(made.id, state, Some("why")).unwrap();
            assert_eq!(store.in_state(state).unwrap().len(), 1);
        }
        store.set_state(made.id, State::Removed, None).unwrap();
        store.finish_cleanup(cleanup, None).unwrap();
        assert_eq!(store.totals().unwrap(), Totals { cleanups: 1, removed: 1, freed: 4096 });
        assert_eq!(store.history(10).unwrap().len(), 1);
        assert_eq!(store.removal(77).unwrap(), None);
    }

    #[test]
    fn keeps_are_remembered_once() {
        let temp = tempfile::tempdir().unwrap();
        let store = Store::open(&temp.path().join("history.db")).unwrap();
        for keep in [Keep::Path("/code/app".into()), Keep::Rule("rust-target".into()), Keep::Pattern("**/*.db".into())] {
            assert!(store.keep(&keep, Until::NextBuild).unwrap());
            assert!(!store.keep(&keep, Until::Forever).unwrap());
        }
        assert!(store.keeps().unwrap().iter().all(|k| k.until == Until::Forever && k.added > 0));
        assert_eq!(store.keeps().unwrap().len(), 3);
        store.keep(&Keep::Pattern("**/*.db".into()), Until::Time(5)).unwrap();
        assert_eq!(store.keeps().unwrap().len(), 2, "that time is over");
        assert!(store.stop_keeping(&Keep::Rule("rust-target".into())).unwrap());
        assert!(!store.stop_keeping(&Keep::Rule("rust-target".into())).unwrap());
        assert_eq!(store.keeps().unwrap().into_iter().map(|k| k.keep).collect::<Vec<_>>(), [Keep::Path("/code/app".into())]);
    }

    #[test]
    fn a_file_from_a_newer_version_is_left_alone() {
        let temp = tempfile::tempdir().unwrap();
        let file = temp.path().join("history.db");
        drop(Store::open(&file).unwrap());
        Connection::open(&file).unwrap().pragma_update(None, "user_version", 999).unwrap();
        assert!(matches!(Store::open(&file), Err(Error::TooNew(999))));
        std::fs::write(&file, "this is not a database, and it is long enough to be noticed as one").unwrap();
        assert!(Store::open(&file).is_err());
    }
}
