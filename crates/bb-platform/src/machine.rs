//! Whether now is a good moment to do something: power, load, and whether anyone is there.

/// What the computer is doing right now.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Machine {
    /// On mains power, or a computer without a battery.
    pub plugged_in: bool,
    /// Something is working hard, such as a build.
    pub busy: bool,
    /// Seconds since someone last used it. `None` when the system does not say.
    pub idle: Option<u64>,
}

impl Machine {
    pub fn now() -> Self {
        Self { plugged_in: plugged_in(), busy: busy(), idle: idle() }
    }
}

/// Let everything else on the computer go first. For work that nobody is waiting for.
pub fn go_background() {
    #[cfg(target_os = "macos")]
    // SAFETY: this changes only this process. If it fails, the work just runs at normal speed.
    unsafe {
        const DARWIN_PROCESS: i32 = 4;
        const DARWIN_BACKGROUND: i32 = 0x1000;
        libc::setpriority(DARWIN_PROCESS, 0, DARWIN_BACKGROUND);
    }
    #[cfg(target_os = "linux")]
    // SAFETY: the same.
    unsafe {
        const ONE_PROCESS: i32 = 1;
        const WHEN_IDLE: i32 = 3 << 13;
        libc::setpriority(libc::PRIO_PROCESS, 0, 19);
        libc::syscall(libc::SYS_ioprio_set, ONE_PROCESS, 0, WHEN_IDLE);
    }
    #[cfg(windows)]
    // SAFETY: the same.
    unsafe {
        use windows_sys::Win32::System::Threading::{GetCurrentProcess, PROCESS_MODE_BACKGROUND_BEGIN, SetPriorityClass};
        SetPriorityClass(GetCurrentProcess(), PROCESS_MODE_BACKGROUND_BEGIN);
    }
}

/// Wait until the system says that a disk is getting full, has room again, or was connected or
/// removed. Returns false at once where there is no such signal. It is a bonus: on every system,
/// free space is read once a minute anyway.
pub fn wait_for_disk_signal() -> bool {
    #[cfg(target_os = "macos")]
    {
        // SAFETY: a new queue, one filter without any data, and room for the one event asked for.
        unsafe {
            let queue = libc::kqueue();
            let want =
                libc::kevent { ident: 0, filter: libc::EVFILT_FS, flags: libc::EV_ADD | libc::EV_CLEAR, fflags: 0, data: 0, udata: std::ptr::null_mut() };
            let mut got: libc::kevent = std::mem::zeroed();
            let count = if queue < 0 { -1 } else { libc::kevent(queue, &want, 1, &mut got, 1, std::ptr::null()) };
            if queue >= 0 {
                libc::close(queue);
            }
            count == 1
        }
    }
    #[cfg(not(target_os = "macos"))]
    false
}

#[cfg(target_os = "macos")]
fn plugged_in() -> bool {
    #[link(name = "IOKit", kind = "framework")]
    unsafe extern "C" {
        fn IOPSGetTimeRemainingEstimate() -> f64;
    }
    // SAFETY: takes nothing and returns a number. -2 means mains power, -1 means still working it out.
    unsafe { IOPSGetTimeRemainingEstimate() == -2.0 }
}

#[cfg(target_os = "linux")]
fn plugged_in() -> bool {
    let supplies: Vec<_> = std::fs::read_dir("/sys/class/power_supply").into_iter().flatten().flatten().map(|e| e.path()).collect();
    let read = |p: &std::path::Path, name: &str| std::fs::read_to_string(p.join(name)).unwrap_or_default().trim().to_owned();
    // A battery in a mouse or a phone says "Device", and does not count.
    let on_battery = supplies.iter().any(|p| read(p, "type") == "Battery" && read(p, "scope") != "Device" && read(p, "status") == "Discharging");
    !on_battery
}

#[cfg(windows)]
fn plugged_in() -> bool {
    use windows_sys::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    // SAFETY: the struct is plain numbers, filled in by the call.
    let mut status: SYSTEM_POWER_STATUS = unsafe { std::mem::zeroed() };
    // 0 means on battery. 255 means unknown, as on most desktops.
    unsafe { GetSystemPowerStatus(&mut status) == 0 || status.ACLineStatus != 0 }
}

/// More than half of the processors are busy.
#[cfg(unix)]
fn busy() -> bool {
    let mut load = [0f64; 1];
    // SAFETY: `load` has room for the one number asked for.
    let got = unsafe { libc::getloadavg(load.as_mut_ptr(), 1) };
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get()) as f64;
    got == 1 && load[0] > (cores / 2.0).max(1.0)
}

#[cfg(windows)]
fn busy() -> bool {
    use std::sync::Mutex;
    use windows_sys::Win32::{Foundation::FILETIME, System::Threading::GetSystemTimes};
    static BEFORE: Mutex<(u64, u64)> = Mutex::new((0, 0));
    let zero = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
    let (mut idle, mut kernel, mut user) = (zero, zero, zero);
    // SAFETY: all three are places the call may write to.
    if unsafe { GetSystemTimes(&mut idle, &mut kernel, &mut user) } == 0 {
        return false;
    }
    let number = |t: FILETIME| u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime);
    // Kernel time includes idle time.
    let now = (number(idle), number(kernel) + number(user));
    let mut before = BEFORE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let (idle, all) = (now.0.saturating_sub(before.0), now.1.saturating_sub(before.1));
    *before = now;
    all > 0 && idle * 2 < all
}

#[cfg(target_os = "macos")]
fn idle() -> Option<u64> {
    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGEventSourceSecondsSinceLastEventType(state: i32, kind: u32) -> f64;
    }
    // SAFETY: takes two numbers and returns one. 0 is this login session, and the other is any input.
    let seconds = unsafe { CGEventSourceSecondsSinceLastEventType(0, u32::MAX) };
    (seconds.is_finite() && seconds >= 0.0).then_some(seconds as u64)
}

#[cfg(windows)]
fn idle() -> Option<u64> {
    use windows_sys::Win32::{
        System::SystemInformation::GetTickCount,
        UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO},
    };
    let mut last = LASTINPUTINFO { cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    // SAFETY: the struct says its own size, and the call fills in the rest.
    (unsafe { GetLastInputInfo(&mut last) } != 0).then(|| u64::from(unsafe { GetTickCount() }.wrapping_sub(last.dwTime)) / 1000)
}

/// Every Linux desktop has its own way to say this, so the load has to be enough.
#[cfg(target_os = "linux")]
fn idle() -> Option<u64> {
    None
}

/// Whether the person asked the system for less movement on the screen. It may start another program
/// to find out, so ask on a thread where that is fine.
pub fn less_motion() -> bool {
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{SPI_GETCLIENTAREAANIMATION, SystemParametersInfoW};
        let mut moves: i32 = 1;
        // SAFETY: this question writes one BOOL, which is what the pointer has room for.
        unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&raw mut moves).cast(), 0) != 0 && moves == 0 }
    }
    #[cfg(unix)]
    {
        let says = |program: &str, args: &[&str], answer: &str| {
            let told = std::process::Command::new(program).args(args).stderr(std::process::Stdio::null()).output();
            told.is_ok_and(|o| String::from_utf8_lossy(&o.stdout).trim() == answer)
        };
        if cfg!(target_os = "macos") {
            says("/usr/bin/defaults", &["read", "com.apple.universalaccess", "reduceMotion"], "1")
        } else {
            says("gsettings", &["get", "org.gnome.desktop.interface", "enable-animations"], "false")
                || says("kreadconfig6", &["--group", "KDE", "--key", "AnimationDurationFactor"], "0")
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_computer_answers() {
        let now = super::Machine::now();
        assert!(now.idle.is_none_or(|s| s < 10 * 365 * 86400), "{now:?}");
    }
}
