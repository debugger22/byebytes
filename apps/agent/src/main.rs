//! `byebytes-agent`: sits in the menu bar or tray, waits for a good moment to clean, and warns
//! before the disk is full. It never removes anything itself. It starts `byebytes` for that, so a
//! problem here can never leave a cleanup half done, and the memory a scan needs is given back.
#![cfg_attr(windows, windows_subsystem = "windows")]

mod brain;
mod notify;
mod own;
mod tray;
mod window;
mod worker;

use std::{path::PathBuf, sync::mpsc};
use worker::End;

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
    /// "Get Byebytes ..." in the menu.
    Update,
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
    /// Such as "Get Byebytes 0.2.0". `None` when this is the newest version.
    pub newer: Option<String>,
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
    let program = bb_platform::app_image().map_or_else(std::env::current_exe, Ok).map_err(|e| e.to_string())?;
    let own = own::Own::new(&program);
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
        let end = worker.run(own, &receive, show);
        // The next one can only start once this is free.
        drop(lock);
        match end {
            End::Gone => {
                own::forget(&home, &program);
                std::process::exit(0);
            }
            // Windows does not start it again, so the new version is started from here.
            End::Replaced if cfg!(windows) => {
                let code = i32::from(std::process::Command::new(&program).spawn().is_err());
                std::process::exit(code);
            }
            End::Replaced => {}
            End::Problem(problem) => eprintln!("byebytes-agent: {problem}"),
        }
        // It ends with an error, so the system starts it again.
        std::process::exit(1);
    })
}
