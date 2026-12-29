//! The only part of Byebytes that changes files.
//!
//! Every removal goes the same way: check everything again, write down what is about to happen,
//! move the folder aside in one step, make sure the right folder moved, and only then hold or
//! delete it. If anything stops it half way, the next start reads what was written and finishes or
//! undoes it.

mod files;
mod hold;
pub mod keep;
mod meet;
mod programs;
mod sure;
pub mod talk;
mod users;
pub mod wake;

use bb_platform::FileId;
use bb_rules::Group;
use bb_scan::{Item, Report, Scanner, Worktree};
use bb_store::{Kept, NewRemoval, Removal, State, Store};
use std::{
    collections::HashSet,
    fmt, fs,
    path::{Path, PathBuf},
};

pub use bb_platform::data_folder;
pub use bb_store;
pub use keep::KEEP_FILE;
pub use meet::meet;
pub use sure::{Signs, used_recently};

const DAY: u64 = 24 * 60 * 60;
/// A folder that changed this recently may still be being written to.
const JUST_NOW: u64 = 60;
/// How the history names worktrees, which have no rule.
pub const WORKTREE: &str = "worktree";

#[derive(Debug)]
pub enum Error {
    Store(bb_store::Error),
    Files(PathBuf, std::io::Error),
    /// Another cleanup is running.
    Busy,
    Refused(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Store(e) => e.fmt(f),
            Self::Files(path, e) => write!(f, "{}: {e}", path.display()),
            Self::Busy => f.write_str("another cleanup is running"),
            Self::Refused(why) => f.write_str(why),
        }
    }
}

impl std::error::Error for Error {}

impl From<bb_store::Error> for Error {
    fn from(e: bb_store::Error) -> Self {
        Self::Store(e)
    }
}

pub type Result<T> = std::result::Result<T, Error>;

/// Which of the things a scan found to remove.
#[derive(Clone, Debug)]
pub struct Choice {
    /// Only things inside these folders. Empty means everywhere the scan looked.
    pub inside: Vec<PathBuf>,
    /// Also things that a tool has to download again.
    pub downloads: bool,
    /// Also things that need a look first. They are always held.
    pub look: bool,
    /// Also finished worktrees. They are always held.
    pub worktrees: bool,
    /// Only these rules, or `worktree`. Empty means all.
    pub rules: Vec<String>,
    /// Never these rules, because a person wants to be asked.
    pub not_rules: Vec<String>,
    /// Only things in projects that nobody worked on for this many days.
    pub unused_days: u64,
    /// Only these exact folders.
    pub only: Option<HashSet<PathBuf>>,
    /// Only what is safe enough for one click. See `sure.rs`.
    pub sure: bool,
    /// Stop when this much is free again. The safest and oldest things go first.
    pub enough: Option<u64>,
    /// Hold everything, even what a build makes again.
    pub hold_all: bool,
    pub hold_days: u64,
    /// Someone just said that they are done with these worktrees, so a change a moment ago is no
    /// reason to wait. Every other check stays.
    pub done: bool,
}

impl Default for Choice {
    fn default() -> Self {
        Self {
            inside: vec![],
            downloads: false,
            look: false,
            worktrees: false,
            rules: vec![],
            not_rules: vec![],
            unused_days: 0,
            only: None,
            sure: false,
            enough: None,
            hold_all: false,
            hold_days: 7,
            done: false,
        }
    }
}

#[derive(Clone, Debug)]
pub enum Target {
    Item(Item),
    Worktree(Worktree),
}

impl Target {
    pub fn path(&self) -> &Path {
        match self {
            Self::Item(i) => &i.path,
            Self::Worktree(w) => &w.path,
        }
    }

    pub fn name(&self) -> &str {
        match self {
            Self::Item(i) => &i.name,
            Self::Worktree(_) => "Finished worktrees",
        }
    }

    pub fn rule(&self) -> &str {
        match self {
            Self::Item(i) => &i.rule,
            Self::Worktree(_) => WORKTREE,
        }
    }

    pub fn size(&self) -> bb_scan::Size {
        match self {
            Self::Item(i) => i.size,
            Self::Worktree(w) => w.size,
        }
    }

    fn repo(&self) -> Option<&Path> {
        match self {
            Self::Item(_) => None,
            Self::Worktree(w) => Some(&w.repo),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Planned {
    pub target: Target,
    pub hold: bool,
    id: FileId,
}

#[derive(Clone, Debug, Default)]
pub struct Plan {
    pub entries: Vec<Planned>,
    /// Left out because of the Keep list.
    pub kept: Vec<PathBuf>,
    /// Left out because only the tool that made them may remove them.
    pub tool_only: Vec<PathBuf>,
    /// Stop when this much is free again.
    pub enough: Option<u64>,
    sure: bool,
    unused_days: u64,
    hold_days: u64,
    done: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Outcome {
    Removed {
        frees: u64,
    },
    Held {
        id: i64,
        frees: u64,
        until: u64,
    },
    /// Left exactly where it was.
    Skipped {
        reason: String,
    },
    /// Moved out of its place, but not fully deleted. The next cleanup tries again.
    Unfinished {
        reason: String,
    },
}

pub struct Engine {
    store: Store,
    data: PathBuf,
    home: PathBuf,
    /// A safety net for tests: nothing outside this folder may be touched.
    only_inside: Option<PathBuf>,
    _lock: Lock,
}

/// Held while an engine is open, so that only one program removes anything.
struct Lock(fs::File);

impl Drop for Lock {
    /// Closing the file is not enough: a `git` that is just being started may still have it open.
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

impl Engine {
    /// Opens the history and finishes or undoes whatever an earlier run left half way.
    pub fn open(data: &Path, home: &Path, only_inside: Option<PathBuf>) -> Result<Self> {
        if bb_platform::is_root() {
            return Err(Error::Refused("Byebytes does not run as root, where one mistake could harm the whole computer".into()));
        }
        let files = |e| Error::Files(data.to_owned(), e);
        files::create_private(data).map_err(files)?;
        let data = bb_scan::real_path(data).ok_or_else(|| Error::Refused(format!("{} could not be opened", data.display())))?;
        let lock = fs::OpenOptions::new().create(true).truncate(false).write(true).open(data.join("lock")).map_err(files)?;
        lock.try_lock().map_err(|_| Error::Busy)?;
        let lock = Lock(lock);
        let store = Store::open(&data.join("history.db"))?;
        let engine = Self { store, home: bb_scan::real_path(home).unwrap_or_else(|| home.to_owned()), data, only_inside, _lock: lock };
        engine.recover()?;
        Ok(engine)
    }

    /// Where the last scan is written down in full.
    pub fn report_file(&self) -> PathBuf {
        self.data.join("report.json")
    }

    pub fn store(&self) -> &Store {
        &self.store
    }

    pub fn store_mut(&mut self) -> &mut Store {
        &mut self.store
    }

    /// Choose from what a scan found. Nothing is touched.
    pub fn plan(&self, report: &Report, choice: &Choice, scanner: &Scanner<'_>) -> Result<Plan> {
        let keeps = self.store.keeps()?;
        let mut plan = Plan {
            hold_days: choice.hold_days,
            enough: choice.enough,
            sure: choice.sure,
            unused_days: choice.unused_days,
            done: choice.done,
            ..Plan::default()
        };
        let items = report.items.iter().filter(|i| match i.group {
            Group::Rebuild => true,
            Group::Download => choice.downloads,
            Group::Look => choice.look,
            Group::Report => false,
        });
        let trees = report.worktrees.iter().filter(|w| choice.worktrees && w.finished && !w.missing);
        // Only for this pass. Each one is looked at again, without this, before it goes.
        let signs = Signs::new(std::time::Duration::from_secs(60));
        // Build files inside a worktree go first, so the worktree is held without them.
        for target in items.cloned().map(Target::Item).chain(trees.cloned().map(Target::Worktree)) {
            let named = |list: &[String]| list.iter().any(|r| r == target.rule());
            let wanted = (choice.rules.is_empty() || named(&choice.rules)) && !named(&choice.not_rules);
            let inside = choice.inside.is_empty() || choice.inside.iter().any(|f| target.path().starts_with(f));
            let named = choice.only.as_ref().is_none_or(|only| only.contains(target.path()));
            if !wanted || !inside || !named {
                continue;
            }
            if sure::used_recently(
                target.path(),
                target.size().changed,
                scanner.is_shared_download(target.rule()),
                &self.home,
                choice.unused_days,
                Some(&signs),
            )
            .is_some()
            {
                continue;
            }
            if scanner.is_tool_only(target.rule()) {
                plan.tool_only.push(target.path().to_owned());
                continue;
            }
            if is_kept(&keeps, &target) {
                plan.kept.push(target.path().to_owned());
                continue;
            }
            if choice.sure && self.not_sure(&target, scanner).is_some() {
                continue;
            }
            let Some(id) = bb_platform::identity(target.path()) else { continue };
            let hold = choice.hold_all || matches!(&target, Target::Worktree(_)) || matches!(&target, Target::Item(i) if i.group == Group::Look);
            plan.entries.push(Planned { target, hold, id });
        }
        if let Some(enough) = choice.enough {
            // What is held frees nothing yet, so it does not help here.
            plan.entries.retain(|e| !e.hold);
            plan.entries.sort_by_key(|e| (matches!(&e.target, Target::Item(i) if i.group != Group::Rebuild), e.target.size().changed));
            let mut sum = 0;
            plan.entries.retain(|e| {
                let wanted = sum < enough && e.target.size().frees > 0;
                sum += if wanted { e.target.size().frees } else { 0 };
                wanted
            });
        }
        Ok(plan)
    }

    /// Whether something is safe enough to offer in one click.
    pub fn is_sure(&self, item: &Item, scanner: &Scanner<'_>) -> bool {
        self.not_sure(&Target::Item(item.clone()), scanner).is_none()
    }

    fn not_sure(&self, target: &Target, scanner: &Scanner<'_>) -> Option<&'static str> {
        let Target::Item(item) = target else { return Some("is a worktree") };
        let removed = self.store.last_removed(&item.path).ok()?;
        sure::why_not(item, scanner.made_by(&item.rule), &self.home, removed)
    }

    /// Carry out a plan, one folder at a time. Everything is checked again first. Returns the number
    /// of the cleanup.
    pub fn run(&mut self, plan: &Plan, scanner: &Scanner<'_>, mut tell: impl FnMut(&Planned, &Outcome)) -> Result<i64> {
        let free = |path: &Path| bb_platform::free_space(path).map(|(free, _)| free);
        let cleanup = self.store.start_cleanup(free(&self.home))?;
        for entry in &plan.entries {
            let outcome = match self.remove_one(cleanup, entry, plan, scanner) {
                Ok(outcome) => outcome,
                Err(Error::Refused(reason)) => Outcome::Skipped { reason },
                Err(e) => return Err(e),
            };
            tell(entry, &outcome);
        }
        self.store.finish_cleanup(cleanup, free(&self.home))?;
        Ok(cleanup)
    }

    fn remove_one(&mut self, cleanup: i64, entry: &Planned, plan: &Plan, scanner: &Scanner<'_>) -> Result<Outcome> {
        let refuse = |why: &str| Err(Error::Refused(why.to_owned()));
        let path = entry.target.path();
        if bb_platform::identity(path) != Some(entry.id) {
            return refuse("is no longer the same folder");
        }
        if bb_rules::off_limits(path, &self.home) || path.starts_with(&self.data) || self.data.starts_with(path) {
            return refuse("is somewhere Byebytes never touches");
        }
        self.stay_inside(path)?;
        let keeps = self.store.keeps()?;
        if is_kept(&keeps, &entry.target) {
            return refuse("is on your Keep list");
        }
        if scanner.is_tool_only(entry.target.rule()) {
            return refuse("can only be removed by the tool that made it");
        }
        let fresh = match &entry.target {
            Target::Item(i) => scanner.check_item(i).map(Target::Item),
            Target::Worktree(w) => scanner.check_worktree(w).map(Target::Worktree),
        }
        .map_err(Error::Refused)?;
        if plan.sure
            && let Some(why) = self.not_sure(&fresh, scanner)
        {
            return refuse(why);
        }
        if let Some(why) = sure::used_recently(path, fresh.size().changed, scanner.is_shared_download(fresh.rule()), &self.home, plan.unused_days, None) {
            return refuse(why);
        }
        match keep::inside(&keeps, path) {
            Ok(None) => {}
            Ok(Some(found)) => return refuse(&format!("holds something on your Keep list: {}", found.display())),
            Err(e) => return refuse(&format!("could not be checked against your Keep list: {}", files::explain(&e))),
        }
        let done = plan.done && entry.hold && matches!(fresh, Target::Worktree(_));
        if !done && fresh.size().changed.is_some_and(|t| bb_store::now().saturating_sub(t) < JUST_NOW) {
            return refuse("changed in the last minute, so something may be using it");
        }
        let project = matches!(&fresh, Target::Item(i) if scanner.is_in_project(&i.rule)).then(|| path.parent()).flatten();
        let Some(running) = bb_platform::processes(true) else { return refuse("may be in use, and this system could not say") };
        if let Some(who) = users::of(&running, path, project) {
            return Err(Error::Refused(who));
        }

        let holding =
            hold::folder_for(&self.data, path, entry.id.device).ok_or_else(|| Error::Refused("is on a disk with no room for the holding folder".into()))?;
        let what = NewRemoval {
            rule: fresh.rule().to_owned(),
            name: fresh.name().to_owned(),
            path: path.to_owned(),
            repo: fresh.repo().map(Path::to_owned),
            device: entry.id.device,
            number: entry.id.number,
            files: fresh.size().files,
            frees: fresh.size().frees,
            hold_until: entry.hold.then(|| bb_store::now() + plan.hold_days * DAY),
        };
        let name = path.file_name().unwrap_or_default().to_owned();
        let removal = self.store.plan_removal(cleanup, &what, |id| holding.join(id.to_string()).join(name))?;
        stop_at("written");
        if let Err(e) = files::move_new(path, &removal.place) {
            let reason = files::explain(&e);
            self.store.set_state(removal.id, State::Skipped, Some(&reason))?;
            files::remove_empty_parent(&removal.place);
            return Err(Error::Refused(reason));
        }
        stop_at("moved");
        self.settle(&removal)
    }

    /// Something was moved aside. Make sure it is the right thing, then hold or delete it.
    fn settle(&self, removal: &Removal) -> Result<Outcome> {
        if bb_platform::identity(&removal.place) != Some(id_of(removal)) {
            return self.put_back_after(removal, "another folder took its place at the last moment");
        }
        if let Some(repo) = &removal.what.repo {
            if !hold::follow(repo, &removal.place) {
                return self.put_back_after(removal, "could not be moved without Git losing track of it");
            }
            hold::lock(repo, &removal.place);
        }
        stop_at("settled");
        match removal.what.hold_until {
            Some(until) => {
                self.store.set_state(removal.id, State::Held, None)?;
                Ok(Outcome::Held { id: removal.id, frees: removal.what.frees, until })
            }
            None => self.delete(removal),
        }
    }

    fn put_back_after(&self, removal: &Removal, reason: &str) -> Result<Outcome> {
        files::move_new(&removal.place, &removal.what.path).map_err(|e| Error::Files(removal.place.clone(), e))?;
        if let Some(repo) = &removal.what.repo {
            hold::follow(repo, &removal.what.path);
        }
        files::remove_empty_parent(&removal.place);
        self.store.set_state(removal.id, State::Skipped, Some(reason))?;
        Ok(Outcome::Skipped { reason: reason.into() })
    }

    /// Delete something that is already in the holding folder. After this it cannot come back.
    fn delete(&self, removal: &Removal) -> Result<Outcome> {
        let place = &removal.place;
        if !hold::is_inside(place) {
            return Err(Error::Refused(format!("{} is not in a holding folder", place.display())));
        }
        self.stay_inside(place)?;
        // Deleting would go through anything connected in there, and empty it.
        if bb_platform::has_mount_inside(place) != Some(false) {
            return Err(Error::Refused("has another disk connected inside it".into()));
        }
        self.store.set_state(removal.id, State::Removing, None)?;
        stop_at("removing");
        let done = match &removal.what.repo {
            Some(repo) => hold::remove_worktree(repo, place),
            None => files::remove_tree(place).map_err(|e| files::explain(&e)),
        };
        if let Err(reason) = done {
            self.store.set_state(removal.id, State::Removing, Some(&reason))?;
            return Ok(Outcome::Unfinished { reason });
        }
        files::remove_empty_parent(place);
        stop_at("removed");
        self.store.set_state(removal.id, State::Removed, None)?;
        Ok(Outcome::Removed { frees: removal.what.frees })
    }

    /// Everything on hold, oldest first.
    pub fn held(&self) -> Result<Vec<Removal>> {
        Ok(self.store.in_state(State::Held)?)
    }

    fn held_one(&self, id: i64) -> Result<Removal> {
        let found = self.store.removal(id)?.filter(|r| r.state == State::Held);
        let removal = found.ok_or_else(|| Error::Refused(format!("nothing on hold has the number {id}")))?;
        if bb_platform::identity(&removal.place) != Some(id_of(&removal)) {
            return Err(Error::Refused(format!("{} is not where it was put", removal.place.display())));
        }
        Ok(removal)
    }

    /// Put something back exactly where it was.
    pub fn restore(&self, id: i64) -> Result<PathBuf> {
        let removal = self.held_one(id)?;
        let path = &removal.what.path;
        self.stay_inside(path)?;
        if path.symlink_metadata().is_ok() {
            return Err(Error::Refused(format!("something else is at {} now. Move it first", path.display())));
        }
        self.store.set_state(id, State::Restoring, None)?;
        stop_at("restoring");
        if let Err(e) = files::move_new(&removal.place, path) {
            self.store.set_state(id, State::Held, None)?;
            return Err(Error::Files(path.clone(), e));
        }
        stop_at("put back");
        self.finish_restore(&removal)?;
        Ok(path.clone())
    }

    fn finish_restore(&self, removal: &Removal) -> Result<()> {
        if let Some(repo) = &removal.what.repo {
            hold::follow(repo, &removal.what.path);
            hold::unlock(repo, &removal.what.path);
        }
        files::remove_empty_parent(&removal.place);
        self.store.set_state(removal.id, State::Restored, None)?;
        Ok(())
    }

    /// Delete something on hold now, without waiting for its time.
    pub fn remove_held(&self, id: i64) -> Result<Outcome> {
        let removal = self.held_one(id)?;
        if self.is_kept(&removal)? {
            return Err(Error::Refused("it is on your Keep list. Restore it, or take it off the list first".into()));
        }
        if removal.what.repo.is_some() && !hold::is_clean(&removal.place) {
            return Err(Error::Refused("it changed while it was on hold. Restore it to see what is new".into()));
        }
        self.delete(&removal)
    }

    /// Everything whose time on hold is over. Something that was put on the Keep list since then
    /// stays on hold until someone restores it.
    pub fn expired(&self) -> Result<Vec<Removal>> {
        let now = bb_store::now();
        let mut over = vec![];
        for removal in self.held()? {
            if removal.what.hold_until.is_some_and(|t| t <= now) && !self.is_kept(&removal)? {
                over.push(removal);
            }
        }
        Ok(over)
    }

    fn is_kept(&self, removal: &Removal) -> Result<bool> {
        let (keeps, what) = (self.store.keeps()?, &removal.what);
        let inside = !matches!(keep::inside(&keeps, &removal.place), Ok(None));
        Ok(inside || keep::covers(&keeps, &what.path, &what.rule, what.repo.as_deref(), None))
    }

    /// Finish or undo what an earlier run left half way. A problem with one thing never stops the
    /// rest, or the program: it stays written down, and the next start tries again.
    fn recover(&self) -> Result<()> {
        for state in [State::Moving, State::Restoring, State::Removing] {
            for removal in self.store.in_state(state)? {
                match self.recover_one(&removal) {
                    Err(Error::Store(e)) => return Err(e.into()),
                    Err(e) => self.store.set_state(removal.id, state, Some(&e.to_string()))?,
                    Ok(()) => {}
                }
            }
        }
        Ok(())
    }

    fn recover_one(&self, removal: &Removal) -> Result<()> {
        let is_at = |path: &Path| bb_platform::identity(path) == Some(id_of(removal));
        let (path, place) = (&removal.what.path, &removal.place);
        // Its disk may not be connected now. Then nothing can be said about it yet.
        if !place.ancestors().nth(2).is_some_and(Path::is_dir) {
            return Ok(());
        }
        match removal.state {
            State::Moving if is_at(place) => {
                self.settle(removal)?;
            }
            // Something else is in its holding place, and could not be moved back at the time. It must
            // not be forgotten there, so this stays written down with where it is.
            State::Moving if place.symlink_metadata().is_ok() => {
                return Err(Error::Refused(format!("another folder was moved to {} by mistake and is still there", place.display())));
            }
            State::Moving => {
                files::remove_empty_parent(place);
                let reason = if is_at(path) { "stopped before it was moved" } else { "stopped, and it is no longer there" };
                self.store.set_state(removal.id, State::Skipped, Some(reason))?;
            }
            State::Restoring if is_at(path) => self.finish_restore(removal)?,
            State::Restoring => self.store.set_state(removal.id, State::Held, None)?,
            // Half deleted, so there is nothing left to put back.
            State::Removing if is_at(place) || place.symlink_metadata().is_err() => {
                self.delete(removal)?;
            }
            _ => {}
        }
        Ok(())
    }

    fn stay_inside(&self, path: &Path) -> Result<()> {
        match &self.only_inside {
            Some(limit) if !path.starts_with(limit) => Err(Error::Refused(format!("is outside {}", limit.display()))),
            _ => Ok(()),
        }
    }
}

fn id_of(removal: &Removal) -> FileId {
    FileId { device: removal.what.device, number: removal.what.number }
}

/// Whether the Keep list covers something a scan found.
pub fn is_item_kept(keeps: &[Kept], item: &Item) -> bool {
    keep::covers(keeps, &item.path, &item.rule, None, item.size.changed)
}

pub fn is_worktree_kept(keeps: &[Kept], tree: &Worktree) -> bool {
    keep::covers(keeps, &tree.path, WORKTREE, Some(&tree.repo), tree.size.changed)
}

fn is_kept(keeps: &[Kept], target: &Target) -> bool {
    match target {
        Target::Item(item) => is_item_kept(keeps, item),
        Target::Worktree(tree) => is_worktree_kept(keeps, tree),
    }
}

/// Tests stop the program dead at each step, to prove that the next start can sort it out.
fn stop_at(step: &str) {
    if cfg!(debug_assertions) && std::env::var("BYEBYTES_STOP_AT").is_ok_and(|s| s == step) {
        std::process::exit(99);
    }
}
