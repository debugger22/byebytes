//! `byebytes`: shows what could be cleaned. This version cannot remove anything.

use bb_rules::{Group, RuleSet};
use bb_scan::{Item, Progress, Report, Scanner, Worktree};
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
#[command(version, about = "Get your disk space back.\n\nThis early version only looks. It cannot remove anything.")]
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
    /// Explain what Byebytes thinks a folder is, and why
    Why { folder: PathBuf },
    /// List the rules
    Rules,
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
    let rules = RuleSet::built_in().map_err(|e| format!("the built-in rules are broken: {e}"))?;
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
            Ok(describe(&report, &home, all))
        }
        Command::Why { folder } => why(&scanner, &folder),
        Command::Rules => {
            let mut out = String::new();
            for group in [Group::Rebuild, Group::Download, Group::Look, Group::Report] {
                let _ = writeln!(out, "{}", heading(group));
                for rule in rules.rules().iter().filter(|r| r.group == group) {
                    let _ = writeln!(out, "  {:<24} {}", rule.id, rule.name);
                }
                out.push('\n');
            }
            Ok(out)
        }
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
                let _ = write!(std::io::stderr(), "\r\x1b[KLooking. {} folders, {} files measured", count(folders), count(files));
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

fn describe(report: &Report, home: &Path, all: bool) -> String {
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
        let _ = writeln!(out, "{:>9}  {}", bytes(total), heading(group));
        for (name, size, items) in kinds {
            let _ = writeln!(out, "\n{:>9}  {name}", bytes(size));
            let show = if all { items.len() } else { 5 };
            for item in items.iter().take(show) {
                let _ = writeln!(out, "{:>9}    {}  {}", bytes(space(item)), short(&item.path, home), ago(item.size.changed));
                for note in &item.notes {
                    let _ = writeln!(out, "{:>9}    {note}", "");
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
    worktrees(&mut out, report, home, all);
    let _ = writeln!(out, "Looked at {} folders in {:.1} s. Nothing was changed.", count(report.folders_looked_at), report.took.as_secs_f64());
    if report.docker_silent {
        out.push_str("Docker is running but did not answer, so it is not included.\n");
    }
    if report.folders_unreadable > 0 {
        let _ = writeln!(out, "{} could not be opened.", many(report.folders_unreadable as usize, "folder"));
    }
    out
}

fn worktrees(out: &mut String, report: &Report, home: &Path, all: bool) {
    let (missing, present): (Vec<&Worktree>, Vec<&Worktree>) = report.worktrees.iter().partition(|w| w.missing);
    let (finished, holding): (Vec<&Worktree>, Vec<&Worktree>) = present.into_iter().partition(|w| w.finished);
    for (title, trees) in [("Finished worktrees: nothing in them would be lost", finished), ("Worktrees that still hold something", holding)] {
        if trees.is_empty() {
            continue;
        }
        let _ = writeln!(out, "{:>9}  {title}", bytes(trees.iter().map(|w| w.size.frees).sum()));
        let show = if all { trees.len() } else { 8 };
        for tree in trees.iter().take(show) {
            let _ = writeln!(out, "{:>9}    {}  {}", bytes(tree.size.frees), short(&tree.path, home), ago(tree.size.changed));
            if !tree.reasons.is_empty() {
                let reasons: Vec<_> = tree.reasons.iter().map(|r| r.text()).collect();
                let examples = if tree.examples.is_empty() { String::new() } else { format!(": {}", tree.examples.join(", ")) };
                let _ = writeln!(out, "{:>9}    It {}{examples}", "", reasons.join(", and "));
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

/// In thousands, like Finder and most disk makers.
fn bytes(n: u64) -> String {
    let mut value = n as f64;
    for unit in ["B", "KB", "MB", "GB"] {
        if value < 999.5 {
            return if unit == "B" || value >= 99.95 { format!("{value:.0} {unit}") } else { format!("{value:.1} {unit}") };
        }
        value /= 1000.0;
    }
    format!("{value:.1} TB")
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
        for (n, want) in [
            (0, "0 B"),
            (999, "999 B"),
            (1000, "1.0 KB"),
            (99_949, "99.9 KB"),
            (123_456, "123 KB"),
            (999_600, "1.0 MB"),
            (12_340_000_000, "12.3 GB"),
            (4_200_000_000_000, "4.2 TB"),
        ] {
            assert_eq!(bytes(n), want);
        }
        for (n, want) in [(0, "0"), (999, "999"), (1000, "1,000"), (1_234_567, "1,234,567")] {
            assert_eq!(count(n), want);
        }
        assert_eq!(ago(None), "");
        assert_eq!(ago(Some(u64::MAX)), "today");
    }

    #[test]
    fn the_command_line_is_valid() {
        <Cli as clap::CommandFactory>::command().debug_assert();
    }
}
