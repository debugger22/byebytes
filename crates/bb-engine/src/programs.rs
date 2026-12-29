//! Finding a developer's programs. The background agent and the window have almost no `PATH`, so the
//! usual places are looked at too.

use std::{
    fs,
    path::{Path, PathBuf},
};

const ENDINGS: &[&str] = if cfg!(windows) { &[".exe", ".cmd", ".bat"] } else { &[""] };

/// Where programs are, best first.
pub fn places(home: &Path) -> Vec<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let usual = [".cargo/bin", ".local/bin", ".bun/bin", ".deno/bin", ".volta/bin", ".local/share/mise/shims", ".asdf/shims", ".rbenv/shims", "scoop/shims"];
    let mut places: Vec<PathBuf> = std::env::split_paths(&path).filter(|p| p.is_absolute()).chain(usual.iter().map(|p| home.join(p))).collect();
    // Each version has its own folder, as with nvm and fnm. The newest is the best guess.
    for versions in [".nvm/versions/node", ".local/share/fnm/node-versions", ".pyenv/versions"] {
        let mut all: Vec<PathBuf> = fs::read_dir(home.join(versions)).into_iter().flatten().flatten().map(|e| e.path()).collect();
        all.sort_by_key(|p| std::cmp::Reverse(numbers(p)));
        places.extend(all.iter().flat_map(|p| [p.join("bin"), p.join("installation/bin")]));
    }
    places.extend(
        ["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin", "/home/linuxbrew/.linuxbrew/bin", r"C:\Program Files\nodejs", r"C:\Program Files\Git\bin"]
            .map(PathBuf::from),
    );
    // The places of other systems are not absolute on this one.
    places.retain(|p| p.is_absolute());
    places
}

/// `v9.11.2` comes before `v10.0.0`.
fn numbers(path: &Path) -> Vec<u32> {
    let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    name.split(|c: char| !c.is_ascii_digit()).filter_map(|n| n.parse().ok()).collect()
}

pub fn find(program: &str, places: &[PathBuf]) -> Option<PathBuf> {
    places.iter().flat_map(|p| ENDINGS.iter().map(move |end| p.join(format!("{program}{end}")))).find(|p| p.is_file())
}

/// Whether a program is installed, or comes with the project as `gradlew` does.
pub fn is_there(program: &str, near: &Path, home: &Path) -> bool {
    let project = near.ancestors().skip(1).take_while(|a| *a != home).take(8).map(Path::to_owned);
    find(program, &places(home).into_iter().chain(project).collect::<Vec<_>>()).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn newer_versions_come_first() {
        assert!(numbers(Path::new("/x/v10.0.0")) > numbers(Path::new("/x/v9.11.2")));
        assert!(numbers(Path::new("/x/3.13.1")) > numbers(Path::new("/x/3.9.20")));
    }
}
