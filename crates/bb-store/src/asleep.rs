//! Projects that were stripped to their source, and what may run to bring them back.

use crate::{Result, Store, text};
use rusqlite::{OptionalExtension, params};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Asleep {
    pub project: PathBuf,
    pub since: u64,
    pub freed: u64,
}

impl Store {
    pub fn put_to_sleep(&self, project: &Path, cleanup: i64) -> Result<()> {
        self.db.execute("INSERT OR REPLACE INTO asleep (project, cleanup) VALUES (?, ?)", params![text(project)?, cleanup])?;
        Ok(())
    }

    /// Returns whether it was asleep.
    pub fn woke(&self, project: &Path) -> Result<bool> {
        Ok(self.db.execute("DELETE FROM asleep WHERE project = ?", [text(project)?])? > 0)
    }

    /// Newest first. A project that has any of its folders back is awake, whoever woke it.
    pub fn asleep(&self) -> Result<Vec<Asleep>> {
        let sql = "SELECT a.project, c.started, r.path, r.frees FROM asleep a JOIN cleanups c ON c.id = a.cleanup
                   JOIN removals r ON r.cleanup = a.cleanup AND r.state = 'removed' ORDER BY c.started DESC, a.project";
        let mut query = self.db.prepare(sql)?;
        let rows = query.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, String>(2)?, r.get::<_, i64>(3)?)))?;
        let mut all: Vec<(Asleep, bool)> = vec![];
        for row in rows {
            let (project, since, path, frees) = row?;
            let (project, back) = (PathBuf::from(project), Path::new(&path).exists());
            let frees = u64::try_from(frees).unwrap_or(0);
            match all.last_mut().filter(|(a, _)| a.project == project) {
                Some((a, awake)) => {
                    a.freed += frees;
                    *awake |= back;
                }
                None => {
                    let gone = !project.is_dir();
                    all.push((Asleep { project, since: u64::try_from(since).unwrap_or(0), freed: frees }, back || gone));
                }
            }
        }
        Ok(all.into_iter().filter(|(_, awake)| !awake).map(|(a, _)| a).collect())
    }

    /// Everything that was ever deleted inside a folder, with its rule.
    pub fn removed_inside(&self, folder: &Path) -> Result<Vec<(PathBuf, String)>> {
        let mut query = self.db.prepare("SELECT path, rule, max(id) FROM removals WHERE state = 'removed' GROUP BY path ORDER BY path")?;
        let rows = query.query_map([], |r| Ok((PathBuf::from(r.get::<_, String>(0)?), r.get(1)?)))?;
        let all = rows.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(all.into_iter().filter(|(path, _)| path.starts_with(folder)).collect())
    }

    /// Whether someone allowed exactly these commands in this project.
    pub fn is_agreed(&self, project: &Path, commands: &str) -> Result<bool> {
        let known: Option<String> = self.db.query_row("SELECT commands FROM agreed WHERE project = ?", [text(project)?], |r| r.get(0)).optional()?;
        Ok(known.is_some_and(|k| k == commands))
    }

    pub fn agree(&self, project: &Path, commands: &str) -> Result<()> {
        self.db.execute("INSERT OR REPLACE INTO agreed (project, commands) VALUES (?, ?)", [text(project)?, commands])?;
        Ok(())
    }
}
