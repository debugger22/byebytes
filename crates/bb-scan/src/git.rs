//! Questions for Git. Every one is read-only, and any failure means "not sure".

use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    process::Command,
    sync::OnceLock,
    time::Duration,
};

const LIMIT: Duration = Duration::from_secs(60);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Ignored {
    Yes,
    No,
    /// Ignored, but Git tracks something in it or would offer to add it.
    HoldsFiles,
    /// Ignored, but only because everything around it is. That says nothing about this folder.
    WithTheRest,
    Unknown,
}

/// Where Git is. On a Mac without developer tools, `/usr/bin/git` is a stub that opens an install
/// window, so it must not be started.
fn program() -> Option<&'static Path> {
    static GIT: OnceLock<Option<PathBuf>> = OnceLock::new();
    GIT.get_or_init(|| {
        let name = if cfg!(windows) { "git.exe" } else { "git" };
        let found = std::env::split_paths(&std::env::var_os("PATH")?).filter(|p| p.is_absolute()).map(|p| p.join(name)).find(|p| p.is_file())?;
        if !cfg!(target_os = "macos") || found != Path::new("/usr/bin/git") {
            return Some(found);
        }
        let has_tools = ["/Library/Developer/CommandLineTools/usr/bin/git", "/var/db/xcode_select_link"].iter().any(|p| Path::new(p).exists());
        has_tools.then(|| behind_the_stub().unwrap_or(found))
    })
    .as_deref()
}

/// The Git that `/usr/bin/git` on a Mac hands every call on to. Looking it up takes that stub four
/// times as long as Git then needs for a small question, and a scan asks hundreds of them.
fn behind_the_stub() -> Option<PathBuf> {
    let (0, out) = bb_platform::run(Command::new("/usr/bin/xcrun").args(["--find", "git"]), None, Duration::from_secs(10))? else { return None };
    let real = PathBuf::from(String::from_utf8(out).ok()?.trim_end_matches('\n'));
    (real.is_absolute() && real.is_file()).then_some(real)
}

/// Run Git without letting the repo's own settings start programs, write files or use the network.
pub fn run(repo: &Path, args: &[&str], paths: &[&Path], input: Option<Vec<u8>>) -> Option<(i32, Vec<u8>)> {
    let mut command = Command::new(program()?);
    for name in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_INDEX_FILE",
        "GIT_COMMON_DIR",
        "GIT_PREFIX",
        "GIT_NAMESPACE",
        "GIT_OBJECT_DIRECTORY",
        "GIT_LITERAL_PATHSPECS",
        "GIT_GLOB_PATHSPECS",
    ] {
        command.env_remove(name);
    }
    command
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("LC_ALL", "C")
        .args(["-c", "core.fsmonitor=false", "-c", "core.untrackedCache=false", "-c", "core.quotePath=false", "-c", "status.submoduleSummary=false"])
        // A repo's hooks are programs of its own. No file can be inside Git's own program, so none is found.
        .arg("-c")
        .arg({
            let mut hooks = std::ffi::OsString::from("core.hooksPath=");
            hooks.push(program()?);
            hooks
        })
        .arg("-C")
        .arg(repo)
        .args(args);
    if !paths.is_empty() {
        // Take names as they are, so a folder called `[id]` is not read as a pattern.
        command.env("GIT_LITERAL_PATHSPECS", "1").arg("--").args(paths);
    }
    bb_platform::run(&mut command, input, LIMIT)
}

/// Whether asking this checkout for its status could start a program that the repo itself names.
/// `None` when Git cannot say, which is no better.
///
/// To see whether a file changed, Git runs the filters set for it. Filters in a person's own settings,
/// such as Git LFS, are theirs. One in the repo's settings came with the repo, and a repo can come
/// from anywhere: an archive someone unpacked is enough.
pub fn names_programs(checkout: &Path) -> Option<bool> {
    let asked = run(checkout, &["config", "--show-scope", "--includes", "-z", "--get-regexp", r"^filter\..*\.(clean|smudge|process)$"], &[], None)?;
    match asked {
        // Each setting comes as where it is from, then its name and value.
        (0, out) => Some(out.split(|b| *b == 0).step_by(2).any(|scope| !matches!(scope, b"system" | b"global" | b"command" | b""))),
        (1, _) => Some(false),
        _ => None,
    }
}

/// Git's list of the files in a checkout, with how each is marked. `Err` says whether the checkout
/// has a repo inside it, which is a reason of its own.
///
/// This comes before any question about status, because status goes into every repo that is checked
/// out inside, and each of those has settings of its own. A submodule that was never fetched is an
/// empty folder. Status does not go into it, and nothing of anyone's is in there. With anything in
/// that folder it counts as a repo inside, because status would not show a file someone put there.
pub fn files(checkout: &Path) -> Result<Vec<(u8, PathBuf)>, bool> {
    let Some((0, out)) = run(checkout, &["ls-files", "-v", "-s", "-z"], &[], None) else { return Err(false) };
    let mut files = vec![];
    for entry in out.split(|b| *b == 0).filter(|e| !e.is_empty()) {
        // `H 100644 <id> 0<tab>name`
        let (Some(mark), Some(rest)) = (entry.first(), entry.get(2..)) else { return Err(false) };
        let Some(tab) = rest.iter().position(|b| *b == b'\t') else { return Err(false) };
        let (about, name) = rest.split_at(tab);
        let name = from_git(name.get(1..).unwrap_or_default());
        if about.starts_with(b"160000 ") {
            if !is_empty_or_missing(&checkout.join(&name)) {
                return Err(true);
            }
            continue;
        }
        files.push((*mark, name));
    }
    Ok(files)
}

/// A real folder with nothing in it, or nothing at all. A link counts as something.
fn is_empty_or_missing(folder: &Path) -> bool {
    match folder.symlink_metadata() {
        Ok(meta) if meta.is_dir() => std::fs::read_dir(folder).is_ok_and(|mut inside| inside.next().is_none()),
        Ok(_) => false,
        Err(e) => e.kind() == std::io::ErrorKind::NotFound,
    }
}

/// Whether a checkout can be asked for its status without starting anything the repo names.
pub fn is_tame(checkout: &Path) -> bool {
    names_programs(checkout) == Some(false) && files(checkout).is_ok()
}

/// A path the way Git writes it: from the repo's folder, with forward slashes.
fn git_name(repo: &Path, path: &Path) -> Option<Vec<u8>> {
    let inside = path.strip_prefix(repo).ok()?;
    #[cfg(unix)]
    return Some(std::os::unix::ffi::OsStrExt::as_bytes(inside.as_os_str()).to_vec());
    #[cfg(not(unix))]
    Some(inside.to_str()?.replace('\\', "/").into_bytes())
}

/// A path from Git's output, relative to the repo.
pub fn from_git(name: &[u8]) -> PathBuf {
    #[cfg(unix)]
    return PathBuf::from(<std::ffi::OsStr as std::os::unix::ffi::OsStrExt>::from_bytes(name));
    #[cfg(not(unix))]
    PathBuf::from(String::from_utf8_lossy(name).into_owned())
}

/// For each folder, whether Git ignores it and has no interest in anything inside.
pub fn ignored(repo: &Path, folders: &[&Path]) -> Vec<Ignored> {
    let parents = folders.iter().map(|f| f.parent().unwrap_or(repo));
    let mut answers = ask(repo, &folders.iter().copied().chain(parents).collect::<Vec<_>>());
    let around = answers.split_off(folders.len().min(answers.len()));
    answers.into_iter().zip(around).map(|(own, around)| if (own, around) == (Ignored::Yes, Ignored::Yes) { Ignored::WithTheRest } else { own }).collect()
}

fn ask(repo: &Path, folders: &[&Path]) -> Vec<Ignored> {
    let names: Vec<Option<Vec<u8>>> = folders.iter().map(|p| git_name(repo, p).filter(|n| !n.is_empty())).collect();
    // Ask about a made-up file inside. Tools such as pytest and uv ignore a folder's contents from
    // within, which Git does not report for the folder itself.
    let probe = |name: &[u8]| [name, b"/byebytes-probe"].concat();
    let known: Vec<&Vec<u8>> = names.iter().flatten().collect();
    let input: Vec<u8> = known.iter().flat_map(|n| [probe(n), vec![0]].concat()).collect();
    if known.is_empty() {
        return vec![Ignored::Unknown; folders.len()];
    }
    let hits: HashSet<Vec<u8>> = match run(repo, &["check-ignore", "-z", "--stdin"], &[], Some(input)) {
        Some((0 | 1, out)) => out.split(|b| *b == 0).map(<[u8]>::to_vec).collect(),
        // One path Git dislikes fails the whole list, so ask about each by itself.
        _ if folders.len() > 1 => return folders.iter().map(|f| ask(repo, &[f]).pop().unwrap_or(Ignored::Unknown)).collect(),
        _ => return vec![Ignored::Unknown; folders.len()],
    };
    let mut answers: Vec<Ignored> = names
        .iter()
        .map(|n| match n {
            Some(n) if hits.contains(&probe(n)) => Ignored::Yes,
            Some(_) => Ignored::No,
            None => Ignored::Unknown,
        })
        .collect();

    // Now see whether Git tracks anything in the ignored ones, or would list it as new.
    let yes: Vec<(usize, &Path)> = answers.iter().zip(folders).enumerate().filter(|(_, (a, _))| **a == Ignored::Yes).map(|(i, (_, f))| (i, *f)).collect();
    for part in yes.chunks(100) {
        let paths: Vec<PathBuf> = part.iter().filter_map(|(_, p)| p.strip_prefix(repo).ok()).map(Path::to_path_buf).collect();
        let paths: Vec<&Path> = paths.iter().map(PathBuf::as_path).collect();
        let listed = run(repo, &["ls-files", "-z", "--cached", "--others", "--exclude-standard", "--directory", "--no-empty-directory"], &paths, None);
        for (i, folder) in part {
            let Some(answer) = answers.get_mut(*i) else { continue };
            match &listed {
                Some((0, out)) => {
                    let interested = out.split(|b| *b == 0).filter(|n| !n.is_empty()).any(|n| repo.join(from_git(n)).starts_with(folder));
                    if interested {
                        *answer = Ignored::HoldsFiles;
                    }
                }
                _ => *answer = Ignored::Unknown,
            }
        }
    }
    answers
}
