//! The commands that change something, and the ones that look back at it.

use crate::{Paint, ago, bytes, many, short, with_progress};
use bb_engine::{
    Choice, Engine, Outcome, Plan, Planned,
    bb_store::{Keep, Until, now},
    talk::Needs,
};
use bb_rules::{Group, RuleSet};
use bb_scan::{Reason, Scanner, real_path};
use clap::Args;
use std::{
    collections::BTreeMap,
    fmt::Write as _,
    io::{BufRead, IsTerminal, Write},
    path::{Path, PathBuf},
};

pub type Var<'a> = &'a dyn Fn(&str) -> Option<String>;

#[derive(Args)]
pub struct Options {
    /// Clean only inside these folders [default: everywhere, including shared caches]
    folders: Vec<PathBuf>,
    /// Also what your tools can download again, such as node_modules
    #[arg(long)]
    downloads: bool,
    /// Also finished worktrees. They go on hold first
    #[arg(long)]
    worktrees: bool,
    /// Also things that need a look first. They go on hold first
    #[arg(long)]
    look: bool,
    /// Only what this rule finds. Can be repeated. `byebytes rules` lists them
    #[arg(long, value_name = "RULE")]
    only: Vec<String>,
    /// Only in projects that nobody worked on for this many days
    #[arg(long, value_name = "DAYS", default_value_t = 0)]
    unused: u64,
    /// Put everything on hold, so all of it can come back
    #[arg(long)]
    hold: bool,
    /// How long things stay on hold
    #[arg(long, value_name = "DAYS", default_value_t = 7, value_parser = clap::value_parser!(u64).range(1..=365))]
    hold_days: u64,
    /// Show the list and stop
    #[arg(long, conflicts_with = "yes")]
    dry_run: bool,
    /// Do not ask first
    #[arg(long)]
    yes: bool,
    /// Stop when this much is free again.
    #[arg(skip)]
    enough: Option<u64>,
    /// Strip this one project to its source, and remember that.
    #[arg(skip)]
    sleep: Option<PathBuf>,
}

impl Options {
    /// Make room for something, with whatever is safest and oldest.
    pub fn need(size: u64, yes: bool) -> Self {
        Self {
            folders: vec![],
            downloads: true,
            worktrees: false,
            look: false,
            only: vec![],
            unused: 0,
            hold: false,
            hold_days: 7,
            dry_run: false,
            yes,
            enough: Some(size),
            sleep: None,
        }
    }

    fn sleep(project: PathBuf, dry_run: bool, yes: bool) -> Self {
        Self { folders: vec![project.clone()], enough: None, dry_run, sleep: Some(project), ..Self::need(0, yes) }
    }
}

/// Where the history is.
pub fn data(home: &Path, var: Var<'_>) -> PathBuf {
    test(var, "BYEBYTES_DATA").unwrap_or_else(|| bb_engine::data_folder(home, var))
}

/// Tests set these, so that a mistake in one can never reach a real folder.
fn test(var: Var<'_>, name: &str) -> Option<PathBuf> {
    if cfg!(debug_assertions) { var(name).map(PathBuf::from) } else { None }
}

pub fn open(home: &Path, var: Var<'_>) -> Result<Engine, String> {
    // Someone who works on Byebytes must never lose something of their own to an unfinished build.
    // Without a folder of its own, it can only remove things in the system's temporary folder.
    let only_inside = test(var, "BYEBYTES_ONLY_INSIDE").or_else(|| cfg!(debug_assertions).then(std::env::temp_dir));
    let only_inside = only_inside.map(|f| real_path(&f).unwrap_or(f));
    let engine = Engine::open(&data(home, var), home, only_inside).map_err(|e| e.to_string())?;
    bb_engine::meet(engine.store(), &built_in()?).map_err(|e| e.to_string())?;
    Ok(engine)
}

pub fn built_in() -> Result<RuleSet, String> {
    RuleSet::built_in().map_err(|e| format!("the built-in rules are broken: {e}"))
}

/// List the rules, or decide which ones may remove something without a person looking.
pub fn rules(home: &Path, var: Var<'_>, allow: &[String], ask: &[String]) -> Result<String, String> {
    let rules = built_in()?;
    if let Some(bad) = allow.iter().chain(ask).find(|id| !rules.rules().iter().any(|r| r.id == **id)) {
        return Err(format!("there is no rule called {bad}. `byebytes rules` lists them"));
    }
    // Only looking at the list leaves nothing behind.
    let (mut asks, mut waiting) = (vec![], vec![]);
    if !allow.is_empty() || !ask.is_empty() || data(home, var).join("history.db").is_file() {
        let engine = open(home, var)?;
        let store = engine.store();
        let change = || {
            if !allow.is_empty() || !ask.is_empty() {
                let mut settings = store.settings()?;
                settings.ask.retain(|r| !allow.contains(r) && !ask.contains(r));
                settings.ask.extend(ask.iter().cloned());
                store.save_settings(&settings)?;
                store.stop_waiting(&[allow, ask].concat())?;
            }
            Ok((store.settings()?.ask, store.waiting()?))
        };
        (asks, waiting) = change().map_err(|e: bb_engine::bb_store::Error| e.to_string())?;
    }
    let mut out = String::new();
    for group in [Group::Rebuild, Group::Download, Group::Look, Group::Report] {
        let _ = writeln!(out, "{}", crate::heading(group));
        for rule in rules.rules().iter().filter(|r| r.group == group) {
            let note = match (waiting.contains(&rule.id), asks.contains(&rule.id)) {
                (true, _) => "  (new or changed, so it waits for you)",
                (_, true) => "  (only when you choose it)",
                _ => "",
            };
            let _ = writeln!(out, "  {:<24} {}{note}", rule.id, rule.name);
        }
        out.push('\n');
    }
    if !waiting.is_empty() {
        let _ = writeln!(out, "Allow one with: byebytes rules --allow {}", waiting.first().map_or("", String::as_str));
    }
    Ok(out)
}

/// Ask a person. Without one, the answer is no.
fn agreed(question: &str) -> bool {
    if !std::io::stdin().is_terminal() || !std::io::stderr().is_terminal() {
        return false;
    }
    let _ = write!(std::io::stderr(), "{question} [y/N] ");
    let mut answer = String::new();
    std::io::stdin().lock().read_line(&mut answer).is_ok() && matches!(answer.trim().to_lowercase().as_str(), "y" | "yes")
}

pub fn clean(scanner: &Scanner<'_>, home: &Path, var: Var<'_>, options: Options) -> Result<String, String> {
    let inside = options.folders.iter().map(|f| real_path(f).filter(|f| f.is_dir()).ok_or_else(|| format!("{} is not a folder", f.display())));
    let inside = inside.collect::<Result<Vec<_>, _>>()?;
    if let Some(bad) = options.only.iter().find(|r| *r != bb_engine::WORKTREE && scanner.group_of(r).is_none()) {
        return Err(format!("there is no rule called {bad}. `byebytes rules` lists them"));
    }
    // Naming a rule is enough to choose it.
    let names = |group| options.only.iter().any(|r| scanner.group_of(r) == Some(group));
    let choice = Choice {
        downloads: options.downloads || names(Group::Download),
        look: options.look || names(Group::Look),
        worktrees: options.worktrees || options.only.iter().any(|r| r == bb_engine::WORKTREE),
        rules: options.only,
        unused_days: options.unused,
        hold_all: options.hold,
        enough: options.enough,
        hold_days: options.hold_days,
        inside: inside.clone(),
        ..Choice::default()
    };
    let mut engine = open(home, var)?;
    // Nobody looks at the list first, so what waits for a person stays out, unless it was named.
    let waits = options.yes && choice.rules.is_empty() && options.sleep.is_none();
    let not_rules = if waits { engine.store().settings().map_err(|e| e.to_string())?.ask } else { vec![] };
    let choice = Choice { not_rules, ..choice };
    let paint = Paint::for_terminal();
    let mut out = String::new();
    let expired = if options.dry_run { vec![] } else { engine.expired().map_err(|e| e.to_string())? };
    let mut freed = 0;
    for old in expired {
        match engine.remove_held(old.id) {
            Ok(Outcome::Removed { frees }) => freed += frees,
            Ok(Outcome::Unfinished { reason } | Outcome::Skipped { reason }) => {
                let _ = writeln!(out, "{} was on hold and {reason}", short(&old.what.path, home));
            }
            Ok(Outcome::Held { .. }) => {}
            Err(e) => {
                let _ = writeln!(out, "{} stays on hold: {e}", short(&old.what.path, home));
            }
        }
    }
    if freed > 0 {
        let _ = writeln!(out, "Freed {} from things whose time on hold was over.\n", bytes(freed));
    }

    let roots = if inside.is_empty() { vec![home.to_owned()] } else { inside };
    let report = match &options.sleep {
        Some(project) => scanner.project(project).ok_or("could not look at it")?,
        None => with_progress(|progress| scanner.scan(&roots, progress)),
    };
    let plan = engine.plan(&report, &choice, scanner).map_err(|e| e.to_string())?;
    let list = describe(&plan, home, paint);
    let left_out: std::collections::BTreeSet<&str> = report.items.iter().filter(|i| choice.not_rules.contains(&i.rule)).map(|i| i.rule.as_str()).collect();
    if !left_out.is_empty() {
        let names = left_out.into_iter().collect::<Vec<_>>().join(", ");
        let _ = writeln!(out, "Left out, because they wait for you: {names}. `byebytes rules` says more.\n");
    }
    if plan.entries.is_empty() {
        return Ok(out + &list + "Nothing to clean here.\n");
    }
    if let Some(enough) = options.enough {
        let found: u64 = plan.entries.iter().map(|e| e.target.size().frees).sum();
        if found < enough {
            let _ = writeln!(out, "Only {} can go without losing anything. `byebytes scan` shows what else there is.\n", bytes(found));
        }
    }
    if options.dry_run {
        return Ok(out + &list + "Nothing was changed.\n");
    }
    if !options.yes {
        // Show the list before the question, not after it.
        print!("{out}{list}");
        out.clear();
        let _ = std::io::stdout().flush();
        if !agreed(&question(&plan)) {
            return Ok("Nothing was changed. To clean without a question, add --yes.\n".into());
        }
    } else {
        out += &list;
    }

    let (mut removed, mut held, mut until, mut left) = (0, 0, None, vec![]);
    let cleanup = engine
        .run(&plan, scanner, |entry, outcome| match outcome {
            Outcome::Removed { frees } => removed += frees,
            Outcome::Held { frees, until: end, .. } => {
                held += frees;
                until = Some(*end);
            }
            Outcome::Skipped { reason } => left.push(format!("Left {}: it {reason}", short(entry.target.path(), home))),
            Outcome::Unfinished { reason } => {
                left.push(format!("{} was moved out but not fully deleted: it {reason}. The next cleanup tries again", short(entry.target.path(), home)));
            }
        })
        .map_err(|e| format!("stopped: {e}. Run `byebytes clean` again to pick up where it stopped"))?;
    for line in &left {
        let _ = writeln!(out, "{line}");
    }
    if removed > 0 || held == 0 {
        let _ = writeln!(out, "Freed {}.", bytes(removed));
    }
    if let Some(project) = options.sleep.filter(|_| removed > 0) {
        engine.store().put_to_sleep(&project, cleanup).map_err(|e| e.to_string())?;
        let name = short(&project, home);
        let _ = writeln!(out, "{name} is asleep. `byebytes wake {name}` brings it back.");
    }
    if let Some(end) = until {
        let _ = writeln!(out, "Put {} on hold until {}. Until then, `byebytes held` lists it and `byebytes restore` puts it back.", bytes(held), date(end));
    }
    Ok(out)
}

/// Strip a project to its source, or list the ones that are.
pub fn sleep(scanner: &Scanner<'_>, home: &Path, var: Var<'_>, folder: Option<&Path>, dry_run: bool, yes: bool) -> Result<String, String> {
    let Some(folder) = folder else {
        let all = open(home, var)?.store().asleep().map_err(|e| e.to_string())?;
        if all.is_empty() {
            return Ok("No project is asleep.\n".into());
        }
        return Ok(all.iter().map(|a| format!("{:>9}  {}  since {}\n", bytes(a.freed), short(&a.project, home), date(a.since))).collect());
    };
    let path = project(home, folder)?;
    clean(scanner, home, var, Options::sleep(path, dry_run, yes))
}

/// Only a real project can sleep, and never the home folder, even when it is a Git repo itself.
fn project(home: &Path, folder: &Path) -> Result<PathBuf, String> {
    let path = real_path(folder).filter(|f| f.is_dir()).ok_or_else(|| format!("{} is not a folder", folder.display()))?;
    let home = real_path(home).unwrap_or_else(|| home.to_owned());
    if home.starts_with(&path) || !path.ancestors().take_while(|a| *a != home).any(|a| a.join(".git").exists()) {
        return Err(format!("{} is not a project in a Git repo", short(&path, &home)));
    }
    Ok(path)
}

/// What it takes to wake a project, and whether someone allowed it before.
pub fn needs(engine: &Engine, scanner: &Scanner<'_>, project: &Path) -> Result<Needs, String> {
    let needs = engine.steps(project, scanner).map_err(|e| e.to_string())?;
    let commands = needs.commands();
    let agreed = engine.store().is_agreed(project, &commands).map_err(|e| e.to_string())?;
    Ok(Needs { steps: needs.steps.into_iter().map(|s| (s.text, s.folder)).collect(), commands, agreed })
}

/// Download again what a project needs, with its own package manager.
pub fn wake(scanner: &Scanner<'_>, home: &Path, var: Var<'_>, folder: &Path, yes: bool) -> Result<String, String> {
    let path = project(home, folder)?;
    let name = short(&path, home);
    let engine = open(home, var)?;
    let store = engine.store();
    let needs = engine.steps(&path, scanner).map_err(|e| e.to_string())?;
    let mut out = String::new();
    for gone in &needs.unknown {
        let _ = writeln!(out, "Nothing says how to bring back {}.", short(gone, home));
    }
    if needs.steps.is_empty() {
        store.woke(&path).map_err(|e| e.to_string())?;
        return Ok(out + &format!("{name} needs no downloads. Your next build makes the rest.\n"));
    }
    let commands = needs.commands();
    if !yes && !store.is_agreed(&path, &commands).map_err(|e| e.to_string())? {
        println!("{name} comes back with:\n");
        for step in &needs.steps {
            println!("  {}  in {}", step.text, short(&step.folder, home));
        }
        println!("\nThese also run the project's own scripts, which can do anything you can. Byebytes asks only once, unless they change.\n");
        if !agreed(&format!("Run {}?", many(needs.steps.len(), "command"))) {
            return Ok("Nothing was changed. To run them without a question, add --yes.\n".into());
        }
    }
    store.agree(&path, &commands).map_err(|e| e.to_string())?;
    // An install can take long, and a cleanup elsewhere must not wait for it.
    drop(engine);
    for step in &needs.steps {
        let place = short(&step.folder, home);
        eprintln!("Running {} in {place}", step.text);
        let status =
            bb_engine::wake::command(step, home).map_err(|e| format!("{name} {e}"))?.status().map_err(|e| format!("{} did not start: {e}", step.text))?;
        if !status.success() {
            return Err(format!("{} did not work, so {name} is not complete. Fix it, then run `byebytes wake {name}` again", step.text));
        }
    }
    open(home, var)?.store().woke(&path).map_err(|e| e.to_string())?;
    Ok(out + &format!("{name} is awake. Your next build makes the rest.\n"))
}

/// Someone is done with a worktree. If it holds no work, remove its build files and put the rest on
/// hold. Nobody is asked, because calling this is the answer.
pub fn worktree_done(scanner: &Scanner<'_>, home: &Path, var: Var<'_>, folder: &Path, dry_run: bool) -> Result<String, String> {
    let path = real_path(folder).filter(|f| f.is_dir()).ok_or_else(|| format!("{} is not a folder", folder.display()))?;
    let name = short(&path, home);
    let report = scanner.worktree(&path).ok_or_else(|| format!("{name} is not a worktree that `git worktree add` made, so it was left alone"))?;
    let tree = report.worktrees.first().ok_or("could not look at it")?;
    if !tree.finished {
        let mut why = tree.reasons.iter().map(|r| r.text()).collect::<Vec<_>>().join(", and ");
        if !tree.examples.is_empty() {
            let _ = write!(why, ": {}", tree.examples.join(", "));
        }
        if tree.reasons.contains(&Reason::InUse) {
            why += ". Leave the folder first, and run this from somewhere else";
        }
        return Err(format!("{name} was left alone. It {why}"));
    }
    if dry_run {
        return Ok(format!("{name} is finished. Nothing in it would be lost. Nothing was changed.\n"));
    }
    let mut engine = open(home, var)?;
    let choice = Choice { worktrees: true, done: true, ..Choice::default() };
    let plan = engine.plan(&report, &choice, scanner).map_err(|e| e.to_string())?;
    if plan.kept.contains(&path) {
        return Err(format!("{name} was left alone. It is on your Keep list"));
    }
    let (mut freed, mut held, mut problem) = (0, None, None);
    engine
        .run(&plan, scanner, |entry, outcome| match outcome {
            Outcome::Removed { frees } => freed += frees,
            Outcome::Held { id, frees, until } => held = Some((*id, *frees, *until)),
            // Build files that had to stay go on hold with everything else.
            Outcome::Skipped { reason } | Outcome::Unfinished { reason } if entry.target.path() == path => problem = Some(reason.clone()),
            Outcome::Skipped { .. } | Outcome::Unfinished { .. } => {}
        })
        .map_err(|e| e.to_string())?;
    let removed = if freed > 0 { format!("Freed {} of build files in it.\n", bytes(freed)) } else { String::new() };
    let Some((id, frees, until)) = held else {
        return Err(format!("{name} was left alone. It {}\n{removed}", problem.unwrap_or_else(|| "could not be checked again".into())));
    };
    Ok(format!("{removed}Put {name} on hold until {}, {}. `byebytes restore {id}` puts it back.\n", date(until), bytes(frees)))
}

fn question(plan: &Plan) -> String {
    let held = plan.entries.iter().filter(|e| e.hold).count();
    match (plan.entries.len() - held, held) {
        (0, h) => format!("Put {} on hold?", many(h, "folder")),
        (r, 0) => format!("Delete {}?", many(r, "folder")),
        (r, h) => format!("Delete {} and put {} on hold?", many(r, "folder"), many(h, "folder")),
    }
}

fn describe(plan: &Plan, home: &Path, paint: Paint) -> String {
    let mut out = String::new();
    for (hold, title, group) in [(false, "Will be deleted", Group::Rebuild), (true, "Will go on hold, and can come back", Group::Look)] {
        let mut kinds: BTreeMap<&str, Vec<&Planned>> = BTreeMap::new();
        for entry in plan.entries.iter().filter(|e| e.hold == hold) {
            kinds.entry(entry.target.name()).or_default().push(entry);
        }
        if kinds.is_empty() {
            continue;
        }
        let size = |all: &[&Planned]| all.iter().map(|e| e.target.size().frees).sum::<u64>();
        let _ = writeln!(out, "{}", paint.title(kinds.values().map(|k| size(k)).sum(), group, title));
        let mut kinds: Vec<_> = kinds.into_iter().collect();
        kinds.sort_by_key(|(_, all)| std::cmp::Reverse(size(all)));
        for (name, entries) in kinds {
            let _ = writeln!(out, "\n{:>9}  {name}", bytes(size(&entries)));
            // Every folder, because this is what is about to happen.
            for e in entries {
                let _ =
                    writeln!(out, "{:>9}    {}  {}", bytes(e.target.size().frees), short(e.target.path(), home), paint.quiet(&ago(e.target.size().changed)));
            }
        }
        out.push('\n');
    }
    if !plan.kept.is_empty() {
        let _ = writeln!(out, "Left out {} on your Keep list.\n", many(plan.kept.len(), "folder"));
    }
    if !plan.tool_only.is_empty() {
        let _ = writeln!(out, "Left out {} that only Xcode or Android Studio can remove safely.\n", many(plan.tool_only.len(), "simulator or emulator folder"));
    }
    out
}

pub fn held(home: &Path, var: Var<'_>) -> Result<String, String> {
    let all = open(home, var)?.held().map_err(|e| e.to_string())?;
    if all.is_empty() {
        return Ok("Nothing is on hold.\n".into());
    }
    let mut out = String::new();
    for r in &all {
        let end = r.what.hold_until.map(date).unwrap_or_default();
        let _ = writeln!(out, "{:>5}  {:>9}  {}  until {end}", r.id, bytes(r.what.frees), short(&r.what.path, home));
    }
    let _ = writeln!(out, "\n{} still on your disk. The first cleanup after each date deletes it.", bytes(all.iter().map(|r| r.what.frees).sum()));
    Ok(out)
}

pub fn restore(home: &Path, var: Var<'_>, number: i64) -> Result<String, String> {
    let path = open(home, var)?.restore(number).map_err(|e| e.to_string())?;
    Ok(format!("{} is back.\n", short(&path, home)))
}

pub fn drop_held(home: &Path, var: Var<'_>, number: i64, yes: bool) -> Result<String, String> {
    let engine = open(home, var)?;
    let all = engine.held().map_err(|e| e.to_string())?;
    let found = all.iter().find(|r| r.id == number).ok_or_else(|| format!("nothing on hold has the number {number}"))?;
    let name = short(&found.what.path, home);
    if !yes && !agreed(&format!("Delete {name}? It cannot come back.")) {
        return Ok("Nothing was changed. To delete it without a question, add --yes.\n".into());
    }
    match engine.remove_held(number).map_err(|e| e.to_string())? {
        Outcome::Removed { frees } => Ok(format!("Deleted {name} and freed {}.\n", bytes(frees))),
        Outcome::Unfinished { reason } | Outcome::Skipped { reason } => Err(format!("{name} {reason}")),
        Outcome::Held { .. } => Err(format!("{name} is still on hold")),
    }
}

const DAY: u64 = 24 * 60 * 60;

pub fn keep(rules: &RuleSet, home: &Path, var: Var<'_>, what: Option<&str>, days: Option<u64>, stop: bool) -> Result<String, String> {
    let engine = open(home, var)?;
    let store = engine.store();
    let show = |k: &Keep| match k {
        Keep::Path(p) => short(p, home),
        Keep::Rule(r) => format!("everything the rule {r} finds"),
        Keep::Pattern(p) => format!("everything that matches {p}"),
    };
    let end = |until: Until| match until {
        Until::Forever => String::new(),
        Until::NextBuild => ", until it is built again".into(),
        Until::Time(t) => format!(", for {} more days", t.saturating_sub(now()).div_ceil(DAY)),
    };
    let Some(what) = what else {
        let all = store.keeps().map_err(|e| e.to_string())?;
        let lines: String = all.iter().map(|k| format!("{}{}\n", show(&k.keep), end(k.until))).collect();
        return Ok(if all.is_empty() { "Nothing is on your Keep list.\n".into() } else { lines });
    };
    let is_rule = what == bb_engine::WORKTREE || rules.rules().iter().any(|r| r.id == what);
    let keep = if is_rule {
        Keep::Rule(what.into())
    } else if what.contains('*') {
        bb_engine::keep::read(what, home).ok_or_else(|| format!("{what} would keep everything"))?
    } else {
        // A folder that is gone can still be taken off the list.
        let path = real_path(Path::new(what)).or_else(|| stop.then(|| std::path::absolute(what).ok()).flatten());
        Keep::Path(path.ok_or_else(|| format!("{what} is not a folder or the name of a rule"))?)
    };
    let changed = if stop { store.stop_keeping(&keep) } else { store.keep(&keep, days.map_or(Until::Forever, |d| Until::Time(now() + d * DAY))) }
        .map_err(|e| e.to_string())?;
    Ok(match (stop, changed) {
        (false, true) => match days {
            Some(days) => format!("Byebytes will not remove {} in the next {days} days.\n", show(&keep)),
            None => format!("Byebytes will never remove {}.\n", show(&keep)),
        },
        (false, false) => format!("{} was already on your Keep list.\n", show(&keep)),
        (true, true) => format!("{} is no longer on your Keep list.\n", show(&keep)),
        (true, false) => return Err(format!("{} is not on your Keep list", show(&keep))),
    })
}

pub fn history(home: &Path, var: Var<'_>) -> Result<String, String> {
    use bb_engine::bb_store::State;
    let engine = open(home, var)?;
    let all = engine.store().history(50).map_err(|e| e.to_string())?;
    if all.is_empty() {
        return Ok("Nothing has been removed yet.\n".into());
    }
    let mut out = String::new();
    for r in &all {
        let what = match r.state {
            State::Removed => "deleted",
            State::Held => "on hold",
            State::Restored => "put back",
            _ => "not finished",
        };
        let _ = writeln!(out, "{}  {:>9}  {what:<12}  {}", date(r.changed), bytes(r.what.frees), short(&r.what.path, home));
    }
    let totals = engine.store().totals().map_err(|e| e.to_string())?;
    let _ = writeln!(out, "\nFreed {} so far, in {}.", bytes(totals.freed), many(totals.cleanups as usize, "cleanup"));
    Ok(out)
}

/// A day such as `5 Jan 2027`, by the clock in Greenwich.
fn date(seconds: u64) -> String {
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    // Howard Hinnant's civil_from_days, for dates after 1970.
    let days = seconds / 86400 + 719_468;
    let era = days / 146_097;
    let of_era = days % 146_097;
    let year = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year + year / 4 - year / 100);
    let shifted = (5 * of_year + 2) / 153;
    let day = of_year - (153 * shifted + 2) / 5 + 1;
    let month = if shifted < 10 { shifted + 3 } else { shifted - 9 };
    let year = year + era * 400 + u64::from(month <= 2);
    format!("{day:>2} {} {year}", MONTHS.get(month as usize - 1).copied().unwrap_or_default())
}

#[cfg(test)]
mod tests {
    #[test]
    fn dates_are_right() {
        for (seconds, want) in
            [(0, " 1 Jan 1970"), (951_782_400, "29 Feb 2000"), (1_709_251_200, " 1 Mar 2024"), (1_798_675_199, "30 Dec 2026"), (1_798_761_600, " 1 Jan 2027")]
        {
            assert_eq!(super::date(seconds), want);
        }
    }
}
