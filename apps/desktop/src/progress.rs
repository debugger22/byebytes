//! How far a scan is, from what the scan before it took.

use bb_scan::{Report, Step};
use std::time::Instant;

/// What a scan is expected to take when no earlier one says: most of it is measuring.
const USUAL: [f64; 3] = [0.08, 0.12, 0.80];

/// A scan that runs.
#[derive(Clone, Copy, Debug)]
pub struct Looking {
    pub folders: u64,
    pub files: u64,
    pub step: Step,
    /// When this step began. Asking Git has nothing to count, so only time says how far it is.
    since: Instant,
    /// How much of it is done, from 0 to 1. It never goes back.
    pub share: f32,
    before: Before,
}

/// How much the scan before found.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Before {
    pub folders: u64,
    pub files: u64,
    /// The seconds each step took.
    pub steps: [f64; 3],
}

impl Before {
    pub fn of(report: &Report) -> Self {
        let files = report.items.iter().map(|i| i.size.files).chain(report.worktrees.iter().map(|w| w.size.files)).sum();
        Self { folders: report.folders_looked_at, files, steps: report.steps }
    }
}

impl Looking {
    /// A scan that starts now. `before` is what the last one found, if there was one.
    pub fn start(before: Before) -> Self {
        Self { folders: 0, files: 0, step: Step::Finding, since: Instant::now(), share: 0., before }
    }

    /// The newest counts from the scan.
    pub fn hear(&mut self, folders: u64, files: u64, step: Step) {
        if step != self.step {
            self.since = Instant::now();
        }
        (self.folders, self.files, self.step) = (folders, files, step);
        self.share = self.share.max(share(&self.before, step, folders, files, self.since.elapsed().as_secs_f64()));
    }

    /// The share as a whole number of percent. Only an earlier scan says how much there is, so the
    /// first one has no number to show.
    pub fn percent(&self) -> Option<u32> {
        (self.before.folders > 0).then_some((self.share * 100.) as u32)
    }

    /// What it is doing, and how far it is, in a few words.
    pub fn says(&self) -> String {
        let step = crate::words::step(self.step);
        match (self.percent(), self.step) {
            (Some(percent), _) => format!("{step}, {percent}%"),
            (None, Step::Finding) => format!("{step}, {} so far", crate::words::many(self.folders, "folder")),
            (None, Step::Checking) => step.into(),
            (None, Step::Measuring) => format!("{step}, {} so far", crate::words::many(self.files, "file")),
        }
    }
}

/// How much of a scan is done. `in_step` is the seconds since its step began.
pub fn share(before: &Before, step: Step, folders: u64, files: u64, in_step: f64) -> f32 {
    let all: f64 = before.steps.iter().sum();
    let weights = if all > 0. { before.steps.map(|s| s / all) } else { USUAL };
    // Without an earlier scan nobody knows how much there is. Each count then gets nearer to its end
    // the higher it goes, and never arrives.
    let of = |done: u64, whole: u64, usual: u64| if whole > 0 { done as f64 / whole as f64 } else { done as f64 / (done + usual) as f64 };
    let [finding, checking, _] = before.steps;
    let part = match step {
        Step::Finding => of(folders, before.folders, 20_000),
        Step::Checking => in_step / if checking > 0. { checking } else { (finding * 2.).max(2.) },
        Step::Measuring => of(files, before.files, 500_000),
    };
    let at = Step::ALL.iter().position(|s| *s == step).unwrap_or(0);
    let done: f64 = weights.iter().take(at).sum();
    let now = weights.get(at).copied().unwrap_or(0.) * part.clamp(0., 1.);
    // The last bit is sorting and writing it down, which nothing counts.
    (done + now).clamp(0., 0.99) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_scan_goes_from_nothing_to_nearly_all() {
        let before = Before { folders: 1000, files: 50_000, steps: [2., 3., 15.] };
        assert_eq!(share(&before, Step::Finding, 0, 0, 0.), 0.);
        assert!((share(&before, Step::Finding, 500, 0, 1.) - 0.05).abs() < 0.001);
        // More folders than last time do not push it past the end of the step.
        assert!((share(&before, Step::Finding, 5000, 0, 9.) - 0.1).abs() < 0.001);
        assert!((share(&before, Step::Checking, 1000, 0, 1.5) - 0.175).abs() < 0.001);
        assert!((share(&before, Step::Measuring, 1000, 25_000, 0.) - 0.625).abs() < 0.001);
        assert_eq!(share(&before, Step::Measuring, 1000, 900_000, 0.), 0.99);
    }

    #[test]
    fn the_first_scan_moves_without_knowing_the_end() {
        let none = Before::default();
        let early = share(&none, Step::Measuring, 4000, 10_000, 0.);
        let late = share(&none, Step::Measuring, 4000, 5_000_000, 0.);
        assert!(early > 0.2 && early < late && late < 0.99, "{early} {late}");
        let mut looking = Looking::start(none);
        looking.hear(4000, 5_000_000, Step::Measuring);
        assert_eq!((looking.percent(), looking.says().as_str()), (None, "Measuring, 5,000,000 files so far"));
        // A count that starts over does not take the bar back.
        let far = looking.share;
        looking.hear(10, 0, Step::Finding);
        assert_eq!(looking.share, far);
        let mut again = Looking::start(Before { folders: 100, files: 1000, steps: [1., 1., 2.] });
        again.hear(100, 500, Step::Measuring);
        assert_eq!(again.says(), "Measuring, 75%");
    }
}
