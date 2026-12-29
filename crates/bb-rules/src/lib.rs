//! Cleaning rules: what they look like, and the checks every rule must pass.
//!
//! A rule is data. It can name folders and the evidence that proves what they are, but removing one
//! never runs anything. `RuleSet::parse` refuses a rule that relies on a folder's name alone. The
//! only programs a rule can name are package managers, for a person who wakes a project.

mod reach;

pub use reach::Reach;

use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
    path::{Component, Path, PathBuf},
};

/// How something comes back after it is removed.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Group {
    /// The next build makes it again.
    Rebuild,
    /// A tool downloads it again.
    Download,
    /// Never automatic. Someone has to look and choose it.
    Look,
    /// Only its size is shown. It is never removed.
    Report,
}

/// A place that a tool's own settings point to.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Setting {
    /// `CARGO_TARGET_DIR`, or `build.target-dir` in Cargo's own config.
    CargoTargetDir,
}

/// How `byebytes wake` downloads something again. It is shown to a person before it first runs.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Wake {
    /// Any of these, beside the folder or in a parent folder. It runs where the file is.
    pub with: Vec<String>,
    /// Programs and their words, one after the other. No shell reads them. `{python}` is the
    /// system's Python, `{folder}` the folder's name, and `{scripts}` is `bin`, or `Scripts` on
    /// Windows.
    pub run: Vec<String>,
}

/// What a rule may start.
const INSTALLERS: &[&str] =
    &["bun", "bundle", "composer", "mix", "npm", "pdm", "pipenv", "pnpm", "pod", "poetry", "terraform", "uv", "yarn", "{python}", "{folder}/{scripts}/python"];

/// What a match means when Git says nothing about the folder itself, because there is no repo, or
/// because it ignores the whole project. Then it may be something that was downloaded as it is.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum WithoutGit {
    /// The same. Only the tool itself, on this computer, leaves what `contains` asks for.
    Sure,
    /// Someone has to look.
    #[default]
    Look,
    /// Nothing. The other evidence fits any folder.
    No,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    /// The family of tools it belongs to, such as "Rust". It comes from the file the rule is in.
    #[serde(skip)]
    pub stack: &'static str,
    /// Short and permanent, such as `rust-target`.
    pub id: String,
    /// What people see, such as "Rust target folders".
    pub name: String,
    pub group: Group,
    /// Folder names to look for inside projects.
    #[serde(default)]
    pub folder: Vec<String>,
    /// Fixed places, by system: `any`, `macos`, `linux` or `windows`.
    #[serde(default)]
    pub at: BTreeMap<String, Vec<String>>,
    /// A place found through a tool's settings.
    pub setting: Option<Setting>,
    /// List each folder inside `at` by itself.
    #[serde(default)]
    pub each: bool,
    /// Evidence: one of these sits beside the folder.
    #[serde(default)]
    pub beside: Vec<String>,
    /// Evidence: one of these is inside the folder.
    #[serde(default)]
    pub contains: Vec<String>,
    /// Evidence: Git ignores the folder and tracks nothing in it.
    #[serde(default)]
    pub git_ignored: bool,
    #[serde(default)]
    pub without_git: WithoutGit,
    /// Evidence: `package.json` beside the folder has this script.
    pub npm_script: Option<String>,
    /// Without one of these here or in a parent folder, versions could change, so the group becomes Look.
    #[serde(default)]
    pub pinned_by: Vec<String>,
    /// Without one of these beside it, the options it was made with are written down only inside the
    /// folder, so the group becomes Look.
    #[serde(default)]
    pub options_in: Vec<String>,
    /// Things inside that someone may want to keep. Finding one makes the group Look.
    #[serde(default)]
    pub look_if: Vec<String>,
    /// Git repos inside are normal here. For any other rule, finding one means someone has to look.
    #[serde(default)]
    pub repos_inside: bool,
    /// Programs that can make it again. One of them must be installed, or be in the project, before
    /// Byebytes offers this in one click.
    #[serde(default)]
    pub made_by: Vec<String>,
    /// The tool that made these keeps its own list of them, so only that tool may remove one.
    #[serde(default)]
    pub tool_only: bool,
    /// How to get it back, in words or as a command to show. Never run.
    pub restore: String,
    /// How to get it back when a person wakes the project. The first one that fits counts.
    #[serde(default)]
    pub wake: Vec<Wake>,
}

impl Rule {
    /// Downloads that every project on the computer uses, such as Gradle's. Their dates say when
    /// something was downloaded, not when a build last needed it.
    pub fn is_shared_download(&self) -> bool {
        self.group == Group::Download && self.folder.is_empty()
    }
}

impl Rule {
    /// The kinds of evidence this rule asks for. The folder's name is not one of them.
    pub fn evidence_kinds(&self) -> usize {
        [!self.beside.is_empty(), !self.contains.is_empty(), self.git_ignored, self.npm_script.is_some(), !self.at.is_empty() || self.setting.is_some()]
            .into_iter()
            .filter(|asked| *asked)
            .count()
    }

    /// The fixed places for one system, not yet expanded.
    pub fn places(&self, system: &str) -> impl Iterator<Item = &str> {
        ["any", system].into_iter().filter_map(|key| self.at.get(key)).flatten().map(String::as_str)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RuleError {
    pub rule: String,
    pub problem: String,
}

impl fmt::Display for RuleError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.rule, self.problem)
    }
}

impl std::error::Error for RuleError {}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RuleFile {
    #[serde(default)]
    rule: Vec<Rule>,
}

#[derive(Clone, Debug, Default)]
pub struct RuleSet {
    rules: Vec<Rule>,
}

/// The rules that ship inside the app, so it works without a network.
const BUILT_IN: &[(&str, &str, &str)] = &[
    ("beam.toml", "Elixir and Erlang", include_str!("../../../rules/beam.toml")),
    ("dotnet.toml", ".NET", include_str!("../../../rules/dotnet.toml")),
    ("editors.toml", "Editors and package managers", include_str!("../../../rules/editors.toml")),
    ("flutter.toml", "Flutter and Dart", include_str!("../../../rules/flutter.toml")),
    ("games.toml", "Game engines", include_str!("../../../rules/games.toml")),
    ("go.toml", "Go", include_str!("../../../rules/go.toml")),
    ("languages.toml", "Haskell, OCaml, Scala, Zig and others", include_str!("../../../rules/languages.toml")),
    ("native.toml", "C and C++", include_str!("../../../rules/native.toml")),
    ("php.toml", "PHP", include_str!("../../../rules/php.toml")),
    ("ruby.toml", "Ruby", include_str!("../../../rules/ruby.toml")),
    ("agents.toml", "Git and agents", include_str!("../../../rules/agents.toml")),
    ("android.toml", "Android, Java and Kotlin", include_str!("../../../rules/android.toml")),
    ("apple.toml", "Apple", include_str!("../../../rules/apple.toml")),
    ("cloud.toml", "Containers and infrastructure", include_str!("../../../rules/cloud.toml")),
    ("javascript.toml", "JavaScript and TypeScript", include_str!("../../../rules/javascript.toml")),
    ("python.toml", "Python and AI", include_str!("../../../rules/python.toml")),
    ("rust.toml", "Rust", include_str!("../../../rules/rust.toml")),
];

impl RuleSet {
    pub fn built_in() -> Result<Self, RuleError> {
        let mut all = Self::default();
        for (file, stack, text) in BUILT_IN {
            all.rules.extend(Self::parse_unchecked(file, text)?.into_iter().map(|rule| Rule { stack, ..rule }));
        }
        all.check()?;
        Ok(all)
    }

    pub fn parse(text: &str) -> Result<Self, RuleError> {
        let set = Self { rules: Self::parse_unchecked("rules", text)? };
        set.check()?;
        Ok(set)
    }

    fn parse_unchecked(file: &str, text: &str) -> Result<Vec<Rule>, RuleError> {
        toml::from_str::<RuleFile>(text).map(|f| f.rule).map_err(|e| RuleError { rule: file.into(), problem: e.to_string() })
    }

    pub fn rules(&self) -> &[Rule] {
        &self.rules
    }

    fn check(&self) -> Result<(), RuleError> {
        let mut seen = BTreeSet::new();
        for rule in &self.rules {
            let fail = |problem: &str| Err(RuleError { rule: rule.id.clone(), problem: problem.into() });
            if rule.id.is_empty() || !rule.id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-') {
                return fail("the id must use only a-z, 0-9 and -");
            }
            if !seen.insert(&rule.id) {
                return fail("another rule already has this id");
            }
            let by_name = !rule.folder.is_empty();
            let by_place = !rule.at.is_empty() || rule.setting.is_some();
            if by_name == by_place {
                return fail("give either folder names, or places (at or setting), but not both");
            }
            if rule.group != Group::Report && rule.evidence_kinds() < 2 {
                return fail("a name or a place alone is not enough: at least two kinds of evidence are needed");
            }
            if rule.at.keys().any(|k| !matches!(k.as_str(), "any" | "macos" | "linux" | "windows")) {
                return fail("places must be under any, macos, linux or windows");
            }
            if rule.folder.iter().any(|n| n.is_empty() || n.contains(['/', '\\', '*']) || off_limits_name(n)) {
                return fail("folder names must be exact names, and not one that is off limits");
            }
            let inside = |p: &String| Path::new(p).components().any(|c| !matches!(c, Component::Normal(_)));
            if rule.contains.iter().chain(&rule.look_if).any(inside) || rule.beside.iter().any(|p| p.contains(['/', '\\'])) {
                return fail("evidence must stay inside or beside the folder");
            }
            if !rule.wake.is_empty() && (!by_name || rule.group != Group::Download) {
                return fail("only something that is downloaded into a project can be woken");
            }
            let safe = |c: char| c.is_ascii_alphanumeric() || "-_.={}/".contains(c);
            for wake in &rule.wake {
                if wake.with.is_empty() || wake.with.iter().any(|f| f.is_empty() || f.contains(['/', '\\', '*'])) {
                    return fail("wake needs exact file names");
                }
                let runs = |line: &String| line.split(' ').next().is_some_and(|p| INSTALLERS.contains(&p)) && line.chars().all(|c| c == ' ' || safe(c));
                if wake.run.is_empty() || !wake.run.iter().all(runs) {
                    return fail("wake can only start a package manager, with plain words");
                }
            }
            if rule.at.values().flatten().any(|p| p.contains("..") || !(p.starts_with('~') || p.starts_with("${"))) {
                return fail("places must start with ~ or a ${VARIABLE}, and cannot use ..");
            }
        }
        Ok(())
    }
}

/// Folder names that no rule may match, and that nothing may be removed from.
pub fn off_limits_name(name: &str) -> bool {
    const NAMES: &[&str] = &[
        ".git",
        ".hg",
        ".svn",
        ".jj",
        ".ssh",
        ".gnupg",
        ".aws",
        ".kube",
        ".password-store",
        "Keychains",
        "Mobile Documents",
        "CloudStorage",
        "Dropbox",
        "OneDrive",
        "Google Drive",
        "iCloudDrive",
        "Time Machine Backups",
        ".Trash",
        ".Trashes",
        // Where Byebytes itself puts things that are on hold.
        ".byebytes-held",
    ];
    NAMES.iter().any(|n| n.eq_ignore_ascii_case(name))
}

/// Whether a path is somewhere no rule may touch, whatever the rule says.
pub fn off_limits(path: &Path, home: &Path) -> bool {
    if !path.is_absolute() || path.components().any(|c| matches!(c, Component::ParentDir | Component::CurDir)) {
        return true;
    }
    // The disk, the home folder, and every folder above it.
    if home.starts_with(path) || path.components().filter(|c| matches!(c, Component::Normal(_))).count() < 2 {
        return true;
    }
    path.components().any(|c| matches!(c, Component::Normal(n) if n.to_str().is_none_or(off_limits_name)))
}

/// Match one file name against a pattern where `*` stands for any characters.
pub fn name_matches(pattern: &str, name: &str) -> bool {
    let mut parts = pattern.split('*');
    let first = parts.next().unwrap_or_default();
    let Some(mut rest) = name.strip_prefix(first) else { return false };
    let mut parts: Vec<&str> = parts.collect();
    let Some(last) = parts.pop() else { return rest.is_empty() };
    for part in parts {
        match rest.find(part) {
            Some(at) => rest = rest.get(at + part.len()..).unwrap_or_default(),
            None => return false,
        }
    }
    rest.ends_with(last)
}

/// Turn `~` and `${NAME:-default}` into a real path. `None` if a variable is missing and has no default.
pub fn expand(place: &str, home: &Path, var: &dyn Fn(&str) -> Option<String>) -> Option<PathBuf> {
    let text = match place.strip_prefix("${") {
        Some(rest) => {
            let (inside, after) = rest.split_once('}')?;
            let (name, default) = inside.split_once(":-").map_or((inside, None), |(n, d)| (n, Some(d)));
            let value = var(name).filter(|v| !v.trim().is_empty()).or_else(|| default.map(str::to_owned))?;
            format!("{value}{after}")
        }
        None => place.to_owned(),
    };
    let path = match text.strip_prefix('~') {
        Some(rest) => home.join(rest.trim_start_matches(['/', '\\'])),
        None => PathBuf::from(text),
    };
    path.is_absolute().then_some(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(extra: &str) -> Result<RuleSet, RuleError> {
        RuleSet::parse(&format!("[[rule]]\nid = \"x\"\nname = \"X\"\ngroup = \"rebuild\"\nrestore = \"build\"\n{extra}"))
    }

    #[test]
    fn built_in_rules_are_valid_and_all_listed() {
        assert!(RuleSet::built_in().unwrap().rules().len() > 20);
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../rules");
        let on_disk: BTreeSet<_> =
            std::fs::read_dir(folder).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).filter(|n| n.ends_with(".toml")).collect();
        assert_eq!(on_disk, BUILT_IN.iter().map(|(n, _, _)| n.to_string()).collect());
    }

    #[test]
    fn a_name_alone_is_refused() {
        for bad in ["folder = [\"target\"]", "folder = [\"target\"]\nbeside = [\"Cargo.toml\"]", "at.any = [\"~/x\"]"] {
            assert!(rule(bad).unwrap_err().problem.contains("evidence"), "{bad}");
        }
        assert!(rule("folder = [\"target\"]\nbeside = [\"Cargo.toml\"]\ngit_ignored = true").is_ok());
    }

    #[test]
    fn dangerous_rules_are_refused() {
        let ok = "beside = [\"a\"]\ngit_ignored = true\n";
        for bad in [
            "folder = [\".git\"]",
            "folder = [\".SSH\"]",
            "folder = [\"*\"]",
            "folder = [\"a/b\"]",
            "folder = [\"\"]",
            "at.any = [\"/etc\"]",
            "at.any = [\"~/../x\"]",
            "run = \"rm -rf /\"",
            "contains = [\"../x\"]\nfolder = [\"a\"]",
        ] {
            assert!(rule(&format!("{ok}{bad}")).is_err(), "{bad}");
        }
        let wake = |with: &str, run: &str| {
            let text = format!("[[rule]]\nid = \"x\"\nname = \"X\"\ngroup = \"download\"\nrestore = \"x\"\nfolder = [\"a\"]\n{ok}");
            RuleSet::parse(&format!("{text}wake = [{{ with = [\"{with}\"], run = [\"{run}\"] }}]"))
        };
        assert!(wake("package-lock.json", "npm ci").is_ok());
        for bad in ["rm -rf x", "sh -c x", "npm ci; rm x", "npm ci && x", "npm $(x)", "", " npm ci", "./npm ci"] {
            assert!(wake("package-lock.json", bad).is_err(), "{bad}");
        }
        assert!(wake("../x", "npm ci").is_err());
        assert!(rule(&format!("folder = [\"a\"]\n{ok}wake = [{{ with = [\"a\"], run = [\"npm ci\"] }}]")).is_err(), "a build makes this again");
    }

    #[test]
    fn off_limits_places() {
        let home = Path::new(if cfg!(windows) { "C:\\Users\\ada" } else { "/Users/ada" });
        for bad in ["", "code/app/.git/target", ".ssh", "Library/Keychains/x", "Library/Mobile Documents/x/node_modules", "Dropbox/app/target"] {
            assert!(off_limits(&home.join(bad), home), "{bad}");
        }
        assert!(off_limits(Path::new("/"), home) && off_limits(home.parent().unwrap(), home) && off_limits(Path::new("target"), home));
        assert!(!off_limits(&home.join("code/app/target"), home));
    }

    #[test]
    fn names_and_places() {
        for (p, n, want) in [
            ("a", "a", true),
            ("a", "ab", false),
            ("*.gradle", "build.gradle", true),
            ("build.gradle*", "build.gradle.kts", true),
            ("*@*", "x@1", true),
            ("a*a", "a", false),
            ("*", "", true),
            ("a*b*c", "a1b2c", true),
            ("a*b*c", "ac", false),
        ] {
            assert_eq!(name_matches(p, n), want, "{p} {n}");
        }
        let home = std::env::temp_dir();
        let var = |n: &str| (n == "SET").then(|| home.join("set").to_str().unwrap().to_owned());
        assert_eq!(expand("~/a", &home, &var), Some(home.join("a")));
        assert_eq!(expand("${SET:-~/b}/c", &home, &var), Some(home.join("set/c")));
        assert_eq!(expand("${UNSET:-~/b}/c", &home, &var), Some(home.join("b/c")));
        assert_eq!(expand("${UNSET}/c", &home, &var), None);
    }
}
