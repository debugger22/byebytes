//! The checks that prove what a folder is.

use bb_rules::{Rule, name_matches};
use std::{fs, path::Path};

/// The first thing inside `folder` that matches one of the patterns.
pub fn contains(folder: &Path, patterns: &[String]) -> Option<String> {
    patterns.iter().find_map(|p| find(folder, p))
}

fn find(folder: &Path, pattern: &str) -> Option<String> {
    let (first, rest) = pattern.split_once('/').map_or((pattern, None), |(a, b)| (a, Some(b)));
    if !first.contains('*') {
        let next = folder.join(first);
        return match rest {
            None => next.symlink_metadata().is_ok().then(|| first.to_owned()),
            Some(rest) => find(&next, rest).map(|found| format!("{first}/{found}")),
        };
    }
    fs::read_dir(folder).ok()?.flatten().find_map(|entry| {
        let name = entry.file_name();
        let name = name.to_str().filter(|n| name_matches(first, n))?;
        match rest {
            None => Some(name.to_owned()),
            Some(rest) => find(&entry.path(), rest).map(|found| format!("{name}/{found}")),
        }
    })
}

/// The first name that matches one of the patterns.
pub fn beside<'n>(names: impl Iterator<Item = &'n str> + Clone, patterns: &[String]) -> Option<&'n str> {
    patterns.iter().find_map(|p| names.clone().find(|n| name_matches(p, n)))
}

/// Everything but Git. Returns what passed and what failed, in words.
pub fn check(rule: &Rule, folder: &Path) -> (Vec<String>, Vec<String>) {
    let names: Vec<String> =
        folder.parent().and_then(|p| fs::read_dir(p).ok()).map(|d| d.flatten().filter_map(|e| e.file_name().into_string().ok()).collect()).unwrap_or_default();
    check_with(rule, folder, names.iter().map(String::as_str))
}

pub fn check_with<'n>(rule: &Rule, folder: &Path, names: impl Iterator<Item = &'n str> + Clone) -> (Vec<String>, Vec<String>) {
    let (mut passed, mut failed) = (vec![], vec![]);
    if !rule.beside.is_empty() {
        match beside(names, &rule.beside) {
            Some(name) => passed.push(format!("{name} is beside it")),
            None => failed.push(format!("None of these are beside it: {}", rule.beside.join(", "))),
        }
    }
    if !rule.contains.is_empty() {
        match contains(folder, &rule.contains) {
            Some(name) => passed.push(format!("It contains {name}")),
            None => failed.push(format!("It contains none of these: {}", rule.contains.join(", "))),
        }
    }
    if let Some(script) = &rule.npm_script {
        if has_script(folder, script) {
            passed.push(format!("package.json has a \"{script}\" script"));
        } else {
            failed.push(format!("package.json has no \"{script}\" script"));
        }
    }
    (passed, failed)
}

fn has_script(folder: &Path, script: &str) -> bool {
    let package = folder.parent().map(|p| p.join("package.json"));
    package
        .and_then(|p| fs::read(p).ok())
        .and_then(|text| serde_json::from_slice::<serde_json::Value>(&text).ok())
        .is_some_and(|v| v.get("scripts").and_then(|s| s.get(script)).is_some_and(|s| s.is_string()))
}

/// Whether a lockfile sits beside the folder or higher up, no further than the repo's own folder.
pub fn is_pinned(folder: &Path, repo: Option<&Path>, lockfiles: &[String]) -> bool {
    for parent in folder.ancestors().skip(1).take(8) {
        if contains(parent, lockfiles).is_some() {
            return true;
        }
        if repo.is_none_or(|r| r == parent) {
            break;
        }
    }
    false
}
