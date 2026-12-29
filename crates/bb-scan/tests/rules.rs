//! Every rule against the folders in `rules/tests`, and against the same folders with each piece of
//! evidence taken away.
#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

use bb_rules::{Group, RuleSet};
use bb_scan::{Item, Progress, Scanner, real_path};
use serde::Deserialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct Case {
    rule: Option<String>,
    why: Option<String>,
    finds: Option<String>,
    leaves: Option<String>,
    /// Only what is needed. Taking any one away must stop the match.
    files: Vec<String>,
    /// Files that are not evidence, such as lockfiles.
    #[serde(default)]
    also: Vec<String>,
    #[serde(default)]
    text: BTreeMap<String, String>,
    system: Option<String>,
    /// It must be found, but only for someone to look at.
    #[serde(default)]
    look: bool,
}

#[derive(Deserialize)]
struct Cases {
    case: Vec<Case>,
}

fn cases() -> Vec<Case> {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../rules/tests");
    let files = fs::read_dir(folder).unwrap().map(|e| e.unwrap().path());
    files.flat_map(|p| toml::from_str::<Cases>(&fs::read_to_string(&p).unwrap()).unwrap_or_else(|e| panic!("{}: {e}", p.display())).case).collect()
}

fn write(base: &Path, home: &Path, file: &str, text: Option<&String>) {
    let path = place(base, home, file);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text.map_or("x", String::as_str)).unwrap();
}

fn place(base: &Path, home: &Path, file: &str) -> PathBuf {
    file.strip_prefix("~/").map_or_else(|| base.join(file), |f| home.join(f))
}

fn git(folder: &Path, args: &[&str]) {
    let who =
        ["-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false", "-c", "maintenance.auto=false", "-c", "core.autocrlf=false"];
    let out = Command::new("git").arg("-C").arg(folder).args(who).args(args).output().unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
}

fn scan(home: &Path, system: &str, roots: &[PathBuf]) -> Vec<Item> {
    let rules = RuleSet::built_in().unwrap();
    let local = home.join("AppData/Local").to_str().unwrap().to_owned();
    let var = move |n: &str| (n == "LOCALAPPDATA").then(|| local.clone());
    Scanner::new(&rules, home, system, &var).without_docker().scan(roots, &Progress::default()).items
}

#[test]
fn every_rule_has_a_case() {
    let rules = RuleSet::built_in().unwrap();
    let have: BTreeSet<String> = cases().into_iter().filter_map(|c| c.rule).collect();
    let need: BTreeSet<String> = rules.rules().iter().map(|r| r.id.clone()).collect();
    assert_eq!(have, need);
}

#[test]
fn fixed_places() {
    let rules = RuleSet::built_in().unwrap();
    for case in cases().iter().filter(|c| c.finds.as_ref().is_some_and(|f| f.starts_with('~'))) {
        let id = case.rule.as_deref().unwrap();
        let system = case.system.as_deref().unwrap_or("linux");
        // First with everything, then with each file taken away.
        for without in std::iter::once(None).chain(case.files.iter().map(Some)) {
            let temp = tempfile::tempdir().unwrap();
            let home = real_path(temp.path()).unwrap().join("home");
            let target = place(&home, &home, case.finds.as_ref().unwrap());
            fs::create_dir_all(&target).unwrap();
            for file in case.files.iter().filter(|f| Some(*f) != without) {
                write(&home, &home, file, case.text.get(file));
            }
            let found = scan(&home, system, &[]);
            let hit = found.iter().find(|i| i.path == target);
            assert_eq!(hit.is_some_and(|i| i.rule == id), without.is_none(), "{id} without {without:?}: {found:?}");
            if let Some(hit) = hit {
                assert_eq!(hit.group, rules.rules().iter().find(|r| r.id == id).unwrap().group);
            }
        }
    }
}

#[test]
fn project_folders() {
    let temp = tempfile::tempdir().unwrap();
    let base = real_path(temp.path()).unwrap();
    let (home, code) = (base.join("home"), base.join("code"));
    fs::create_dir_all(&home).unwrap();
    let mut expected: Vec<(String, PathBuf, Option<String>, bool)> = vec![];
    let mut make = |name: String, case: &Case, without: Option<&String>, ignore: bool, track: bool, want: bool| {
        let repo = code.join(name);
        let folder = case.finds.as_ref().or(case.leaves.as_ref()).unwrap();
        fs::create_dir_all(repo.join(folder)).unwrap();
        for file in case.files.iter().chain(&case.also).filter(|f| Some(*f) != without) {
            write(&repo, &home, file, case.text.get(file));
        }
        write(&repo, &home, &format!("{folder}/some-output"), None);
        git(&repo, &["init", "-q"]);
        if ignore {
            fs::write(repo.join(".gitignore"), format!("/{folder}/\n")).unwrap();
        }
        if track {
            git(&repo, &["add", "-f", &format!("{folder}/some-output")]);
        }
        expected.push((case.why.clone().unwrap_or_default(), repo.join(folder), case.rule.clone().filter(|_| want), case.look));
    };
    for (n, case) in cases().iter().filter(|c| c.finds.as_ref().or(c.leaves.as_ref()).is_some_and(|f| !f.starts_with('~'))).enumerate() {
        let good = case.rule.is_some();
        make(format!("{n}-all"), case, None, true, false, good);
        if good {
            make(format!("{n}-not-ignored"), case, None, false, false, false);
            make(format!("{n}-tracked"), case, None, true, true, false);
            for (i, file) in case.files.iter().enumerate() {
                make(format!("{n}-without-{i}"), case, Some(file), true, false, false);
            }
        }
    }
    let found = scan(&home, "linux", &[code]);
    for (why, path, want, look) in &expected {
        let hit = found.iter().find(|i| &i.path == path);
        assert_eq!(hit.map(|i| &i.rule), want.as_ref(), "{} {why}", path.display());
        assert!(hit.is_none_or(|i| (i.group == Group::Look) == *look && i.size.files > 0), "{hit:?}");
    }
    assert!(expected.len() > 45, "{}", expected.len());
    assert_eq!(found.len(), expected.iter().filter(|e| e.2.is_some()).count(), "found something no case expects");
}

#[test]
fn outside_git_the_other_evidence_must_be_enough() {
    let temp = tempfile::tempdir().unwrap();
    let base = real_path(temp.path()).unwrap();
    for f in ["code/a/Cargo.toml", "code/a/target/CACHEDIR.TAG", "code/b/package.json", "code/b/.svelte-kit/x"] {
        write(&base, &base, f, None);
    }
    let found = scan(&base.join("home"), "linux", &[base.join("code")]);
    assert_eq!(found.iter().map(|i| i.path.clone()).collect::<Vec<_>>(), [base.join("code/a/target")]);
}

/// A package that came with its `dist` and `node_modules`, as from a release page or a build runner.
/// Nothing here was made on this computer, whether or not a repo around it ignores all of it.
#[test]
fn what_was_downloaded_as_it_is_stays() {
    for in_ignored_folder in [false, true] {
        let temp = tempfile::tempdir().unwrap();
        let base = real_path(temp.path()).unwrap();
        let code = base.join("code");
        let build = r#"{"scripts":{"build":"tsc"}}"#;
        write(&code, &base, "tools/checkout/package.json", Some(&build.to_owned()));
        for f in ["dist/index.js", "package-lock.json", "node_modules/.package-lock.json", ".next/BUILD_ID", ".svelte-kit/x"] {
            write(&code, &base, &format!("tools/checkout/{f}"), None);
        }
        for f in ["Cargo.toml", "target/CACHEDIR.TAG", "tmp/cache/bootsnap/load-path-cache"] {
            write(&code, &base, &format!("tools/mine/{f}"), None);
        }
        if in_ignored_folder {
            git(&code, &["init", "-q"]);
            fs::write(code.join(".gitignore"), "tools/\n").unwrap();
        }
        let mut found: Vec<_> = scan(&base.join("home"), "linux", std::slice::from_ref(&code))
            .into_iter()
            .map(|i| (i.path.strip_prefix(&code).unwrap().to_owned(), i.group))
            .collect();
        found.sort();
        let mut want = vec![("tools/checkout/.next", Group::Look), ("tools/checkout/node_modules", Group::Look), ("tools/mine/target", Group::Rebuild)];
        if in_ignored_folder {
            // That Git ignores it is the second piece of evidence.
            want.push(("tools/mine/tmp/cache", Group::Rebuild));
        }
        assert_eq!(found, want.into_iter().map(|(p, g)| (PathBuf::from(p), g)).collect::<Vec<_>>(), "{in_ignored_folder}");
    }
}

#[test]
fn dates_far_ahead_do_not_count() {
    let temp = tempfile::tempdir().unwrap();
    let base = real_path(temp.path()).unwrap();
    let day = Duration::from_secs(86_400);
    let (old, ahead) = (SystemTime::now() - 30 * day, SystemTime::now() + 3_650 * day);
    for (file, time) in [("Cargo.toml", old), ("target/CACHEDIR.TAG", old), ("target/tool", ahead)] {
        write(&base.join("code"), &base, file, None);
        fs::OpenOptions::new().append(true).open(base.join("code").join(file)).unwrap().set_modified(time).unwrap();
    }
    let found = scan(&base.join("home"), "linux", &[base.join("code")]);
    assert_eq!(found[0].size.changed, Some(old.duration_since(UNIX_EPOCH).unwrap().as_secs()));
}

#[test]
fn missing_lockfile_or_a_repo_inside_means_someone_must_look() {
    let temp = tempfile::tempdir().unwrap();
    let base = real_path(temp.path()).unwrap();
    let files = [
        "a/package.json",
        "a/node_modules/.package-lock.json",
        "b/package.json",
        "b/yarn.lock",
        "b/packages/x/package.json",
        "b/packages/x/node_modules/.bin/y",
        "c/Cargo.toml",
        "c/target/CACHEDIR.TAG",
        "c/target/work/.git/HEAD",
    ];
    for f in files {
        write(&base.join("code"), &base, f, None);
    }
    for repo in ["a", "b", "c"] {
        let repo = base.join("code").join(repo);
        git(&repo, &["init", "-q"]);
        fs::write(repo.join(".gitignore"), "node_modules\ntarget\n").unwrap();
    }
    let found = scan(&base.join("home"), "linux", &[base.join("code")]);
    let group = |p: &str| found.iter().find(|i| i.path == base.join("code").join(p)).unwrap().group;
    assert_eq!(group("a/node_modules"), Group::Look);
    assert_eq!(group("b/packages/x/node_modules"), Group::Download);
    assert_eq!(group("c/target"), Group::Look);
}

#[cfg(unix)]
#[test]
fn links_are_not_followed_and_shared_files_are_not_counted_as_freed() {
    use std::os::unix::fs::symlink;
    let temp = tempfile::tempdir().unwrap();
    let base = real_path(temp.path()).unwrap();
    let code = base.join("code");
    write(&code, &base, "Cargo.toml", None);
    write(&code, &base, "target/CACHEDIR.TAG", None);
    write(&code, &base, "other/Cargo.toml", None);
    write(&base, &base, "precious/CACHEDIR.TAG", None);
    let big = vec![7u8; 1 << 20];
    fs::write(base.join("precious/big"), &big).unwrap();
    fs::write(code.join("target/both-names-inside"), &big).unwrap();
    fs::hard_link(code.join("target/both-names-inside"), code.join("target/second-name")).unwrap();
    fs::write(base.join("kept"), &big).unwrap();
    fs::hard_link(base.join("kept"), code.join("target/also-kept-elsewhere")).unwrap();
    symlink(base.join("precious"), code.join("target/link")).unwrap();
    symlink(base.join("precious"), code.join("other/target")).unwrap();
    symlink(&code, code.join("target/loop")).unwrap();

    let found = scan(&base.join("home"), "linux", std::slice::from_ref(&code));
    assert_eq!(found.len(), 1, "{found:?}");
    let size = found[0].size;
    assert!((2 << 20..(2 << 20) + 65536).contains(&size.used), "{size:?}");
    assert!((1 << 20..(1 << 20) + 65536).contains(&size.frees), "{size:?}");
}

#[test]
fn odd_folder_names() {
    let temp = tempfile::tempdir().unwrap();
    let base = real_path(temp.path()).unwrap();
    let names = ["[id]", "with space", "-dash", "caf\u{e9}", "a'b"];
    for name in names {
        write(&base.join("code"), &base, &format!("{name}/Cargo.toml"), None);
        write(&base.join("code"), &base, &format!("{name}/target/CACHEDIR.TAG"), None);
    }
    git(&base.join("code"), &["init", "-q"]);
    fs::write(base.join("code/.gitignore"), "target\n").unwrap();
    assert_eq!(scan(&base.join("home"), "linux", &[base.join("code")]).len(), names.len());
}
