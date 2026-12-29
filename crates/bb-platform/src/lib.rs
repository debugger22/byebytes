//! The few things that differ between macOS, Windows and Linux. This is the only crate allowed to
//! use `unsafe`, and nothing in it changes a file.
#![allow(unsafe_code)]

use std::{
    fs::Metadata,
    io::Read,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

/// `macos`, `linux` or `windows`, as used in the rules.
pub const SYSTEM: &str = if cfg!(target_os = "macos") {
    "macos"
} else if cfg!(windows) {
    "windows"
} else {
    "linux"
};

/// A file that has more than one name on the disk.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct FileId {
    pub device: u64,
    pub number: u64,
}

/// Which disk a file is on, so a scan never crosses onto another one.
pub fn device(meta: &Metadata) -> u64 {
    #[cfg(unix)]
    return std::os::unix::fs::MetadataExt::dev(meta);
    #[cfg(not(unix))]
    {
        let _ = meta;
        0
    }
}

/// The space a file really takes, which is less than its length for sparse or compressed files.
pub fn space_used(meta: &Metadata) -> u64 {
    #[cfg(unix)]
    return std::os::unix::fs::MetadataExt::blocks(meta) * 512;
    #[cfg(not(unix))]
    meta.len()
}

/// For a file with several names: which file it is, and how many names it has.
pub fn links(meta: &Metadata) -> Option<(FileId, u64)> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        (meta.nlink() > 1).then(|| (FileId { device: meta.dev(), number: meta.ino() }, meta.nlink()))
    }
    #[cfg(not(unix))]
    {
        let _ = meta;
        None
    }
}

/// The part of a file that no copy-on-write clone shares. `None` when the system cannot say.
pub fn private_size(path: &Path) -> Option<u64> {
    #[cfg(target_os = "macos")]
    {
        use std::{ffi::CString, os::unix::ffi::OsStrExt};
        const PRIVATE_SIZE: u32 = 0x8;
        const EXTENDED: u32 = 0x20;
        const NO_FOLLOW: u32 = 0x1;
        let path = CString::new(path.as_os_str().as_bytes()).ok()?;
        let mut want: libc::attrlist = unsafe { std::mem::zeroed() };
        want.bitmapcount = libc::ATTR_BIT_MAP_COUNT;
        want.forkattr = PRIVATE_SIZE;
        // The answer is a 4-byte length, then the 8-byte size.
        let mut answer = [0u8; 12];
        // SAFETY: `path` ends in a zero byte, and `answer` is as long as the length passed.
        let failed = unsafe { libc::getattrlist(path.as_ptr(), (&raw mut want).cast(), answer.as_mut_ptr().cast(), answer.len(), NO_FOLLOW | EXTENDED) };
        let size = i64::from_ne_bytes(answer.get(4..12)?.try_into().ok()?);
        (failed == 0).then(|| u64::try_from(size).ok()).flatten()
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = path;
        None
    }
}

/// Free and total space on the disk that holds `path`, in bytes.
pub fn free_space(path: &Path) -> Option<(u64, u64)> {
    #[cfg(unix)]
    {
        use std::{ffi::CString, os::unix::ffi::OsStrExt};
        let path = CString::new(path.as_os_str().as_bytes()).ok()?;
        let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
        // SAFETY: `path` ends in a zero byte and `s` is the struct the call fills in.
        if unsafe { libc::statvfs(path.as_ptr(), &mut s) } != 0 {
            return None;
        }
        #[allow(clippy::unnecessary_cast)] // These types differ between systems.
        let block = s.f_frsize as u64;
        #[allow(clippy::unnecessary_cast)]
        Some((s.f_bavail as u64 * block, s.f_blocks as u64 * block))
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        None
    }
}

/// The folders that running programs are working in, such as an open terminal or a coding agent.
/// Only programs this user may ask about are included.
pub fn folders_in_use() -> Vec<PathBuf> {
    let mut found = in_use();
    found.sort();
    found.dedup();
    found
}

#[cfg(target_os = "macos")]
fn in_use() -> Vec<PathBuf> {
    use std::{ffi::CStr, mem::size_of, os::unix::ffi::OsStrExt};
    // SAFETY: a null buffer asks only for the count.
    let count = unsafe { libc::proc_listallpids(std::ptr::null_mut(), 0) };
    let mut pids = vec![0i32; usize::try_from(count).unwrap_or(0) + 64];
    let bytes = i32::try_from(pids.len() * size_of::<i32>()).unwrap_or(0);
    // SAFETY: `pids` has room for `bytes` bytes.
    let count = unsafe { libc::proc_listallpids(pids.as_mut_ptr().cast(), bytes) };
    pids.truncate(usize::try_from(count).unwrap_or(0));
    let size = i32::try_from(size_of::<libc::proc_vnodepathinfo>()).unwrap_or(0);
    pids.into_iter()
        .filter_map(|pid| {
            let mut info: libc::proc_vnodepathinfo = unsafe { std::mem::zeroed() };
            // SAFETY: `info` is the struct this request fills in, and `size` is its size.
            let got = unsafe { libc::proc_pidinfo(pid, libc::PROC_PIDVNODEPATHINFO, 0, (&raw mut info).cast(), size) };
            if got != size {
                return None;
            }
            // SAFETY: the system ends the path with a zero byte inside this fixed-size field.
            let path = unsafe { CStr::from_ptr((&raw const info.pvi_cdir.vip_path).cast()) };
            let path = Path::new(std::ffi::OsStr::from_bytes(path.to_bytes()));
            (path.is_absolute() && path != Path::new("/")).then(|| path.to_owned())
        })
        .collect()
}

#[cfg(target_os = "linux")]
fn in_use() -> Vec<PathBuf> {
    let Ok(all) = std::fs::read_dir("/proc") else { return vec![] };
    all.flatten()
        .filter(|e| e.file_name().to_str().is_some_and(|n| n.bytes().all(|b| b.is_ascii_digit())))
        .filter_map(|e| std::fs::read_link(e.path().join("cwd")).ok())
        .filter(|p| p != Path::new("/"))
        .collect()
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn in_use() -> Vec<PathBuf> {
    vec![]
}

/// Run a tool and collect what it prints. `None` if it is missing, or takes longer than `limit`.
pub fn run(command: &mut Command, limit: Duration) -> Option<(i32, Vec<u8>)> {
    let mut child = command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    let mut out = child.stdout.take()?;
    // Read on another thread, so a tool that prints a lot cannot fill the pipe and wait forever.
    let reader = std::thread::spawn(move || {
        let mut text = Vec::new();
        out.read_to_end(&mut text).ok().map(|_| text)
    });
    let start = Instant::now();
    let mut pause = Duration::from_micros(500);
    let code = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status.code()?,
            Ok(None) if start.elapsed() < limit => std::thread::sleep(pause),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
        pause = (pause * 2).min(Duration::from_millis(20));
    };
    Some((code, reader.join().ok()??))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_program_counts_as_using_its_folder() {
        if cfg!(windows) {
            return;
        }
        let here = std::env::current_dir().unwrap().canonicalize().unwrap();
        assert!(folders_in_use().iter().any(|p| p.canonicalize().is_ok_and(|p| p == here)));
    }

    #[test]
    fn free_space_makes_sense() {
        if let Some((free, total)) = free_space(&std::env::temp_dir()) {
            assert!(free <= total && total > 0);
        }
        assert_eq!(free_space(Path::new("/no/such/place")), None);
    }

    #[test]
    fn slow_and_missing_tools_do_not_hang() {
        assert!(run(&mut Command::new("no-such-tool-here"), Duration::from_secs(1)).is_none());
        if cfg!(unix) {
            let start = Instant::now();
            assert!(run(Command::new("sleep").arg("30"), Duration::from_millis(100)).is_none());
            assert!(start.elapsed() < Duration::from_secs(5));
            assert_eq!(run(Command::new("sh").args(["-c", "printf hi; exit 3"]), Duration::from_secs(5)), Some((3, b"hi".to_vec())));
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_clone_is_not_private() {
        let dir = std::env::temp_dir().join(format!("bb-clone-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (a, b) = (dir.join("a"), dir.join("b"));
        std::fs::write(&a, vec![7u8; 4 << 20]).unwrap();
        std::fs::File::open(&a).unwrap().sync_all().unwrap();
        let alone = private_size(&a);
        assert!(Command::new("cp").arg("-c").arg(&a).arg(&b).status().unwrap().success());
        let shared = private_size(&a);
        std::fs::remove_dir_all(&dir).unwrap();
        // Only APFS can answer.
        if let (Some(alone), Some(shared)) = (alone, shared) {
            assert!(alone >= 4 << 20, "{alone}");
            assert!(shared < 1 << 20, "{shared}");
        }
    }
}
