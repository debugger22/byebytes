//! Phase 0: print the disk signals macOS sends. Usage: spike-signals <seconds> <mount point>
#[cfg(target_os = "macos")]
fn main() {
    use std::{
        ffi::CString,
        mem::zeroed,
        ptr::null,
        time::{Duration, Instant},
    };
    let mut args = std::env::args().skip(1);
    let seconds = args.next().and_then(|s| s.parse().ok()).unwrap_or(20);
    let path = CString::new(args.next().unwrap_or("/".into())).unwrap();
    const NAMES: [(u32, &str); 7] = [
        (0x4, "LOW"),
        (0x200, "VERY LOW"),
        (0x2000, "NEARLY LOW"),
        (0x4000, "back to a comfortable level"),
        (0x8000, "free space changed a lot"),
        (0x8, "disk connected"),
        (0x10, "disk removed"),
    ];
    let free = || unsafe {
        let mut s: libc::statfs = zeroed();
        libc::statfs(path.as_ptr(), &mut s);
        (
            s.f_bavail * s.f_bsize as u64 / 1_000_000,
            s.f_blocks * s.f_bsize as u64 / 1_000_000,
        )
    };
    let (start, queue) = (Instant::now(), unsafe { libc::kqueue() });
    let want = libc::kevent {
        ident: 0,
        filter: libc::EVFILT_FS,
        flags: libc::EV_ADD | libc::EV_CLEAR,
        fflags: 0,
        data: 0,
        udata: std::ptr::null_mut(),
    };
    assert_eq!(
        unsafe { libc::kevent(queue, &want, 1, std::ptr::null_mut(), 0, null()) },
        0,
        "could not listen for disk signals"
    );
    println!("listening, {} MB free of {} MB", free().0, free().1);
    while start.elapsed() < Duration::from_secs(seconds) {
        let mut got: libc::kevent = unsafe { zeroed() };
        let wait = libc::timespec {
            tv_sec: 1,
            tv_nsec: 0,
        };
        if unsafe { libc::kevent(queue, null(), 0, &mut got, 1, &wait) } == 1 {
            let names: Vec<_> = NAMES
                .iter()
                .filter(|(bit, _)| got.fflags & bit != 0)
                .map(|(_, n)| *n)
                .collect();
            println!(
                "{:5.1} s  signal {:#x} {:?}, {} MB free",
                start.elapsed().as_secs_f32(),
                got.fflags,
                names,
                free().0
            );
        }
    }
}

#[cfg(not(target_os = "macos"))]
fn main() {
    println!("macOS only: other systems read free space once a minute");
}
