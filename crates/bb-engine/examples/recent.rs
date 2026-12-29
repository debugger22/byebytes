//! How long it takes to decide, for every match of a saved scan, whether its project was used recently.
//! It only reads.
//!
//!     cargo run --release -p bb-engine --example recent -- report.json ~
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::{path::PathBuf, time::Instant};

fn main() {
    let mut args = std::env::args().skip(1);
    let report: bb_scan::Report = serde_json::from_slice(&std::fs::read(args.next().expect("a report.json")).unwrap()).unwrap();
    let home = PathBuf::from(args.next().expect("the home folder"));
    for (name, signs) in [("asking every time", None), ("remembering", Some(bb_engine::Signs::new(std::time::Duration::from_secs(60))))] {
        for run in 0..3 {
            if let Some(signs) = &signs {
                signs.forget();
            }
            let start = Instant::now();
            let recent = |path, changed| bb_engine::used_recently(path, changed, false, &home, 14, signs.as_ref()).is_some();
            let items = report.items.iter().filter(|i| recent(&i.path, i.size.changed)).count();
            let trees = report.worktrees.iter().filter(|w| recent(&w.path, w.size.changed)).count();
            let (all, all_trees) = (report.items.len(), report.worktrees.len());
            println!("{name}, run {run}: {:?} for {all} matches and {all_trees} worktrees, {items} and {trees} used recently", start.elapsed());
        }
    }
}
