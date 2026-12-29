//! Starting the background agent when someone logs in, the way each system wants it.

use std::{path::Path, process::Command};

const NAME: &str = "dev.byebytes.agent";

fn run(program: &str, args: &[&str]) -> Result<(), String> {
    let out = Command::new(program).args(args).output().map_err(|e| format!("{program}: {e}"))?;
    if out.status.success() { Ok(()) } else { Err(format!("{program}: {}", String::from_utf8_lossy(&out.stderr).trim())) }
}

#[cfg(target_os = "macos")]
mod system {
    use super::{NAME, run};
    use std::{
        fs,
        path::{Path, PathBuf},
    };

    fn file(home: &Path) -> PathBuf {
        bb_platform::login_file(home).unwrap_or_default()
    }

    fn session() -> Result<String, String> {
        let out = std::process::Command::new("/usr/bin/id").arg("-u").output().map_err(|e| e.to_string())?;
        Ok(format!("gui/{}", String::from_utf8_lossy(&out.stdout).trim()))
    }

    pub fn is_on(home: &Path) -> bool {
        file(home).is_file()
    }

    pub fn turn_on(home: &Path, program: &Path) -> Result<(), String> {
        if bb_platform::is_read_only(program) {
            return Err("move Byebytes to your Applications folder first, and open it from there. From here it could not start at login".into());
        }
        let path = program.to_str().ok_or("the program is in a folder whose name is not valid text")?;
        let path = path.replace('&', "&amp;").replace('<', "&lt;");
        let text = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>Label</key><string>{NAME}</string>
<key>ProgramArguments</key><array><string>{path}</string></array>
<key>RunAtLoad</key><true/>
<key>KeepAlive</key><dict><key>SuccessfulExit</key><false/></dict>
<key>ThrottleInterval</key><integer>60</integer>
<key>ProcessType</key><string>Interactive</string>
<key>AssociatedBundleIdentifiers</key><string>dev.byebytes.app</string>
</dict></plist>
"#
        );
        let file = file(home);
        let problem = |e: std::io::Error| format!("{}: {e}", file.display());
        fs::create_dir_all(file.parent().unwrap_or(home)).map_err(problem)?;
        fs::write(&file, text).map_err(problem)?;
        let session = session()?;
        // An older copy may still be running.
        let _ = run("/bin/launchctl", &["bootout", &format!("{session}/{NAME}")]);
        run("/bin/launchctl", &["bootstrap", &session, &file.to_string_lossy()])
    }

    pub fn turn_off(home: &Path) -> Result<(), String> {
        let _ = run("/bin/launchctl", &["bootout", &format!("{}/{NAME}", session()?)]);
        match fs::remove_file(file(home)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
            _ => Ok(()),
        }
    }
}

/// What systemd has to know. An AppImage holds all programs, so it is told which one to start.
#[cfg(any(target_os = "linux", test))]
fn unit(path: &str, is_app_image: bool) -> String {
    // Systemd gives % and $ a meaning of their own.
    let there = path.replace('%', "%%");
    let quoted = there.replace('\\', "\\\\").replace('"', "\\\"").replace('$', "$$");
    let which = if is_app_image { " --agent" } else { "" };
    // Without the condition, systemd would try again every minute after Byebytes is uninstalled.
    // Ending the agent must not end a cleanup or the window it started, hence KillMode.
    format!(
        "[Unit]\nDescription=Byebytes background agent\nConditionFileIsExecutable={there}\n\n[Service]\nExecStart=\"{quoted}\"{which}\nRestart=on-failure\nRestartSec=60\nKillMode=process\n\n[Install]\nWantedBy=default.target\n"
    )
}

#[cfg(target_os = "linux")]
mod system {
    use super::{NAME, run};
    use std::{
        fs,
        path::{Path, PathBuf},
    };

    fn file(home: &Path) -> PathBuf {
        bb_platform::login_file(home).unwrap_or_default()
    }

    pub fn is_on(home: &Path) -> bool {
        file(home).is_file()
    }

    pub fn turn_on(home: &Path, program: &Path) -> Result<(), String> {
        let path = program.to_str().ok_or("the program is in a folder whose name is not valid text")?;
        let text = super::unit(path, bb_platform::app_image().is_some());
        let file = file(home);
        let problem = |e: std::io::Error| format!("{}: {e}", file.display());
        fs::create_dir_all(file.parent().unwrap_or(home)).map_err(problem)?;
        fs::write(&file, text).map_err(problem)?;
        let unit = format!("{NAME}.service");
        let start = || {
            run("systemctl", &["--user", "daemon-reload"])?;
            run("systemctl", &["--user", "enable", &unit])?;
            run("systemctl", &["--user", "restart", &unit])
        };
        start().inspect_err(|_| {
            let _ = fs::remove_file(&file);
        })
    }

    pub fn turn_off(home: &Path) -> Result<(), String> {
        let _ = run("systemctl", &["--user", "disable", "--now", &format!("{NAME}.service")]);
        match fs::remove_file(file(home)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
            _ => Ok(()),
        }
    }
}

#[cfg(windows)]
mod system {
    use super::{NAME, run};
    use std::path::Path;

    const KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";

    pub fn is_on(_home: &Path) -> bool {
        run("reg", &["query", KEY, "/v", NAME]).is_ok()
    }

    pub fn turn_on(_home: &Path, program: &Path) -> Result<(), String> {
        run("reg", &["add", KEY, "/v", NAME, "/t", "REG_SZ", "/d", &format!("\"{}\"", program.display()), "/f"])?;
        // A second copy notices the first one and ends.
        std::process::Command::new(program).spawn().map(drop).map_err(|e| e.to_string())
    }

    pub fn turn_off(home: &Path) -> Result<(), String> {
        let _ = run("taskkill", &["/IM", "byebytes-agent.exe", "/F"]);
        if is_on(home) { run("reg", &["delete", KEY, "/v", NAME, "/f"]) } else { Ok(()) }
    }
}

pub fn is_on(home: &Path) -> bool {
    system::is_on(home)
}

pub fn turn_on(home: &Path, program: &Path) -> Result<(), String> {
    system::turn_on(home, program)
}

pub fn turn_off(home: &Path) -> Result<(), String> {
    system::turn_off(home)
}

#[cfg(test)]
mod tests {
    #[test]
    fn systemd_gets_the_path_as_it_is() {
        let text = super::unit("/home/a b/100%/$x/byebytes-agent", false);
        assert!(text.contains("\nConditionFileIsExecutable=/home/a b/100%%/$x/byebytes-agent\n"), "{text}");
        assert!(text.contains("\nExecStart=\"/home/a b/100%%/$$x/byebytes-agent\"\n"), "{text}");
        assert!(super::unit("/home/a/byebytes.AppImage", true).contains("\nExecStart=\"/home/a/byebytes.AppImage\" --agent\n"));
    }
}
