//! Bringing a project back after it was stripped to its source.
//!
//! What a build makes comes back with the next build. What was downloaded comes back by running the
//! project's own package manager, which also runs whatever scripts the project has. So a person sees
//! every command first, and is asked again when one changes.

use crate::{Engine, Error, Result, programs};
use bb_scan::Scanner;
use std::{
    path::{Path, PathBuf},
    process::Command,
};

/// One command that brings something back.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Step {
    /// Where it runs.
    pub folder: PathBuf,
    /// What a person sees, such as `npm ci`.
    pub text: String,
}

#[derive(Clone, Debug, Default)]
pub struct Steps {
    pub steps: Vec<Step>,
    /// Downloads that are gone, with nothing beside them that says how to get them back.
    pub unknown: Vec<PathBuf>,
}

impl Steps {
    /// What someone agrees to. It changes when any command, or its place, does.
    pub fn commands(&self) -> String {
        self.steps.iter().map(|s| format!("{}\t{}", s.folder.display(), s.text)).collect::<Vec<_>>().join("\n")
    }
}

impl Engine {
    /// What it takes to bring back everything Byebytes ever removed from a project, and that is
    /// still gone. Nothing runs.
    pub fn steps(&self, project: &Path, scanner: &Scanner<'_>) -> Result<Steps> {
        let mut all = Steps::default();
        for (path, rule) in self.store().removed_inside(project)? {
            let ways = scanner.wake(&rule);
            let (Some(parent), Some(name)) = (path.parent(), path.file_name().and_then(|n| n.to_str())) else { continue };
            // A folder around it may be gone too, such as a worktree that was finished.
            if ways.is_empty() || path.exists() || !parent.is_dir() {
                continue;
            }
            // In a workspace, the lock file is in a folder further up.
            let found = parent.ancestors().take_while(|a| a.starts_with(project)).find_map(|folder| {
                let way = ways.iter().find(|w| w.with.iter().any(|f| folder.join(f).is_file()))?;
                Some((folder, way))
            });
            let Some((folder, way)) = found else {
                all.unknown.push(path);
                continue;
            };
            for line in &way.run {
                let text = line
                    .replace("{python}", if cfg!(windows) { "python" } else { "python3" })
                    .replace("{folder}", name)
                    .replace("{scripts}", if cfg!(windows) { "Scripts" } else { "bin" });
                let step = Step { folder: folder.to_owned(), text };
                if !all.steps.contains(&step) {
                    all.steps.push(step);
                }
            }
        }
        Ok(all)
    }
}

/// Get one step ready to start. The words go straight to the program, not through a shell.
pub fn command(step: &Step, home: &Path) -> Result<Command> {
    let mut words = step.text.split(' ');
    let program = words.next().unwrap_or_default();
    let places = programs::places(home);
    let found = if program.contains('/') {
        let own = step.folder.join(program);
        if cfg!(windows) { own.with_extension("exe") } else { own }
    } else {
        // Never from the project itself, where anyone could have put a file called `npm`.
        let outside: Vec<PathBuf> = places.iter().filter(|p| !p.starts_with(&step.folder)).cloned().collect();
        programs::find(program, &outside).ok_or_else(|| Error::Refused(format!("needs {program}, which was not found")))?
    };
    // `npm` looks for `node` by itself, so it has to find what is beside it.
    let path = std::env::join_paths(found.parent().map(Path::to_owned).into_iter().chain(places)).map_err(|_| Error::Refused("has an odd PATH".into()))?;
    let mut command = Command::new(found);
    command.args(words).current_dir(&step.folder).env("PATH", path);
    Ok(command)
}
