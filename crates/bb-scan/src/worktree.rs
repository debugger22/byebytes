//! Sorts Git worktrees into finished ones and ones that still hold work.
//!
//! A worktree is finished only when every check passes. A check that cannot run counts as a reason
//! to keep it.

use crate::{Size, git, lossy, real_path};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeSet, HashSet},
    fs,
    path::{Path, PathBuf},
};

/// Where the engine keeps things that are on hold.
pub const HOLDING_FOLDER: &str = ".byebytes-held";

/// Why a worktree is not finished.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Reason {
    Changes,
    HiddenChanges,
    NewFiles,
    /// Ignored files that no rule explains, such as `.env`.
    IgnoredFiles,
    /// Commits that no branch, tag or remote has.
    CommitsOnlyHere,
    /// In the middle of a merge, rebase or similar.
    Unfinished,
    Locked,
    InUse,
    Submodules,
    Unsure,
}

impl Reason {
    pub fn text(self) -> &'static str {
        match self {
            Self::Changes => "has uncommitted changes",
            Self::HiddenChanges => "has files Git was told not to check for changes",
            Self::NewFiles => "has new files that are not in Git",
            Self::IgnoredFiles => "has ignored files that may matter",
            Self::CommitsOnlyHere => "has commits that are nowhere else",
            Self::Unfinished => "is in the middle of a merge or rebase",
            Self::Locked => "is locked",
            Self::InUse => "is open in a terminal, editor or agent",
            Self::Submodules => "has submodules",
            Self::Unsure => "could not be fully checked",
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Worktree {
    #[serde(serialize_with = "lossy")]
    pub path: PathBuf,
    /// The repo's main folder.
    #[serde(serialize_with = "lossy")]
    pub repo: PathBuf,
    pub branch: Option<String>,
    /// Without the build files in it, which are listed by themselves.
    pub size: Size,
    pub finished: bool,
    pub reasons: Vec<Reason>,
    /// The first few files behind those reasons.
    pub examples: Vec<String>,
    /// Git still has a record of it, but the folder is gone.
    pub missing: bool,
}

/// The `.git` folder a checkout really uses. For a worktree, that is the main repo's.
pub fn shared_git_folder(dot_git: &Path) -> Option<PathBuf> {
    let meta = fs::symlink_metadata(dot_git).ok()?;
    if meta.is_dir() {
        return real_path(dot_git);
    }
    let own = linked_git_folder(dot_git)?;
    let parent = own.parent()?;
    // `.git/worktrees/name`. A submodule points to `.git/modules/name` instead.
    (parent.file_name()? == "worktrees").then(|| parent.parent().and_then(real_path)).flatten()
}

/// Where Git keeps what belongs to one checkout alone, such as its index. For a worktree, that is not
/// inside the worktree.
pub fn own_git_folder(dot_git: &Path) -> Option<PathBuf> {
    if fs::symlink_metadata(dot_git).ok()?.is_dir() { Some(dot_git.to_owned()) } else { linked_git_folder(dot_git) }
}

fn linked_git_folder(dot_git: &Path) -> Option<PathBuf> {
    let text = fs::read_to_string(dot_git).ok()?;
    let target = text.strip_prefix("gitdir:")?.trim();
    Some(dot_git.parent()?.join(target))
}

/// Git's own record of each worktree: its private folder, and where the worktree should be.
fn records(repo: &Path) -> Vec<(PathBuf, PathBuf)> {
    let Ok(entries) = fs::read_dir(repo.join("worktrees")) else { return vec![] };
    entries
        .flatten()
        .filter_map(|e| {
            let own = e.path();
            let dot_git = own.join(fs::read_to_string(own.join("gitdir")).ok()?.trim());
            Some((own, dot_git.parent()?.to_owned()))
        })
        .collect()
}

pub fn folders(repo: &Path) -> Vec<PathBuf> {
    records(repo).into_iter().map(|(_, folder)| folder).collect()
}

/// Look at every worktree of these repos, or at only one of them.
pub fn inspect(repos: &BTreeSet<PathBuf>, items: &HashSet<PathBuf>, only: Option<&Path>) -> Vec<Worktree> {
    let all: Vec<_> = repos
        .iter()
        .flat_map(|repo| records(repo).into_iter().map(move |(own, folder)| (repo, own, folder)))
        // One that is on hold is not in its place, so it is not listed.
        .filter(|(_, _, folder)| !folder.components().any(|c| c.as_os_str() == HOLDING_FOLDER))
        .filter(|(_, _, folder)| only.is_none_or(|o| real_path(folder).is_some_and(|f| f == o)))
        .collect();
    if all.is_empty() {
        return vec![];
    }
    let in_use: Option<Vec<PathBuf>> = bb_platform::folders_in_use().map(|f| f.into_iter().map(|p| real_path(&p).unwrap_or(p)).collect());
    all.into_par_iter().map(|(repo, own, folder)| inspect_one(repo, &own, &folder, items, in_use.as_deref())).collect()
}

fn inspect_one(repo: &Path, own: &Path, folder: &Path, items: &HashSet<PathBuf>, in_use: Option<&[PathBuf]>) -> Worktree {
    let main = if repo.file_name().is_some_and(|n| n == ".git") { repo.parent().unwrap_or(repo) } else { repo };
    let head = fs::read_to_string(own.join("HEAD")).unwrap_or_default();
    let branch = head.trim().strip_prefix("ref: refs/heads/").map(str::to_owned);
    let path = real_path(folder);
    let mut tree = Worktree {
        path: path.clone().unwrap_or_else(|| folder.to_owned()),
        repo: main.to_owned(),
        branch,
        size: Size::default(),
        finished: false,
        reasons: vec![],
        examples: vec![],
        missing: path.is_none(),
    };
    let locked = own.join("locked").exists();
    if locked {
        tree.reasons.push(Reason::Locked);
    }
    let Some(path) = path else { return tree };

    // The folder must point back to this record. Otherwise something else lives there now.
    let points_back = linked_git_folder(&path.join(".git")).and_then(|p| real_path(&p)) == real_path(own);
    if !points_back {
        tree.reasons.push(Reason::Unsure);
        return tree;
    }
    match in_use {
        Some(folders) if folders.iter().any(|f| f.starts_with(&path)) => tree.reasons.push(Reason::InUse),
        Some(_) => {}
        None => tree.reasons.push(Reason::Unsure),
    }
    let busy = ["rebase-merge", "rebase-apply", "MERGE_HEAD", "CHERRY_PICK_HEAD", "REVERT_HEAD", "BISECT_LOG", "index.lock", "sequencer"];
    if busy.iter().any(|f| own.join(f).exists()) {
        tree.reasons.push(Reason::Unfinished);
    }
    if own.join("modules").exists() {
        tree.reasons.push(Reason::Submodules);
    }
    if tree.branch.is_none() && !commits_are_elsewhere(&path) {
        tree.reasons.push(Reason::CommitsOnlyHere);
    }
    check_files(&path, main, items, &mut tree);
    tree.finished = tree.reasons.is_empty();
    tree
}

/// Whether some branch, tag or remote has the commit a detached worktree is on.
fn commits_are_elsewhere(path: &Path) -> bool {
    let args = ["for-each-ref", "--contains", "HEAD", "--count=1", "--format=x", "refs/heads", "refs/remotes", "refs/tags"];
    matches!(git::run(path, &args, &[], None), Some((0, out)) if out.starts_with(b"x"))
}

fn check_files(path: &Path, main: &Path, items: &HashSet<PathBuf>, tree: &mut Worktree) {
    // Status runs the filters a repo names for its files, and goes into submodules. So first make sure
    // there are none of either. Neither question starts anything.
    if git::names_programs(path) != Some(false) {
        tree.reasons.push(Reason::Unsure);
        return;
    }
    let files = match git::files(path) {
        Ok(files) => files,
        Err(has_submodules) => {
            let reason = if has_submodules { Reason::Submodules } else { Reason::Unsure };
            if !tree.reasons.contains(&reason) {
                tree.reasons.push(reason);
            }
            return;
        }
    };
    let args = ["status", "--porcelain=v1", "-z", "--untracked-files=all", "--ignored=matching", "--ignore-submodules=none", "--no-renames"];
    let Some((0, out)) = git::run(path, &args, &[], None) else {
        tree.reasons.push(Reason::Unsure);
        return;
    };
    for entry in out.split(|b| *b == 0) {
        let (Some(state), Some(name)) = (entry.get(..2), entry.get(3..)) else { continue };
        let inside = git::from_git(name.strip_suffix(b"/").unwrap_or(name));
        let reason = match state {
            b"!!" if is_explained(&path.join(&inside), &main.join(&inside), items) => continue,
            b"!!" => Reason::IgnoredFiles,
            b"??" => Reason::NewFiles,
            _ => Reason::Changes,
        };
        note(tree, reason, &inside);
    }
    // Files marked "assume unchanged" or "skip" can hide edits from the check above.
    for (mark, inside) in files {
        if (mark.is_ascii_lowercase() || mark == b'S') && path.join(&inside).symlink_metadata().is_ok() {
            note(tree, Reason::HiddenChanges, &inside);
        }
    }
}

fn note(tree: &mut Worktree, reason: Reason, file: &Path) {
    if !tree.reasons.contains(&reason) {
        tree.reasons.push(reason);
    }
    if tree.examples.len() < 5 {
        tree.examples.push(file.to_string_lossy().into_owned());
    }
}

/// Whether losing this ignored file or folder would lose nothing.
fn is_explained(path: &Path, in_main: &Path, items: &HashSet<PathBuf>) -> bool {
    if path.ancestors().any(|a| items.contains(a)) {
        return true;
    }
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    let made_again =
        matches!(name, ".DS_Store" | "Thumbs.db" | "desktop.ini" | "__pycache__" | "next-env.d.ts") || name.ends_with(".pyc") || name.ends_with(".tsbuildinfo");
    let is_link = path.symlink_metadata().is_ok_and(|m| m.is_symlink());
    made_again || is_link || is_copy(path, in_main, &mut 200)
}

/// Whether the main folder has exactly the same thing, as when a tool copied `.env` across.
fn is_copy(path: &Path, in_main: &Path, files_left: &mut u32) -> bool {
    let (Ok(a), Ok(b)) = (path.symlink_metadata(), in_main.symlink_metadata()) else { return false };
    if a.is_file() && b.is_file() {
        *files_left = files_left.saturating_sub(1);
        let small = a.len() == b.len() && a.len() <= 4 << 20 && *files_left > 0;
        return small && matches!((fs::read(path), fs::read(in_main)), (Ok(a), Ok(b)) if a == b);
    }
    let folders = a.is_dir() && b.is_dir();
    folders && fs::read_dir(path).is_ok_and(|mut d| d.all(|e| e.is_ok_and(|e| is_copy(&e.path(), &in_main.join(e.file_name()), files_left))))
}
