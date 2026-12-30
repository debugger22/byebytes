//! The loop: once a minute, look at the computer, ask the brain, and start what it says.

use crate::{
    Event, View,
    brain::{self, DAY, Do, HOUR, Known},
    notify::{self, Answer, Note},
    own::{Fate, Own},
    window::{Window, open_page},
};
use bb_platform::{Machine, bytes};
use bb_store::{AlertKind, Every, Found, State, Store, now};
use jiff::{Timestamp, tz::TimeZone};
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::mpsc::{Receiver, RecvTimeoutError, Sender},
    time::{Duration, Instant},
};

/// Work for the `byebytes` program.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Job {
    Scan,
    Clean,
    MakeRoom,
    EndHolds,
    Update,
    /// Install the newer version, after a click in the menu.
    Install,
    Offer(i64),
}

/// Why the agent has to stop.
#[derive(Debug)]
pub enum End {
    /// Something is so wrong that starting again is best.
    Problem(String),
    /// Another version is in its place now.
    Replaced,
    /// Byebytes was removed.
    Gone,
}

impl Job {
    fn name(self) -> &'static str {
        match self {
            Self::Scan => "scan",
            Self::Clean => "clean",
            Self::MakeRoom => "make-room",
            Self::EndHolds => "end-holds",
            Self::Update => "update",
            Self::Install => "install",
            Self::Offer(_) => "offer",
        }
    }
}

const OWN: &str = env!("CARGO_PKG_VERSION");

pub struct Worker {
    store: Store,
    home: PathBuf,
    data: PathBuf,
    program: PathBuf,
    window: Option<Window>,
    send: Sender<Event>,
    running: Option<Job>,
    /// The offer someone agreed to while something else ran. It is cleaned next.
    asked: Option<i64>,
    /// What one click could remove, from the last scan, and which scan that was.
    sure: (i64, Vec<Found>),
    /// The last sample that was written down.
    sample: (u64, u64),
}

/// Hold on to this file. `None` means another agent already does.
pub fn only_one(data: &Path) -> Result<Option<fs::File>, String> {
    let problem = |e: std::io::Error| format!("{}: {e}", data.display());
    bb_platform::create_private(data).map_err(problem)?;
    let lock = fs::OpenOptions::new().create(true).truncate(false).write(true).open(data.join("agent.lock")).map_err(problem)?;
    Ok(lock.try_lock().is_ok().then_some(lock))
}

impl Worker {
    pub fn new(home: &Path, data: &Path, window: Option<Window>, send: Sender<Event>) -> Result<Self, String> {
        let store = Store::open(&data.join("history.db")).map_err(|e| e.to_string())?;
        let program = bb_platform::program("byebytes").map_err(|e| e.to_string())?;
        Ok(Self { store, home: home.into(), data: data.into(), program, window, send, running: None, asked: None, sure: (0, vec![]), sample: (0, 0) })
    }

    /// Only comes back when the agent has to stop.
    pub fn run(mut self, mut own: Own, events: &Receiver<Event>, mut show: impl FnMut(View)) -> End {
        let mut shown = View::default();
        loop {
            if self.running.is_none() {
                match own.fate(Instant::now()) {
                    Fate::Same => {}
                    Fate::Replaced => return End::Replaced,
                    Fate::Gone => return End::Gone,
                }
            }
            // One problem, such as a history file that is busy, must not end the agent.
            if let Err(e) = self.look() {
                self.log(&e.to_string());
            }
            match self.view() {
                Ok(view) if view != shown => {
                    show(view.clone());
                    shown = view;
                }
                Ok(_) => {}
                Err(e) => self.log(&e.to_string()),
            }
            match events.recv_timeout(Duration::from_secs(60)) {
                Ok(event) => {
                    if let Err(e) = self.handle(event) {
                        self.log(&e.to_string());
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return End::Problem("the menu is gone".into()),
            }
        }
    }

    /// A short log for bug reports. It holds no paths.
    fn log(&self, text: &str) {
        use std::io::Write;
        let file = self.data.join("agent.log");
        if fs::metadata(&file).is_ok_and(|m| m.len() > 200_000) {
            let _ = fs::rename(&file, self.data.join("agent.old.log"));
        }
        if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(&file) {
            let _ = writeln!(f, "{}  {text}", Timestamp::now().strftime("%Y-%m-%d %H:%M:%S"));
        }
    }

    fn look(&mut self) -> bb_store::Result<()> {
        let Some(known) = self.known()? else { return Ok(()) };
        // Every five minutes, or at once when a lot changed.
        if known.now.saturating_sub(self.sample.0) >= 300 || known.free.abs_diff(self.sample.1) > 1_000_000_000 {
            self.store.add_sample(known.now, known.free, known.total)?;
            self.sample = (known.now, known.free);
        }
        if self.running.is_some() {
            return Ok(());
        }
        match brain::decide(&known, &TimeZone::system()) {
            Some(Do::Scan) => self.start(Job::Scan),
            Some(Do::Clean) => self.start(Job::Clean),
            Some(Do::MakeRoom) => self.start(Job::MakeRoom),
            Some(Do::EndHolds) => self.start(Job::EndHolds),
            Some(Do::Update) => self.start(Job::Update),
            Some(Do::Tell(kind)) => self.tell(kind, &known),
            None => Ok(()),
        }
    }

    fn known(&mut self) -> bb_store::Result<Option<Known>> {
        let Some((free, total)) = bb_platform::free_space(&self.home) else { return Ok(None) };
        let (store, now) = (&self.store, now());
        // After a cleanup the last scan is out of date.
        let changed = store.last_change()?.unwrap_or(0);
        let scan = store.last_scan()?.filter(|s| s.time >= changed);
        let id = scan.as_ref().map_or(0, |s| s.id);
        if self.sure.0 != id {
            let found = if id == 0 { vec![] } else { store.found(id)? };
            self.sure = (id, found.into_iter().filter(|f| f.sure).collect());
        }
        let alerts = store.alerts(now.saturating_sub(90 * DAY))?;
        let low = alerts.iter().rev().find(|a| a.kind == AlertKind::Low).map(|a| a.time);
        let most = |since: u64| store.samples(since).map(|s| s.iter().map(|(_, f)| *f).max().unwrap_or(free).max(free));
        Ok(Some(Known {
            now,
            free,
            total,
            machine: Machine::now(),
            settings: store.settings()?,
            settings_changed: store.mark("settings")?,
            scan: scan.map(|s| (s.time, s.took_ms)),
            cleaned: store.mark("clean-done")?,
            skipped: store.mark("skip")?,
            tried_scan: store.mark("scan")?,
            tried_clean: store.mark("clean")?,
            tried_room: store.mark("make-room")?,
            tried_holds: store.mark("end-holds")?,
            tried_update: store.mark("update")?,
            hold_is_over: store.in_state(State::Held)?.iter().any(|r| r.what.hold_until.is_some_and(|t| t <= now)),
            sure: self.sure.1.iter().map(|f| f.frees).sum(),
            most_in_hour: most(now.saturating_sub(HOUR))?,
            most_since_low: low.map_or(Ok(free), |t| most(t + 1))?,
            alerts,
        }))
    }

    fn view(&self) -> bb_store::Result<View> {
        let free = bb_platform::free_space(&self.home).map_or(0, |(free, _)| free);
        let sure: u64 = self.sure.1.iter().map(|f| f.frees).sum();
        let offer = match self.running {
            Some(Job::Scan | Job::Update | Job::Install) | None => (sure > 0).then(|| format!("Clean {} of old build files", bytes(sure))),
            Some(_) => None,
        };
        let settings = self.store.settings()?;
        let zone = TimeZone::system();
        let next = bb_store::next_cleanup(&settings, self.store.mark("skip")?, now(), &zone);
        let next = match (self.running, next) {
            (Some(Job::Scan), _) => "Looking for things to clean".into(),
            (Some(Job::Install), _) => "Installing the new version".into(),
            (Some(job), _) if job != Job::Update => "Cleaning".into(),
            (_, Some(t)) if settings.clean != Every::Off => {
                let when = Timestamp::from_second(t as i64).map(|t| t.to_zoned_datetime(zone).strftime("%A, %H:%M").to_string());
                when.map_or_else(|_| "Cleans by itself".into(), |w| format!("Next cleanup: {w}"))
            }
            _ => "Cleans only when you ask".into(),
        };
        let newer = self.store.newer_than(OWN)?.map(|v| format!("Update to Byebytes {v}"));
        Ok(View { free: format!("{} free", bytes(free)), offer, next, newer })
    }

    fn handle(&mut self, event: Event) -> bb_store::Result<()> {
        match event {
            Event::Disk => {}
            // It installs itself where it can. Where it cannot, the page says how to get it.
            Event::Update if self.running.is_none() => self.start(Job::Install)?,
            Event::Update => self.show_newer()?,
            Event::Scan if self.running.is_none() => self.start(Job::Scan)?,
            Event::Scan => {}
            // Someone asked for this, so it happens: now, or as soon as the scan or the cleanup that
            // runs is over. Dropping it would leave a click without an answer.
            Event::Clean if self.asked.is_none() => {
                let alert = self.store.add_alert(now(), AlertKind::Asked, &self.sure.1)?;
                self.store.answer_alert(alert.id, "clean")?;
                self.clean_when_free(alert.id)?;
            }
            Event::Clean => {}
            Event::Answer { alert, answer } => {
                if let Some(alert) = alert {
                    self.store.answer_alert(alert, answer.name())?;
                }
                match (answer, alert) {
                    (Answer::Clean, Some(alert)) => self.clean_when_free(alert)?,
                    (Answer::Look, _) => self.window.iter().for_each(Window::open),
                    _ => {}
                }
            }
            Event::Done { job, result } => {
                self.done(job, result)?;
                if let Some(alert) = self.asked.take() {
                    self.start(Job::Offer(alert))?;
                }
            }
        }
        Ok(())
    }

    /// Open the page of the newer version in the browser.
    fn show_newer(&self) -> bb_store::Result<()> {
        self.store.newer_than(OWN)?.iter().for_each(|v| open_page(&bb_store::page(v)));
        Ok(())
    }

    /// Clean what an offer named, once nothing else runs.
    fn clean_when_free(&mut self, alert: i64) -> bb_store::Result<()> {
        if self.running.is_some() {
            self.asked = Some(alert);
            return Ok(());
        }
        self.start(Job::Offer(alert))
    }

    fn start(&mut self, job: Job) -> bb_store::Result<()> {
        // Written down first, so a job that brings the computer down is not tried again at once.
        self.store.set_mark(job.name(), now())?;
        let mut command = Command::new(&self.program);
        command.args(["work", job.name()]).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        if let Job::Offer(alert) = job {
            command.arg(alert.to_string());
        }
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000); // No console window.
        self.running = Some(job);
        let send = self.send.clone();
        std::thread::spawn(move || {
            let result = match command.output() {
                Ok(out) if out.status.success() => Ok(String::from_utf8_lossy(&out.stdout).into_owned()),
                Ok(out) => Err(String::from_utf8_lossy(&out.stderr).trim().to_owned()),
                Err(e) => Err(e.to_string()),
            };
            let _ = send.send(Event::Done { job, result });
        });
        Ok(())
    }

    fn done(&mut self, job: Job, result: Result<String, String>) -> bb_store::Result<()> {
        self.running = None;
        let text = match result {
            Ok(text) => text,
            Err(problem) => {
                self.log(&format!("{} failed: {}", job.name(), problem.replace(&*self.home.to_string_lossy(), "~")));
                if matches!(job, Job::Offer(_)) {
                    self.say("Nothing was cleaned", "Byebytes could not finish. Nothing you need was removed.");
                }
                if job == Job::Install {
                    self.show_newer()?;
                }
                return Ok(());
            }
        };
        let answer: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
        let number = |name: &str| answer.get(name).and_then(serde_json::Value::as_u64).unwrap_or(0);
        self.log(&format!("{} done: {}", job.name(), text.trim()));
        if job == Job::Clean {
            self.store.set_mark("clean-done", now())?;
        }
        if matches!(job, Job::Offer(_)) {
            let left = match number("left") {
                0 => String::new(),
                1 => "One folder was in use, so it stayed.".into(),
                n => format!("{n} folders were in use, so they stayed."),
            };
            self.say(&format!("Freed {}", bytes(number("freed"))), &left);
        }
        Ok(())
    }

    fn tell(&mut self, kind: AlertKind, known: &Known) -> bb_store::Result<()> {
        // Written down before it is shown, with exactly what the button will clean.
        let alert = self.store.add_alert(known.now, kind, &self.sure.1)?;
        let (title, body) = words(kind, known, alert.offered, self.window.is_some());
        let clean = (alert.offered > 0).then(|| format!("Clean {}", bytes(alert.offered)));
        notify::show(Note { alert: Some(alert.id), title: &title, body: &body, clean: clean.as_deref(), look: self.window.is_some() });
        Ok(())
    }

    /// How something ended.
    fn say(&self, title: &str, body: &str) {
        notify::show(Note { alert: None, title, body, clean: None, look: self.window.is_some() });
    }
}

fn words(kind: AlertKind, known: &Known, offered: u64, has_window: bool) -> (String, String) {
    let can_go = if offered > 0 {
        format!("{} can go, and all of it rebuilds itself.", bytes(offered))
    } else {
        let how = if has_window { "Look inside to see" } else { "`byebytes scan` shows" };
        format!("No old build files are left to clean. {how} what else takes space.")
    };
    match kind {
        AlertKind::Low => (format!("{} left", bytes(known.free)), can_go),
        AlertKind::Dropping => (format!("You lost {} in the last hour", bytes(known.most_in_hour.saturating_sub(known.free))), can_go),
        AlertKind::BuiltUp | AlertKind::Asked => (format!("{} of old build files can go", bytes(offered)), "All of it rebuilds itself.".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_one_agent_runs() {
        let temp = tempfile::tempdir().unwrap();
        let first = only_one(temp.path()).unwrap();
        assert!(first.is_some() && only_one(temp.path()).unwrap().is_none());
        drop(first);
        assert!(only_one(temp.path()).unwrap().is_some());
    }
}
