//! The few things that differ between macOS, Windows and Linux. This is the only crate allowed to
//! use `unsafe`, apart from the macOS notifications in the agent. Nothing in it changes a file.
#![allow(unsafe_code)]

mod machine;

/// Where another of the Byebytes programs is, such as `byebytes-agent`.
pub fn program(name: &str) -> io::Result<PathBuf> {
    if let Some(image) = app_image() {
        return Ok(image);
    }
    let own = std::env::current_exe()?;
    // A Mac does not follow links by itself, and `byebytes` is often started through one.
    let own = if cfg!(target_os = "macos") { own.canonicalize().unwrap_or(own) } else { own };
    Ok(find_program(&own, name))
}

/// The one file all of this came in, if that is an AppImage. What is inside it can only be seen while
/// it runs, so whatever may run longer has to be started through the file itself. Which program
/// that starts is up to `packaging/linux/AppRun`.
pub fn app_image() -> Option<PathBuf> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    find_app_image(&std::env::current_exe().ok()?, std::env::var_os("APPDIR"), std::env::var_os("APPIMAGE"))
}

fn find_app_image(own: &Path, folder: Option<OsString>, file: Option<OsString>) -> Option<PathBuf> {
    let (folder, file) = (PathBuf::from(folder?), PathBuf::from(file?));
    // A terminal that is an AppImage too passes these names on to everything it starts.
    (folder.is_absolute() && own.starts_with(&folder) && file.is_file()).then_some(file)
}

/// They are all in one folder. Only in the Mac app, the agent has an app of its own inside the big
/// one, because macOS shows notifications only for apps.
fn find_program(own: &Path, name: &str) -> PathBuf {
    let file = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    let beside = own.with_file_name(&file);
    if beside.is_file() {
        return beside;
    }
    let contents = own.ancestors().filter(|a| a.file_name().is_some_and(|n| n == "Contents"));
    let mut places = contents.flat_map(|c| [c.join("MacOS").join(&file), c.join("Helpers/Byebytes Agent.app/Contents/MacOS").join(&file)]);
    places.find(|p| p.is_file()).unwrap_or(beside)
}

pub use machine::{Machine, go_background, less_motion, wait_for_disk_signal};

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
    pub number: u128,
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
#[cfg(unix)]
fn space_used(meta: &Metadata) -> u64 {
    std::os::unix::fs::MetadataExt::blocks(meta) * 512
}

/// Which file or folder this really is, whatever it is called. Links are not followed.
pub fn identity(path: &Path) -> Option<FileId> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let meta = std::fs::symlink_metadata(path).ok()?;
        Some(FileId { device: meta.dev(), number: meta.ino().into() })
    }
    #[cfg(windows)]
    win::File::open(path)?.id()
}

/// The part of a file that no copy-on-write clone shares. `None` when the system cannot say, or when
/// the file shares nothing, so all of it is its own.
pub fn private_size(path: &Path) -> Option<u64> {
    #[cfg(target_os = "macos")]
    {
        use std::{ffi::CString, os::unix::ffi::OsStrExt};
        const PRIVATE_SIZE: u32 = 0x8;
        const EXT_FLAGS: u32 = 0x200;
        const MAY_SHARE: u64 = 0x1;
        const EXTENDED: u32 = 0x20;
        const NO_FOLLOW: u32 = 0x1;
        let path = CString::new(path.as_os_str().as_bytes()).ok()?;
        let ask = |extra: u32| {
            let mut want: libc::attrlist = unsafe { std::mem::zeroed() };
            want.bitmapcount = libc::ATTR_BIT_MAP_COUNT;
            want.forkattr = PRIVATE_SIZE | extra;
            // The answer is a 4-byte length, the 8-byte size, and then the 8 bytes of flags if asked for.
            let mut answer = [0u8; 20];
            // SAFETY: `path` ends in a zero byte, and `answer` is as long as the length passed.
            let failed = unsafe { libc::getattrlist(path.as_ptr(), (&raw mut want).cast(), answer.as_mut_ptr().cast(), answer.len(), NO_FOLLOW | EXTENDED) };
            (failed == 0).then_some(answer)
        };
        // The flags came with macOS 11. Before that, the size is all there is to go by.
        let (answer, has_flags) = ask(EXT_FLAGS).map(|a| (a, true)).or_else(|| ask(0).map(|a| (a, false)))?;
        let size = i64::from_ne_bytes(answer.get(4..12)?.try_into().ok()?);
        let flags = u64::from_ne_bytes(answer.get(12..20)?.try_into().ok()?);
        // The size is also too small for a file the system stores compressed, which shares nothing.
        (!has_flags || flags & MAY_SHARE != 0).then(|| u64::try_from(size).ok()).flatten()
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
    /// A file in it shares space with another file, as copy-on-write clones do. Folders inside it
    /// probably do too.
    pub shares: bool,
}

/// List a folder and measure what is directly in it. Links are listed, never followed.
///
/// `shares` says that the folder around this one has files that share space, which is only a hint
/// about the quickest way to ask. The answer is the same either way.
pub fn list(folder: &Path, shares: bool) -> io::Result<Listing> {
    #[cfg(target_os = "macos")]
    if let Some(listing) = bulk::list(folder, shares)? {
        return Ok(listing);
    }
    let _ = shares;
    list_one_by_one(folder)
}

fn list_one_by_one(folder: &Path) -> io::Result<Listing> {
    let mut listing = Listing { device: device(&std::fs::symlink_metadata(folder)?), ..Listing::default() };
    for entry in std::fs::read_dir(folder)? {
        let Some((entry, meta)) = entry.ok().and_then(|e| e.metadata().ok().map(|m| (e, m))) else {
            listing.unreadable += 1;
            continue;
        };
        #[cfg(unix)]
        let (used, links) = {
            use std::os::unix::fs::MetadataExt;
            let id = FileId { device: meta.dev(), number: meta.ino().into() };
            (space_used(&meta), (meta.nlink() > 1).then_some((id, meta.nlink())))
        };
        #[cfg(windows)]
        let (used, links) = if meta.is_dir() { (0, None) } else { win::size_and_links(&entry.path()).unwrap_or((meta.len(), None)) };
        let used = if meta.is_dir() { 0 } else { used };
        let private = if used == 0 { 0 } else { private_size(&entry.path()).map_or(used, |p| p.min(used)) };
        listing.shares |= private < used;
        listing.entries.push(Entry {
            name: entry.file_name(),
            is_folder: meta.is_dir(),
            placeholder: is_placeholder(&meta),
            used,
            private,
            links: if meta.is_dir() { None } else { links },
            changed: meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs()),
        });
    }
    Ok(listing)
}

/// macOS can describe a whole folder in one call, which is far quicker than asking about each file.
#[cfg(target_os = "macos")]
mod bulk {
    use super::{Entry, FileId, Listing};
    use std::{
        ffi::OsStr,
        io,
        os::{
            fd::AsRawFd,
            unix::{
                ffi::OsStrExt,
                fs::{MetadataExt, OpenOptionsExt},
            },
        },
        path::Path,
        sync::atomic::{AtomicBool, Ordering::Relaxed},
    };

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
    const EXT_FLAGS: u32 = 0x200;
    /// From <sys/stat.h>: the file may share blocks with another file.
    const MAY_SHARE: u64 = 0x1;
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

    /// Whether this system knows the flag that marks files which share space. It came with macOS 11.
    static KNOWS_FLAGS: AtomicBool = AtomicBool::new(true);

    /// `None` when this disk does not support the call.
    ///
    /// Working out what a file shares with clones is slow, and most folders hold no clones. So the
    /// first question is only whether any file shares space, which is a flag the system keeps. The
    /// slow question follows for a folder where one does, or comes at once when `shares` says the
    /// folder around this one had some.
    pub fn list(folder: &Path, shares: bool) -> io::Result<Option<Listing>> {
        let open = std::fs::OpenOptions::new().read(true).custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC).open(folder)?;
        let device = open.metadata()?.dev();
        if !KNOWS_FLAGS.load(Relaxed) {
            return ask(&open, device, PRIVATE);
        }
        if !shares {
            match ask(&open, device, EXT_FLAGS)? {
                Some(listing) if !listing.shares => return Ok(Some(listing)),
                // Some file shares space, so ask again for how much of each is its own.
                Some(_) => {}
                None => {
                    KNOWS_FLAGS.store(false, Relaxed);
                    return ask(&open, device, PRIVATE);
                }
            }
            // Listing starts again from the first entry.
            // SAFETY: the file is open.
            if unsafe { libc::lseek(open.as_raw_fd(), 0, libc::SEEK_SET) } != 0 {
                return Err(io::Error::last_os_error());
            }
        }
        match ask(&open, device, PRIVATE | EXT_FLAGS)? {
            Some(listing) => Ok(Some(listing)),
            None => {
                KNOWS_FLAGS.store(false, Relaxed);
                // SAFETY: the file is open.
                if unsafe { libc::lseek(open.as_raw_fd(), 0, libc::SEEK_SET) } != 0 {
                    return Err(io::Error::last_os_error());
                }
                ask(&open, device, PRIVATE)
            }
        }
    }

    /// One pass over a folder. `extra` is what to ask about shared space: the flag, the private size, or both.
    fn ask(open: &std::fs::File, device: u64, extra: u32) -> io::Result<Option<Listing>> {
        let mut want: libc::attrlist = unsafe { std::mem::zeroed() };
        want.bitmapcount = libc::ATTR_BIT_MAP_COUNT;
        want.commonattr = RETURNED | ERROR | NAME | KIND | CHANGED | FLAGS | FILE_ID;
        want.fileattr = LINKS | ALLOCATED;
        want.forkattr = extra;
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
                    Some((entry, shares)) => {
                        listing.shares |= shares;
                        listing.entries.push(entry);
                    }
                    None => listing.unreadable += 1,
                }
            }
        }
    }

    /// One entry, and whether it shares space with another file.
    fn read(entry: &[u8], device: u64) -> Option<(Entry, bool)> {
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
        // Each value is there only when the system says so. Folders come without the ones about files.
        let is_folder = kind == FOLDER;
        let [.., about_files, about_space] = returned;
        let names = if about_files & LINKS != 0 { u64::from(r.u32()?) } else { 0 };
        let used = if about_files & ALLOCATED != 0 { r.u64()? } else { 0 };
        let private = if about_space & PRIVATE != 0 { Some(r.u64()?.min(used)) } else { None };
        let may_share = if about_space & EXT_FLAGS != 0 { Some(r.u64()? & MAY_SHARE != 0) } else { None };
        // A file that shares nothing with another file is all its own. The system's number is too small
        // for a file it stores compressed, which it counts as nothing, and for one that a snapshot
        // holds for a while.
        let private = match (private, may_share) {
            (Some(private), Some(true) | None) => private,
            _ => used,
        };
        let may_share = may_share.unwrap_or(private < used);
        let start = name_at.checked_add(name_offset as usize)?;
        let name = entry.get(start..start.checked_add(name_length as usize)?)?;
        let name = name.strip_suffix(b"\0").unwrap_or(name);
        let entry = Entry {
            name: OsStr::from_bytes(name).to_owned(),
            is_folder,
            placeholder: flags & IN_CLOUD != 0,
            used: if is_folder { 0 } else { used },
            private: if is_folder { 0 } else { private },
            links: (names > 1 && !is_folder).then_some((FileId { device, number: number.into() }, names)),
            changed: if changed > i64::MAX as u64 { 0 } else { changed },
        };
        let shares = !is_folder && used > 0 && may_share;
        Some((entry, shares))
    }
}

/// Whether something is connected somewhere inside a folder, such as another disk, or a folder of the
/// same disk a second time. `None` when the system cannot say.
///
/// Comparing disks does not find the second kind: on Linux, `mount --bind` shows a folder in two
/// places on one disk, and deleting through one of them empties the other.
pub fn has_mount_inside(folder: &Path) -> Option<bool> {
    #[cfg(target_os = "linux")]
    {
        match std::fs::read("/proc/self/mountinfo") {
            Ok(text) => Some(mount_points(&text).iter().any(|at| at != folder && at.starts_with(folder))),
            // Without `/proc` there is nothing to read, as in some containers. Other disks are still found.
            Err(e) if e.kind() == io::ErrorKind::NotFound => Some(false),
            Err(_) => None,
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = folder;
        Some(false)
    }
}

/// Where things are connected, from Linux's own list. Each line has the place as its fifth word, with
/// spaces and the like written as a backslash and three digits.
#[cfg(any(target_os = "linux", test))]
fn mount_points(list: &[u8]) -> Vec<PathBuf> {
    let place = |line: &[u8]| {
        let word = line.split(|b| *b == b' ').nth(4)?;
        let (mut name, mut rest) = (Vec::with_capacity(word.len()), word);
        while let Some((first, after)) = rest.split_first() {
            let code = after.get(..3).and_then(|d| std::str::from_utf8(d).ok()).and_then(|d| u8::from_str_radix(d, 8).ok());
            match code {
                Some(byte) if *first == b'\\' => {
                    name.push(byte);
                    rest = after.get(3..).unwrap_or_default();
                }
                _ => {
                    name.push(*first);
                    rest = after;
                }
            }
        }
        #[cfg(unix)]
        return Some(PathBuf::from(<OsString as std::os::unix::ffi::OsStringExt>::from_vec(name)));
        #[cfg(not(unix))]
        Some(PathBuf::from(String::from_utf8_lossy(&name).into_owned()))
    };
    list.split(|b| *b == b'\n').filter_map(place).collect()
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
    #[cfg(windows)]
    win::free_space(path)
}

/// Whether this user owns it. Windows checks this itself when something is changed.
pub fn belongs_to_us(meta: &Metadata) -> bool {
    #[cfg(unix)]
    // SAFETY: this call cannot fail and touches no memory.
    return std::os::unix::fs::MetadataExt::uid(meta) == unsafe { libc::geteuid() };
    #[cfg(not(unix))]
    {
        let _ = meta;
        true
    }
}

/// In thousands, like Finder and most disk makers.
pub fn bytes(n: u64) -> String {
    let mut value = n as f64;
    for unit in ["B", "KB", "MB", "GB"] {
        if value < 999.5 {
            return if unit == "B" || value >= 99.95 { format!("{value:.0} {unit}") } else { format!("{value:.1} {unit}") };
        }
        value /= 1000.0;
    }
    format!("{value:.1} TB")
}

/// Where Byebytes keeps its history on each system.
pub fn data_folder(home: &Path, var: &dyn Fn(&str) -> Option<String>) -> PathBuf {
    let from = |name: &str| var(name).map(PathBuf::from).filter(|p| p.is_absolute());
    if cfg!(target_os = "macos") {
        home.join("Library/Application Support/Byebytes")
    } else if cfg!(windows) {
        from("LOCALAPPDATA").unwrap_or_else(|| home.join("AppData/Local")).join("Byebytes")
    } else {
        from("XDG_DATA_HOME").unwrap_or_else(|| home.join(".local/share")).join("byebytes")
    }
}

/// The file that starts the background agent at login. Windows has a list of its own instead.
pub fn login_file(home: &Path) -> Option<PathBuf> {
    if cfg!(target_os = "macos") {
        Some(home.join("Library/LaunchAgents/dev.byebytes.agent.plist"))
    } else if cfg!(target_os = "linux") {
        let config = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).filter(|p| p.is_absolute()).unwrap_or_else(|| home.join(".config"));
        Some(config.join("systemd/user/dev.byebytes.agent.service"))
    } else {
        None
    }
}

/// Whether a file is on a disk that nobody can write to, such as an open disk image. macOS also
/// shows an app that was started straight from Downloads at such a place, for as long as it runs.
#[cfg(target_os = "macos")]
pub fn is_read_only(path: &Path) -> bool {
    use std::{ffi::CString, os::unix::ffi::OsStrExt};
    let Ok(path) = CString::new(path.as_os_str().as_bytes()) else { return false };
    let mut s: libc::statfs = unsafe { std::mem::zeroed() };
    // SAFETY: `path` ends in a zero byte and `s` is the struct the call fills in.
    unsafe { libc::statfs(path.as_ptr(), &mut s) == 0 && s.f_flags & libc::MNT_RDONLY as u32 != 0 }
}

/// Create a folder that only this user can open.
pub fn create_private(path: &Path) -> std::io::Result<()> {
    #[allow(unused_mut)]
    let mut how = std::fs::DirBuilder::new();
    how.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut how, 0o700);
    how.create(path)
}

/// Whether this runs as root. Always false on Windows, where many people work as administrator.
pub fn is_root() -> bool {
    #[cfg(unix)]
    // SAFETY: this call cannot fail and touches no memory.
    return unsafe { libc::geteuid() } == 0;
    #[cfg(not(unix))]
    false
}

/// A running program.
#[derive(Clone, Debug, Default)]
pub struct Process {
    pub id: u32,
    pub name: String,
    /// The file it was started from.
    pub program: Option<PathBuf>,
    /// The folder it is working in.
    pub folder: Option<PathBuf>,
    /// Files and folders it has open. Not filled in on Windows, which refuses to move a folder
    /// while something inside it is open.
    pub open: Vec<PathBuf>,
}

/// Every program this user may ask about. `None` when the system cannot say, which must never be
/// read as "nothing is running". Listing open files takes longer, so it is optional.
pub fn processes(with_open_files: bool) -> Option<Vec<Process>> {
    let found = list_processes(with_open_files)?;
    // This program is always running, so an answer without it, or without its folder, is wrong.
    let own = found.iter().find(|p| p.id == std::process::id())?;
    own.folder.as_ref()?;
    Some(found)
}

/// The folders that running programs are working in, such as an open terminal or a coding agent.
pub fn folders_in_use() -> Option<Vec<PathBuf>> {
    let mut found: Vec<PathBuf> = processes(false)?.into_iter().filter_map(|p| p.folder).filter(|f| f.parent().is_some()).collect();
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
fn list_processes(with_open_files: bool) -> Option<Vec<Process>> {
    use std::mem::size_of;
    // SAFETY: a null buffer asks only for the count.
    let count = unsafe { libc::proc_listallpids(std::ptr::null_mut(), 0) };
    let mut pids = vec![0i32; usize::try_from(count).ok()? + 64];
    let bytes = i32::try_from(pids.len() * size_of::<i32>()).ok()?;
    // SAFETY: `pids` has room for `bytes` bytes.
    let count = unsafe { libc::proc_listallpids(pids.as_mut_ptr().cast(), bytes) };
    pids.truncate(usize::try_from(count).ok()?);
    let one = |pid: i32| {
        let folder = mac::ask::<libc::proc_vnodepathinfo>(pid, libc::PROC_PIDVNODEPATHINFO).and_then(|i| mac::path(&i.pvi_cdir.vip_path));
        let mut buffer = [0u8; 4096];
        // SAFETY: `buffer` is as long as the length passed.
        let length = unsafe { libc::proc_pidpath(pid, buffer.as_mut_ptr().cast(), buffer.len() as u32) };
        let program = usize::try_from(length).ok().and_then(|n| buffer.get(..n)).filter(|b| !b.is_empty()).map(mac::to_path);
        let name = program.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let open = if with_open_files { mac::open_files(pid) } else { vec![] };
        Process { id: pid.unsigned_abs(), name, program, folder, open }
    };
    Some(pids.into_iter().filter(|p| *p > 0).map(one).filter(|p| p.folder.is_some() || p.program.is_some()).collect())
}

#[cfg(target_os = "macos")]
mod mac {
    use std::{ffi::OsStr, mem::size_of, os::unix::ffi::OsStrExt, path::PathBuf};

    const OPEN_FILES: i32 = 1; // PROC_PIDLISTFDS
    const OPEN_FILE_PATH: i32 = 2; // PROC_PIDFDVNODEPATHINFO
    const IS_FILE: u32 = 1; // PROX_FDTYPE_VNODE

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct OpenFile {
        number: i32,
        kind: u32,
    }

    /// `struct vnode_fdinfowithpath` from <sys/proc_info.h>.
    #[repr(C)]
    struct FilePath {
        file: [u64; 3], // struct proc_fileinfo
        info: libc::vnode_info_path,
    }

    pub fn to_path(bytes: &[u8]) -> PathBuf {
        PathBuf::from(OsStr::from_bytes(bytes))
    }

    /// A path that ends at the first zero byte of a fixed-size field.
    pub fn path<T>(field: &T) -> Option<PathBuf> {
        // SAFETY: the field is plain bytes, read only as far as its own size.
        let bytes = unsafe { std::slice::from_raw_parts(std::ptr::from_ref(field).cast::<u8>(), size_of::<T>()) };
        let end = bytes.iter().position(|b| *b == 0)?;
        bytes.get(..end).filter(|b| b.first() == Some(&b'/')).map(to_path)
    }

    pub fn ask<T>(pid: i32, what: i32) -> Option<T> {
        let mut info = std::mem::MaybeUninit::<T>::zeroed();
        let size = i32::try_from(size_of::<T>()).ok()?;
        // SAFETY: `info` has room for `size` bytes, and is used only when all of them were written.
        let got = unsafe { libc::proc_pidinfo(pid, what, 0, info.as_mut_ptr().cast(), size) };
        (got == size).then(|| unsafe { info.assume_init() })
    }

    pub fn open_files(pid: i32) -> Vec<PathBuf> {
        // SAFETY: a null buffer asks only for the size.
        let bytes = unsafe { libc::proc_pidinfo(pid, OPEN_FILES, 0, std::ptr::null_mut(), 0) };
        let Some(count) = usize::try_from(bytes).ok().filter(|b| *b > 0).map(|b| b / size_of::<OpenFile>() + 32) else { return vec![] };
        let mut files = vec![OpenFile { number: 0, kind: 0 }; count];
        let room = i32::try_from(count * size_of::<OpenFile>()).unwrap_or(0);
        // SAFETY: `files` has room for `room` bytes.
        let bytes = unsafe { libc::proc_pidinfo(pid, OPEN_FILES, 0, files.as_mut_ptr().cast(), room) };
        files.truncate(usize::try_from(bytes).unwrap_or(0) / size_of::<OpenFile>());
        let size = i32::try_from(size_of::<FilePath>()).unwrap_or(0);
        files
            .into_iter()
            .filter(|f| f.kind == IS_FILE)
            .filter_map(|f| {
                let mut info = std::mem::MaybeUninit::<FilePath>::zeroed();
                // SAFETY: `info` has room for `size` bytes, and is used only when all were written.
                let got = unsafe { libc::proc_pidfdinfo(pid, f.number, OPEN_FILE_PATH, info.as_mut_ptr().cast(), size) };
                (got == size).then(|| unsafe { info.assume_init() }).and_then(|i| path(&i.info.vip_path))
            })
            .collect()
    }
}

#[cfg(target_os = "linux")]
fn list_processes(with_open_files: bool) -> Option<Vec<Process>> {
    let link = |p: PathBuf| std::fs::read_link(p).ok().filter(|p| p.is_absolute());
    let one = |id: u32, own: PathBuf| Process {
        id,
        name: std::fs::read_to_string(own.join("comm")).unwrap_or_default().trim_end().to_owned(),
        program: link(own.join("exe")),
        folder: link(own.join("cwd")),
        open: if with_open_files {
            std::fs::read_dir(own.join("fd")).map(|d| d.flatten().filter_map(|e| link(e.path())).collect()).unwrap_or_default()
        } else {
            vec![]
        },
    };
    let all = std::fs::read_dir("/proc").ok()?.flatten();
    Some(all.filter_map(|e| Some(one(e.file_name().to_str()?.parse().ok()?, e.path()))).filter(|p| p.folder.is_some() || p.program.is_some()).collect())
}

#[cfg(windows)]
fn list_processes(_with_open_files: bool) -> Option<Vec<Process>> {
    use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
    let mut system = System::new().ok()?;
    let what = ProcessRefreshKind::nothing().with_cwd(UpdateKind::Always).with_exe(UpdateKind::Always);
    system.refresh_processes_specifics(ProcessesToUpdate::All, true, what);
    let one = |(id, p): (&sysinfo::Pid, &sysinfo::Process)| Process {
        id: id.as_u32(),
        name: p.name().to_string_lossy().into_owned(),
        program: p.exe().map(Path::to_owned),
        folder: p.cwd().filter(|f| f.is_absolute()).map(Path::to_owned),
        open: vec![],
    };
    Some(system.processes().iter().map(one).collect())
}

#[cfg(windows)]
mod win {
    use super::FileId;
    use std::{
        mem::{MaybeUninit, size_of},
        os::windows::{ffi::OsStrExt, fs::OpenOptionsExt, io::AsRawHandle},
        path::Path,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_ID_INFO, FILE_INFO_BY_HANDLE_CLASS, FILE_READ_ATTRIBUTES, FILE_STANDARD_INFO,
        FileIdInfo, FileStandardInfo, GetDiskFreeSpaceExW, GetFileInformationByHandleEx,
    };

    /// Open only to ask about, which works even while another program is using it.
    pub struct File(std::fs::File);

    impl File {
        pub fn open(path: &Path) -> Option<Self> {
            let mut how = std::fs::OpenOptions::new();
            how.access_mode(FILE_READ_ATTRIBUTES).custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT);
            how.open(path).ok().map(Self)
        }

        fn ask<T>(&self, what: FILE_INFO_BY_HANDLE_CLASS) -> Option<T> {
            let mut info = MaybeUninit::<T>::zeroed();
            // SAFETY: the handle is open, and `info` has room for the size passed.
            let worked = unsafe { GetFileInformationByHandleEx(self.0.as_raw_handle(), what, info.as_mut_ptr().cast(), size_of::<T>() as u32) };
            // SAFETY: these are plain numbers, and Windows filled them in.
            (worked != 0).then(|| unsafe { info.assume_init() })
        }

        pub fn id(&self) -> Option<FileId> {
            let info: FILE_ID_INFO = self.ask(FileIdInfo)?;
            Some(FileId { device: info.VolumeSerialNumber, number: u128::from_le_bytes(info.FileId.Identifier) })
        }
    }

    /// The space a file really takes, and which file it is when it has more than one name.
    pub fn size_and_links(path: &Path) -> Option<(u64, Option<(FileId, u64)>)> {
        let file = File::open(path)?;
        let info: FILE_STANDARD_INFO = file.ask(FileStandardInfo)?;
        let links = if info.NumberOfLinks > 1 { file.id().map(|id| (id, u64::from(info.NumberOfLinks))) } else { None };
        Some((u64::try_from(info.AllocationSize).ok()?, links))
    }

    pub fn free_space(path: &Path) -> Option<(u64, u64)> {
        let name: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
        let (mut free, mut total) = (0u64, 0u64);
        // SAFETY: `name` ends in a zero, and both numbers are valid places to write to.
        let worked = unsafe { GetDiskFreeSpaceExW(name.as_ptr(), &mut free, &mut total, std::ptr::null_mut()) };
        (worked != 0).then_some((free, total))
    }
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
    let (send, done) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut text = Vec::new();
        let _ = send.send(out.read_to_end(&mut text).ok().map(|_| text));
    });
    let start = Instant::now();
    let stop = |child: &mut std::process::Child| {
        let _ = child.kill();
        let _ = child.wait();
    };
    // A tool closes its output when it ends, so its end is known at once, without asking again and again.
    let Ok(text) = done.recv_timeout(limit) else {
        stop(&mut child);
        return None;
    };
    // By now it has ended or is about to. One that closed its output and goes on is stopped at the limit.
    let mut pause = Duration::from_micros(50);
    let code = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status.code()?,
            Ok(None) if start.elapsed() < limit => std::thread::sleep(pause),
            _ => {
                stop(&mut child);
                return None;
            }
        }
        pause = (pause * 2).min(Duration::from_millis(20));
    };
    Some((code, text?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_programs_find_each_other() {
        let temp = tempfile::tempdir().unwrap();
        let file = |name: &str| format!("{name}{}", std::env::consts::EXE_SUFFIX);
        let make = |folder: &str, name: &str| {
            let path = temp.path().join(folder).join(file(name));
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, "").unwrap();
            path
        };
        let (flat, flat_agent) = (make("bin", "byebytes"), make("bin", "byebytes-agent"));
        assert_eq!(find_program(&flat, "byebytes-agent"), flat_agent);
        // One that is missing is said to be beside the others, for the error message.
        assert_eq!(find_program(&flat, "byebytes-app"), flat.with_file_name(file("byebytes-app")));
        let (app, command) = (make("Byebytes.app/Contents/MacOS", "byebytes-app"), make("Byebytes.app/Contents/MacOS", "byebytes"));
        let agent = make("Byebytes.app/Contents/Helpers/Byebytes Agent.app/Contents/MacOS", "byebytes-agent");
        for from in [&app, &command, &agent] {
            assert_eq!(find_program(from, "byebytes-app"), app);
            assert_eq!(find_program(from, "byebytes"), command);
            assert_eq!(find_program(from, "byebytes-agent"), agent);
        }
    }

    #[test]
    fn only_our_own_app_image_counts() {
        let temp = tempfile::tempdir().unwrap();
        let (folder, file) = (temp.path().join("mounted"), temp.path().join("byebytes.AppImage"));
        let own = folder.join("usr/bin/byebytes");
        let find = |own: &Path, folder: &Path| find_app_image(own, Some(folder.into()), Some(file.clone().into()));
        assert_eq!(find(&own, &folder), None, "the file is gone");
        std::fs::write(&file, "").unwrap();
        assert_eq!(find(&own, &folder), Some(file.clone()));
        assert_eq!(find(Path::new("/usr/bin/byebytes"), &folder), None, "it belongs to another program");
        assert_eq!(find(&own, Path::new("")), None);
        assert_eq!(find_app_image(&own, None, Some(file.into())), None);
    }

    #[test]
    fn sizes_read_well() {
        for (n, want) in [
            (0, "0 B"),
            (999, "999 B"),
            (1000, "1.0 KB"),
            (99_949, "99.9 KB"),
            (123_456, "123 KB"),
            (999_600, "1.0 MB"),
            (12_340_000_000, "12.3 GB"),
            (4_200_000_000_000, "4.2 TB"),
        ] {
            assert_eq!(bytes(n), want);
        }
    }

    #[test]
    fn this_program_is_seen_with_what_it_uses() {
        let here = std::env::current_dir().unwrap().canonicalize().unwrap();
        assert!(folders_in_use().unwrap().iter().any(|p| p.canonicalize().is_ok_and(|p| p == here)));
        let path = std::env::temp_dir().canonicalize().unwrap().join(format!("bb-open-{}", std::process::id()));
        let _open = std::fs::File::create(&path).unwrap();
        let all = processes(true).unwrap();
        std::fs::remove_file(&path).unwrap();
        let own = all.iter().find(|p| p.id == std::process::id()).unwrap();
        assert_eq!(own.program.as_ref().unwrap().canonicalize().unwrap(), std::env::current_exe().unwrap().canonicalize().unwrap());
        assert!(!own.name.is_empty());
        if cfg!(unix) {
            assert!(own.open.contains(&path), "{:?}", own.open);
        }
    }

    #[test]
    fn a_folder_keeps_its_identity_when_renamed() {
        let dir = std::env::temp_dir().join(format!("bb-id-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("a")).unwrap();
        std::fs::create_dir_all(dir.join("other")).unwrap();
        let before = identity(&dir.join("a")).unwrap();
        std::fs::rename(dir.join("a"), dir.join("b")).unwrap();
        std::fs::create_dir(dir.join("a")).unwrap();
        let (moved, fresh) = (identity(&dir.join("b")), identity(&dir.join("a")));
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(moved, Some(before));
        assert_ne!(fresh, Some(before));
        assert_eq!(identity(&dir), None);
    }

    #[test]
    fn a_second_name_is_noticed() {
        let dir = std::env::temp_dir().join(format!("bb-names-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a"), vec![1u8; 100_000]).unwrap();
        std::fs::hard_link(dir.join("a"), dir.join("b")).unwrap();
        let found = list(&dir, false).unwrap().entries;
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(found.len(), 2);
        assert!(found.iter().all(|e| e.used >= 100_000 && e.links.is_some_and(|(_, n)| n == 2)), "{found:?}");
        assert_eq!(found[0].links, found[1].links);
    }

    #[test]
    fn mounted_places_are_read_from_the_list() {
        let list = b"36 35 98:0 /mnt1 /mnt2 rw,noatime master:1 - ext3 /dev/root rw\n\
                     41 36 8:1 /photos /home/me/code/app/target/my\\040data rw - ext4 /dev/sda1 rw\n\
                     broken line\n";
        assert_eq!(mount_points(list), [PathBuf::from("/mnt2"), PathBuf::from("/home/me/code/app/target/my data")]);
        // Nothing is connected inside a folder that was just made.
        let temp = tempfile::tempdir().unwrap();
        assert_eq!(has_mount_inside(temp.path()), Some(false));
        if cfg!(target_os = "linux") {
            assert_eq!(has_mount_inside(Path::new("/")), Some(true));
        }
    }

    #[test]
    fn free_space_makes_sense() {
        let (free, total) = free_space(&std::env::temp_dir()).unwrap();
        assert!(free <= total && total > 0);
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
            // One that leaves something running with its output open, and one that closes its output and goes on.
            for script in ["sleep 30 & echo hi", "exec >&-; sleep 30"] {
                let start = Instant::now();
                assert!(run(Command::new("sh").args(["-c", script]), None, Duration::from_millis(300)).is_none(), "{script}");
                assert!(start.elapsed() < Duration::from_secs(5), "{script}");
            }
            // A quick one is not kept waiting.
            let start = Instant::now();
            for _ in 0..20 {
                assert_eq!(run(&mut Command::new("true"), None, Duration::from_secs(5)), Some((0, vec![])));
            }
            assert!(start.elapsed() < Duration::from_secs(2), "{:?}", start.elapsed());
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
        // A file the system stores compressed. Its private size reads as nothing, though all of it is its own.
        let mut seed = 7u32;
        let half_random: Vec<u8> = (0..2 << 20).map(|_| (seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223), (seed >> 28) as u8).1).collect();
        std::fs::write(dir.join("plain"), half_random).unwrap();
        let _ = Command::new("ditto").arg("--hfsCompression").arg(dir.join("plain")).arg(dir.join("packed")).status();
        let sorted = |l: Listing| {
            let mut all: Vec<_> = l.entries.iter().map(|e| format!("{e:?}")).collect();
            all.sort();
            (l.device, l.unreadable, l.shares, all)
        };
        let folders = [dir.clone(), dir.join("folder"), PathBuf::from("/usr/bin"), PathBuf::from("/usr/lib")];
        // Whatever the hint says about the folder around it, the answer is the same.
        let hinted: Vec<_> = folders.iter().map(|f| (sorted(bulk::list(f, false).unwrap().unwrap()), sorted(bulk::list(f, true).unwrap().unwrap()))).collect();
        let pairs: Vec<_> = folders.iter().map(|f| (sorted(bulk::list(f, false).unwrap().unwrap()), sorted(list_one_by_one(f).unwrap()))).collect();
        let clone = list(&dir, false).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        for (without, with) in hinted {
            assert_eq!(without, with);
        }
        assert!(clone.shares, "a clone was not noticed");
        if let Some(packed) = clone.entries.iter().find(|e| e.name == "packed") {
            assert!(packed.used > 100_000 && packed.private == packed.used, "{packed:?}");
        }
        let private = |name: &str| clone.entries.iter().find(|e| e.name == name).map(|e| (e.private, e.used)).unwrap();
        assert!(private("clone").0 < private("clone").1, "{:?}", private("clone"));
        assert_eq!(private("file with a rather long name, number 598").0, private("file with a rather long name, number 598").1);
        for (quick, slow) in pairs {
            assert_eq!(quick, slow);
        }
        assert!(list(Path::new("/no/such/place"), false).is_err());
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
        assert_eq!(alone, None, "it shares nothing yet, so all of it is its own");
        // Only APFS can make a clone.
        if let Some(shared) = shared {
            assert!(shared < 1 << 20, "{shared}");
        }
    }
}
