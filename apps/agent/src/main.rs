//! `byebytes-agent`: sits in the menu bar or tray, waits for a good moment to clean, and warns
//! before the disk is full. It never removes anything itself. It starts `byebytes` for that, so a
//! problem here can never leave a cleanup half done, and the memory a scan needs is given back.
#![cfg_attr(windows, windows_subsystem = "windows")]

mod brain;
mod notify;
mod tray;
mod window;
mod worker;

use std::{path::PathBuf, sync::mpsc};

/// What can happen, from the menu, a notification, or a program that ended.
#[derive(Debug)]
pub enum Event {
    /// "Clean" in the menu.
    Clean,
    /// Someone answered a notification.
    Answer {
        /// `None` when it only told how something ended.
        alert: Option<i64>,
        answer: notify::Answer,
    },
    /// "Look again now" in the menu.
    Scan,
    /// The system says something about a disk.
    Disk,
    Done {
        job: worker::Job,
        result: Result<String, String>,
    },
}

/// What the menu shows.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct View {
    pub free: String,
    /// Such as "Clean 31 GB of old build files". `None` when there is nothing to clean.
    pub offer: Option<String>,
    pub next: String,
}

fn main() {
    if let Err(problem) = start() {
        eprintln!("byebytes-agent: {problem}");
        std::process::exit(1);
    }
}

fn start() -> Result<(), String> {
    let home = std::env::home_dir().filter(|h| h.is_dir()).ok_or("could not find your home folder")?;
    let var = |name: &str| std::env::var(name).ok();
    let test_data = if cfg!(debug_assertions) { var("BYEBYTES_DATA").map(PathBuf::from) } else { None };
    let data = test_data.unwrap_or_else(|| bb_platform::data_folder(&home, &var));
    let Some(lock) = worker::only_one(&data)? else { return Ok(()) };
    let (send, receive) = mpsc::channel();
    let window = window::Window::find();
    let worker = worker::Worker::new(&home, &data, window.clone(), send.clone())?;
    let signals = send.clone();
    std::thread::spawn(move || {
        while bb_platform::wait_for_disk_signal() && signals.send(Event::Disk).is_ok() {
            // They come in groups.
            std::thread::sleep(std::time::Duration::from_secs(10));
        }
    });
    notify::prepare(&send);
    tray::run(send, window, move |show| {
        let _lock = lock;
        // If this ever ends, end the program with an error, so the system starts it again.
        let problem = worker.run(&receive, show);
        eprintln!("byebytes-agent: {problem}");
        std::process::exit(1);
    })
}
