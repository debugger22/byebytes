//! Numbers from the history file, ready to draw.

use crate::{map::group_number, shell::Env};
use bb_engine::{
    WORKTREE,
    bb_store::{self, Cleanup, Records, Store, Totals, now},
};
use bb_rules::RuleSet;
use jiff::{Timestamp, ToSpan, ZonedDateTime, tz::TimeZone};
use std::collections::HashMap;

pub const QUESTION: &str = "SELECT kind, round(sum(bytes) / 1e9, 1) AS gb, count(*) AS folders FROM removed GROUP BY kind ORDER BY gb DESC LIMIT 5";
pub const DAY: u64 = 86_400;
pub const DAYS: u64 = 90;

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Month {
    /// `Jan`
    pub name: String,
    /// `January 2026`
    pub label: String,
    /// What rebuilds itself, downloads again, and needed a look.
    pub removed: [u64; 3],
}

#[derive(Clone, Debug, Default)]
pub struct Stats {
    /// Free space over the last days: when, and how much.
    pub samples: Vec<(u64, u64)>,
    pub cleanups: Vec<Cleanup>,
    pub months: Vec<Month>,
    /// What grows back in a day: the name, its group, and how much.
    pub grows: Vec<(String, usize, u64)>,
    pub records: Records,
    pub totals: Totals,
    pub now: u64,
}

fn local(time: u64) -> ZonedDateTime {
    Timestamp::from_second(time as i64).unwrap_or_default().to_zoned_datetime(TimeZone::system())
}

/// `3 Jan`
pub fn short_day(time: u64) -> String {
    local(time).strftime("%-d %b").to_string()
}

/// `3 January`
pub fn long_day(time: u64) -> String {
    local(time).strftime("%-d %B").to_string()
}

impl Stats {
    pub fn read(env: &Env) -> Result<Self, String> {
        Self::from(&env.store()?, &env.rules, now()).map_err(|e| e.to_string())
    }

    fn from(store: &Store, rules: &RuleSet, now: u64) -> bb_store::Result<Self> {
        let known: HashMap<&str, (&str, usize)> = rules.rules().iter().map(|r| (r.id.as_str(), (r.name.as_str(), group_number(r.group)))).collect();
        let name = |rule: &str| if rule == WORKTREE { ("Git worktrees", 2) } else { known.get(rule).copied().unwrap_or(("Older rules", 0)) };
        let year = months(now);
        let mut months: Vec<Month> =
            year.iter().map(|m| Month { name: m.strftime("%b").to_string(), label: m.strftime("%B %Y").to_string(), ..Month::default() }).collect();
        let first = year.first().map_or(0, |m| m.timestamp().as_second().max(0) as u64);
        for one in store.removed_since(first)? {
            let label = local(one.time).strftime("%B %Y").to_string();
            if let Some(slot) = months.iter_mut().find(|m| m.label == label).and_then(|m| m.removed.get_mut(name(&one.rule).1)) {
                *slot += one.frees;
            }
        }
        let mut grows: Vec<(String, usize, u64)> = vec![];
        for (rule, bytes) in store.grows_back(now.saturating_sub(DAYS * DAY))? {
            let (name, group) = name(&rule);
            match grows.iter_mut().find(|g| g.0 == name) {
                Some(g) => g.2 += bytes,
                None => grows.push((name.to_owned(), group, bytes)),
            }
        }
        grows.sort_by_key(|g| std::cmp::Reverse(g.2));
        let since = now.saturating_sub(DAYS * DAY);
        Ok(Self {
            samples: store.samples(since)?,
            cleanups: store.cleanups_since(since)?,
            months,
            grows,
            records: store.records()?,
            totals: store.totals()?,
            now,
        })
    }

    /// How much free space is lost in a day, without counting cleanups. `None` until there are three
    /// days to go by.
    pub fn pace(&self) -> Option<u64> {
        let (first, last) = (self.samples.first()?, self.samples.last()?);
        let took = last.0.saturating_sub(first.0);
        if took < 3 * DAY {
            return None;
        }
        let lost: u64 = self.samples.iter().zip(self.samples.iter().skip(1)).map(|(a, b)| a.1.saturating_sub(b.1)).sum();
        // Space also comes back by itself, as when a video is moved away. A cleanup is not that.
        let back: u64 = self.samples.iter().zip(self.samples.iter().skip(1)).map(|(a, b)| b.1.saturating_sub(a.1)).sum();
        let cleaned: u64 = self.cleanups.iter().map(|c| c.after.saturating_sub(c.before)).sum();
        Some((lost.saturating_sub(back.saturating_sub(cleaned)) as f64 / took as f64 * DAY as f64) as u64)
    }

    /// Days until the disk is full.
    pub fn full_in(&self, free: u64) -> Option<u64> {
        self.pace().filter(|p| *p > 0).map(|p| free / p)
    }

    pub fn year(&self) -> u64 {
        self.months.iter().flat_map(|m| m.removed).sum()
    }
}

/// The first day of the last twelve months, oldest first.
fn months(now: u64) -> Vec<ZonedDateTime> {
    let Ok(this) = local(now).first_of_month().and_then(|m| m.start_of_day()) else { return vec![] };
    (0..12i64).rev().filter_map(|back| this.checked_sub(back.months()).ok()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const GB: u64 = 1_000_000_000;

    #[test]
    fn the_pace_ignores_cleanups() {
        let at = |day: u64, gb: u64| (1_000_000 + day * DAY, gb * GB);
        let mut stats = Stats { samples: vec![at(0, 50), at(1, 45), at(2, 40)], ..Stats::default() };
        assert_eq!(stats.pace(), None, "two days say too little");
        stats.samples.extend([at(3, 35), at(4, 130), at(5, 125)]);
        stats.cleanups = vec![Cleanup { time: at(4, 0).0, before: 35 * GB, after: 130 * GB, freed: 95 * GB }];
        assert_eq!(stats.pace(), Some(4 * GB));
        assert_eq!(stats.full_in(125 * GB), Some(31));
        assert_eq!(Stats::default().pace(), None);
        let still = Stats { samples: vec![at(0, 50), at(9, 50)], ..Stats::default() };
        assert_eq!((still.pace(), still.full_in(50 * GB)), (Some(0), None));
    }

    #[test]
    fn there_are_always_twelve_months() {
        let temp = tempfile::tempdir().unwrap();
        let store = Store::open(&temp.path().join("history.db")).unwrap();
        let stats = Stats::from(&store, &RuleSet::built_in().unwrap(), 1_798_500_000).unwrap();
        assert_eq!((stats.months.len(), stats.months[11].label.as_str(), stats.months[0].name.as_str()), (12, "December 2026", "Jan"));
        assert_eq!((stats.year(), stats.totals.removed), (0, 0));
    }
}
