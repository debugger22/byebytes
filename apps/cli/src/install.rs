//! Puts a newer version of Byebytes in the place of this one.
//!
//! The files come from the release on GitHub. The release has a list of their checksums, signed with
//! a key that only the release workflow holds. This program knows the public half. Nothing is opened
//! or started before the list is proven and the file matches it. After that the release's own install
//! script does the work, the same one that `curl … | sh` runs, or on Windows its installer. So there
//! is one way to install Byebytes, and it is tried on every system before each release.

use minisign_verify::{PublicKey, Signature};
use semver::Version;
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    fs,
    io::Read,
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};

/// The public halves of the keys a release may be signed with, one in each line.
const KEYS: &str = include_str!("../update.pub");
const SITE: &str = "https://github.com/debugger22/byebytes/releases/download";
const OWN: &str = env!("CARGO_PKG_VERSION");
const LIST: &str = "SHA256SUMS";
const SCRIPT: &str = "install.sh";
/// Ten times the size of a release, so a wrong answer cannot fill the disk.
const LARGEST: u64 = 400_000_000;

/// How this copy got here, which is also how a newer one gets here.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Way {
    /// `Byebytes.app` in this folder.
    Mac { apps: PathBuf },
    /// What the install command puts in `~/.local/lib/byebytes`.
    Linux,
    /// What the installer puts in someone's own programs.
    Windows,
    /// Something else put it here, and has to bring the next one too.
    ByHand(String),
}

/// Where a release is read from.
#[derive(Clone, Debug)]
pub enum From {
    Site,
    /// A folder with the files of one release, for trying it before it is public.
    Folder(PathBuf),
}

#[derive(Debug, Eq, PartialEq)]
pub enum Done {
    Installed(Version),
    /// On Windows the installer goes on after this program has ended, because it replaces it.
    Started(Version),
}

/// What this computer is, for the name of the file.
pub struct Here<'a> {
    pub system: &'a str,
    pub chip: &'a str,
    pub program: &'a Path,
    pub home: &'a Path,
    /// Where Windows keeps someone's own programs.
    pub programs: Option<PathBuf>,
    pub is_app_image: bool,
}

impl<'a> Here<'a> {
    pub fn now(program: &'a Path, home: &'a Path) -> Self {
        let programs = std::env::var_os("LOCALAPPDATA").map(|f| PathBuf::from(f).join("Programs"));
        Self { system: bb_platform::SYSTEM, chip: std::env::consts::ARCH, program, home, programs, is_app_image: std::env::var_os("APPIMAGE").is_some() }
    }

    pub fn way(&self) -> Way {
        let real = |p: &Path| bb_scan::real_path(p).unwrap_or_else(|| p.to_owned());
        let program = real(self.program);
        match self.system {
            "macos" => {
                let bundle =
                    program.ancestors().nth(3).filter(|b| b.file_name().is_some_and(|n| n == "Byebytes.app") && program.ends_with("Contents/MacOS/byebytes"));
                let Some(apps) = bundle.and_then(Path::parent) else {
                    return Way::ByHand("this copy is not inside Byebytes.app".into());
                };
                if apps.components().any(|c| c.as_os_str() == "AppTranslocation") {
                    return Way::ByHand("macOS runs this copy from a folder of its own. Move Byebytes to Applications, and open it there".into());
                }
                if tempfile::Builder::new().prefix(".byebytes-try").tempdir_in(apps).is_err() {
                    return Way::ByHand(format!("only an administrator can change {}", apps.display()));
                }
                Way::Mac { apps: apps.to_owned() }
            }
            "windows" => match &self.programs {
                Some(programs) if program.parent() == Some(&real(&programs.join("Byebytes"))) => Way::Windows,
                _ => Way::ByHand("this copy did not come from the installer".into()),
            },
            _ if self.is_app_image => Way::ByHand("an AppImage is one file that you keep where you like. Download the new one in its place".into()),
            _ if program == real(&self.home.join(".local/lib/byebytes")).join("byebytes") => Way::Linux,
            _ if program.starts_with("/usr") || program.starts_with("/opt") => {
                Way::ByHand("it was installed as a package. Install the new package the same way".into())
            }
            _ => Way::ByHand("this copy did not come from the install command".into()),
        }
    }

    /// The file of a release that fits this computer.
    fn file(&self, way: &Way, version: &Version) -> Result<String, String> {
        let chip = match self.chip {
            "x86_64" => "x64",
            "aarch64" => "arm64",
            other => return Err(format!("there is no build for {other}")),
        };
        Ok(match way {
            Way::Mac { .. } => format!("byebytes-{version}-macos.zip"),
            Way::Linux => format!("byebytes-{version}-linux-{chip}.tar.gz"),
            Way::Windows => format!("byebytes-{version}-windows-{chip}.msi"),
            Way::ByHand(why) => return Err(why.clone()),
        })
    }
}

/// The keys this build trusts. A development build also takes one from a test.
fn keys(var: crate::clean::Var<'_>) -> Vec<String> {
    let test = if cfg!(debug_assertions) { var("BYEBYTES_UPDATE_KEY") } else { None };
    let built_in = KEYS.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).map(str::to_owned);
    built_in.chain(test).collect()
}

/// Whether this build can prove where a download is from. Without that it installs nothing.
pub fn can_check(var: crate::clean::Var<'_>) -> bool {
    !keys(var).is_empty()
}

/// The checksums in a list, by the name of the file, once the list is proven to be from a release.
fn proven(list: &[u8], signature: &str, keys: &[String]) -> Result<HashMap<String, String>, String> {
    let signature = Signature::decode(signature).map_err(|_| "the signature of the release cannot be read")?;
    let fits = |key: &String| PublicKey::from_base64(key).is_ok_and(|key| key.verify(list, &signature, false).is_ok());
    if !keys.iter().any(fits) {
        return Err("the release is not signed by the key of Byebytes, so nothing was installed".into());
    }
    let text = std::str::from_utf8(list).map_err(|_| "the list of files cannot be read")?;
    let mut sums = HashMap::new();
    for line in text.lines().filter(|l| !l.trim().is_empty()) {
        let (sum, name) = line.split_once(' ').ok_or("the list of files cannot be read")?;
        let is_sum = sum.len() == 64 && sum.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
        // `sha256sum` puts a star before the name of a file it read as it is.
        let name = name.trim_start_matches([' ', '*']);
        if !is_sum || name.is_empty() || name.contains(['/', '\\']) {
            return Err("the list of files cannot be read".into());
        }
        sums.insert(name.to_owned(), sum.to_owned());
    }
    Ok(sums)
}

fn sum_of(file: &Path) -> Result<String, String> {
    let mut file = fs::File::open(file).map_err(|e| e.to_string())?;
    let (mut hash, mut part) = (Sha256::new(), vec![0; 1 << 16]);
    loop {
        match file.read(&mut part).map_err(|e| e.to_string())? {
            0 => break,
            n => hash.update(part.get(..n).unwrap_or_default()),
        }
    }
    Ok(hash.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// Bring one file of a release here. It is not trusted yet.
fn fetch(from: &From, version: Option<&Version>, name: &str, to: &Path, largest: u64, limit: Duration) -> Result<(), String> {
    match from {
        From::Folder(folder) => {
            let file = folder.join(name);
            let size = file.metadata().map_err(|_| format!("{} is missing", file.display()))?.len();
            if size > largest {
                return Err(format!("{name} is larger than a release can be"));
            }
            fs::copy(&file, to).map(drop).map_err(|e| format!("{}: {e}", file.display()))
        }
        From::Site => {
            let version = version.ok_or("no version was named")?;
            let mut command = Command::new(crate::updates::curl());
            // `--disable` has to come first. It ignores the settings someone has for their own use.
            command.args(["--disable", "--silent", "--fail", "--location", "--proto", "=https", "--proto-redir", "=https", "--user-agent", "byebytes"]);
            command.args(["--max-time", &limit.as_secs().to_string(), "--max-filesize", &largest.to_string(), "--output"]).arg(to);
            command.arg(format!("{SITE}/v{version}/{name}"));
            match bb_platform::run(&mut command, None, limit + Duration::from_secs(10)) {
                Some((0, _)) if to.metadata().is_ok_and(|m| m.len() <= largest) => Ok(()),
                Some((0, _)) => Err(format!("{name} is larger than a release can be")),
                Some((22, _)) => Err(format!("the release has no {name}")),
                Some((code, _)) => Err(format!("{name} could not be downloaded (curl said {code})")),
                None => Err("`curl` is missing, or took too long".into()),
            }
        }
    }
}

/// A folder as an address, for the `curl` in the install script.
fn address(folder: &Path) -> Option<String> {
    let mut address = String::from("file://");
    for byte in folder.to_str()?.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'/' | b'-' | b'_' | b'.' | b'~') {
            address.push(char::from(byte));
        } else {
            address.push_str(&format!("%{byte:02X}"));
        }
    }
    Some(address)
}

/// The version a copy of the install script belongs to.
fn version_in(script: &Path) -> Result<Version, String> {
    let text = fs::read_to_string(script).map_err(|e| e.to_string())?;
    let line = text.lines().find_map(|l| l.strip_prefix("version='")?.strip_suffix('\''));
    line.and_then(|v| Version::parse(v).ok()).ok_or_else(|| "the install script names no version".into())
}

pub struct Request<'a> {
    pub here: Here<'a>,
    /// A private folder that only this person can write to.
    pub data: &'a Path,
    pub from: From,
    /// The version to get from the site. A folder says its own.
    pub version: Option<Version>,
    /// Open the window again afterwards, where the installer has to close it.
    pub reopen: bool,
}

/// Download, check and install. `hold` is called once everything is here and proven, right before
/// anything changes, and what it returns is kept until the end: the lock that keeps a cleanup away.
pub fn install<L>(request: &Request<'_>, var: crate::clean::Var<'_>, hold: impl FnOnce() -> Result<L, String>) -> Result<Done, String> {
    let way = request.here.way();
    if let Way::ByHand(why) = &way {
        return Err(why.clone());
    }
    let keys = keys(var);
    if keys.is_empty() {
        return Err("this build cannot prove where a download is from, so it installs nothing".into());
    }
    let own = Version::parse(OWN).map_err(|e| e.to_string())?;
    let work = request.data.join("update");
    clear(&work)?;
    bb_platform::create_private(&work).map_err(|e| format!("{}: {e}", work.display()))?;
    let done = (|| {
        let named = request.version.as_ref();
        let quick = Duration::from_secs(60);
        fetch(&request.from, named, LIST, &work.join(LIST), 100_000, quick)?;
        fetch(&request.from, named, &format!("{LIST}.minisig"), &work.join("signature"), 100_000, quick)?;
        let list = fs::read(work.join(LIST)).map_err(|e| e.to_string())?;
        let signature = fs::read_to_string(work.join("signature")).map_err(|_| "the signature of the release cannot be read")?;
        let sums = proven(&list, &signature, &keys)?;
        let get = |name: &str, largest: u64, limit: Duration| {
            let want = sums.get(name).ok_or_else(|| format!("the release has no {name}"))?;
            fetch(&request.from, named, name, &work.join(name), largest, limit)?;
            if sum_of(&work.join(name))? != *want {
                return Err(format!("{name} is not the file that the release lists, so nothing was installed"));
            }
            Ok::<_, String>(())
        };
        // The script is part of the signed list, and says which version all of this is.
        get(SCRIPT, 1_000_000, quick)?;
        let version = version_in(&work.join(SCRIPT))?;
        if named.is_some_and(|named| *named != version) {
            return Err(format!("the release is {version}, and not the one that was asked for"));
        }
        // Never back to an older one: its mistakes are the reason for the newer one.
        let again = matches!(request.from, From::Folder(_)) && version == own;
        if version < own || (version == own && !again) {
            return Err(format!("{version} is not newer than {OWN}"));
        }
        let file = request.here.file(&way, &version)?;
        get(&file, LARGEST, Duration::from_secs(15 * 60))?;
        let _held = hold()?;
        match &way {
            Way::Windows => start_installer(&work.join(&file), request.reopen).map(|()| Done::Started(version)),
            _ => run_script(&way, &work, request, var).and_then(|()| arrived(request.here.program, &version)).map(|()| Done::Installed(version)),
        }
    })();
    // The Windows installer still reads its file. The next update clears it away.
    if !matches!(done, Ok(Done::Started(_))) {
        let _ = clear(&work);
    }
    done
}

/// Remove what an earlier try left. Only ever this one folder, and never through a link.
fn clear(work: &Path) -> Result<(), String> {
    match work.symlink_metadata() {
        Ok(meta) if meta.is_dir() => fs::remove_dir_all(work),
        Ok(_) => fs::remove_file(work),
        Err(_) => Ok(()),
    }
    .map_err(|e| format!("{}: {e}", work.display()))
}

fn run_script(way: &Way, work: &Path, request: &Request<'_>, var: crate::clean::Var<'_>) -> Result<(), String> {
    let from = address(work).ok_or("the name of the data folder cannot be written as an address")?;
    let mut command = Command::new("/bin/sh");
    // Both of what it prints, because it says what went wrong on the second one.
    command.args(["-c", "exec /bin/sh \"$1\" 2>&1", "sh"]).arg(work.join(SCRIPT));
    command.env_clear().env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin").env("HOME", request.here.home).env("BYEBYTES_FROM", from);
    for name in ["TMPDIR", "XDG_DATA_HOME", "LANG"] {
        command.envs(std::env::var_os(name).map(|value| (name, value)));
    }
    if let Way::Mac { apps } = way {
        command.env("BYEBYTES_APPS", apps);
    }
    // Someone who dragged the app from the disk image never asked for a command in the terminal.
    let link = request.here.home.join(".local/bin/byebytes");
    if !link.symlink_metadata().is_ok_and(|m| m.is_symlink()) {
        command.env("BYEBYTES_LINK", "no");
    }
    // A build of one's own is not checked by Apple.
    if cfg!(debug_assertions) && var("BYEBYTES_UNSIGNED").is_some() {
        command.env("BYEBYTES_UNSIGNED", "1");
    }
    match bb_platform::run(&mut command, None, Duration::from_secs(10 * 60)) {
        Some((0, _)) => Ok(()),
        Some((_, said)) => {
            let said = String::from_utf8_lossy(&said);
            let last = said.lines().rfind(|l| !l.trim().is_empty()).unwrap_or("the install script stopped without a reason");
            Err(last.trim().trim_start_matches("Byebytes was not installed: ").to_owned())
        }
        None => Err("the install script took too long".into()),
    }
}

/// The copy at this place is the new one now.
fn arrived(program: &Path, version: &Version) -> Result<(), String> {
    let mut command = Command::new(program);
    command.arg("--version").env_remove("BYEBYTES_UPDATE_FROM");
    match bb_platform::run(&mut command, None, Duration::from_secs(30)) {
        Some((0, said)) if String::from_utf8_lossy(&said).trim() == format!("byebytes {version}") => Ok(()),
        _ => Err(format!("the install script ended, but {} is not version {version}", program.display())),
    }
}

/// Windows cannot replace a program that runs, and this is one. So the installer starts on its own,
/// and this program ends. The installer closes the agent and the window, and starts the agent again.
fn start_installer(file: &Path, reopen: bool) -> Result<(), String> {
    let root = std::env::var_os("SystemRoot").map_or_else(|| PathBuf::from("C:\\Windows"), PathBuf::from);
    let mut command = Command::new(root.join("System32").join("msiexec.exe"));
    command.arg("/i").arg(file).args(["/qn", "/norestart"]);
    // What the installer did stays beside its file, for when someone has to find out what went wrong.
    command.arg("/l*v").arg(file.with_file_name("installer.log"));
    if reopen {
        command.arg("REOPEN=1");
    }
    command.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    // Not a child of this console, so it goes on when this program and whoever started it are gone.
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0000_0008 | 0x0000_0200 | 0x0800_0000);
    command.spawn().map(drop).map_err(|e| format!("the installer could not start: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn here<'a>(system: &'a str, program: &'a Path, home: &'a Path) -> Here<'a> {
        Here { system, chip: "aarch64", program, home, programs: Some(home.join("AppData/Local/Programs")), is_app_image: false }
    }

    #[test]
    fn only_a_copy_that_an_installer_put_there_updates_itself() {
        let temp = tempfile::tempdir().unwrap();
        let home = bb_scan::real_path(temp.path()).unwrap();
        let make = |path: &str| {
            let file = home.join(path);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(&file, "").unwrap();
            file
        };
        let in_app = make("Applications/Byebytes.app/Contents/MacOS/byebytes");
        assert_eq!(here("macos", &in_app, &home).way(), Way::Mac { apps: home.join("Applications") });
        let moved = make("AppTranslocation/X/d/Byebytes.app/Contents/MacOS/byebytes");
        assert!(matches!(here("macos", &moved, &home).way(), Way::ByHand(why) if why.contains("Move Byebytes to Applications")));
        let built = make("code/target/debug/byebytes");
        assert!(matches!(here("macos", &built, &home).way(), Way::ByHand(_)));

        let local = make(".local/lib/byebytes/byebytes");
        assert_eq!(here("linux", &local, &home).way(), Way::Linux);
        assert!(matches!(here("linux", &built, &home).way(), Way::ByHand(_)));
        assert!(matches!(here("linux", Path::new("/usr/bin/byebytes"), &home).way(), Way::ByHand(why) if why.contains("package")));
        let mut image = here("linux", &local, &home);
        image.is_app_image = true;
        assert!(matches!(image.way(), Way::ByHand(why) if why.contains("AppImage")));

        let installed = make("AppData/Local/Programs/Byebytes/byebytes.exe");
        assert_eq!(here("windows", &installed, &home).way(), Way::Windows);
        assert!(matches!(here("windows", &built, &home).way(), Way::ByHand(_)));
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_that_cannot_be_changed_is_left_to_its_owner() {
        use std::os::unix::fs::PermissionsExt;
        let temp = tempfile::tempdir().unwrap();
        let home = bb_scan::real_path(temp.path()).unwrap();
        let program = home.join("Applications/Byebytes.app/Contents/MacOS/byebytes");
        fs::create_dir_all(program.parent().unwrap()).unwrap();
        fs::write(&program, "").unwrap();
        fs::set_permissions(home.join("Applications"), fs::Permissions::from_mode(0o555)).unwrap();
        let way = here("macos", &program, &home).way();
        fs::set_permissions(home.join("Applications"), fs::Permissions::from_mode(0o755)).unwrap();
        assert!(matches!(way, Way::ByHand(why) if why.contains("administrator")), "root can write anywhere, so this needs a normal user");
    }

    #[test]
    fn each_computer_gets_its_own_file() {
        let (home, version) = (Path::new("/home/x"), Version::parse("1.2.3-beta.1").unwrap());
        let mut here = here("linux", home, home);
        assert_eq!(here.file(&Way::Linux, &version).unwrap(), "byebytes-1.2.3-beta.1-linux-arm64.tar.gz");
        assert_eq!(here.file(&Way::Mac { apps: home.into() }, &version).unwrap(), "byebytes-1.2.3-beta.1-macos.zip");
        here.chip = "x86_64";
        assert_eq!(here.file(&Way::Windows, &version).unwrap(), "byebytes-1.2.3-beta.1-windows-x64.msi");
        here.chip = "riscv64";
        assert!(here.file(&Way::Linux, &version).is_err());
    }

    #[test]
    fn a_folder_becomes_an_address() {
        assert_eq!(address(Path::new("/Users/a b/Library/Application Support/x")).unwrap(), "file:///Users/a%20b/Library/Application%20Support/x");
        assert_eq!(address(Path::new("/tmp/é#?")).unwrap(), "file:///tmp/%C3%A9%23%3F");
    }
}
