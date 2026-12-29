//! How fast folders can be listed and measured, which is most of what a scan does. It only reads.
//!
//!     cargo run --release -p bb-scan --example listing -- <folder> [threads] [runs]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use rayon::Scope;
use std::{
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering::Relaxed},
    time::Instant,
};

#[derive(Default)]
struct Total {
    folders: AtomicU64,
    files: AtomicU64,
    used: AtomicU64,
    private: AtomicU64,
}

fn visit<'s>(scope: &Scope<'s>, folder: PathBuf, shares: bool, total: &'s Total) {
    // With `ALWAYS=1`, every folder is asked the slow question, as a way to check the quick one.
    let Ok(listing) = bb_platform::list(&folder, shares || std::env::var_os("ALWAYS").is_some()) else { return };
    let shares = listing.shares;
    total.folders.fetch_add(1, Relaxed);
    let (mut files, mut used, mut private) = (0, 0, 0);
    for entry in listing.entries {
        if entry.is_folder {
            let path = folder.join(&entry.name);
            scope.spawn(move |scope| visit(scope, path, shares, total));
        } else {
            files += 1;
            used += entry.used;
            private += entry.private;
        }
    }
    total.files.fetch_add(files, Relaxed);
    total.used.fetch_add(used, Relaxed);
    total.private.fetch_add(private, Relaxed);
}

fn main() {
    let mut args = std::env::args().skip(1);
    let folder = PathBuf::from(args.next().expect("a folder to list"));
    let threads: usize = args.next().and_then(|n| n.parse().ok()).unwrap_or(8);
    let runs: usize = args.next().and_then(|n| n.parse().ok()).unwrap_or(3);
    let pool = rayon::ThreadPoolBuilder::new().num_threads(threads).build().unwrap();
    for run in 0..runs {
        let total = Total::default();
        let start = Instant::now();
        pool.install(|| rayon::scope(|scope| visit(scope, folder.clone(), false, &total)));
        let took = start.elapsed().as_secs_f64();
        let files = total.files.load(Relaxed);
        println!(
            "run {run}: {took:.3} s, {} folders, {files} files, {:.0} files a second, {} bytes used, {} private",
            total.folders.load(Relaxed),
            files as f64 / took,
            total.used.load(Relaxed),
            total.private.load(Relaxed),
        );
    }
}
