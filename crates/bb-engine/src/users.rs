//! Which running programs are using a folder.

use bb_platform::Process;
use std::path::{Path, PathBuf};

/// A shell that is only waiting in a project is not using its build files. Anything not listed here
/// counts as using them.
const WAITING: &[&str] =
    &["sh", "bash", "zsh", "fish", "dash", "ksh", "tcsh", "csh", "nu", "pwsh", "powershell", "cmd", "login", "tmux", "screen", "zellij", "byebytes"];

/// Says who is using `folder`, in words that follow "it". `project` is the folder around it, for
/// things that belong to one project.
pub fn of(running: &[Process], folder: &Path, project: Option<&Path>) -> Option<String> {
    let (folder, project) = (plain(folder), project.map(plain));
    running.iter().filter(|p| p.id != std::process::id()).find_map(|p| {
        let name = p.name.strip_suffix(".exe").unwrap_or(&p.name);
        let works_in = p.folder.as_deref().map(plain);
        let paths = p.folder.iter().chain(&p.program).chain(&p.open);
        if paths.map(|x| plain(x)).any(|x| x.starts_with(&folder)) {
            return Some(format!("is being used by {name}"));
        }
        let waiting = WAITING.contains(&name.to_lowercase().as_str());
        let in_project = project.as_ref().is_some_and(|project| works_in.is_some_and(|w| w.starts_with(project)));
        (in_project && !waiting).then(|| format!("belongs to a project that {name} is working in"))
    })
}

/// Windows ignores the case of names, and writes some paths with a prefix.
fn plain(path: &Path) -> PathBuf {
    if !cfg!(windows) {
        return path.to_owned();
    }
    let text = path.to_string_lossy().to_lowercase().replace('/', "\\");
    PathBuf::from(text.strip_prefix(r"\\?\").unwrap_or(&text))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn program(name: &str, folder: &str, open: &[&str]) -> Vec<Process> {
        vec![Process { id: 0, name: name.into(), program: Some("/usr/bin/x".into()), folder: Some(folder.into()), open: open.iter().map(Into::into).collect() }]
    }

    #[test]
    fn who_counts_as_using_a_folder() {
        let (target, project) = (Path::new("/code/app/target"), Some(Path::new("/code/app")));
        let of = |p: Vec<Process>| of(&p, target, project);
        assert_eq!(of(program("zsh", "/code/app", &[])), None);
        assert_eq!(of(program("zsh.exe", "/code/app", &[])), None);
        assert_eq!(of(program("node", "/code/application", &["/code/app/src/main.rs"])), None);
        assert!(of(program("zsh", "/code/app/target/debug", &[])).unwrap().contains("used by zsh"));
        assert!(of(program("cargo", "/", &["/code/app/target/debug/.cargo-lock"])).unwrap().contains("used by cargo"));
        assert!(of(program("claude", "/code/app/src", &[])).unwrap().contains("working in"));
        let mut started = program("app", "/", &[]);
        started[0].program = Some("/code/app/target/debug/app".into());
        assert!(of(started).is_some());
    }
}
