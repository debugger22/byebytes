//! What a rule can reach, so that a new version can tell which of its rules go further than before.

use crate::{Group, Rule, WithoutGit};
use serde::{Deserialize, Serialize};

/// Everything that decides whether a rule removes something by itself. It is written down, so a
/// field that is missing in an older file has to mean the same as its default.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct Reach {
    group: Option<Group>,
    folder: Vec<String>,
    places: Vec<String>,
    each: bool,
    beside: Vec<String>,
    contains: Vec<String>,
    git_ignored: bool,
    without_git: WithoutGit,
    npm_script: Option<String>,
    pinned_by: Vec<String>,
    options_in: Vec<String>,
    look_if: Vec<String>,
    repos_inside: bool,
    tool_only: bool,
}

impl Reach {
    /// What a rule reaches on one system.
    pub fn of(rule: &Rule, system: &str) -> Self {
        let setting = rule.setting.map(|s| format!("{s:?}"));
        Self {
            group: Some(rule.group),
            folder: rule.folder.clone(),
            places: rule.places(system).map(str::to_owned).chain(setting).collect(),
            each: rule.each,
            beside: rule.beside.clone(),
            contains: rule.contains.clone(),
            git_ignored: rule.git_ignored,
            without_git: rule.without_git,
            npm_script: rule.npm_script.clone(),
            pinned_by: rule.pinned_by.clone(),
            options_in: rule.options_in.clone(),
            look_if: rule.look_if.clone(),
            repos_inside: rule.repos_inside,
            tool_only: rule.tool_only,
        }
    }

    /// Whether a schedule could ever remove what this finds.
    pub fn goes_by_itself(&self) -> bool {
        matches!(self.group, Some(Group::Rebuild | Group::Download)) && !self.tool_only
    }

    /// Whether this could remove something by itself that `old` would not have.
    pub fn goes_further_than(&self, old: &Self) -> bool {
        let added = |new: &[String], old: &[String]| new.iter().any(|n| !old.contains(n));
        // A demand gets weaker when it is dropped, or when more things meet it.
        let weaker = |new: &[String], old: &[String]| !old.is_empty() && (new.is_empty() || added(new, old));
        self.goes_by_itself()
            && (!old.goes_by_itself()
                || self.group < old.group
                || added(&self.folder, &old.folder)
                || added(&self.places, &old.places)
                || self.each != old.each
                || weaker(&self.beside, &old.beside)
                || weaker(&self.contains, &old.contains)
                || weaker(&self.pinned_by, &old.pinned_by)
                || weaker(&self.options_in, &old.options_in)
                || (old.git_ignored && !self.git_ignored)
                || self.without_git < old.without_git
                || (old.npm_script.is_some() && self.npm_script != old.npm_script)
                || added(&old.look_if, &self.look_if)
                || (self.repos_inside && !old.repos_inside))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RULE: &str = r#"
        id = "rust-target"
        name = "Rust"
        group = "download"
        folder = ["target"]
        beside = ["Cargo.toml"]
        contains = ["CACHEDIR.TAG"]
        git_ignored = true
        pinned_by = ["Cargo.lock"]
        look_if = ["release"]
        restore = "cargo build"
    "#;

    fn reach(from: &str, to: &str) -> Reach {
        assert!(RULE.contains(from), "{from}");
        Reach::of(&toml::from_str(&RULE.replace(from, to)).unwrap(), "linux")
    }

    #[test]
    fn only_what_goes_further_counts() {
        let old = reach("", "");
        assert!(!old.goes_further_than(&old));
        for (from, to) in [
            (r#""download""#, r#""rebuild""#),
            (r#"["target"]"#, r#"["target", "out"]"#),
            (r#"folder = "#, "at.linux = [\"~/.cache/x\"]\nfolder = "),
            (r#"["Cargo.toml"]"#, r#"["Cargo.toml", "x.toml"]"#),
            (r#"contains = ["CACHEDIR.TAG"]"#, ""),
            ("git_ignored = true", ""),
            ("git_ignored = true", "git_ignored = true\nwithout_git = \"sure\""),
            (r#"["Cargo.lock"]"#, "[]"),
            (r#"["release"]"#, "[]"),
            ("git_ignored = true", "git_ignored = true\nrepos_inside = true"),
        ] {
            let new = reach(from, to);
            assert!(new.goes_further_than(&old), "{from} became {to}");
            assert!(!old.goes_further_than(&new), "{to} became {from}");
        }
        for (from, to) in [
            (r#""download""#, r#""look""#),
            ("git_ignored = true", "git_ignored = true\nwithout_git = \"no\""),
            ("git_ignored = true", "git_ignored = true\nnpm_script = \"build\""),
            (r#"["release"]"#, r#"["release", "dist"]"#),
            (r#"folder = "#, "at.windows = [\"~/x\"]\nfolder = "),
            (r#""Rust""#, r#""Rust folders""#),
            ("git_ignored = true", "git_ignored = true\ntool_only = true"),
        ] {
            assert!(!reach(from, to).goes_further_than(&old), "{from} became {to}");
        }
        // Something that was only shown before.
        assert!(old.goes_further_than(&reach(r#""download""#, r#""look""#)));
        assert!(old.goes_further_than(&reach("git_ignored = true", "git_ignored = true\ntool_only = true")));
    }

    #[test]
    fn an_older_file_can_be_read() {
        let old: Reach = serde_json::from_str(r#"{"group":"rebuild","folder":["target"],"from_the_past":1}"#).unwrap();
        assert!(old.goes_by_itself() && old.beside.is_empty());
    }
}
