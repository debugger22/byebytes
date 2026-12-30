//! `byebytes`: shows what could be cleaned, and cleans what you choose.

mod clean;
mod install;
mod startup;
mod updates;
mod watch;

use bb_platform::bytes;
use bb_rules::Group;
use bb_scan::{Item, Progress, Report, Scanner, Step, Worktree};
use clap::{Parser, Subcommand};
use std::{
    collections::BTreeMap,
    fmt::Write as _,
    io::{IsTerminal, Write},
    path::{Path, PathBuf},
    process::ExitCode,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

#[derive(Parser)]
#[command(version, about = "Get your disk space back.\n\nNothing is removed until you say yes. `byebytes scan` only looks.")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Find what could be cleaned, and how much space it takes
    Scan {
        /// Folders that hold your projects [default: your home folder]
        folders: Vec<PathBuf>,
        /// List everything, not only the largest
        #[arg(long)]
        all: bool,
        /// Print JSON
        #[arg(long)]
        json: bool,
    },
    /// Remove what your next build makes again. Shows the list and asks first
    Clean(clean::Options),
    /// Make room: free this much, safest and oldest first. Asks first
    Need {
        /// Such as 40G or 500M
        #[arg(value_parser = watch::size)]
        size: u64,
        /// Do not ask first
        #[arg(long)]
        yes: bool,
    },
    /// Show what grew since the last days
    Grew {
        #[arg(long, value_name = "DAYS", default_value_t = 1)]
        days: u64,
    },
    /// Show or change when Byebytes cleans by itself
    Schedule(watch::Schedule),
    /// Turn the background agent on or off
    Agent {
        #[arg(value_enum, default_value_t = watch::Switch::Status)]
        what: watch::Switch,
    },
    /// See whether a newer version is out, and install it
    Update {
        /// Install the newer version now
        #[arg(long)]
        install: bool,
        /// Whether the background agent looks once a day
        #[arg(long, value_name = "YES|NO", value_parser = watch::yes_or_no)]
        daily: Option<bool>,
        /// Whether the agent also installs what it finds, or only tells you
        #[arg(long, value_name = "YES|NO", value_parser = watch::yes_or_no)]
        auto: Option<bool>,
        /// Install from a folder with the files of a release, to try one before it is public. Its
        /// signature is checked all the same
        #[arg(long, value_name = "FOLDER", conflicts_with_all = ["daily", "auto"])]
        from: Option<PathBuf>,
    },
    /// What the background agent starts
    #[command(hide = true, subcommand)]
    Work(watch::Work),
    /// List what is on hold, and can still be put back
    Held,
    /// Put something that is on hold back where it was
    Restore {
        /// The number that `byebytes held` shows
        number: i64,
    },
    /// Delete something that is on hold now. It cannot come back after this
    Drop {
        /// The number that `byebytes held` shows
        number: i64,
        /// Do not ask first
        #[arg(long)]
        yes: bool,
    },
    /// Never remove a folder, or anything one rule finds. Without a name, list what is kept
    Keep {
        /// A folder, a pattern such as '**/*.sqlite', or the short name of a rule
        what: Option<String>,
        /// Only for this many days
        #[arg(long = "for", value_name = "DAYS")]
        days: Option<u64>,
        /// Take it off the list
        #[arg(long)]
        stop: bool,
    },
    /// Strip a project to its source: everything a build or an install makes again. Asks first.
    /// Without a folder, list the projects that are asleep
    Sleep {
        project: Option<PathBuf>,
        /// Show the list and stop
        #[arg(long, conflicts_with = "yes")]
        dry_run: bool,
        /// Do not ask first
        #[arg(long)]
        yes: bool,
    },
    /// Bring a project back by running its package manager. Shows the commands, and asks the first time
    Wake {
        project: PathBuf,
        /// Do not ask first
        #[arg(long)]
        yes: bool,
    },
    /// For coding agents and scripts: say that you are done with a worktree
    #[command(subcommand)]
    Worktree(WorktreeCommand),
    /// Show what was removed before
    History,
    /// Explain what Byebytes thinks a folder is, and why
    Why { folder: PathBuf },
    /// List the rules, and choose which ones may clean by themselves
    Rules {
        /// Let this rule clean by itself, on a schedule or with --yes. Can be repeated
        #[arg(long, value_name = "RULE")]
        allow: Vec<String>,
        /// Clean what this rule finds only when you choose it. Can be repeated
        #[arg(long, value_name = "RULE", conflicts_with = "allow")]
        ask: Vec<String>,
    },
}

#[derive(Subcommand)]
enum WorktreeCommand {
    /// Put a finished worktree on hold, without asking. Fails, and changes nothing, if it still holds work
    Done {
        folder: PathBuf,
        /// Only say whether it is finished
        #[arg(long)]
        dry_run: bool,
    },
}

fn main() -> ExitCode {
    let (text, code) = match run(Cli::parse().command) {
        Ok(text) => (text, ExitCode::SUCCESS),
        Err(problem) => {
            eprintln!("byebytes: {problem}");
            return ExitCode::FAILURE;
        }
    };
    // Someone may stop reading early, as in `byebytes scan | head`. That is not an error.
    let _ = std::io::stdout().lock().write_all(text.as_bytes());
    code
}

fn run(command: Command) -> Result<String, String> {
    let rules = clean::built_in()?;
    let home = std::env::home_dir().filter(|h| h.is_dir()).ok_or("could not find your home folder")?;
    let var = |name: &str| std::env::var(name).ok();
    let scanner = Scanner::new(&rules, &home, bb_platform::SYSTEM, &var);
    match command {
        Command::Scan { folders, all, json } => {
            if let Some(bad) = folders.iter().find(|f| !f.is_dir()) {
                return Err(format!("{} is not a folder", bad.display()));
            }
            let roots = if folders.is_empty() { vec![home.clone()] } else { folders };
            let report = with_progress(|progress| scanner.scan(&roots, progress));
            if json {
                return serde_json::to_string_pretty(&report).map(|t| t + "\n").map_err(|e| e.to_string());
            }
            Ok(describe(&report, &home, all, Paint::for_terminal()))
        }
        Command::Clean(options) => clean::clean(&scanner, &home, &var, options),
        Command::Need { size, yes } => clean::clean(&scanner, &home, &var, clean::Options::need(size, yes)),
        Command::Grew { days } => watch::grew(&home, &var, days),
        Command::Schedule(change) => watch::schedule(&home, &var, &change),
        Command::Agent { what } => watch::agent(&home, what),
        Command::Update { install, daily, auto, from } => updates::update(&home, &var, &updates::Asked { daily, auto, install, from }),
        Command::Work(work) => watch::work(&scanner, &home, &var, &work),
        Command::Held => clean::held(&home, &var),
        Command::Restore { number } => clean::restore(&home, &var, number),
        Command::Drop { number, yes } => clean::drop_held(&home, &var, number, yes),
        Command::Keep { what, days, stop } => clean::keep(&rules, &home, &var, what.as_deref(), days, stop),
        Command::Sleep { project, dry_run, yes } => clean::sleep(&scanner, &home, &var, project.as_deref(), dry_run, yes),
        Command::Wake { project, yes } => clean::wake(&scanner, &home, &var, &project, yes),
        Command::Worktree(WorktreeCommand::Done { folder, dry_run }) => clean::worktree_done(&scanner, &home, &var, &folder, dry_run),
        Command::History => clean::history(&home, &var),
        Command::Why { folder } => why(&scanner, &folder),
        Command::Rules { allow, ask } => clean::rules(&home, &var, &allow, &ask),
    }
}

/// Show counts while the work runs, but only to a person at a terminal.
fn with_progress<T>(work: impl FnOnce(&Progress) -> T) -> T {
    let progress = Progress::default();
    if !std::io::stderr().is_terminal() {
        return work(&progress);
    }
    let done = AtomicBool::new(false);
    std::thread::scope(|s| {
        s.spawn(|| {
            while !done.load(Ordering::Relaxed) {
                let (folders, files) = (progress.folders.load(Ordering::Relaxed), progress.files.load(Ordering::Relaxed));
                let step = match progress.step() {
                    Step::Finding => "Finding folders",
                    Step::Checking => "Checking with Git",
                    Step::Measuring => "Measuring",
                };
                let _ = write!(std::io::stderr(), "\r\x1b[K{step}. {} folders, {} files measured", count(folders), count(files));
                std::thread::sleep(Duration::from_millis(100));
            }
            let _ = write!(std::io::stderr(), "\r\x1b[K");
        });
        let result = work(&progress);
        done.store(true, Ordering::Relaxed);
        result
    })
}

fn heading(group: Group) -> &'static str {
    match group {
        Group::Rebuild => "Rebuild: your next build makes it again",
        Group::Download => "Download: your tools fetch it again",
        Group::Look => "Look first: check before removing",
        Group::Report => "Only shown: Byebytes never removes these",
    }
}

/// Colours, when a person is reading at a terminal.
#[derive(Clone, Copy)]
struct Paint(bool);

impl Paint {
    fn for_terminal() -> Self {
        Self(
            std::io::stdout().is_terminal()
                && std::env::var_os("NO_COLOR").is_none_or(|v| v.is_empty())
                && std::env::var_os("TERM").is_none_or(|t| t != "dumb"),
        )
    }

    fn with(self, code: &str, text: &str) -> String {
        if self.0 { format!("\x1b[{code}m{text}\x1b[0m") } else { text.to_owned() }
    }

    fn title(self, size: u64, group: Group, text: &str) -> String {
        let code = match group {
            Group::Rebuild => "1;33",
            Group::Download => "1;35",
            Group::Look => "1;36",
            Group::Report => "1;90",
        };
        self.with(code, &format!("{:>9}  {text}", bytes(size)))
    }

    fn quiet(self, text: &str) -> String {
        self.with("90", text)
    }
}

fn describe(report: &Report, home: &Path, all: bool, paint: Paint) -> String {
    let mut out = String::new();
    for group in [Group::Rebuild, Group::Download, Group::Look, Group::Report] {
        let mut kinds: BTreeMap<&str, Vec<&Item>> = BTreeMap::new();
        for item in report.items.iter().filter(|i| i.group == group) {
            kinds.entry(&item.name).or_default().push(item);
        }
        let space = |i: &Item| if group == Group::Report { i.size.used } else { i.size.frees };
        let mut kinds: Vec<(&str, u64, Vec<&Item>)> = kinds.into_iter().map(|(name, items)| (name, items.iter().map(|i| space(i)).sum(), items)).collect();
        kinds.sort_by_key(|(_, size, _)| std::cmp::Reverse(*size));
        let docker: Vec<_> = report.docker.iter().filter(|d| d.group == group).collect();
        if kinds.is_empty() && docker.is_empty() {
            continue;
        }
        let total: u64 = kinds.iter().map(|k| k.1).sum::<u64>() + docker.iter().map(|d| if group == Group::Report { d.used } else { d.frees }).sum::<u64>();
        let _ = writeln!(out, "{}", paint.title(total, group, heading(group)));
        for (name, size, items) in kinds {
            let _ = writeln!(out, "\n{:>9}  {name}", bytes(size));
            let show = if all { items.len() } else { 5 };
            for item in items.iter().take(show) {
                let _ = writeln!(out, "{:>9}    {}  {}", bytes(space(item)), short(&item.path, home), paint.quiet(&ago(item.size.changed)));
                for note in &item.notes {
                    let _ = writeln!(out, "{:>9}    {}", "", paint.quiet(note));
                }
            }
            if items.len() > show {
                let _ = writeln!(out, "{:>9}    and {} more", "", items.len() - show);
            }
        }
        for d in docker {
            let _ = writeln!(out, "\n{:>9}  {}", bytes(if group == Group::Report { d.used } else { d.frees }), d.name);
        }
        out.push('\n');
    }
    worktrees(&mut out, report, home, all, paint);
    let _ = writeln!(out, "Looked at {} folders in {:.1} s. Nothing was changed.", count(report.folders_looked_at), report.took.as_secs_f64());
    if report.docker_silent {
        out.push_str("Docker is running but did not answer, so it is not included.\n");
    }
    if report.folders_unreadable > 0 {
        let _ = writeln!(out, "{} could not be opened.", many(report.folders_unreadable as usize, "folder"));
    }
    out
}

fn worktrees(out: &mut String, report: &Report, home: &Path, all: bool, paint: Paint) {
    let (missing, present): (Vec<&Worktree>, Vec<&Worktree>) = report.worktrees.iter().partition(|w| w.missing);
    let (finished, holding): (Vec<&Worktree>, Vec<&Worktree>) = present.into_iter().partition(|w| w.finished);
    for (title, trees) in [("Finished worktrees: nothing in them would be lost", finished), ("Worktrees that still hold something", holding)] {
        if trees.is_empty() {
            continue;
        }
        let _ = writeln!(out, "{}\n", paint.title(trees.iter().map(|w| w.size.frees).sum(), Group::Look, title));
        let show = if all { trees.len() } else { 8 };
        for tree in trees.iter().take(show) {
            let _ = writeln!(out, "{:>9}    {}  {}", bytes(tree.size.frees), short(&tree.path, home), paint.quiet(&ago(tree.size.changed)));
            if !tree.reasons.is_empty() {
                let reasons: Vec<_> = tree.reasons.iter().map(|r| r.text()).collect();
                let examples = if tree.examples.is_empty() { String::new() } else { format!(": {}", tree.examples.join(", ")) };
                let _ = writeln!(out, "{:>9}    {}", "", paint.quiet(&format!("It {}{examples}", reasons.join(", and "))));
            }
        }
        if trees.len() > show {
            let _ = writeln!(out, "{:>9}    and {} more", "", trees.len() - show);
        }
        out.push('\n');
    }
    if !missing.is_empty() {
        let _ = writeln!(out, "{} whose folder is gone. The folder may be on a disk that is not connected.\n", many(missing.len(), "worktree record"));
    }
}

fn why(scanner: &Scanner, folder: &Path) -> Result<String, String> {
    if !folder.is_dir() {
        return Err(format!("{} is not a folder", folder.display()));
    }
    let verdicts = scanner.explain(folder);
    if verdicts.is_empty() {
        return Ok("No rule names this folder, so Byebytes leaves it alone.\n".into());
    }
    let mut out = String::new();
    for v in verdicts {
        let _ = writeln!(out, "{} ({}): {}", v.name, v.rule, if v.matches { "yes" } else { "no, so it is left alone" });
        for (mark, lines) in [("  yes  ", v.passed), ("  no   ", v.failed)] {
            for line in lines {
                let _ = writeln!(out, "{mark}{line}");
            }
        }
    }
    Ok(out)
}

fn short(path: &Path, home: &Path) -> String {
    match path.strip_prefix(home) {
        Ok(rest) => Path::new("~").join(rest).display().to_string(),
        Err(_) => path.display().to_string(),
    }
}

fn many(n: usize, thing: &str) -> String {
    format!("{} {thing}{}", count(n as u64), if n == 1 { "" } else { "s" })
}

fn count(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

fn ago(changed: Option<u64>) -> String {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let Some(days) = changed.map(|t| now.saturating_sub(t) / 86400) else { return String::new() };
    match days {
        0 => "today".into(),
        1 => "yesterday".into(),
        2..=59 => format!("{days} days ago"),
        60..=729 => format!("{} months ago", days / 30),
        _ => format!("{} years ago", days / 365),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_read_well() {
        for (n, want) in [(0, "0"), (999, "999"), (1000, "1,000"), (1_234_567, "1,234,567")] {
            assert_eq!(count(n), want);
        }
        assert_eq!(ago(None), "");
        assert_eq!(ago(Some(u64::MAX)), "today");
    }

    /// The example in the README comes from here, so it always shows what the tool really prints.
    #[test]
    fn the_example_is_current() {
        use bb_scan::{Reason, Size};
        let home = Path::new("/home/ada");
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs();
        let size = |gb: f64, days: u64| Size { files: 1, used: (gb * 1e9) as u64, frees: (gb * 1e9) as u64, changed: Some(now - days * 86400), unreadable: 0 };
        let item = |name: &str, group, path: &str, gb, days| Item {
            rule: String::new(),
            name: name.into(),
            group,
            path: home.join(path),
            size: size(gb, days),
            evidence: vec![],
            notes: vec![],
            restore: String::new(),
        };
        let tree = |path: &str, gb, days, reasons: Vec<Reason>, examples: &[&str]| Worktree {
            path: home.join(path),
            repo: home.join("code/shop"),
            branch: None,
            size: size(gb, days),
            finished: reasons.is_empty(),
            reasons,
            examples: examples.iter().map(|e| (*e).to_owned()).collect(),
            missing: false,
        };
        let report = Report {
            items: vec![
                item("Rust target folders", Group::Rebuild, "code/engine/target", 18.9, 3),
                item("Rust target folders", Group::Rebuild, "code/old-game/target", 12.5, 240),
                item("Gradle and Android builds", Group::Rebuild, "code/shop-android/app/build", 9.3, 12),
                item("node_modules", Group::Download, "code/shop/node_modules", 2.4, 1),
                item("node_modules", Group::Download, "code/blog/node_modules", 1.1, 400),
                item("Simulators", Group::Look, "Library/Developer/CoreSimulator/Devices/4DB6", 7.5, 90),
            ],
            worktrees: vec![
                tree("code/shop/.claude/worktrees/fix-login", 1.8, 9, vec![], &[]),
                tree("code/shop/.claude/worktrees/new-checkout", 1.7, 2, vec![Reason::Changes], &["src/cart.rs"]),
            ],
            folders_looked_at: 160_229,
            took: Duration::from_millis(36_200),
            ..Report::default()
        };
        let text = describe(&report, home, false, Paint(false)).replace('\\', "/");
        let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/images/scan.txt");
        if std::env::var_os("UPDATE_EXAMPLE").is_some() {
            std::fs::write(&file, &text).unwrap();
        }
        assert_eq!(text, std::fs::read_to_string(&file).unwrap(), "run the tests with UPDATE_EXAMPLE=1, then make docs/images/scan.svg again");
        assert!(describe(&report, home, false, Paint(true)).contains("\x1b[1;33m"));
    }

    #[test]
    fn the_command_line_is_valid() {
        <Cli as clap::CommandFactory>::command().debug_assert();
    }
}
