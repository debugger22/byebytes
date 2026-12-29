//! Schedules, what grew, and the work that the background agent asks for.

use crate::{
    bytes,
    clean::{Var, data, open},
    short, with_progress,
};
use bb_engine::{
    Choice, Engine, Outcome,
    bb_store::{Every, Found, Settings, Store, now},
    talk::{Line, Ticked},
};
use bb_scan::{Progress, Report, Scanner, real_path};
use clap::{Args, Subcommand, ValueEnum};
use std::{
    collections::{BTreeMap, HashMap},
    fmt::Write as _,
    io::{BufRead as _, BufReader, Write as _},
    path::{Path, PathBuf},
    process::Stdio,
    sync::atomic::{AtomicBool, Ordering::Relaxed},
    time::Duration,
};

const DAY: u64 = 24 * 60 * 60;

/// Read a size such as `40G`, `1.5 TB` or `500M`.
pub fn size(text: &str) -> Result<u64, String> {
    let text = text.trim().to_uppercase();
    let digits = text.find(|c: char| !c.is_ascii_digit() && c != '.').unwrap_or(text.len());
    let (number, unit) = text.split_at(digits);
    let times = match unit.trim().trim_end_matches('B') {
        "K" => 1e3,
        "M" => 1e6,
        "G" => 1e9,
        "T" => 1e12,
        _ => return Err("write a size such as 40G or 500M".into()),
    };
    number.parse::<f64>().ok().map(|n| (n * times) as u64).filter(|n| *n > 0).ok_or_else(|| "write a size such as 40G or 500M".into())
}

#[derive(Clone, Copy, ValueEnum)]
pub enum When {
    /// Only by hand
    Off,
    Daily,
    /// On Sundays
    Weekly,
    /// On the last Sunday
    Monthly,
}

#[derive(Args)]
pub struct Schedule {
    #[arg(value_enum)]
    when: Option<When>,
    /// The hour it is due, from 0 to 23
    #[arg(long, value_parser = clap::value_parser!(u8).range(0..24))]
    hour: Option<u8>,
    /// Also remove what your tools can download again
    #[arg(long, value_name = "YES|NO", value_parser = yes_or_no)]
    downloads: Option<bool>,
    /// Skip projects that someone worked on in the last days
    #[arg(long, value_name = "DAYS")]
    unused: Option<u64>,
    /// Clean the safest things whenever less than this is free, such as 40G, or `off`
    #[arg(long, value_name = "SIZE", value_parser = size_or_off)]
    keep_free: Option<Limit>,
}

#[derive(Clone, Copy)]
struct Limit(Option<u64>);

pub fn yes_or_no(text: &str) -> Result<bool, String> {
    match text {
        "yes" => Ok(true),
        "no" => Ok(false),
        _ => Err("write yes or no".into()),
    }
}

fn size_or_off(text: &str) -> Result<Limit, String> {
    if text == "off" { Ok(Limit(None)) } else { size(text).map(|s| Limit(Some(s))) }
}

pub fn schedule(home: &Path, var: Var<'_>, change: &Schedule) -> Result<String, String> {
    let engine = open(home, var)?;
    let store = engine.store();
    let before = store.settings().map_err(|e| e.to_string())?;
    let mut s = before.clone();
    if let Some(when) = change.when {
        s.clean = match when {
            When::Off => Every::Off,
            When::Daily => Every::Day,
            When::Weekly => Every::Week,
            When::Monthly => Every::Month,
        };
    }
    s.hour = change.hour.unwrap_or(s.hour);
    s.downloads = change.downloads.unwrap_or(s.downloads);
    s.unused_days = change.unused.unwrap_or(s.unused_days);
    s.keep_free = change.keep_free.map_or(s.keep_free, |l| l.0);
    if s != before {
        store.save_settings(&s).map_err(|e| e.to_string())?;
        store.set_mark("settings", now()).map_err(|e| e.to_string())?;
    }
    let mut out = String::new();
    let hour = s.hour;
    let _ = match s.clean {
        Every::Off => writeln!(out, "Byebytes cleans only when you ask."),
        Every::Day => writeln!(out, "Cleans every day after {hour:02}:00, once the computer is plugged in and idle."),
        Every::Week => writeln!(out, "Cleans on Sundays after {hour:02}:00, once the computer is plugged in and idle."),
        Every::Month => writeln!(out, "Cleans on the last Sunday of the month after {hour:02}:00, once the computer is plugged in and idle."),
    };
    if let Some(goal) = s.keep_free {
        let _ = writeln!(out, "Cleans the safest things whenever less than {} is free.", bytes(goal));
    }
    if s.clean != Every::Off {
        let what = if s.downloads { "build files and downloads" } else { "build files" };
        let _ = writeln!(out, "It takes {what} from projects nobody worked on for {} days. Never worktrees, simulators or AI models.", s.unused_days);
    }
    if (s.clean != Every::Off || s.keep_free.is_some()) && !crate::startup::is_on(home) {
        out.push_str("This needs the background agent. Turn it on with: byebytes agent on\n");
    }
    Ok(out)
}

pub fn grew(home: &Path, var: Var<'_>, days: u64) -> Result<String, String> {
    let engine = open(home, var)?;
    let store = engine.store();
    let text = |e: bb_engine::bb_store::Error| e.to_string();
    let (last, before) = (store.last_scan().map_err(text)?, store.scan_before(now().saturating_sub(days * DAY)).map_err(text)?);
    let (Some(last), Some(before)) = (last, before) else {
        return Ok("There is nothing to compare yet. The background agent looks every hour: byebytes agent on\n".into());
    };
    if last.id == before.id {
        return Ok("There is only one scan so far, so there is nothing to compare it with yet.\n".into());
    }
    let changes = compare(&store.found(before.id).map_err(text)?, &store.found(last.id).map_err(text)?);
    let mut out = String::new();
    let hours = (last.time - before.time) / 3600;
    let since = if hours < 48 { format!("the last {hours} hours") } else { format!("the last {} days", hours / 24) };
    let grown: u64 = changes.iter().map(|c| c.1).sum();
    match (before.free, last.free) {
        (Some(a), Some(b)) if a > b => {
            let _ = writeln!(out, "You lost {} in {since}. {} of it is in things Byebytes knows.\n", bytes(a - b), bytes(grown.min(a - b)));
        }
        _ => {
            let _ = writeln!(out, "In {since}, things Byebytes knows grew by {}.\n", bytes(grown));
        }
    }
    for (path, more, name) in changes.iter().take(15) {
        let _ = writeln!(out, "{:>9}  {}  {name}", format!("+{}", bytes(*more)), short(path, home));
    }
    Ok(out)
}

/// What takes more than before, largest first.
fn compare(before: &[Found], after: &[Found]) -> Vec<(PathBuf, u64, String)> {
    let old: HashMap<&Path, u64> = before.iter().map(|f| (f.path.as_path(), f.used)).collect();
    let mut all: Vec<_> = after
        .iter()
        .map(|f| (f.path.clone(), f.used.saturating_sub(old.get(f.path.as_path()).copied().unwrap_or(0)), f.name.clone()))
        .filter(|(_, more, _)| *more >= 1_000_000)
        .collect();
    all.sort_by_key(|(path, more, _)| (std::cmp::Reverse(*more), path.clone()));
    all
}

#[derive(Subcommand)]
pub enum Work {
    /// Scan everything and remember it
    Scan,
    /// The scheduled cleanup
    Clean,
    /// Clean the safest things until the goal is met
    MakeRoom,
    /// Delete what was on hold long enough
    EndHolds,
    /// Clean exactly what one notification offered
    Offer { alert: i64 },
    /// Scan for the window: says how far it is, then prints the whole report
    Look,
    /// Clean exactly what is ticked in the window. Reads the list from standard input
    Chosen {
        /// Remember that this project is asleep now
        #[arg(long)]
        sleep: Option<PathBuf>,
    },
    /// See whether a newer version is out
    Update,
    /// Say what it takes to wake a project
    Needs { project: PathBuf },
    /// Wake a project. Reads the commands that a person allowed from standard input
    Wake { project: PathBuf },
}

/// Wait a little when a person is cleaning at the same moment.
fn open_soon(home: &Path, var: Var<'_>) -> Result<Engine, String> {
    for _ in 0..30 {
        match open(home, var) {
            Err(e) if e == bb_engine::Error::Busy.to_string() => std::thread::sleep(Duration::from_secs(1)),
            other => return other,
        }
    }
    open(home, var)
}

/// Prints one line of JSON for the agent.
pub fn work(scanner: &Scanner<'_>, home: &Path, var: Var<'_>, work: &Work) -> Result<String, String> {
    // Nobody waits for this, except after a click.
    if !matches!(work, Work::Offer { .. } | Work::Look | Work::Chosen { .. } | Work::Needs { .. } | Work::Wake { .. }) {
        bb_platform::go_background();
    }
    let text = |e: bb_engine::bb_store::Error| e.to_string();
    let store = {
        let folder = data(home, var);
        std::fs::create_dir_all(&folder).map_err(|e| format!("{}: {e}", folder.display()))?;
        Store::open(&folder.join("history.db")).map_err(text)?
    };
    bb_engine::meet(&store, &crate::clean::built_in()?).map_err(text)?;
    let settings = store.settings().map_err(text)?;
    let free = bb_platform::free_space(home).map_or(0, |(free, _)| free);
    let choice = match work {
        Work::Scan => {
            let report = scan(scanner, home, &settings);
            let mut engine = open_soon(home, var)?;
            let sure = remember(&mut engine, scanner, home, &report)?;
            return Ok(format!("{{\"sure\":{sure}}}\n"));
        }
        Work::Look => {
            let report = scan_aloud(scanner, home, &settings);
            let mut engine = open_soon(home, var)?;
            remember(&mut engine, scanner, home, &report)?;
            return serde_json::to_string(&Line::Report(Box::new(report))).map(|t| t + "\n").map_err(|e| e.to_string());
        }
        Work::Chosen { sleep } => {
            drop(store);
            return chosen(scanner, home, var, sleep.as_deref());
        }
        Work::Update => {
            let newer = crate::updates::look(&store)?;
            return Ok(format!("{{\"newer\":{}}}\n", newer.map_or_else(|| "null".into(), |v| format!("\"{v}\""))));
        }
        Work::Needs { project } => {
            drop(store);
            let needs = crate::clean::needs(&open_soon(home, var)?, scanner, project)?;
            return serde_json::to_string(&needs).map(|t| t + "\n").map_err(|e| e.to_string());
        }
        Work::Wake { project } => {
            drop(store);
            return wake(scanner, home, var, project);
        }
        Work::EndHolds => {
            let engine = open_soon(home, var)?;
            let (mut freed, mut left) = (0, 0);
            for old in engine.expired().map_err(|e| e.to_string())? {
                match engine.remove_held(old.id) {
                    Ok(Outcome::Removed { frees }) => freed += frees,
                    _ => left += 1,
                }
            }
            return Ok(format!("{{\"freed\":{freed},\"left\":{left}}}\n"));
        }
        Work::Clean => Choice { downloads: settings.downloads, unused_days: settings.unused_days, not_rules: settings.ask.clone(), ..Choice::default() },
        Work::MakeRoom => {
            let missing = settings.keep_free.unwrap_or(0).saturating_sub(free);
            Choice { sure: true, enough: Some(missing), not_rules: settings.ask.clone(), ..Choice::default() }
        }
        Work::Offer { alert } => {
            let known = store.alerts(now().saturating_sub(DAY)).map_err(text)?;
            if !known.iter().any(|a| a.id == *alert) {
                return Err("this offer is more than a day old".into());
            }
            let only = store.offer(*alert).map_err(text)?.into_iter().collect();
            Choice { sure: true, only: Some(only), not_rules: settings.ask.clone(), ..Choice::default() }
        }
    };
    drop(store);
    let report = scan(scanner, home, &settings);
    let mut engine = open_soon(home, var)?;
    let plan = engine.plan(&report, &choice, scanner).map_err(|e| e.to_string())?;
    let (mut freed, mut left) = (0, 0);
    let run = engine.run(&plan, scanner, |_, outcome| match outcome {
        Outcome::Removed { frees } => freed += frees,
        _ => left += 1,
    });
    run.map_err(|e| e.to_string())?;
    Ok(format!("{{\"freed\":{freed},\"left\":{left}}}\n"))
}

fn say(line: &Line) {
    if let Ok(text) = serde_json::to_string(line) {
        // The window may be gone by now. The work goes on.
        let _ = writeln!(std::io::stdout(), "{text}");
    }
}

/// There is no new scan, because every item is checked again by itself right before it goes.
fn chosen(scanner: &Scanner<'_>, home: &Path, var: Var<'_>, sleep: Option<&Path>) -> Result<String, String> {
    let ticked: Ticked = serde_json::from_reader(std::io::stdin().lock()).map_err(|e| e.to_string())?;
    let report = Report { items: ticked.items, worktrees: ticked.worktrees, ..Report::default() };
    let mut engine = open_soon(home, var)?;
    let choice = Choice { downloads: true, look: true, worktrees: true, ..Choice::default() };
    let plan = engine.plan(&report, &choice, scanner).map_err(|e| e.to_string())?;
    for path in plan.kept.iter().chain(&plan.tool_only) {
        say(&Line::Left { path: path.clone(), reason: "is kept, or only its own tool can remove it".into() });
    }
    let mut removed = false;
    let run = engine.run(&plan, scanner, |entry, outcome| {
        removed |= matches!(outcome, Outcome::Removed { .. });
        let path = entry.target.path().to_owned();
        say(&match outcome {
            Outcome::Removed { frees } => Line::Removed { path, frees: *frees },
            Outcome::Held { frees, .. } => Line::Held { path, frees: *frees },
            Outcome::Skipped { reason } | Outcome::Unfinished { reason } => Line::Left { path, reason: reason.clone() },
        });
    });
    let cleanup = run.map_err(|e| e.to_string())?;
    if let Some(project) = sleep.filter(|_| removed) {
        engine.store().put_to_sleep(project, cleanup).map_err(|e| e.to_string())?;
    }
    Ok(String::new())
}

/// Nobody can answer a question here, so it only runs what a person has already seen.
fn wake(scanner: &Scanner<'_>, home: &Path, var: Var<'_>, project: &Path) -> Result<String, String> {
    let allowed = std::io::read_to_string(std::io::stdin().lock()).map_err(|e| e.to_string())?;
    let engine = open_soon(home, var)?;
    let needs = crate::clean::needs(&engine, scanner, project)?;
    if needs.commands != allowed {
        return Err("what this project needs has changed. Look at the commands again".into());
    }
    engine.store().agree(project, &allowed).map_err(|e| e.to_string())?;
    // An install can take long, and a cleanup elsewhere must not wait for it.
    drop(engine);
    for (text, folder) in needs.steps {
        say(&Line::Says(text.clone()));
        let step = bb_engine::wake::Step { folder, text };
        let mut command = bb_engine::wake::command(&step, home).map_err(|e| format!("{} {e}", short(project, home)))?;
        let started = command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn();
        let mut child = started.map_err(|e| format!("{} did not start: {e}", step.text))?;
        let (out, complaints) = (child.stdout.take(), child.stderr.take());
        let complaints = std::thread::scope(|s| {
            s.spawn(|| out.map(pass_on));
            s.spawn(|| complaints.map(pass_on).unwrap_or_default()).join().unwrap_or_default()
        });
        if !child.wait().map_err(|e| e.to_string())?.success() {
            let is_error = |l: &&String| l.to_lowercase().contains("err");
            let why = complaints.iter().find(is_error).or(complaints.last()).map(|l| format!(": {l}")).unwrap_or_default();
            return Err(format!("{} did not work{why}", step.text));
        }
    }
    open_soon(home, var)?.store().woke(project).map_err(|e| e.to_string())?;
    Ok(String::new())
}

/// Tell the window every line, and return the last ones.
fn pass_on(from: impl std::io::Read) -> Vec<String> {
    let mut last = std::collections::VecDeque::new();
    for line in BufReader::new(from).split(b'\n').map_while(Result::ok) {
        let line = String::from_utf8_lossy(&line).trim().to_owned();
        if !line.is_empty() {
            say(&Line::Says(line.clone()));
            last.push_back(line);
            if last.len() > 200 {
                last.pop_front();
            }
        }
    }
    last.into()
}

fn folders(home: &Path, settings: &Settings) -> Vec<PathBuf> {
    let chosen: Vec<PathBuf> = settings.folders.iter().filter_map(|f| real_path(f)).filter(|f| f.is_dir()).collect();
    if chosen.is_empty() { vec![home.to_owned()] } else { chosen }
}

fn scan_aloud(scanner: &Scanner<'_>, home: &Path, settings: &Settings) -> Report {
    let progress = Progress::default();
    let done = AtomicBool::new(false);
    std::thread::scope(|s| {
        s.spawn(|| {
            while !done.load(Relaxed) {
                say(&Line::Progress { folders: progress.folders.load(Relaxed), files: progress.files.load(Relaxed) });
                std::thread::sleep(Duration::from_millis(100));
            }
        });
        let report = scanner.scan(&folders(home, settings), &progress);
        done.store(true, Relaxed);
        report
    })
}

fn scan(scanner: &Scanner<'_>, home: &Path, settings: &Settings) -> Report {
    with_progress(|p: &Progress| scanner.scan(&folders(home, settings), p))
}

/// Keep the whole report, so that the window has something to show the moment it opens. Without it,
/// the window only has to wait for a scan.
fn save_report(file: &Path, report: &Report) {
    let new = file.with_extension("new");
    if serde_json::to_vec(report).is_ok_and(|text| std::fs::write(&new, text).is_ok()) {
        let _ = std::fs::rename(&new, file);
    }
}

/// Write down what a scan found. Returns how much one click could free.
fn remember(engine: &mut Engine, scanner: &Scanner<'_>, home: &Path, report: &Report) -> Result<u64, String> {
    let keeps = engine.store().keeps().map_err(|e| e.to_string())?;
    let ask = engine.store().settings().map_err(|e| e.to_string())?.ask;
    let mut found = BTreeMap::new();
    for i in &report.items {
        let sure = !ask.contains(&i.rule) && engine.is_sure(i, scanner) && !bb_engine::is_item_kept(&keeps, i);
        let one =
            Found { path: i.path.clone(), rule: i.rule.clone(), name: i.name.clone(), used: i.size.used, frees: i.size.frees, changed: i.size.changed, sure };
        found.insert(i.path.clone(), one);
    }
    for w in report.worktrees.iter().filter(|w| !w.missing) {
        let one = Found {
            path: w.path.clone(),
            rule: bb_engine::WORKTREE.into(),
            name: "Worktrees".into(),
            used: w.size.used,
            frees: w.size.frees,
            changed: w.size.changed,
            sure: false,
        };
        found.entry(w.path.clone()).or_insert(one);
    }
    let found: Vec<Found> = found.into_values().collect();
    let free = bb_platform::free_space(home).map(|(free, _)| free);
    save_report(&engine.report_file(), report);
    engine.store_mut().add_scan(now(), report.took.as_millis() as u64, report.folders_looked_at, free, &found).map_err(|e| e.to_string())?;
    Ok(found.iter().filter(|f| f.sure).map(|f| f.frees).sum())
}

#[derive(Clone, Copy, ValueEnum)]
pub enum Switch {
    On,
    Off,
    Status,
}

pub fn agent(home: &Path, what: Switch) -> Result<String, String> {
    use crate::startup;
    match what {
        Switch::On => {
            let program = bb_platform::program("byebytes-agent").map_err(|e| e.to_string())?;
            if !program.is_file() {
                return Err(format!("{} is missing", program.display()));
            }
            startup::turn_on(home, &program)?;
            Ok("The agent is running, and starts when you log in. Turn it off with: byebytes agent off\n".into())
        }
        Switch::Off => {
            startup::turn_off(home)?;
            Ok("The agent is off, and does not start by itself any more.\n".into())
        }
        Switch::Status => Ok(if startup::is_on(home) { "The agent is on.\n".into() } else { "The agent is off. Turn it on with: byebytes agent on\n".into() }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_are_read() {
        for (text, want) in [("40G", 40_000_000_000), ("40gb", 40_000_000_000), ("1.5 TB", 1_500_000_000_000), ("500M", 500_000_000), ("20K", 20_000)] {
            assert_eq!(size(text), Ok(want), "{text}");
        }
        for text in ["", "40", "G", "-1G", "0G", "1.2.3G", "40X", "ten"] {
            assert!(size(text).is_err(), "{text}");
        }
    }

    #[test]
    fn growth_is_listed_largest_first() {
        let one = |path: &str, used| Found { path: path.into(), rule: String::new(), name: "x".into(), used, frees: 0, changed: None, sure: false };
        let (mb, before) = (1_000_000, vec![one("/a", 5_000_000), one("/b", 9_000_000), one("/gone", 9_000_000)]);
        let after = vec![one("/a", 25 * mb), one("/b", 3 * mb), one("/new", 90 * mb), one("/tiny", 10)];
        let found: Vec<_> = compare(&before, &after).into_iter().map(|(p, more, _)| (p, more)).collect();
        assert_eq!(found, [(PathBuf::from("/new"), 90 * mb), ("/a".into(), 20 * mb)]);
    }
}
