//! Starting the `byebytes` program, which does all the work, and reading what it says.

use bb_engine::talk::Line;
use std::{
    io::{BufRead, BufReader, Read, Write},
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::{
        Arc, Mutex,
        mpsc::{Receiver, Sender, TryRecvError, channel},
    },
    thread,
};

pub enum News {
    Line(Box<Line>),
    /// It ended, well or with a reason.
    End(Result<(), String>),
}

pub struct Job {
    news: Receiver<News>,
    child: Arc<Mutex<Child>>,
}

/// The `byebytes` program.
#[derive(Clone, Debug, Default)]
pub struct Program {
    pub path: PathBuf,
    /// If there are any, these are the only variables it gets. Tests use this to give it a home
    /// folder of its own.
    pub vars: Vec<(&'static str, PathBuf)>,
}

fn command(program: &Program, args: &[&str]) -> Command {
    let mut command = Command::new(&program.path);
    command.args(args);
    if !program.vars.is_empty() {
        command.env_clear().envs(program.vars.iter().map(|(name, value)| (name, value)));
    }
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000); // No console window.
    command
}

/// The last line of an error, without the program's own name in front.
fn reason(text: &str) -> String {
    let last = text.lines().rfind(|l| !l.trim().is_empty()).unwrap_or("The byebytes program stopped without a reason.");
    last.trim().trim_start_matches("byebytes: ").trim_start_matches("error: ").to_owned()
}

impl Job {
    pub fn start(program: &Program, args: &[&str], input: Option<String>) -> Result<Self, String> {
        let stdin = if input.is_some() { Stdio::piped() } else { Stdio::null() };
        let started = command(program, args).stdin(stdin).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn();
        let mut child = started.map_err(|e| format!("{} could not start: {e}", program.path.display()))?;
        let (send, news) = channel();
        let (stdin, stdout, stderr) = (child.stdin.take(), child.stdout.take(), child.stderr.take());
        let child = Arc::new(Mutex::new(child));
        if let (Some(mut stdin), Some(input)) = (stdin, input) {
            // Closing it at the end tells the program that the list is complete.
            thread::spawn(move || stdin.write_all(input.as_bytes()));
        }
        // Read what goes wrong at the same time, so a long complaint cannot block the program.
        let errors = thread::spawn(move || {
            let mut text = String::new();
            let _ = stderr.map(|e| e.take(100_000).read_to_string(&mut text));
            text
        });
        let same = child.clone();
        thread::spawn(move || {
            if let Some(out) = stdout {
                read(out, &send);
            }
            let ended = same.lock().map_err(|e| e.to_string()).and_then(|mut c| c.wait().map_err(|e| e.to_string()));
            let text = errors.join().unwrap_or_default();
            let _ = send.send(News::End(match ended {
                Ok(status) if status.success() => Ok(()),
                Ok(_) => Err(reason(&text)),
                Err(e) => Err(e),
            }));
        });
        Ok(Self { news, child })
    }

    /// What it said since last time.
    pub fn news(&self) -> Vec<News> {
        let mut all = vec![];
        loop {
            match self.news.try_recv() {
                Ok(news) => all.push(news),
                Err(TryRecvError::Empty) => return all,
                Err(TryRecvError::Disconnected) => {
                    if all.is_empty() {
                        all.push(News::End(Ok(())));
                    }
                    return all;
                }
            }
        }
    }

    /// Only for scans, which change nothing.
    pub fn stop(&self) {
        if let Ok(mut child) = self.child.try_lock() {
            let _ = child.kill();
        }
    }
}

fn read(out: impl Read, send: &Sender<News>) {
    for line in BufReader::new(out).lines().map_while(Result::ok) {
        // A line this version does not know is skipped.
        if let Ok(line) = serde_json::from_str::<Line>(&line)
            && send.send(News::Line(Box::new(line))).is_err()
        {
            // The window is gone. Keep reading, so the program can finish.
        }
    }
}

/// Run a short command and wait for it.
pub fn ask(program: &Program, args: &[&str]) -> Result<String, String> {
    let out = command(program, args).stdin(Stdio::null()).output().map_err(|e| format!("{} could not start: {e}", program.path.display()))?;
    if out.status.success() { Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned()) } else { Err(reason(&String::from_utf8_lossy(&out.stderr))) }
}
