//! Adds up what folders take, and what removing them would really give back.

use crate::{Progress, Size};
use bb_platform::FileId;
use rayon::Scope;
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
    },
};

pub struct Measured {
    pub size: Size,
    pub has_repo: bool,
    /// Another disk is connected somewhere inside.
    pub has_other_disk: bool,
}

struct Linked {
    seen: u64,
    names: u64,
    used: u64,
    private: u64,
}

#[derive(Default)]
struct Total {
    files: AtomicU64,
    used: AtomicU64,
    frees: AtomicU64,
    changed: AtomicU64,
    unreadable: AtomicU64,
    has_repo: AtomicBool,
    has_other_disk: AtomicBool,
    linked: Mutex<HashMap<FileId, Linked>>,
}

/// Measure every folder at once. One that is inside another is counted only by itself, so the
/// results can be added up.
pub fn all(folders: &[&Path], progress: &Progress) -> Vec<Measured> {
    let totals: Vec<Total> = folders.iter().map(|_| Total::default()).collect();
    let separate: HashSet<&Path> = folders.iter().copied().collect();
    rayon::scope(|scope| {
        for (folder, total) in folders.iter().zip(&totals) {
            let separate = &separate;
            let Ok(meta) = fs::symlink_metadata(folder) else { continue };
            let device = bb_platform::device(&meta);
            scope.spawn(move |scope| visit(scope, folder.to_path_buf(), device, total, separate, progress));
        }
    });
    totals.into_iter().map(finish).collect()
}

fn visit<'s>(scope: &Scope<'s>, folder: PathBuf, device: u64, total: &'s Total, separate: &'s HashSet<&'s Path>, progress: &'s Progress) {
    let Ok(listing) = bb_platform::list(&folder) else {
        total.unreadable.fetch_add(1, Relaxed);
        return;
    };
    // Another disk is connected here.
    if listing.device != device {
        total.has_other_disk.store(true, Relaxed);
        return;
    }
    let (mut files, mut used, mut frees, mut changed) = (0, 0, 0, 0);
    let mut linked = vec![];
    for entry in listing.entries {
        if entry.name == ".git" {
            total.has_repo.store(true, Relaxed);
        }
        if entry.is_folder {
            let path = folder.join(&entry.name);
            if !entry.placeholder && !separate.contains(path.as_path()) {
                scope.spawn(move |scope| visit(scope, path, device, total, separate, progress));
            }
            continue;
        }
        files += 1;
        changed = changed.max(entry.changed);
        match entry.links {
            Some((id, names)) => linked.push((id, Linked { seen: 0, names, used: entry.used, private: entry.private })),
            None => {
                used += entry.used;
                frees += entry.private;
            }
        }
    }
    if !linked.is_empty() {
        let mut all = total.linked.lock().unwrap_or_else(PoisonError::into_inner);
        for (id, file) in linked {
            all.entry(id).or_insert(file).seen += 1;
        }
    }
    progress.files.fetch_add(files, Relaxed);
    total.files.fetch_add(files, Relaxed);
    total.used.fetch_add(used, Relaxed);
    total.frees.fetch_add(frees, Relaxed);
    total.changed.fetch_max(changed, Relaxed);
    total.unreadable.fetch_add(listing.unreadable, Relaxed);
}

fn finish(total: Total) -> Measured {
    let (mut used, mut frees) = (total.used.into_inner(), total.frees.into_inner());
    for file in total.linked.into_inner().unwrap_or_else(PoisonError::into_inner).into_values() {
        used += file.used;
        // The space comes back only when the last name goes.
        if file.seen >= file.names {
            frees += file.private;
        }
    }
    let changed = Some(total.changed.into_inner()).filter(|t| *t > 0);
    Measured {
        size: Size { files: total.files.into_inner(), used, frees, changed, unreadable: total.unreadable.into_inner() },
        has_repo: total.has_repo.into_inner(),
        has_other_disk: total.has_other_disk.into_inner(),
    }
}
