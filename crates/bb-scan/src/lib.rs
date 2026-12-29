//! Finds what could be cleaned, says why, and measures it. Nothing in this crate changes a file.

mod docker;
mod evidence;
mod git;
mod measure;
mod walk;
mod worktree;

use bb_rules::{Group, Rule, RuleSet, Setting, WithoutGit};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU8, AtomicU64, Ordering},
    time::{Duration, Instant},
};

pub use docker::DockerItem;
pub use git::{from_git, is_tame, run as git};
pub use measure::{Part, parts};
pub use worktree::{HOLDING_FOLDER, Reason, Worktree, own_git_folder};

/// An empty file with this name keeps the folder it is in, for everyone who has the project.
pub const KEEP_FILE: &str = ".byebyteskeep";

/// Space on the disk, in bytes.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct Size {
    pub files: u64,
    /// What it takes up.
    pub used: u64,
    /// What removing it gives back. Smaller when files are shared with something that stays.
    pub frees: u64,
    /// When something in it last changed, in seconds since 1970.
    pub changed: Option<u64>,
    /// Files and folders that could not be read, so the real size is larger.
    pub unreadable: u64,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Item {
    pub rule: String,
    pub name: String,
    pub group: Group,
    #[serde(serialize_with = "lossy")]
    pub path: PathBuf,
    pub size: Size,
    /// Why Byebytes is sure what this is.
    pub evidence: Vec<String>,
    /// Anything to know before removing it.
    pub notes: Vec<String>,
    pub restore: String,
}

/// Something that looked like a match but was left out.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct LeftAlone {
    #[serde(serialize_with = "lossy")]
    pub path: PathBuf,
    pub looked_like: String,
    pub reason: String,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct Report {
    pub items: Vec<Item>,
    pub worktrees: Vec<Worktree>,
    pub docker: Vec<DockerItem>,
    /// Docker is running but did not answer in time.
    pub docker_silent: bool,
    pub left_alone: Vec<LeftAlone>,
    pub folders_looked_at: u64,
    pub folders_unreadable: u64,
    #[serde(serialize_with = "seconds", deserialize_with = "from_seconds")]
    pub took: Duration,
    /// How many seconds each step took, in the order of [`Step::ALL`].
    #[serde(default)]
    pub steps: [f64; 3],
}

/// The parts of a scan, in the order they run.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Step {
    /// Going through folders to find what a rule names.
    #[default]
    Finding,
    /// Asking Git about what was found, and about every worktree.
    Checking,
    /// Adding up what each one takes.
    Measuring,
}

impl Step {
    pub const ALL: [Self; 3] = [Self::Finding, Self::Checking, Self::Measuring];
}

/// Counts that go up while a scan runs, for showing progress.
#[derive(Debug, Default)]
pub struct Progress {
    pub folders: AtomicU64,
    pub files: AtomicU64,
    step: AtomicU8,
}

impl Progress {
    pub fn step(&self) -> Step {
        Step::ALL.get(usize::from(self.step.load(Ordering::Relaxed))).copied().unwrap_or_default()
    }
}

/// Says which step runs, and keeps how long each took.
struct Clock<'a> {
    progress: &'a Progress,
    since: Instant,
    took: [f64; 3],
}

impl<'a> Clock<'a> {
    fn start(progress: &'a Progress) -> Self {
        progress.step.store(0, Ordering::Relaxed);
        Self { progress, since: Instant::now(), took: [0.; 3] }
    }

    fn now(&mut self, step: Step) {
        let was = usize::from(self.progress.step.swap(step as u8, Ordering::Relaxed));
        self.end(was);
    }

    fn end(&mut self, step: usize) {
        if let Some(took) = self.took.get_mut(step) {
            *took += self.since.elapsed().as_secs_f64();
        }
        self.since = Instant::now();
    }

    fn finish(mut self) -> [f64; 3] {
        self.end(usize::from(self.progress.step.load(Ordering::Relaxed)));
        self.took
    }
}

/// One rule's answer about one folder.
#[derive(Clone, Debug, Serialize)]
pub struct Verdict {
    pub rule: String,
    pub name: String,
    pub matches: bool,
    pub passed: Vec<String>,
    pub failed: Vec<String>,
    /// Git's word is one of the reasons, or the rule does not need it.
    pub by_git: bool,
}

pub(crate) fn lossy<S: Serializer>(path: &Path, s: S) -> Result<S::Ok, S::Error> {
    s.serialize_str(&path.to_string_lossy())
}

fn seconds<S: Serializer>(d: &Duration, s: S) -> Result<S::Ok, S::Error> {
    s.serialize_f64(d.as_secs_f64())
}

fn from_seconds<'de, D: Deserializer<'de>>(d: D) -> Result<Duration, D::Error> {
    Duration::try_from_secs_f64(f64::deserialize(d)?).map_err(serde::de::Error::custom)
}

/// A folder that passed every check except Git's.
pub(crate) struct Candidate {
    pub path: PathBuf,
    pub rule: usize,
    pub evidence: Vec<String>,
    pub repo: Option<PathBuf>,
}

pub struct Scanner<'a> {
    rules: &'a RuleSet,
    home: PathBuf,
    system: &'a str,
    var: &'a (dyn Fn(&str) -> Option<String> + Sync),
    use_docker: bool,
}

impl<'a> Scanner<'a> {
    /// `var` looks up an environment variable, and `system` is `macos`, `linux` or `windows`.
    pub fn new(rules: &'a RuleSet, home: &Path, system: &'a str, var: &'a (dyn Fn(&str) -> Option<String> + Sync)) -> Self {
        Self { rules, home: real_path(home).unwrap_or_else(|| home.to_owned()), system, var, use_docker: true }
    }

    pub fn without_docker(mut self) -> Self {
        self.use_docker = false;
        self
    }

    pub fn scan(&self, roots: &[PathBuf], progress: &Progress) -> Report {
        // More threads than this only wait for each other inside the system. On an 18-core Mac,
        // 8 took 36 s, 12 took 39 s and 18 took 68 s, with three times the load.
        let threads = std::thread::available_parallelism().map_or(4, |n| n.get().min(8));
        match rayon::ThreadPoolBuilder::new().num_threads(threads).build() {
            Ok(pool) => pool.install(|| self.scan_here(roots, progress)),
            Err(_) => self.scan_here(roots, progress),
        }
    }

    fn scan_here(&self, roots: &[PathBuf], progress: &Progress) -> Report {
        let start = Instant::now();
        let mut report = Report::default();
        // Docker can be slow to answer, or never answer, so nothing else waits for it.
        let docker = self.use_docker.then(|| std::thread::spawn(docker::items));
        let mut clock = Clock::start(progress);
        let walked = self.walk_all(roots, progress);
        report.folders_unreadable = walked.unreadable;

        clock.now(Step::Checking);
        let mut items = self.check_git(walked.candidates, &mut report.left_alone);
        items.extend(self.fixed_places());
        items.retain(|i| !bb_rules::off_limits(&i.path, &self.home));
        // Something inside a match is already counted with it.
        items.sort_by(|a, b| a.path.cmp(&b.path));
        let paths: HashSet<PathBuf> = items.iter().map(|i| i.path.clone()).collect();
        items.retain(|i| !i.path.ancestors().skip(1).any(|a| paths.contains(a)));
        items.dedup_by(|a, b| a.path == b.path);

        let paths: HashSet<PathBuf> = items.iter().map(|i| i.path.clone()).collect();
        report.worktrees = worktree::inspect(&walked.repos, &paths, None);

        let mut targets: Vec<&Path> = items.iter().map(|i| i.path.as_path()).collect();
        targets.extend(report.worktrees.iter().filter(|w| !w.missing).map(|w| w.path.as_path()));
        clock.now(Step::Measuring);
        let measured = measure::all(&targets, progress);
        let mut measured = measured.into_iter();
        let by_id: HashMap<&str, &Rule> = self.rules.rules().iter().map(|r| (r.id.as_str(), r)).collect();
        let mut stays = HashSet::new();
        for (item, m) in items.iter_mut().zip(measured.by_ref()) {
            item.size = m.size;
            let rule = by_id.get(item.rule.as_str());
            if m.has_repo && item.group != Group::Report && rule.is_some_and(|r| !r.repos_inside && !r.folder.is_empty()) {
                item.group = Group::Look;
                item.notes.push("There is a Git repo inside it, which may hold work".into());
            }
            // The last look before a cleanup would refuse it every time. So it is not offered at all.
            if let Some(why) = m.stays_because().filter(|_| item.group != Group::Report) {
                report.left_alone.push(LeftAlone { path: item.path.clone(), looked_like: item.name.clone(), reason: format!("It {why}") });
                stays.insert(item.path.clone());
            }
        }
        items.retain(|i| !stays.contains(&i.path));
        for (tree, m) in report.worktrees.iter_mut().filter(|w| !w.missing).zip(measured) {
            tree.size = m.size;
        }
        items.sort_by(|a, b| b.size.frees.cmp(&a.size.frees).then_with(|| a.path.cmp(&b.path)));
        report.worktrees.sort_by(|a, b| b.size.frees.cmp(&a.size.frees).then_with(|| a.path.cmp(&b.path)));
        report.left_alone.sort_by(|a, b| a.path.cmp(&b.path));
        report.items = items;
        report.steps = clock.finish();
        match docker.map(|d| d.join()) {
            Some(Ok(docker::Answer::Items(found))) => report.docker = found,
            Some(Ok(docker::Answer::Silent) | Err(_)) => report.docker_silent = true,
            Some(Ok(docker::Answer::NotRunning)) | None => {}
        }
        report.folders_looked_at = progress.folders.load(Ordering::Relaxed);
        report.took = start.elapsed();
        report
    }

    /// Walk the roots, then any worktrees that live somewhere else.
    fn walk_all(&self, roots: &[PathBuf], progress: &Progress) -> walk::Walked {
        let mut roots: Vec<PathBuf> = roots.iter().filter_map(|r| real_path(r)).collect();
        roots.sort();
        roots.dedup();
        let all = roots.clone();
        roots.retain(|r| !all.iter().any(|other| r != other && r.starts_with(other)));
        let mut walked = walk::walk(self.rules, &self.home, &roots, progress);
        let elsewhere: Vec<PathBuf> = walked
            .repos
            .iter()
            .flat_map(|repo| worktree::folders(repo))
            .filter_map(|p| real_path(&p))
            .filter(|p| !roots.iter().any(|r| p.starts_with(r)) && !bb_rules::off_limits(p, &self.home))
            .collect::<HashSet<_>>()
            .into_iter()
            .collect();
        if !elsewhere.is_empty() {
            let more = walk::walk(self.rules, &self.home, &elsewhere, progress);
            walked.candidates.extend(more.candidates);
            walked.repos.extend(more.repos);
            walked.unreadable += more.unreadable;
        }
        walked
    }

    /// Ask Git about every candidate, one repo at a time, and turn the ones that pass into items.
    fn check_git(&self, candidates: Vec<Candidate>, left_alone: &mut Vec<LeftAlone>) -> Vec<Item> {
        use rayon::prelude::*;
        let mut by_repo: BTreeMap<Option<PathBuf>, Vec<Candidate>> = BTreeMap::new();
        for c in candidates {
            by_repo.entry(c.repo.clone()).or_default().push(c);
        }
        let answers: Vec<_> = by_repo
            .into_par_iter()
            .flat_map_iter(|(repo, list)| {
                let paths: Vec<&Path> = list.iter().map(|c| c.path.as_path()).collect();
                let ignored = repo.as_deref().map(|r| git::ignored(r, &paths));
                list.into_iter()
                    .enumerate()
                    .map(|(i, c)| {
                        let answer = ignored.as_ref().map(|all| all.get(i).cloned().unwrap_or(git::Ignored::Unknown));
                        (c, answer)
                    })
                    .collect::<Vec<_>>()
            })
            .collect();
        let mut items = vec![];
        for (mut c, answer) in answers {
            let Some(rule) = self.rules.rules().get(c.rule) else { continue };
            let by_git = by_git(rule, answer);
            if by_git == Ok(true) && rule.git_ignored {
                c.evidence.push(GIT_IGNORES_IT.into());
            }
            let by_git = by_git.and_then(|sure| if c.evidence.len() < 2 { Err(NOT_ENOUGH) } else { Ok(sure) });
            match by_git {
                Ok(sure) => items.push(self.item(rule, c.path, c.evidence, c.repo.as_deref(), sure)),
                Err(reason) => left_alone.push(LeftAlone { path: c.path, looked_like: rule.name.clone(), reason: reason.into() }),
            }
        }
        items
    }

    /// Look at one match again, right before something happens to it. An error says, in words that
    /// follow "it", why it is no longer the same.
    pub fn check_item(&self, item: &Item) -> Result<Item, String> {
        if real_path(&item.path).as_ref() != Some(&item.path) || !is_real_folder(&item.path) {
            return Err("is no longer there".into());
        }
        let rule = self.rules.rules().iter().find(|r| r.id == item.rule).ok_or("has no rule any more")?;
        let verdict = self.explain_with(&item.path, Some(&item.rule)).pop().ok_or("no longer matches its rule")?;
        if !verdict.matches {
            return Err(format!("no longer matches its rule. {}", verdict.failed.join(". ")));
        }
        let repo = item.path.ancestors().skip(1).find(|a| a.join(".git").exists()).filter(|_| !rule.folder.is_empty());
        let mut fresh = self.item(rule, item.path.clone(), verdict.passed, repo, verdict.by_git);
        let measured = self.measure_one(&item.path)?;
        fresh.size = measured.size;
        if measured.has_repo && fresh.group != Group::Report && !rule.repos_inside && !rule.folder.is_empty() {
            fresh.group = Group::Look;
        }
        if fresh.group > item.group {
            return Err("now needs someone to look at it".into());
        }
        Ok(fresh)
    }

    /// The same for one worktree, with every check done again.
    pub fn check_worktree(&self, tree: &Worktree) -> Result<Worktree, String> {
        if real_path(&tree.path).as_ref() != Some(&tree.path) {
            return Err("is no longer there".into());
        }
        let (mut fresh, _) = self.look_at_worktree(&tree.path).ok_or("is no longer a worktree")?;
        if !fresh.finished {
            return Err(fresh.reasons.iter().map(|r| r.text()).collect::<Vec<_>>().join(", and "));
        }
        fresh.size = self.measure_one(&tree.path)?.size;
        Ok(fresh)
    }

    /// One worktree by itself, and what a build makes again inside it. Nothing when the folder is
    /// not a worktree, such as a repo's main folder.
    pub fn worktree(&self, path: &Path) -> Option<Report> {
        let (tree, items) = self.look_at_worktree(&real_path(path)?)?;
        Some(Report { items: items.iter().filter_map(|i| self.check_item(i).ok()).collect(), worktrees: vec![tree], ..Report::default() })
    }

    /// Everything in one project, without the places that all projects share.
    pub fn project(&self, path: &Path) -> Option<Report> {
        let walked = walk::walk(self.rules, &self.home, &[real_path(path)?], &Progress::default());
        let mut left_alone = vec![];
        let items = self.check_git(walked.candidates, &mut left_alone);
        Some(Report { items: items.iter().filter_map(|i| self.check_item(i).ok()).collect(), left_alone, ..Report::default() })
    }

    fn look_at_worktree(&self, path: &Path) -> Option<(Worktree, Vec<Item>)> {
        let walked = walk::walk(self.rules, &self.home, &[path.to_owned()], &Progress::default());
        let items = self.check_git(walked.candidates, &mut vec![]);
        let inside: HashSet<PathBuf> = items.iter().map(|i| i.path.clone()).collect();
        let tree = worktree::inspect(&walked.repos, &inside, Some(path)).pop()?;
        Some((tree, items))
    }

    pub fn group_of(&self, rule: &str) -> Option<Group> {
        self.rules.rules().iter().find(|r| r.id == rule).map(|r| r.group)
    }

    /// The programs that can make something again.
    pub fn made_by(&self, rule: &str) -> &[String] {
        self.rules.rules().iter().find(|r| r.id == rule).map_or(&[], |r| &r.made_by)
    }

    /// The commands that download something again, for a person who asks for it.
    pub fn wake(&self, rule: &str) -> &[bb_rules::Wake] {
        self.rules.rules().iter().find(|r| r.id == rule).map_or(&[], |r| &r.wake)
    }

    /// Whether only the tool that made something may remove it.
    pub fn is_tool_only(&self, rule: &str) -> bool {
        self.rules.rules().iter().any(|r| r.id == rule && r.tool_only)
    }

    pub fn is_shared_download(&self, rule: &str) -> bool {
        self.rules.rules().iter().any(|r| r.id == rule && r.is_shared_download())
    }

    /// Whether a rule finds folders inside projects, and not one shared place.
    pub fn is_in_project(&self, rule: &str) -> bool {
        self.rules.rules().iter().any(|r| r.id == rule && !r.folder.is_empty())
    }

    fn measure_one(&self, path: &Path) -> Result<measure::Measured, String> {
        let measured = measure::all(&[path], &Progress::default()).pop().ok_or("could not be measured")?;
        if let Some(why) = measured.stays_because() {
            return Err(why.into());
        }
        // A folder of the same disk can be connected a second time, and deleting would go through it.
        if bb_platform::has_mount_inside(path) != Some(false) {
            return Err("has another disk connected inside it".into());
        }
        Ok(measured)
    }

    fn item(&self, rule: &Rule, path: PathBuf, evidence: Vec<String>, repo: Option<&Path>, by_git: bool) -> Item {
        let mut group = rule.group;
        let mut notes = vec![];
        if !by_git && rule.without_git != WithoutGit::Sure {
            group = group.max(Group::Look);
            notes.push("Git says nothing about it, so you may have downloaded it as it is".into());
        }
        if !rule.pinned_by.is_empty() && !evidence::is_pinned(&path, repo, &rule.pinned_by) {
            group = group.max(Group::Look);
            notes.push("No lockfile, so you could get different versions back".into());
        }
        if !rule.options_in.is_empty() && path.parent().is_none_or(|p| evidence::contains(p, &rule.options_in).is_none()) {
            group = group.max(Group::Look);
            notes.push("The options it was made with are written down only in here".into());
        }
        if let Some(found) = evidence::contains(&path, &rule.look_if) {
            group = group.max(Group::Look);
            notes.push(format!("It holds {found}, which you may want to keep"));
        }
        Item { rule: rule.id.clone(), name: rule.name.clone(), group, path, size: Size::default(), evidence, notes, restore: rule.restore.clone() }
    }

    fn places(&self, rule: &Rule) -> Vec<PathBuf> {
        let mut places: Vec<PathBuf> = rule.places(self.system).filter_map(|p| bb_rules::expand(p, &self.home, self.var)).collect();
        if rule.setting == Some(Setting::CargoTargetDir) {
            places.extend(self.cargo_target_dir());
        }
        if rule.each {
            places = places.iter().filter(|p| is_real_folder(p)).filter_map(|p| fs::read_dir(p).ok()).flat_map(|d| d.flatten()).map(|e| e.path()).collect();
        }
        places.into_iter().filter(|p| is_real_folder(p)).filter_map(|p| real_path(&p)).collect()
    }

    fn fixed_places(&self) -> Vec<Item> {
        let mut items = vec![];
        for rule in self.rules.rules().iter().filter(|r| r.folder.is_empty()) {
            for path in self.places(rule) {
                let mut found = vec!["It is where the tool keeps it".to_owned()];
                match evidence::contains(&path, &rule.contains) {
                    Some(name) => found.push(format!("It contains {name}")),
                    None if rule.contains.is_empty() => {}
                    None => continue,
                }
                items.push(self.item(rule, path, found, None, true));
            }
        }
        items
    }

    /// Where Cargo is told to build, from the environment or its own settings file.
    fn cargo_target_dir(&self) -> Option<PathBuf> {
        let set = ["CARGO_TARGET_DIR", "CARGO_BUILD_TARGET_DIR"].iter().find_map(|v| (self.var)(v)).map(PathBuf::from);
        let from_file = || {
            let folder = (self.var)("CARGO_HOME").map(PathBuf::from).unwrap_or_else(|| self.home.join(".cargo"));
            let text = ["config.toml", "config"].iter().find_map(|f| fs::read_to_string(folder.join(f)).ok())?;
            let settings: toml::Table = text.parse().ok()?;
            let dir = settings.get("build")?.get("target-dir")?.as_str()?;
            // Cargo reads this path from the folder that holds `.cargo`.
            Some(folder.parent()?.join(dir))
        };
        set.or_else(from_file).filter(|p| p.is_absolute())
    }

    /// What every rule with a matching name or place says about one folder, and why.
    pub fn explain(&self, path: &Path) -> Vec<Verdict> {
        self.explain_with(path, None)
    }

    /// The same, for one rule alone when `only` names it.
    fn explain_with(&self, path: &Path, only: Option<&str>) -> Vec<Verdict> {
        let Some(path) = real_path(path) else { return vec![] };
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default();
        let repo = path.parent().and_then(|p| p.ancestors().find(|a| a.join(".git").exists()));
        let ignored = repo.map(|r| git::ignored(r, &[&path]).pop().unwrap_or(git::Ignored::Unknown));
        let blocked = bb_rules::off_limits(&path, &self.home);
        let mut verdicts = vec![];
        for rule in self.rules.rules().iter().filter(|r| only.is_none_or(|id| r.id == id)) {
            let by_name = rule.folder.iter().any(|f| f == name);
            if !by_name && !self.places(rule).contains(&path) {
                continue;
            }
            let (mut passed, mut failed) = evidence::check(rule, &path);
            if !by_name {
                passed.push("It is where the tool keeps it".into());
            }
            let by_git = by_git(rule, ignored);
            match by_git {
                Ok(true) if rule.git_ignored => passed.push(GIT_IGNORES_IT.into()),
                Ok(_) => {}
                Err(reason) => failed.push(reason.into()),
            }
            if blocked {
                failed.push("This place is off limits to every rule".into());
            }
            let enough = passed.len() >= 2 || rule.group == Group::Report;
            if !enough && failed.is_empty() {
                failed.push(NOT_ENOUGH.into());
            }
            verdicts.push(Verdict {
                rule: rule.id.clone(),
                name: rule.name.clone(),
                matches: enough && failed.is_empty(),
                passed,
                failed,
                by_git: by_git == Ok(true),
            });
        }
        verdicts
    }
}

const GIT_IGNORES_IT: &str = "Git ignores it and tracks nothing in it";
const NOT_ENOUGH: &str = "It is not in a Git repo of its own, so there is not enough to be sure";

/// Whether Git's word is one of the reasons to believe a match, or why the match is wrong.
fn by_git(rule: &Rule, answer: Option<git::Ignored>) -> Result<bool, &'static str> {
    match answer {
        _ if !rule.git_ignored => Ok(true),
        Some(git::Ignored::Yes) => Ok(true),
        // Such as `tmp/cache` in a Rails project that ignores all of `tmp`.
        Some(git::Ignored::WithTheRest) if rule.without_git == WithoutGit::Sure => Ok(true),
        Some(git::Ignored::No) => Err("Git does not ignore it"),
        Some(git::Ignored::HoldsFiles) => Err("Git tracks files in it, or would"),
        Some(git::Ignored::Unknown) => Err("Git could not say whether it is ignored"),
        None | Some(git::Ignored::WithTheRest) if rule.without_git == WithoutGit::No => Err(NOT_ENOUGH),
        None | Some(git::Ignored::WithTheRest) => Ok(false),
    }
}

/// A folder itself, not a link to one.
fn is_real_folder(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.is_dir() && !bb_platform::is_placeholder(&m))
}

/// The path with every link resolved, in the form people type it.
pub fn real_path(path: &Path) -> Option<PathBuf> {
    let real = fs::canonicalize(path).ok()?;
    #[cfg(windows)]
    if let Some(text) = real.to_str().and_then(|t| t.strip_prefix(r"\\?\")).filter(|t| t.as_bytes().get(1) == Some(&b':')) {
        return Some(PathBuf::from(text));
    }
    Some(real)
}
