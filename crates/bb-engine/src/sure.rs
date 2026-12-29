//! What is safe enough to remove in one click, or without anyone looking.

use crate::programs;
use bb_rules::Group;
use bb_scan::Item;
use moka::sync::Cache;
use std::{
    fs,
    path::{Path, PathBuf},
    time::{Duration, UNIX_EPOCH},
};

const DAY: u64 = 24 * 60 * 60;
/// How long nobody must have worked on the project.
const QUIET_DAYS: u64 = 14;
/// Something that came back this soon after a cleanup is still being used.
const CAME_BACK_DAYS: u64 = 7;

/// What folders said about recent work, remembered for a short while. Hundreds of build folders in
/// one project all ask about the same few folders above them.
///
/// The last look before something is removed does not use this, so it always sees the disk as it is.
#[derive(Clone)]
pub struct Signs(Cache<PathBuf, Option<u64>>);

impl Signs {
    /// `keep` is how long an answer counts. It is short, because people go on working.
    pub fn new(keep: Duration) -> Self {
        Self(Cache::builder().max_capacity(50_000).time_to_live(keep).build())
    }

    /// Forget everything, as after a new scan.
    pub fn forget(&self) {
        self.0.invalidate_all();
    }

    fn of(signs: Option<&Self>, folder: &Path, read: impl FnOnce() -> Option<u64>) -> Option<u64> {
        match signs {
            Some(signs) => signs.0.get_with_by_ref(folder, read),
            None => read(),
        }
    }
}

/// Whether something, or the project around it, was used in the last days. `is_shared` is for
/// downloads that belong to no project: nothing says when a build last needed those.
pub fn used_recently(path: &Path, changed: Option<u64>, is_shared: bool, home: &Path, days: u64, signs: Option<&Signs>) -> Option<&'static str> {
    let recent = |time: u64| bb_store::now().saturating_sub(time) < days * DAY;
    if days == 0 {
        return None;
    }
    if is_shared {
        return Some("is shared by all projects, and may still be needed");
    }
    // Without a date, nobody can say that it is old.
    if changed.is_none_or(recent) {
        return Some("was used recently");
    }
    last_work(path, home, signs).is_some_and(recent).then_some("belongs to a project someone worked on recently")
}

/// Says why not, in words that follow "it". `removed` is when it was last cleaned.
pub fn why_not(item: &Item, made_by: &[String], home: &Path, removed: Option<u64>) -> Option<&'static str> {
    if item.group != Group::Rebuild {
        return Some("cannot be made again by a build alone");
    }
    if let Some(why) = used_recently(&item.path, item.size.changed, false, home, QUIET_DAYS, None) {
        return Some(why);
    }
    if let Some(removed) = removed {
        let made = fs::metadata(&item.path).ok().and_then(|m| m.created().ok()).and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|t| t.as_secs());
        if made.is_none_or(|made| made.saturating_sub(removed) < CAME_BACK_DAYS * DAY) {
            return Some("came back soon after the last cleanup, so it is still used");
        }
    }
    (!made_by.iter().any(|program| programs::is_there(program, &item.path, home))).then_some("needs a program that was not found")
}

fn time(path: &Path) -> Option<u64> {
    fs::symlink_metadata(path).ok()?.modified().ok()?.duration_since(UNIX_EPOCH).ok().map(|t| t.as_secs())
}

/// The last sign of work on the project around something: a commit, a checkout, or a changed file
/// beside it. A worktree is a project of its own.
fn last_work(path: &Path, home: &Path, signs: Option<&Signs>) -> Option<u64> {
    let mut last = None;
    let around = usize::from(!path.join(".git").exists());
    for folder in path.ancestors().skip(around).take_while(|a| *a != home && a.parent().is_some()).take(8) {
        let newest_file = || {
            let files = fs::read_dir(folder).into_iter().flatten().flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_file())).map(|e| e.path());
            files.filter_map(|p| time(&p)).max()
        };
        last = Signs::of(signs, folder, newest_file).into_iter().chain(last).max();
        let git = folder.join(".git");
        if git.exists() {
            return Signs::of(signs, &git, || last_git(&git)).into_iter().chain(last).max();
        }
    }
    // Shared places, such as Xcode's, are not in a project. Files beside them say nothing.
    None
}

/// When Git last wrote down a commit or a checkout. Someone who works in a worktree also works on the
/// project it belongs to, but not on its other worktrees.
fn last_git(dot_git: &Path) -> Option<u64> {
    let own = bb_scan::own_git_folder(dot_git)?;
    let worktrees = fs::read_dir(own.join("worktrees")).into_iter().flatten().flatten().map(|e| e.path());
    let signs = |folder: &Path| ["index", "HEAD", "logs/HEAD"].iter().filter_map(|f| time(&folder.join(f))).max();
    signs(&own).into_iter().chain(worktrees.filter_map(|w| signs(&w))).max()
}
