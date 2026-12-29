//! What a person wants to keep, and whether it covers something.

use bb_store::{Keep, Kept, Until};
use std::{
    fs, io,
    path::{Component, Path, PathBuf},
};

/// An empty file with this name keeps the folder it is in, for everyone who has the project. One that
/// is deeper inside something is found when that is measured, and keeps it as a whole.
pub const KEEP_FILE: &str = bb_scan::KEEP_FILE;

/// Read what a person typed: a folder such as `~/code/app`, or a pattern where `*` stands for any
/// name and `**` for any folders.
pub fn read(text: &str, home: &Path) -> Option<Keep> {
    let text = text.trim();
    let whole = match text.strip_prefix('~') {
        Some("") => home.to_str()?.to_owned(),
        Some(rest) if rest.starts_with(['/', '\\']) => format!("{}{rest}", home.to_str()?),
        _ => text.to_owned(),
    };
    // Everything in a folder is the same as the folder, and that also covers its worktrees.
    let plain = whole.strip_suffix("/**").or_else(|| whole.strip_suffix("\\**")).unwrap_or(&whole);
    if !plain.contains('*') {
        let path = PathBuf::from(plain);
        if path.is_absolute() && path.parent().is_some() {
            // The way the disk spells it, because `~/Code` and `~/code` are often the same folder.
            return Some(Keep::Path(bb_scan::real_path(&path).unwrap_or_else(|| path.components().collect())));
        }
    }
    // Without any name in it, a pattern would keep the whole computer.
    whole.split(['/', '\\']).any(|p| p.chars().any(|c| c != '*')).then_some(Keep::Pattern(whole))
}

/// Whether the list covers a folder that `rule` found. `changed` is when it last changed.
pub fn covers(keeps: &[Kept], path: &Path, rule: &str, repo: Option<&Path>, changed: Option<u64>) -> bool {
    has_keep_file(path) || repo.is_some_and(has_keep_file) || keeps.iter().any(|kept| covers_one(kept, path, rule, repo, changed))
}

pub fn covers_one(kept: &Kept, path: &Path, rule: &str, repo: Option<&Path>, changed: Option<u64>) -> bool {
    // It was built again after this was added. Without a date, nobody can say so.
    if kept.until == Until::NextBuild && changed.is_some_and(|t| t > kept.added) {
        return false;
    }
    match &kept.keep {
        Keep::Rule(kept) => kept == rule,
        // Keeping a project keeps its worktrees too, wherever they are.
        Keep::Path(kept) => path.starts_with(kept) || kept.starts_with(path) || repo.is_some_and(|r| r.starts_with(kept)),
        Keep::Pattern(text) => {
            let pattern = Pattern::new(text);
            pattern.matches(path) || repo.is_some_and(|r| pattern.matches(r))
        }
    }
}

fn has_keep_file(path: &Path) -> bool {
    path.ancestors().any(|a| a.join(KEEP_FILE).symlink_metadata().is_ok())
}

/// Capitals make no difference, because on most disks they do not. At worst this keeps too much.
struct Pattern(Vec<String>);

impl Pattern {
    fn new(text: &str) -> Self {
        let mut parts: Vec<String> = text.split(['/', '\\']).filter(|p| !p.is_empty()).map(str::to_lowercase).collect();
        // `node_modules` alone means any folder with that name.
        let rooted = text.starts_with(['/', '\\']) || parts.first().is_some_and(|p| p.ends_with(':'));
        if !rooted {
            parts.insert(0, "**".into());
        }
        Self(parts)
    }

    fn start(&self) -> Vec<bool> {
        let mut at = vec![false; self.0.len() + 1];
        if let Some(first) = at.first_mut() {
            *first = true;
        }
        self.skip(&mut at);
        at
    }

    /// `**` also stands for no folder at all.
    fn skip(&self, at: &mut [bool]) {
        for (i, part) in self.0.iter().enumerate() {
            if *part == "**" && at.get(i) == Some(&true) {
                at.iter_mut().skip(i + 1).take(1).for_each(|next| *next = true);
            }
        }
    }

    /// Go one name deeper.
    fn step(&self, at: &[bool], name: &str) -> Vec<bool> {
        let name = name.to_lowercase();
        let mut next = vec![false; at.len()];
        for (i, part) in self.0.iter().enumerate().filter(|(i, _)| at.get(*i) == Some(&true)) {
            let to = if *part == "**" { i } else { i + 1 };
            if *part == "**" || bb_rules::name_matches(part, &name) {
                next.iter_mut().skip(to).take(1).for_each(|n| *n = true);
            }
        }
        self.skip(&mut next);
        next
    }

    fn done(at: &[bool]) -> bool {
        at.last() == Some(&true)
    }

    /// Where the pattern is after a whole path, or `None` if it already matched on the way.
    fn follow(&self, path: &Path) -> Option<Vec<bool>> {
        let mut at = self.start();
        for part in path.components() {
            let name = match part {
                Component::Normal(name) => name.to_string_lossy(),
                Component::Prefix(p) => p.as_os_str().to_string_lossy(),
                _ => continue,
            };
            at = self.step(&at, &name);
            if Self::done(&at) {
                return None;
            }
        }
        Some(at)
    }

    /// The path itself, or any folder around it.
    fn matches(&self, path: &Path) -> bool {
        self.follow(path).is_none()
    }
}

/// Something inside a folder that a pattern keeps, such as `**/*.sqlite`. The folder can only go as
/// a whole, so it then has to stay.
pub fn inside(keeps: &[Kept], folder: &Path) -> io::Result<Option<PathBuf>> {
    let patterns: Vec<Pattern> = keeps.iter().filter_map(|k| if let Keep::Pattern(text) = &k.keep { Some(Pattern::new(text)) } else { None }).collect();
    let mut start = vec![];
    for pattern in &patterns {
        match pattern.follow(folder) {
            Some(at) => start.push(at),
            None => return Ok(Some(folder.to_owned())),
        }
    }
    if patterns.is_empty() {
        return Ok(None);
    }
    // One walk for all patterns, however many there are: the folder can hold a million files.
    let mut todo = vec![(folder.to_owned(), start)];
    while let Some((folder, at)) = todo.pop() {
        for entry in fs::read_dir(&folder)? {
            let entry = entry?;
            let name = entry.file_name();
            let name = name.to_string_lossy();
            let next: Vec<Vec<bool>> = patterns.iter().zip(&at).map(|(pattern, at)| pattern.step(at, &name)).collect();
            if next.iter().any(|at| Pattern::done(at)) {
                return Ok(Some(entry.path()));
            }
            if next.iter().any(|at| at.contains(&true)) && entry.file_type()?.is_dir() {
                todo.push((entry.path(), next));
            }
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn matches(pattern: &str, path: &str) -> bool {
        Pattern::new(pattern).matches(Path::new(path))
    }

    #[test]
    fn patterns_match_whole_names() {
        for (pattern, path) in [
            ("**/node_modules", "/code/app/node_modules"),
            ("node_modules", "/code/app/node_modules/x"),
            ("/code/*/target", "/code/app/target"),
            ("/code/**/target", "/code/target"),
            ("/code/**/target", "/code/a/b/c/target/debug"),
            ("/code/app-*", "/code/app-one/target"),
            ("/Code/App", "/code/app/target"),
            ("**/a/**/b/**", "/a/x/b"),
        ] {
            assert!(matches(pattern, path), "{pattern} {path}");
        }
        for (pattern, path) in [
            ("**/node_modules", "/code/app/old_node_modules"),
            ("/code/*/target", "/code/a/b/target"),
            ("/code/*/target", "/code/app"),
            ("/code/app-*", "/work/code/app-one"),
            ("/target", "/code/target"),
        ] {
            assert!(!matches(pattern, path), "{pattern} {path}");
        }
        // Many stars must not take forever.
        assert!(!matches(&"**/a/".repeat(60), &"/a".repeat(59)));
    }

    #[cfg(unix)]
    #[test]
    fn typed_text_becomes_a_folder_or_a_pattern() {
        let home = Path::new("/home/me");
        let path = |p: &str| Some(Keep::Path(p.into()));
        assert_eq!(read(" ~/code/app/ ", home), path("/home/me/code/app"));
        assert_eq!(read("~/code/app/**", home), path("/home/me/code/app"));
        assert_eq!(read("~", home), path("/home/me"));
        assert_eq!(read("~/code/*/target", home), Some(Keep::Pattern("/home/me/code/*/target".into())));
        assert_eq!(read("node_modules", home), Some(Keep::Pattern("node_modules".into())));
        assert_eq!(read("~other/x", home), Some(Keep::Pattern("~other/x".into())));
        for bad in ["", "  ", "*", "**", "/**", "/", "**/*"] {
            assert_eq!(read(bad, home), None, "{bad}");
        }
    }

    #[test]
    fn files_inside_are_found() {
        let temp = tempfile::tempdir().unwrap();
        let folder = temp.path().join("app/target");
        fs::create_dir_all(folder.join("debug/deep")).unwrap();
        fs::write(folder.join("debug/deep/data.sqlite"), "").unwrap();
        let keep = |text: &str| [Kept { keep: Keep::Pattern(text.into()), added: 0, until: Until::Forever }];
        assert_eq!(inside(&keep("**/*.sqlite"), &folder).unwrap(), Some(folder.join("debug/deep/data.sqlite")));
        assert_eq!(inside(&keep("**/*.db"), &folder).unwrap(), None);
        assert_eq!(inside(&keep("/somewhere/else/*.sqlite"), &folder).unwrap(), None);
        assert!(inside(&keep("**/*.sqlite"), &temp.path().join("gone")).is_err());
    }
}
