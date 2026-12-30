//! Sizes, ages and counts, in the words the screens use.

use std::path::{Component, Path};

const DAY: u64 = 24 * 60 * 60;

/// Round, for headlines and totals: `162 GB`, `9.4 GB`, `700 MB`.
pub fn size(bytes: u64) -> String {
    let n = bytes as f64;
    let (value, unit) = match n {
        n if n >= 999.5e9 => (n / 1e12, "TB"),
        n if n >= 999.5e6 => (n / 1e9, "GB"),
        n if n >= 999.5e3 => (n / 1e6, "MB"),
        n if n > 0.0 => ((n / 1e3).max(1.0), "KB"),
        _ => return "0 GB".into(),
    };
    let short = match unit {
        "TB" => format!("{value:.2}"),
        "GB" if value < 9.95 => format!("{value:.1}"),
        _ => format!("{value:.0}"),
    };
    let short = if short.contains('.') { short.trim_end_matches('0').trim_end_matches('.') } else { &short };
    format!("{short} {unit}")
}

/// One digit after the point, so a column of sizes lines up.
pub fn exact(bytes: u64) -> String {
    let n = bytes as f64;
    if (999.5e6..999.5e9).contains(&n) { format!("{:.1} GB", n / 1e9) } else { size(bytes) }
}

pub fn count(n: u64) -> String {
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

/// What a scan is doing.
pub fn step(step: bb_scan::Step) -> &'static str {
    match step {
        bb_scan::Step::Finding => "Finding folders",
        bb_scan::Step::Checking => "Checking with Git",
        bb_scan::Step::Measuring => "Measuring",
    }
}

/// `1 folder`, `2 folders`.
pub fn many(n: u64, one: &str) -> String {
    format!("{} {one}{}", count(n), if n == 1 { "" } else { "s" })
}

pub fn ago(time: Option<u64>, now: u64) -> String {
    let Some(time) = time else { return "Unknown".into() };
    let gone = now.saturating_sub(time);
    let days = gone / DAY;
    match days {
        0 if gone < 3600 => "Just now".into(),
        0 => format!("{} ago", many(gone / 3600, "hour")),
        1 => "Yesterday".into(),
        2..14 => format!("{days} days ago"),
        14..60 => format!("{} weeks ago", (days as f64 / 7.0).round()),
        60..345 => format!("{} months ago", (days as f64 / 30.4).round()),
        345..550 => "A year ago".into(),
        _ => format!("{} years ago", (days as f64 / 365.0).round()),
    }
}

/// `~/code/app` for something in the home folder.
pub fn short(path: &Path, home: &Path) -> String {
    match path.strip_prefix(home) {
        Ok(rest) if rest.as_os_str().is_empty() => "~".into(),
        Ok(rest) => format!("~{}{}", std::path::MAIN_SEPARATOR, rest.display()),
        Err(_) => path.display().to_string(),
    }
}

/// Folders that say nothing about whose they are.
const PLAIN: [&str; 32] = [
    "_cacache",
    "bin",
    "build",
    "cache",
    "caches",
    "data",
    "dist",
    "downloads",
    "env",
    "files",
    "hub",
    "lib",
    "library",
    "mod",
    "models",
    "node_modules",
    "obj",
    "out",
    "output",
    "packages",
    "pkg",
    "pods",
    "registry",
    "share",
    "src",
    "store",
    "target",
    "temp",
    "tmp",
    "vendor",
    "venv",
    "wrapper",
];

/// What people call something on the list: `relay` for `~/code/relay/target`, `ollama` for `~/.ollama/models`.
pub fn known_as(path: &Path, project: Option<&Path>, home: &Path) -> String {
    let name = |p: &Path| p.file_name().unwrap_or(p.as_os_str()).to_string_lossy().into_owned();
    // In a project, its name, and then the part of it.
    if let Some(project) = project
        && let Some(inside) = path.parent().and_then(|p| p.strip_prefix(project).ok())
    {
        let parts = inside.components().map(|c| c.as_os_str().to_string_lossy().into_owned());
        return std::iter::once(name(project)).chain(parts).collect::<Vec<_>>().join("/");
    }
    // Otherwise the nearest folder with a name of its own. Hidden ones only have that in the home folder.
    let mut folders = path.ancestors().take_while(|a| *a != home && matches!(a.components().next_back(), Some(Component::Normal(_))));
    let own = folders.find(|a| {
        let name = name(a).to_lowercase();
        !PLAIN.contains(&name.trim_start_matches('.')) && (!name.starts_with('.') || a.parent() == Some(home))
    });
    let name = name(own.unwrap_or(path));
    // Xcode adds 28 letters to every project.
    let short = name.rsplit_once('-').filter(|(_, id)| id.len() == 28 && id.bytes().all(|b| b.is_ascii_lowercase())).map(|(name, _)| name);
    short.unwrap_or(&name).trim_start_matches('.').to_owned()
}

/// The same words, starting with a capital letter.
pub fn sentence(text: &str) -> String {
    let mut letters = text.chars();
    letters.next().map(|c| c.to_uppercase().collect::<String>() + letters.as_str()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_read_well() {
        for (bytes, round, column) in [
            (0, "0 GB", "0 GB"),
            (1, "1 KB", "1 KB"),
            (700_000_000, "700 MB", "700 MB"),
            (999_600_000, "1 GB", "1.0 GB"),
            (9_440_000_000, "9.4 GB", "9.4 GB"),
            (9_960_000_000, "10 GB", "10.0 GB"),
            (162_300_000_000, "162 GB", "162.3 GB"),
            (999_900_000_000, "1 TB", "1 TB"),
            (1_684_000_000_000, "1.68 TB", "1.68 TB"),
        ] {
            assert_eq!((size(bytes).as_str(), exact(bytes).as_str()), (round, column), "{bytes}");
        }
    }

    #[test]
    fn folders_are_known_by_their_project() {
        let home = Path::new("/home/me");
        for (path, project, name) in [
            ("code/relay/target", Some("code/relay"), "relay"),
            ("code/relay-android/app/build", Some("code/relay-android"), "relay-android/app"),
            ("code/shop/.next", Some("code/shop"), "shop"),
            ("code/shop/.next", None, "shop"),
            ("code/shop/target", None, "shop"),
            ("code/relay/.claude/worktrees/agent-3", None, "agent-3"),
            (".ollama/models", None, "ollama"),
            (".npm/_cacache", None, "npm"),
            (".cache/uv", None, "uv"),
            (".cargo/registry", None, "cargo"),
            ("go/pkg/mod", None, "go"),
            (".local/share/pnpm/store", None, "pnpm"),
            ("Library/Developer/Xcode/DerivedData/Relay-iOS-abcdefghijklmnopqrstuvwxyzab", None, "Relay-iOS"),
            ("Library/Developer/Xcode/DerivedData/ModuleCache.noindex", None, "ModuleCache.noindex"),
            // Nothing better to say.
            ("build", None, "build"),
        ] {
            assert_eq!(known_as(&home.join(path), project.map(|p| home.join(p)).as_deref(), home), name, "{path}");
        }
        assert_eq!(known_as(Path::new("/"), None, home), "/");
    }

    #[test]
    fn counts_and_ages_read_well() {
        assert_eq!([count(7), count(1000), count(1_284_310)], ["7", "1,000", "1,284,310"]);
        assert_eq!([many(1, "place"), many(1200, "place")], ["1 place", "1,200 places"]);
        let now = 2_000 * DAY;
        for (days, words) in [(1, "Yesterday"), (12, "12 days ago"), (21, "3 weeks ago"), (212, "7 months ago"), (368, "A year ago"), (1100, "3 years ago")] {
            assert_eq!(ago(Some(now - days * DAY), now), words);
        }
        assert_eq!([ago(None, now), ago(Some(now + 5), now), ago(Some(now - 7200), now)], ["Unknown", "Just now", "2 hours ago"]);
    }
}
