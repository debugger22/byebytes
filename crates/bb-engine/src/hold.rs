//! The holding folder, and keeping Git informed about worktrees that move into it.

use crate::files;
use bb_scan::HOLDING_FOLDER;
use std::{
    fs,
    path::{Path, PathBuf},
};

/// A holding folder on the same disk as `path`, because only then is moving instant and safe.
pub fn folder_for(data: &Path, path: &Path, device: u64) -> Option<PathBuf> {
    let on_disk = |p: &Path| bb_platform::identity(p).is_some_and(|id| id.device == device);
    let own = data.join(HOLDING_FOLDER);
    if files::create_private(&own).is_ok() && is_ours(&own) && on_disk(&own) {
        return Some(own);
    }
    // Another disk: as near to its top as this user may write.
    let above: Vec<&Path> = path.ancestors().skip(1).take_while(|a| on_disk(a)).collect();
    above.into_iter().rev().map(|a| a.join(HOLDING_FOLDER)).find(|h| files::create_private(h).is_ok() && is_ours(h) && on_disk(h))
}

/// A real folder that belongs to this user, not a link that someone left there.
fn is_ours(folder: &Path) -> bool {
    let Ok(meta) = fs::symlink_metadata(folder) else { return false };
    meta.is_dir() && bb_platform::belongs_to_us(&meta)
}

/// Whether this is `.byebytes-held/<number>/<name>`, the only shape that may be deleted.
pub fn is_inside(place: &Path) -> bool {
    let mut up = place.ancestors().skip(1).filter_map(|a| a.file_name());
    let numbered = up.next().and_then(|n| n.to_str()).is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
    numbered && up.next().is_some_and(|n| n == HOLDING_FOLDER)
}

fn git(repo: &Path, args: &[&str], place: &Path) -> bool {
    matches!(bb_scan::git(repo, args, &[place], None), Some((0, _)))
}

/// Whether Git has a record of a worktree at this place. `None` when Git cannot say.
fn is_recorded(repo: &Path, place: &Path) -> Option<bool> {
    let (0, out) = bb_scan::git(repo, &["worktree", "list", "--porcelain", "-z"], &[], None)? else { return None };
    // The folder may be gone by now, so compare what is around it.
    let real = |p: &Path| Some(bb_scan::real_path(p.parent()?).unwrap_or_else(|| p.parent().unwrap_or(p).to_owned()).join(p.file_name()?));
    let want = real(place)?;
    Some(out.split(|b| *b == 0).filter_map(|l| l.strip_prefix(b"worktree ")).any(|p| real(&bb_scan::from_git(p)).is_some_and(|p| p == want)))
}

/// Tell Git where a worktree is now, and check that it understood.
pub fn follow(repo: &Path, place: &Path) -> bool {
    git(repo, &["worktree", "repair"], place)
        && is_recorded(repo, place) == Some(true)
        && matches!(bb_scan::git(place, &["rev-parse", "--verify", "-q", "HEAD"], &[], None), Some((0, _)))
}

/// Stop Git from forgetting a worktree while it is on hold.
pub fn lock(repo: &Path, place: &Path) {
    git(repo, &["worktree", "lock", "--reason", "On hold in Byebytes. Restore it with: byebytes restore"], place);
}

pub fn unlock(repo: &Path, place: &Path) {
    git(repo, &["worktree", "unlock"], place);
}

/// Nothing changed or was added since it was checked. Otherwise, why it has to stay.
pub fn is_clean(place: &Path) -> Result<(), &'static str> {
    let args = ["status", "--porcelain", "--untracked-files=all", "--ignore-submodules=none"];
    // Status can start programs that a repo names, so ask only one that names none.
    if !bb_scan::is_tame(place) {
        return Err("it has a repo inside, or its repo names programs to run, so Git cannot be asked safely whether it changed. Restore it to look at it");
    }
    match bb_scan::git(place, &args, &[], None) {
        Some((0, out)) if out.is_empty() => Ok(()),
        Some((0, _)) => Err("it changed while it was on hold. Restore it to see what is new"),
        _ => Err("Git could not say whether it changed while it was on hold. Restore it to look at it"),
    }
}

/// Remove a worktree the way Git wants, so no record of it is left behind.
pub fn remove_worktree(repo: &Path, place: &Path) -> Result<(), String> {
    unlock(repo, place);
    // It was checked before, and may be half deleted by now, so `--force` is right here.
    git(repo, &["worktree", "remove", "--force"], place);
    if place.symlink_metadata().is_ok() {
        files::remove_tree(place).map_err(|e| files::explain(&e))?;
    }
    // Git may have stopped half way. With the folder gone, this removes only the record.
    if is_recorded(repo, place) == Some(true) && !git(repo, &["worktree", "remove", "--force"], place) {
        return Err("was deleted, but Git still has a record of it".into());
    }
    Ok(())
}
