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
    time::{SystemTime, UNIX_EPOCH},
};

pub struct Measured {
    pub size: Size,
    pub has_repo: bool,
    /// Another disk is connected somewhere inside.
    pub has_other_disk: bool,
    /// Someone put a file inside that says to keep the folder it is in.
    pub has_keep_file: bool,
}

impl Measured {
    /// Why this can never be removed, whatever a person ticks. In words that follow "it".
    pub fn stays_because(&self) -> Option<&'static str> {
        if self.has_other_disk {
            return Some("has another disk connected inside it");
        }
        if self.size.unreadable > 0 {
            return Some("has something inside that could not be opened");
        }
        self.has_keep_file.then_some("has a .byebyteskeep file inside, which keeps it")
    }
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
    has_keep_file: AtomicBool,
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
            scope.spawn(move |scope| visit(scope, folder.to_path_buf(), device, false, total, separate, progress));
        }
    });
    totals.into_iter().map(finish).collect()
}

/// One part of a folder.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Part {
    /// The path inside the folder. `None` is for loose files.
    pub name: Option<PathBuf>,
    pub size: Size,
}

/// What a folder is made of, largest first. A folder that holds almost everything is opened up,
/// because `debug` says less than what is in it.
pub fn parts(folder: &Path) -> Vec<Part> {
    let mut folders: Vec<PathBuf> = subfolders(folder);
    let sizes = |folders: &[PathBuf]| {
        // The folder itself counts too, for its loose files.
        let paths: Vec<&Path> = folders.iter().map(PathBuf::as_path).chain([folder]).collect();
        all(&paths, &Progress::default())
    };
    let mut measured = sizes(&folders);
    let whole: u64 = measured.iter().map(|m| m.size.used).sum();
    let main = folders.iter().zip(&measured).find(|(_, m)| m.size.used > whole / 10 * 6).map(|(f, _)| f.clone());
    if let Some(main) = main {
        let inside = subfolders(&main);
        if !inside.is_empty() {
            folders.extend(inside);
            measured = sizes(&folders);
        }
    }
    let name = |path: Option<&PathBuf>| path.and_then(|p| p.strip_prefix(folder).ok()).map(Path::to_owned);
    let mut parts: Vec<Part> = measured.into_iter().enumerate().map(|(i, m)| Part { name: name(folders.get(i)), size: m.size }).collect();
    parts.retain(|p| p.size.used > 0);
    parts.sort_by(|a, b| b.size.used.cmp(&a.size.used).then_with(|| a.name.cmp(&b.name)));
    parts
}

fn subfolders(folder: &Path) -> Vec<PathBuf> {
    fs::read_dir(folder).into_iter().flatten().flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())).map(|e| e.path()).collect()
}

/// `shares` is a hint for the listing: the folder around this one has files that share space.
fn visit<'s>(scope: &Scope<'s>, folder: PathBuf, device: u64, shares: bool, total: &'s Total, separate: &'s HashSet<&'s Path>, progress: &'s Progress) {
    let Ok(listing) = bb_platform::list(&folder, shares) else {
        total.unreadable.fetch_add(1, Relaxed);
        return;
    };
    // Another disk is connected here.
    if listing.device != device {
        total.has_other_disk.store(true, Relaxed);
        return;
    }
    let tomorrow = SystemTime::now().duration_since(UNIX_EPOCH).map_or(u64::MAX, |d| d.as_secs() + 24 * 60 * 60);
    let (mut files, mut used, mut frees, mut changed) = (0, 0, 0, 0);
    let mut linked = vec![];
    let shares = listing.shares;
    for entry in listing.entries {
        if entry.name == ".git" {
            total.has_repo.store(true, Relaxed);
        }
        if entry.name == crate::KEEP_FILE {
            total.has_keep_file.store(true, Relaxed);
        }
        if entry.is_folder {
            let path = folder.join(&entry.name);
            if !entry.placeholder && !separate.contains(path.as_path()) {
                scope.spawn(move |scope| visit(scope, path, device, shares, total, separate, progress));
            }
            continue;
        }
        files += 1;
        // Bazel dates its files ten years ahead, to notice when one is changed. That is not a time
        // when anything happened.
        if entry.changed < tomorrow {
            changed = changed.max(entry.changed);
        }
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
        has_keep_file: total.has_keep_file.into_inner(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parts_add_up_and_the_main_one_is_opened() {
        let temp = tempfile::tempdir().unwrap();
        for (file, kb) in [("debug/deps/a", 400), ("debug/incremental/b", 200), ("debug/loose", 100), ("doc/c", 60), ("top", 20)] {
            let path = temp.path().join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, vec![1; kb * 1024]).unwrap();
        }
        let parts = parts(temp.path());
        let names: Vec<_> = parts.iter().map(|p| p.name.as_ref().map(|n| n.to_string_lossy().replace('\\', "/"))).collect();
        let want = ["debug/deps", "debug/incremental", "debug", "doc"].map(|n| Some(n.to_owned()));
        assert_eq!((&names[..4], names[4].as_deref()), (&want[..], None));
        assert_eq!(parts.iter().map(|p| p.size.files).sum::<u64>(), 5);
        assert!(super::parts(&temp.path().join("gone")).is_empty());
    }
}
