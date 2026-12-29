//! A made-up computer: a home folder with empty folders in the right places, a scan that says they
//! are large, and 90 days of history. For tests and for pictures of the app.
#![allow(dead_code, clippy::unwrap_used, clippy::indexing_slicing)]

use bb_rules::RuleSet;
use bb_scan::{Item, LeftAlone, Report, Size, Worktree};
use byebytes_app::{shell::Env, work::Program};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};

pub const DAY: u64 = 86_400;

/// Rule, path, days since it was used, gigabytes, and thousands of files.
const FOLDERS: &[(&str, &str, u64, f64, u64)] = &[
    ("rust-target", "code/relay/target", 21, 11.2, 48),
    ("rust-target", "code/ferrite/target", 35, 7.9, 34),
    ("rust-target", "code/archive/raytrace/target", 212, 4.6, 20),
    ("rust-target", "code/notes-cli/target", 64, 1.9, 8),
    ("rust-target", "code/tidepool-core/target", 48, 1.6, 7),
    ("rust-target", "code/wasm-demo/target", 131, 1.1, 5),
    ("rust-target", "code/advent-2025/target", 368, 0.9, 4),
    ("rust-target", "code/ledger/target", 94, 0.7, 3),
    ("rust-target", "code/ferrite-next/target", 3, 3.0, 13),
    ("xcode-derived-data", "Library/Developer/Xcode/DerivedData/Relay-iOS", 15, 9.8, 89),
    ("xcode-derived-data", "Library/Developer/Xcode/DerivedData/Tidepool", 42, 8.1, 73),
    ("xcode-derived-data", "Library/Developer/Xcode/DerivedData/ModuleCache.noindex", 15, 3.2, 29),
    ("xcode-derived-data", "Library/Developer/Xcode/DerivedData/WidgetLab", 120, 2.9, 8),
    ("gradle-build", "code/relay-android/app/build", 9, 9.7, 23),
    ("gradle-build", "code/tidepool-android/build", 51, 6.0, 6),
    ("gradle-build", "code/kmp-shared/build", 83, 3.8, 5),
    ("nextjs", "code/storefront/.next", 22, 3.8, 57),
    ("web-build-output", "code/admin/dist", 73, 2.8, 12),
    ("web-framework-output", "code/storefront-v1/.svelte-kit", 245, 2.6, 9),
    ("node-modules", "code/storefront-v1/node_modules", 245, 6.1, 61),
    ("node-modules", "code/archive/landing/node_modules", 368, 5.6, 52),
    ("node-modules", "code/expo-spike/node_modules", 92, 4.4, 48),
    ("node-modules", "code/docs/node_modules", 118, 3.3, 41),
    ("node-modules", "code/admin/node_modules", 73, 3.2, 39),
    ("node-modules", "work/console/node_modules", 6, 12.6, 88),
    ("xcode-device-support", "Library/Developer/Xcode/iOS DeviceSupport/iPhone17,1 18.2", 150, 7.9, 9),
    ("xcode-device-support", "Library/Developer/Xcode/iOS DeviceSupport/iPhone15,4 17.5", 334, 7.4, 9),
    ("xcode-device-support", "Library/Developer/Xcode/iOS DeviceSupport/Watch7,1 11.2", 210, 3.6, 4),
    ("gradle-caches", "Library/Caches/gradle", 9, 12.4, 77),
    ("npm-cache", ".npm/_cacache", 33, 5.6, 30),
    ("pnpm-store", "Library/pnpm/store", 5, 6.3, 91),
    ("uv-cache", ".cache/uv", 1, 4.8, 60),
    ("cargo-registry", ".cargo/registry", 21, 3.8, 44),
    ("ollama-models", ".ollama/models", 60, 14.7, 1),
    ("huggingface-models", ".cache/huggingface", 35, 8.1, 1),
    ("android-emulators", ".android/avd/Pixel_7_API_34.avd", 182, 9.6, 1),
    ("android-system-images", "Library/Android/sdk/system-images/android-33", 301, 8.4, 1),
];

/// Path, project, days since it was used, gigabytes, what it still holds, and a file that shows it.
type Tree = (&'static str, &'static str, u64, f64, &'static [bb_scan::Reason], Option<&'static str>);

const TREES: &[Tree] = &[
    ("code/relay/.claude/worktrees/relay-agent-3", "relay", 12, 3.1, &[], None),
    ("code/relay-fix-sync", "relay", 22, 2.4, &[], None),
    ("code/storefront-checkout", "storefront", 35, 2.2, &[], None),
    (".cursor/worktrees/ferrite/simd", "ferrite", 42, 1.6, &[], None),
    ("code/relay/.claude/worktrees/relay-agent-1", "relay", 43, 1.2, &[], None),
    ("code/docs-search", "docs", 61, 0.9, &[], None),
    ("code/tidepool-icons", "tidepool", 90, 0.6, &[], None),
    ("code/relay/.claude/worktrees/relay-agent-7", "relay", 1, 3.4, &[bb_scan::Reason::Changes, bb_scan::Reason::NewFiles], Some("src/sync/merge.rs")),
    (".codex/worktrees/ledger-csv", "ledger", 9, 1.8, &[bb_scan::Reason::CommitsOnlyHere], None),
    ("code/storefront-tax", "storefront", 17, 1.1, &[bb_scan::Reason::IgnoredFiles], Some(".env.local")),
];

fn size(gb: f64, files: u64, days: u64) -> Size {
    let bytes = (gb * 1e9) as u64;
    Size { used: bytes, frees: bytes, files, changed: Some(bb_store::now() - days * DAY), ..Size::default() }
}

/// Written the way this system writes paths, as a real scan does.
fn below(home: &Path, path: &str) -> PathBuf {
    path.split('/').fold(home.to_owned(), |all, part| all.join(part))
}

pub fn report(home: &Path, rules: &RuleSet) -> Report {
    let items = FOLDERS.iter().map(|(rule, path, days, gb, files)| {
        let r = rules.rules().iter().find(|r| r.id == *rule).unwrap();
        let path = below(home, path);
        fs::create_dir_all(&path).unwrap();
        // Everything someone works on is a repo.
        if let Some(repo) = path
            .ancestors()
            .find(|a| a.parent().is_some_and(|p| ["code", "archive", "work"].iter().any(|n| p == below(home, n) || p == below(home, "code").join(n))))
        {
            fs::create_dir_all(repo.join(".git")).unwrap();
        }
        let facts: &[&str] = match *rule {
            "rust-target" => &["Cargo.toml sits beside it", "Git ignores it", "Cargo marked it as a cache", "No program has it open"],
            _ => &["The tool that makes it says so", "No program has it open"],
        };
        Item {
            rule: r.id.clone(),
            name: r.name.clone(),
            group: r.group,
            path,
            size: size(*gb, files * 1000 + files * 37 % 1000, *days),
            evidence: facts.iter().map(|f| (*f).to_owned()).collect(),
            notes: if r.group == bb_rules::Group::Look { vec!["A large download to get back".into()] } else { vec![] },
            restore: r.restore.clone(),
        }
    });
    let trees = TREES.iter().map(|(path, repo, days, gb, reasons, file)| {
        let path = below(home, path);
        fs::create_dir_all(&path).unwrap();
        Worktree {
            branch: Some(path.file_name().unwrap().to_string_lossy().into_owned()),
            path,
            repo: home.join("code").join(repo),
            size: size(*gb, 14_000, *days),
            finished: reasons.is_empty(),
            reasons: reasons.to_vec(),
            examples: file.iter().map(|f| (*f).to_owned()).collect(),
            missing: false,
        }
    });
    let left_alone = [
        ("code/geo/target", "Rust target folders", "nothing like Cargo.toml is beside it"),
        ("code/shop/dist", "Web framework output", "Git does not ignore it"),
    ];
    Report {
        items: items.collect(),
        worktrees: trees.collect(),
        left_alone: left_alone.map(|(path, like, why)| LeftAlone { path: below(home, path), looked_like: like.into(), reason: why.into() }).to_vec(),
        folders_looked_at: 412_000,
        ..Report::default()
    }
}

/// Everything the window reads when it opens. The program it would start is not there, so nothing
/// can be removed by accident.
pub fn made_up_computer(at: &Path, with_history: bool) -> Env {
    let home = bb_scan::real_path(at).unwrap().join("home");
    let data = home.join("data");
    fs::create_dir_all(&data).unwrap();
    let rules = Arc::new(RuleSet::built_in().unwrap());
    fs::write(data.join("report.json"), serde_json::to_vec(&report(&home, &rules)).unwrap()).unwrap();
    let env = Env { home, data, program: Program { path: at.join("no-such-program"), vars: vec![] }, rules };
    let store = env.store().unwrap();
    if with_history {
        drop(store);
        history(&env);
    }
    env
}

fn history(env: &Env) {
    use bb_store::{Every, Keep, Settings, Until};
    let store = env.store().unwrap();
    store.save_settings(&Settings { clean: Every::Week, unused_days: 0, ..Settings::default() }).unwrap();
    store.keep(&Keep::Path(env.home.join("work")), Until::Forever).unwrap();
    store.keep(&Keep::Path(below(&env.home, "code/ferrite-next/target")), Until::NextBuild).unwrap();
    store.keep(&Keep::Pattern(format!("{}/code/**/*.sqlite", env.home.display())), Until::Time(bb_store::now() + 30 * DAY)).unwrap();
    drop(store);
    let db = rusqlite::Connection::open(env.file()).unwrap();
    let now = bb_store::now() as i64;
    let gb = 1_000_000_000i64;
    let mut wiggle = 7i64;
    let mut random = move |n: i64| {
        wiggle = wiggle * 16_807 % 2_147_483_647;
        wiggle % n
    };
    db.execute_batch("BEGIN").unwrap();
    // The last scans, for how fast things grow back.
    for days in (0..90i64).rev() {
        db.execute("INSERT INTO scans (time, took_ms, folders, free) VALUES (?, 900, 412000, 0)", [now - days * 86_400]).unwrap();
        let scan = db.last_insert_rowid();
        for (i, (rule, path, _, size, _)) in FOLDERS.iter().enumerate().filter(|(_, f)| f.3 > 3.0) {
            let day = (90 - days + i as i64 * 5) % 30;
            let used = (*size * 1e9) as i64 / 30 * day;
            db.execute(
                "INSERT INTO items (scan, path, rule, name, used, frees, changed, sure) VALUES (?1, ?2, ?3, ?3, ?4, ?4, 0, 1)",
                rusqlite::params![scan, below(&env.home, path).to_str().unwrap(), rule, used],
            )
            .unwrap();
        }
    }
    // Free space every six hours, with a cleanup every few weeks.
    let (mut free, cleanups) = (118 * gb, [(76i64, 64 * gb), (55, 48 * gb), (31, 88 * gb), (12, 41 * gb)]);
    let mut done = cleanups.iter().peekable();
    for step in (0..360i64).rev() {
        let time = now - step * 21_600;
        free = (free - gb / 2 - random(900_000_000) + random(300_000_000)).max(9 * gb);
        if let Some((_, freed)) = done.next_if(|c| c.0 * 4 >= step) {
            clean(&db, env, time - 60, free, *freed, 0);
            free += freed;
        }
        db.execute("INSERT INTO disk_samples VALUES (?, ?, ?)", [time, free, 512 * gb]).unwrap();
    }
    for month in 4..11i64 {
        clean(&db, env, now - month * 30 * 86_400, 40 * gb, (30 + month * 11) * gb, month);
    }
    db.execute_batch("COMMIT").unwrap();
}

fn clean(db: &rusqlite::Connection, env: &Env, time: i64, free: i64, freed: i64, seed: i64) {
    db.execute("INSERT INTO cleanups (started, finished, free_before, free_after) VALUES (?, ?, ?, ?)", [time, time + 40, free, free + freed]).unwrap();
    let cleanup = db.last_insert_rowid();
    let parts = [(0usize, 40), (9, 22), (13, 8 + seed), (19, 14), (28, 9), (33, 7 - seed.min(5))];
    let all: i64 = parts.iter().map(|p| p.1).sum();
    for (i, share) in parts {
        let (rule, path, _, _, files) = FOLDERS[i];
        db.execute(
            "INSERT INTO removals (cleanup, rule, name, path, device, number, files, frees, state, place, changed) VALUES (?1, ?2, ?2, ?3, '1', '1', ?4, ?5, 'removed', '', ?6)",
            rusqlite::params![cleanup, rule, below(&env.home, path).to_str().unwrap(), files as i64 * 1000, freed * share / all, time],
        )
        .unwrap();
    }
}
