//! Starts the window, or the small panel beside the icon. Both are the program `byebytes-app`, so
//! nothing here has to load what draws them.

use std::{path::PathBuf, process::Command};

#[derive(Clone, Debug)]
pub struct Window {
    program: PathBuf,
}

impl Window {
    /// `None` where only the command line programs are installed.
    pub fn find() -> Option<Self> {
        let program = bb_platform::program("byebytes-app").ok()?;
        program.is_file().then_some(Self { program })
    }

    fn command(&self) -> Command {
        let mut command = Command::new(&self.program);
        // The window stays when the agent ends.
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        with_desktop(&mut command);
        command
    }

    /// Open the window, or bring it to the front.
    pub fn open(&self) {
        if let Ok(mut child) = self.command().spawn() {
            // On Unix a program that ended stays in the list until someone asks how it ended.
            std::thread::spawn(move || child.wait());
        }
    }
}

/// Open a page in someone's browser.
pub fn open_page(address: &str) {
    let (program, first) = if cfg!(target_os = "macos") {
        ("/usr/bin/open", None)
    } else if cfg!(windows) {
        // The part of Windows that opens links. `start` would give some characters a meaning.
        ("rundll32", Some("url.dll,FileProtocolHandler"))
    } else {
        ("xdg-open", None)
    };
    let mut command = Command::new(program);
    command.args(first).arg(address);
    with_desktop(&mut command);
    if let Ok(mut child) = command.spawn() {
        std::thread::spawn(move || child.wait());
    }
}

/// Tell a program where the desktop is, if the agent does not know.
#[allow(unused_variables)]
fn with_desktop(command: &mut Command) {
    #[cfg(target_os = "linux")]
    if ["DISPLAY", "WAYLAND_DISPLAY"].iter().all(|n| std::env::var_os(n).is_none()) {
        command.envs(desktop());
    }
}

/// The agent can start before the desktop does. Then only systemd knows where the desktop is.
#[cfg(target_os = "linux")]
fn desktop() -> Vec<(String, String)> {
    let told = Command::new("systemctl").args(["--user", "show-environment"]).output();
    told.map(|o| names_of_desktop(&String::from_utf8_lossy(&o.stdout))).unwrap_or_default()
}

#[cfg(any(target_os = "linux", test))]
fn names_of_desktop(text: &str) -> Vec<(String, String)> {
    const NAMES: [&str; 5] = ["DISPLAY", "WAYLAND_DISPLAY", "XAUTHORITY", "XDG_CURRENT_DESKTOP", "XDG_SESSION_TYPE"];
    let pairs = text.lines().filter_map(|l| l.split_once('='));
    pairs.filter(|(name, _)| NAMES.contains(name)).map(|(name, value)| (name.into(), value.into())).collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_the_desktop_is_taken_over() {
        let text = "HOME=/home/a\nDISPLAY=:0\nWAYLAND_DISPLAY=wayland-0\nPATH=/bin\nnonsense\n";
        let names = super::names_of_desktop(text);
        assert_eq!(names, [("DISPLAY".into(), ":0".into()), ("WAYLAND_DISPLAY".to_owned(), "wayland-0".to_owned())]);
    }
}

#[cfg(not(target_os = "linux"))]
pub use panel::{Panel, Place};

/// On Linux a program can not say where on the screen its window goes, so there the icon has only
/// a menu.
#[cfg(not(target_os = "linux"))]
mod panel {
    use super::Window;
    use std::{
        process::Child,
        sync::{Arc, Mutex, PoisonError},
        time::{Duration, Instant},
    };

    /// Where the icon is: which screen, and the area on it.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Place {
        pub screen: u64,
        pub x: f64,
        pub y: f64,
        pub width: f64,
        pub height: f64,
    }

    #[derive(Default)]
    struct State {
        child: Option<Child>,
        closed: Option<Instant>,
    }

    #[derive(Debug, Eq, PartialEq)]
    enum Do {
        Open,
        Close,
        Nothing,
    }

    /// A click on the icon opens the panel, and the next click closes it. That second click may
    /// have closed it already, because the panel goes away when someone clicks elsewhere.
    fn click(is_open: bool, closed: Option<Duration>) -> Do {
        match closed {
            _ if is_open => Do::Close,
            Some(ago) if ago < Duration::from_millis(400) => Do::Nothing,
            _ => Do::Open,
        }
    }

    pub struct Panel {
        window: Window,
        state: Arc<Mutex<State>>,
    }

    impl Panel {
        pub fn new(window: Window) -> Self {
            Self { window, state: Arc::default() }
        }

        pub fn click(&self, place: Place) {
            let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            match click(state.child.is_some(), state.closed.map(|c| c.elapsed())) {
                Do::Nothing => {}
                // It holds nothing that could be lost. A cleanup is done by another program.
                Do::Close => drop(state.child.as_mut().map(Child::kill)),
                Do::Open => {
                    let numbers = [place.x, place.y, place.width, place.height].map(|n| format!("{n:.1}"));
                    let started = self.window.command().arg("panel").arg(place.screen.to_string()).args(numbers).spawn();
                    state.child = started.ok();
                    if state.child.is_some() {
                        let state = self.state.clone();
                        std::thread::spawn(move || watch(&state));
                    }
                }
            }
        }
    }

    fn watch(state: &Mutex<State>) {
        loop {
            std::thread::sleep(Duration::from_millis(50));
            let mut state = state.lock().unwrap_or_else(PoisonError::into_inner);
            if !matches!(state.child.as_mut().map(Child::try_wait), Some(Ok(None))) {
                *state = State { child: None, closed: Some(Instant::now()) };
                return;
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn clicks() {
            assert_eq!(click(false, None), Do::Open);
            assert_eq!(click(true, None), Do::Close);
            assert_eq!(click(true, Some(Duration::ZERO)), Do::Close);
            assert_eq!(click(false, Some(Duration::from_millis(60))), Do::Nothing);
            assert_eq!(click(false, Some(Duration::from_secs(1))), Do::Open);
        }
    }
}
