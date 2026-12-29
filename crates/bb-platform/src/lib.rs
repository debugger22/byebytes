//! The few things that differ between macOS, Windows and Linux. This is the only crate allowed to
//! use `unsafe`, and nothing in it changes a file.
#![allow(unsafe_code)]

use std::{
    ffi::OsString,
    fs::Metadata,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant, UNIX_EPOCH},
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

/// One thing in a folder, with what is needed to measure it.
#[derive(Clone, Debug)]
pub struct Entry {
    pub name: OsString,
    pub is_folder: bool,
    /// In the cloud only. See [`is_placeholder`].
    pub placeholder: bool,
    pub used: u64,
    /// The part no clone shares. The same as `used` when the system cannot say.
    pub private: u64,
    /// Set when the file has more than one name: which file it is, and how many names it has.
    pub links: Option<(FileId, u64)>,
    /// Seconds since 1970.
    pub changed: u64,
}

/// Everything in a folder.
#[derive(Clone, Debug, Default)]
pub struct Listing {
    pub device: u64,
    pub entries: Vec<Entry>,
    /// Entries that are there but could not be read.
    pub unreadable: u64,
}

/// List a folder and measure what is directly in it. Links are listed, never followed.
pub fn list(folder: &Path) -> io::Result<Listing> {
    #[cfg(target_os = "macos")]
    if let Some(listing) = bulk::list(folder)? {
        return Ok(listing);
    }
    list_one_by_one(folder)
}

fn list_one_by_one(folder: &Path) -> io::Result<Listing> {
    let mut listing = Listing { device: device(&std::fs::symlink_metadata(folder)?), ..Listing::default() };
    for entry in std::fs::read_dir(folder)? {
        let Some((entry, meta)) = entry.ok().and_then(|e| e.metadata().ok().map(|m| (e, m))) else {
            listing.unreadable += 1;
            continue;
        };
        let used = if meta.is_dir() { 0 } else { space_used(&meta) };
        listing.entries.push(Entry {
            name: entry.file_name(),
            is_folder: meta.is_dir(),
            placeholder: is_placeholder(&meta),
            used,
            private: if used == 0 { 0 } else { private_size(&entry.path()).map_or(used, |p| p.min(used)) },
            links: if meta.is_dir() { None } else { links(&meta) },
            changed: meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs()),
        });
    }
    Ok(listing)
}

/// macOS can describe a whole folder in one call, which is far quicker than asking about each file.
#[cfg(target_os = "macos")]
mod bulk {
    use super::{Entry, FileId, Listing};
    use std::{ffi::OsStr, io, os::fd::AsRawFd, os::unix::ffi::OsStrExt, os::unix::fs::MetadataExt, os::unix::fs::OpenOptionsExt, path::Path};

    // From <sys/attr.h>.
    const RETURNED: u32 = 0x8000_0000;
    const NAME: u32 = 0x1;
    const KIND: u32 = 0x8;
    const CHANGED: u32 = 0x400;
    const FLAGS: u32 = 0x4_0000;
    const FILE_ID: u32 = 0x200_0000;
    const ERROR: u32 = 0x2000_0000;
    const LINKS: u32 = 0x1;
    const ALLOCATED: u32 = 0x4;
    const PRIVATE: u32 = 0x8;
    const PACK_ALL: u64 = 0x8;
    const EXTENDED: u64 = 0x20;
    const FOLDER: u32 = 2;
    const IN_CLOUD: u32 = 0x4000_0000;

    /// Reads fixed-size values one after another, and stops cleanly at the end.
    struct Reader<'a>(&'a [u8]);

    impl Reader<'_> {
        fn u32(&mut self) -> Option<u32> {
            let (value, rest) = self.0.split_first_chunk()?;
            self.0 = rest;
            Some(u32::from_ne_bytes(*value))
        }
        fn u64(&mut self) -> Option<u64> {
            let (value, rest) = self.0.split_first_chunk()?;
            self.0 = rest;
            Some(u64::from_ne_bytes(*value))
        }
    }

    /// `None` when this disk does not support the call.
    pub fn list(folder: &Path) -> io::Result<Option<Listing>> {
        let open = std::fs::OpenOptions::new().read(true).custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC).open(folder)?;
        let device = open.metadata()?.dev();
        let mut want: libc::attrlist = unsafe { std::mem::zeroed() };
        want.bitmapcount = libc::ATTR_BIT_MAP_COUNT;
        want.commonattr = RETURNED | ERROR | NAME | KIND | CHANGED | FLAGS | FILE_ID;
        want.fileattr = LINKS | ALLOCATED;
        want.forkattr = PRIVATE;
        let mut listing = Listing { device, ..Listing::default() };
        let mut buffer = vec![0u8; 64 * 1024];
        loop {
            // SAFETY: the file is an open folder, and `buffer` is as long as the length passed.
            let found =
                unsafe { libc::getattrlistbulk(open.as_raw_fd(), (&raw mut want).cast(), buffer.as_mut_ptr().cast(), buffer.len(), PACK_ALL | EXTENDED) };
            if found < 0 {
                let error = io::Error::last_os_error();
                return if matches!(error.raw_os_error(), Some(libc::ENOTSUP | libc::EINVAL)) { Ok(None) } else { Err(error) };
            }
            if found == 0 {
                return Ok(Some(listing));
            }
            let mut rest = buffer.as_slice();
            for _ in 0..found {
                let length = Reader(rest).u32().unwrap_or(0) as usize;
                let Some((entry, next)) = rest.split_at_checked(length).filter(|_| length > 0) else {
                    return Err(io::Error::other("macOS returned a folder listing that makes no sense"));
                };
                rest = next;
                match read(entry, device) {
                    Some(entry) => listing.entries.push(entry),
                    None => listing.unreadable += 1,
                }
            }
        }
    }

    fn read(entry: &[u8], device: u64) -> Option<Entry> {
        let mut r = Reader(entry);
        r.u32()?; // Length.
        let returned = [r.u32()?, r.u32()?, r.u32()?, r.u32()?, r.u32()?];
        if r.u32()? != 0 {
            return None;
        }
        let name_at = entry.len() - r.0.len();
        let (name_offset, name_length) = (r.u32()?, r.u32()?);
        let kind = r.u32()?;
        let changed = r.u64()?;
        r.u64()?; // The part of a second.
        let flags = r.u32()?;
        let number = r.u64()?;
        // Folders come without these three.
        let is_folder = kind == FOLDER;
        let (names, used, private) = if is_folder { (0, 0, 0) } else { (u64::from(r.u32()?), r.u64()?, r.u64()?) };
        let start = name_at.checked_add(name_offset as usize)?;
        let name = entry.get(start..start.checked_add(name_length as usize)?)?;
        let name = name.strip_suffix(b"\0").unwrap_or(name);
        Some(Entry {
            name: OsStr::from_bytes(name).to_owned(),
            is_folder,
            placeholder: flags & IN_CLOUD != 0,
            used,
            private: if returned[4] & PRIVATE != 0 { private.min(used) } else { used },
            links: (names > 1).then_some((FileId { device, number }, names)),
            changed: if changed > i64::MAX as u64 { 0 } else { changed },
        })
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
/// Only programs this user may ask about are included. `None` when the system cannot say, which
/// must never be read as "nothing is in use".
pub fn folders_in_use() -> Option<Vec<PathBuf>> {
    let mut found = in_use()?;
    found.sort();
    found.dedup();
    Some(found)
}

/// Whether this is only a stand-in for something kept in the cloud. Opening one would download it.
pub fn is_placeholder(meta: &Metadata) -> bool {
    #[cfg(target_os = "macos")]
    return std::os::macos::fs::MetadataExt::st_flags(meta) & 0x4000_0000 != 0;
    #[cfg(windows)]
    return std::os::windows::fs::MetadataExt::file_attributes(meta) & (0x1000 | 0x4_0000 | 0x40_0000) != 0;
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        let _ = meta;
        false
    }
}

#[cfg(target_os = "macos")]
fn in_use() -> Option<Vec<PathBuf>> {
    use std::{ffi::CStr, mem::size_of, os::unix::ffi::OsStrExt};
    // SAFETY: a null buffer asks only for the count.
    let count = unsafe { libc::proc_listallpids(std::ptr::null_mut(), 0) };
    let mut pids = vec![0i32; usize::try_from(count).unwrap_or(0) + 64];
    let bytes = i32::try_from(pids.len() * size_of::<i32>()).unwrap_or(0);
    // SAFETY: `pids` has room for `bytes` bytes.
    let count = unsafe { libc::proc_listallpids(pids.as_mut_ptr().cast(), bytes) };
    pids.truncate(usize::try_from(count).unwrap_or(0));
    let size = i32::try_from(size_of::<libc::proc_vnodepathinfo>()).unwrap_or(0);
    if pids.is_empty() {
        return None;
    }
    let found = pids
        .into_iter()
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
        .collect();
    Some(found)
}

#[cfg(target_os = "linux")]
fn in_use() -> Option<Vec<PathBuf>> {
    let all = std::fs::read_dir("/proc").ok()?;
    let found = all
        .flatten()
        .filter(|e| e.file_name().to_str().is_some_and(|n| n.bytes().all(|b| b.is_ascii_digit())))
        .filter_map(|e| std::fs::read_link(e.path().join("cwd")).ok())
        .filter(|p| p != Path::new("/"))
        .collect();
    Some(found)
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn in_use() -> Option<Vec<PathBuf>> {
    None
}

/// Run a tool and collect what it prints. `None` if it is missing, or takes longer than `limit`.
pub fn run(command: &mut Command, input: Option<Vec<u8>>, limit: Duration) -> Option<(i32, Vec<u8>)> {
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(command, 0x0800_0000); // No console window.
    let stdin = if input.is_some() { Stdio::piped() } else { Stdio::null() };
    let mut child = command.stdin(stdin).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    let mut out = child.stdout.take()?;
    if let (Some(input), Some(mut stdin)) = (input, child.stdin.take()) {
        std::thread::spawn(move || stdin.write_all(&input));
    }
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
        assert!(folders_in_use().unwrap().iter().any(|p| p.canonicalize().is_ok_and(|p| p == here)));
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
        assert!(run(&mut Command::new("no-such-tool-here"), None, Duration::from_secs(1)).is_none());
        if cfg!(unix) {
            let start = Instant::now();
            assert!(run(Command::new("sleep").arg("30"), None, Duration::from_millis(100)).is_none());
            assert!(start.elapsed() < Duration::from_secs(5));
            assert_eq!(run(Command::new("sh").args(["-c", "cat; exit 3"]), Some(b"hi".to_vec()), Duration::from_secs(5)), Some((3, b"hi".to_vec())));
        }
    }

    /// The quick way and the slow way must agree about every file.
    #[cfg(target_os = "macos")]
    #[test]
    fn both_ways_of_listing_agree() {
        let dir = std::env::temp_dir().join(format!("bb-list-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("folder")).unwrap();
        for i in 0..600 {
            std::fs::write(dir.join(format!("file with a rather long name, number {i}")), vec![1u8; i * 97]).unwrap();
        }
        std::fs::hard_link(dir.join("file with a rather long name, number 9"), dir.join("caf\u{e9}")).unwrap();
        std::os::unix::fs::symlink("nowhere", dir.join("link")).unwrap();
        assert!(Command::new("cp").arg("-c").arg(dir.join("file with a rather long name, number 599")).arg(dir.join("clone")).status().unwrap().success());
        std::fs::File::open(dir.join("clone")).unwrap().sync_all().unwrap();
        let sorted = |l: Listing| {
            let mut all: Vec<_> = l.entries.iter().map(|e| format!("{e:?}")).collect();
            all.sort();
            (l.device, l.unreadable, all)
        };
        let folders = [dir.clone(), PathBuf::from("/usr/bin"), PathBuf::from("/usr/lib")];
        let pairs: Vec<_> = folders.iter().map(|f| (sorted(bulk::list(f).unwrap().unwrap()), sorted(list_one_by_one(f).unwrap()))).collect();
        std::fs::remove_dir_all(&dir).unwrap();
        for (quick, slow) in pairs {
            assert_eq!(quick, slow);
        }
        assert!(list(Path::new("/no/such/place")).is_err());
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
