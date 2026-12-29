//! What the window and the `byebytes` program say to each other: one line of JSON at a time.

use bb_scan::{Item, Report, Step, Worktree};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// What the program tells the window.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Line {
    Progress {
        folders: u64,
        files: u64,
        /// Which part of the scan runs.
        #[serde(default)]
        step: Step,
    },
    Report(Box<Report>),
    Removed {
        path: PathBuf,
        frees: u64,
    },
    Held {
        path: PathBuf,
        frees: u64,
    },
    /// It stayed where it was.
    Left {
        path: PathBuf,
        reason: String,
    },
    /// What a package manager says while a project wakes.
    Says(String),
}

/// What it takes to wake a project.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct Needs {
    /// Each command, and where it runs.
    pub steps: Vec<(String, PathBuf)>,
    /// The same as one text. Sending it back means that a person allowed exactly this.
    pub commands: String,
    /// Someone allowed this before.
    pub agreed: bool,
}

/// What is ticked in the window, exactly as the report described it. Every part is checked again
/// before it goes, so an old or wrong list cannot do harm.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct Ticked {
    pub items: Vec<Item>,
    pub worktrees: Vec<Worktree>,
}
