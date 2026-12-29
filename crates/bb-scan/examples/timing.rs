//! How long a scan takes, and where the time goes, on a made-up disk. Nothing outside the folder it is given is read.
//!
//!     cargo run --release -p bb-scan --example timing -- /tmp/made-up 120 5
//!
//! The first run makes the folder: 120 projects with about 1,700 files each. Later runs use it as it is.
//! To time a real home folder, which a scan only reads:
//!
//!     cargo run --release -p bb-scan --example timing -- --home ~ 1
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

use bb_rules::RuleSet;
use bb_scan::{Progress, Scanner, Step};
use rayon::prelude::*;
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    time::Instant,
};

fn main() {
    let mut args = std::env::args().skip(1).peekable();
    let real = args.next_if(|a| a == "--home").is_some();
    let root = PathBuf::from(args.next().expect("a folder to make the disk in"));
    let projects: usize = if real { 0 } else { args.next().and_then(|n| n.parse().ok()).unwrap_or(120) };
    let runs: usize = args.next().and_then(|n| n.parse().ok()).unwrap_or(5);
    let home = if real { root } else { root.join("home") };
    if !home.exists() {
        let start = Instant::now();
        (0..projects).into_par_iter().for_each(|n| project(&home.join("work"), n));
        println!("made {projects} projects in {:.1} s", start.elapsed().as_secs_f64());
    }
    let rules = RuleSet::built_in().unwrap();
    let no_var = |_: &str| None;
    let scanner = Scanner::new(&rules, &home, std::env::consts::OS, &no_var).without_docker();
    let mut all = vec![];
    for run in 0..runs {
        let progress = Progress::default();
        let start = Instant::now();
        let report = scanner.scan(std::slice::from_ref(&home), &progress);
        let took = start.elapsed().as_secs_f64();
        let files: u64 = report.items.iter().map(|i| i.size.files).chain(report.worktrees.iter().map(|w| w.size.files)).sum();
        if run == 0 {
            println!("{} folders, {} matches, {} worktrees, {files} files measured", report.folders_looked_at, report.items.len(), report.worktrees.len());
        }
        println!("run {run}: {took:.3} s  {}", steps(&report.steps));
        all.push((took, report.steps));
    }
    all.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (took, each) = all[all.len() / 2];
    println!("median: {took:.3} s  {}", steps(&each));
}

fn steps(took: &[f64; 3]) -> String {
    Step::ALL.iter().zip(took).map(|(step, took)| format!("{step:?} {took:.3}")).collect::<Vec<_>>().join(", ")
}

fn write(path: PathBuf, n: usize) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    // Most files are empty, so the disk this makes stays small.
    fs::write(path, if n.is_multiple_of(8) { vec![b'x'; 2048] } else { vec![] }).unwrap();
}

fn git(folder: &Path, args: &[&str]) {
    let who = ["-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false", "-c", "maintenance.auto=false"];
    let out = Command::new("git").arg("-C").arg(folder).args(who).args(args).output().unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
}

/// A project that builds with npm, Cargo and Gradle at once, so one folder exercises many rules.
fn project(work: &Path, n: usize) {
    let p = work.join(format!("p{n}"));
    for name in ["package.json", "package-lock.json", "Cargo.toml", "Cargo.lock", "settings.gradle", "build.gradle", "gradlew"] {
        write(p.join(name), 1);
    }
    fs::write(p.join(".gitignore"), "node_modules/\ntarget/\nbuild/\n.gradle/\n").unwrap();
    for (m, f) in (0..10).flat_map(|m| (0..5).map(move |f| (m, f))) {
        write(p.join(format!("src/m{m}/f{f}.rs")), 1);
    }
    git(&p, &["init", "-q"]);
    git(&p, &["add", "-A"]);
    git(&p, &["commit", "-q", "-m", "first"]);
    if n.is_multiple_of(10) {
        git(&p, &["worktree", "add", "-q", &format!("../wt{n}"), "-b", &format!("b{n}")]);
    }

    write(p.join("node_modules/.package-lock.json"), 1);
    for k in 0..60 {
        let package = p.join(format!("node_modules/pkg{k}"));
        write(package.join("package.json"), 1);
        write(package.join("index.js"), 0);
        for f in 0..8 {
            write(package.join(format!("lib/f{f}.js")), f + k);
            write(package.join(format!("dist/f{f}.js")), 1);
        }
    }
    write(p.join("target/CACHEDIR.TAG"), 1);
    for f in 0..200 {
        write(p.join(format!("target/debug/deps/f{f}.rlib")), f);
    }
    for (c, f) in (0..10).flat_map(|c| (0..10).map(move |f| (c, f))) {
        write(p.join(format!("target/debug/incremental/c{c}/f{f}.o")), f);
    }
    for app in 0..4 {
        let module = p.join(format!("app{app}"));
        write(module.join("build.gradle"), 1);
        for (d, f) in (0..5).flat_map(|d| (0..10).map(move |f| (d, f))) {
            write(module.join(format!("build/intermediates/d{d}/f{f}.class")), f);
        }
        for f in 0..5 {
            write(module.join(format!("build/outputs/f{f}.txt")), 1);
        }
    }
    write(p.join(".gradle/buildOutputCleanup/cache.properties"), 1);
    write(p.join(".gradle/8.0/fileHashes/fileHashes.bin"), 1);
}
