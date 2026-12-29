//! What is safe enough to remove in one click, or without anyone looking.

use crate::programs;
use bb_rules::Group;
use bb_scan::Item;
use std::{fs, path::Path, time::UNIX_EPOCH};

const DAY: u64 = 24 * 60 * 60;
/// How long nobody must have worked on the project.
const QUIET_DAYS: u64 = 14;
/// Something that came back this soon after a cleanup is still being used.
const CAME_BACK_DAYS: u64 = 7;

/// Whether something, or the project around it, was used in the last days.
pub fn used_recently(path: &Path, changed: Option<u64>, home: &Path, days: u64) -> Option<&'static str> {
    let recent = |time: u64| bb_store::now().saturating_sub(time) < days * DAY;
    if days == 0 {
        return None;
    }
    // Without a date, nobody can say that it is old.
    if changed.is_none_or(recent) {
        return Some("was used recently");
    }
    last_work(path, home).is_some_and(recent).then_some("belongs to a project someone worked on recently")
}

/// Says why not, in words that follow "it". `removed` is when it was last cleaned.
pub fn why_not(item: &Item, made_by: &[String], home: &Path, removed: Option<u64>) -> Option<&'static str> {
    if item.group != Group::Rebuild {
        return Some("cannot be made again by a build alone");
    }
    if let Some(why) = used_recently(&item.path, item.size.changed, home, QUIET_DAYS) {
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

/// The last sign of work on the project around something: a commit, a checkout, or a changed file
/// beside it.
fn last_work(path: &Path, home: &Path) -> Option<u64> {
    let time = |p: &Path| fs::symlink_metadata(p).ok()?.modified().ok()?.duration_since(UNIX_EPOCH).ok().map(|t| t.as_secs());
    let mut last = None;
    for folder in path.ancestors().skip(1).take_while(|a| *a != home && a.parent().is_some()).take(8) {
        let files = fs::read_dir(folder).into_iter().flatten().flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_file())).map(|e| e.path());
        last = files.filter_map(|p| time(&p)).chain(last).max();
        let git = folder.join(".git");
        if git.exists() {
            return [git.join("index"), git.join("HEAD"), git.join("logs/HEAD")].iter().filter_map(|p| time(p)).chain(last).max();
        }
    }
    // Shared places, such as Xcode's, are not in a project. Files beside them say nothing.
    None
}
