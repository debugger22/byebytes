//! Sizes, ages and counts, in the words the screens use.

use std::path::Path;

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
