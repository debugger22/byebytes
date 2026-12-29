//! Looks through project folders for anything a rule names, and for Git repos.

use crate::{Candidate, Progress, evidence, worktree};
use bb_rules::RuleSet;
use rayon::Scope;
use std::{
    collections::{BTreeSet, HashMap},
    fs,
    path::{Path, PathBuf},
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
};

#[derive(Default)]
pub struct Walked {
    pub candidates: Vec<Candidate>,
    /// The `.git` folder of every repo, once each, however many worktrees it has.
    pub repos: BTreeSet<PathBuf>,
    pub unreadable: u64,
}

/// Folders that hold other people's code, where a match would mean nothing.
const NEVER_ENTER: &[&str] = &["node_modules", "bower_components", "Pods", "site-packages", ".venv", ".yarn", ".pnpm-store"];
/// Folders in the home folder that do not hold projects. Tools' own folders have their own rules.
const NOT_PROJECTS: &[&str] = &["Library", "Applications", "Movies", "Music", "Pictures", "Videos", "Public", "Downloads", "AppData"];
/// macOS shows these folders as a single file.
const BUNDLES: &[&str] = &["app", "framework", "xcarchive", "photoslibrary", "bundle", "sparsebundle"];

struct Walk<'a> {
    rules: &'a RuleSet,
    by_name: HashMap<&'a str, Vec<usize>>,
    home: &'a Path,
    progress: &'a Progress,
    candidates: Mutex<Vec<Candidate>>,
    repos: Mutex<BTreeSet<PathBuf>>,
    unreadable: AtomicU64,
}

pub fn walk(rules: &RuleSet, home: &Path, roots: &[PathBuf], progress: &Progress) -> Walked {
    let mut by_name: HashMap<&str, Vec<usize>> = HashMap::new();
    for (i, rule) in rules.rules().iter().enumerate() {
        for name in &rule.folder {
            by_name.entry(name).or_default().push(i);
        }
    }
    let walk = Walk { rules, by_name, home, progress, candidates: Mutex::default(), repos: Mutex::default(), unreadable: AtomicU64::new(0) };
    // Each folder is its own job. None waits for another, so deep folders cannot overflow a stack.
    rayon::scope(|scope| {
        for root in roots {
            let Ok(meta) = fs::symlink_metadata(root) else { continue };
            let device = bb_platform::device(&meta);
            let repo = root.ancestors().skip(1).find(|a| a.join(".git").exists()).map(Path::to_path_buf);
            let walk = &walk;
            scope.spawn(move |scope| walk.folder(scope, root.clone(), repo, device, true));
        }
    });
    Walked {
        candidates: walk.candidates.into_inner().unwrap_or_else(PoisonError::into_inner),
        repos: walk.repos.into_inner().unwrap_or_else(PoisonError::into_inner),
        unreadable: walk.unreadable.into_inner(),
    }
}

impl Walk<'_> {
    fn folder<'s>(&'s self, scope: &Scope<'s>, folder: PathBuf, mut repo: Option<PathBuf>, device: u64, is_root: bool) {
        self.progress.folders.fetch_add(1, Ordering::Relaxed);
        let Ok(entries) = fs::read_dir(&folder) else {
            self.unreadable.fetch_add(1, Ordering::Relaxed);
            return;
        };
        let (mut names, mut folders) = (vec![], vec![]);
        for entry in entries.flatten() {
            // A name that is not valid text cannot match a rule, and is safest left alone.
            let Ok(name) = entry.file_name().into_string() else { continue };
            if entry.file_type().is_ok_and(|t| t.is_dir()) {
                folders.push(name.clone());
            }
            names.push(name);
        }
        let has = |n: &str| names.iter().any(|x| x == n);
        // Marked as a cache or a Python environment, so it is not a place for projects.
        if !is_root && (has("CACHEDIR.TAG") || has("pyvenv.cfg")) {
            return;
        }
        if has(".git") {
            if let Some(shared) = worktree::shared_git_folder(&folder.join(".git")) {
                self.repos.lock().unwrap_or_else(PoisonError::into_inner).insert(shared);
            }
            repo = Some(folder.clone());
        }
        let in_home = folder == self.home;
        for name in folders {
            let path = folder.join(&name);
            if let Some(rules) = self.by_name.get(name.as_str()) {
                let found = rules.iter().find_map(|&i| {
                    let rule = self.rules.rules().get(i)?;
                    let (passed, failed) = evidence::check_with(rule, &path, names.iter().map(String::as_str));
                    (failed.is_empty() && !passed.is_empty()).then_some((i, passed))
                });
                if let Some((rule, evidence)) = found {
                    let candidate = Candidate { path, rule, evidence, repo: repo.clone() };
                    self.candidates.lock().unwrap_or_else(PoisonError::into_inner).push(candidate);
                    continue;
                }
            }
            let skip = NEVER_ENTER.contains(&name.as_str())
                || bb_rules::off_limits_name(&name)
                || (in_home && (name.starts_with('.') || NOT_PROJECTS.contains(&name.as_str())))
                || Path::new(&name).extension().and_then(|e| e.to_str()).is_some_and(|e| BUNDLES.contains(&e))
                || path.ends_with("pkg/mod");
            if skip {
                continue;
            }
            let Ok(meta) = fs::symlink_metadata(&path) else { continue };
            if !meta.is_dir() || bb_platform::device(&meta) != device || bb_platform::is_placeholder(&meta) {
                continue;
            }
            let repo = repo.clone();
            scope.spawn(move |scope| self.folder(scope, path, repo, device, false));
        }
    }
}
