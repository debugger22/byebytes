//! The window, used only the way a person without a mouse or a screen would: by what a screen reader
//! says, and with the keyboard.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

mod common;

use bb_store::{Every, Keep, Kept, Settings, Until, next_cleanup, now};
use byebytes_app::{
    control::Follow,
    shell::{Env, Page, Phase, Shell},
};
use common::DAY;
use gpui::{Context, Entity, KeyUpEvent, Keystroke, Pixels, Size, TestAppContext, VisualTestContext, Window, px, size};
use jiff::tz::TimeZone;
use serde_json::Value;
use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, Instant, SystemTime},
};

const HIGH: f32 = 700.;

struct Screen<'a> {
    shell: Entity<Shell>,
    cx: &'a mut VisualTestContext,
}

/// One thing a screen reader can say.
#[derive(Clone, Debug)]
struct Node {
    id: String,
    role: String,
    label: String,
    toggled: String,
    clickable: bool,
}

impl<'a> Screen<'a> {
    fn open(env: Env, cx: &'a mut TestAppContext) -> Self {
        Self::show(cx, size(px(1280.), px(HIGH)), |window, cx| Shell::new(env, window, cx))
    }

    fn show(cx: &'a mut TestAppContext, size: Size<Pixels>, shell: impl FnOnce(&mut Window, &mut Context<Shell>) -> Shell) -> Self {
        cx.update(byebytes_app::prepare);
        let (shell, cx) = cx.add_window_view(shell);
        cx.simulate_resize(size);
        cx.simulate_accessibility_activation();
        let mut screen = Self { shell, cx };
        screen.settle();
        // There is no program to ask whether the agent runs.
        screen.shell.update(screen.cx, |s, _| s.problem = None);
        screen.settle();
        screen
    }

    /// Let everything that was started finish.
    fn settle(&mut self) {
        for _ in 0..3 {
            self.cx.run_until_parked();
            self.cx.executor().advance_clock(Duration::from_millis(50));
        }
        self.cx.update(|window, _| window.refresh());
        self.cx.run_until_parked();
    }

    fn tree(&mut self) -> (Option<String>, Vec<Node>) {
        let tree: Value = serde_json::from_str(&self.cx.update(|w, _| w.debug_a11y_tree_json()).unwrap()).unwrap();
        let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
        let nodes = tree["nodes"].as_object().unwrap().iter().map(|(id, node)| {
            let aria = &node["aria"];
            let clickable = aria["on_action"].as_array().is_some_and(|a| a.iter().any(|a| a == "Click"));
            Node { id: id.clone(), role: text(&aria["role"]), label: text(&aria["label"]), toggled: text(&aria["toggled"]), clickable }
        });
        (tree["gpui_focus"].as_str().map(str::to_owned), nodes.collect())
    }

    fn focused(&mut self) -> Option<Node> {
        let (focus, nodes) = self.tree();
        nodes.into_iter().find(|n| Some(&n.id) == focus.as_ref())
    }

    /// Whether anything on the screen says this.
    fn says(&mut self, text: &str) -> bool {
        let text = &as_here(text);
        self.tree().1.iter().any(|n| n.label.contains(text))
    }

    #[track_caller]
    fn must_say(&mut self, text: &str) {
        let text = &as_here(text);
        let all: Vec<String> = self.tree().1.into_iter().map(|n| n.label).filter(|l| !l.is_empty()).collect();
        assert!(all.iter().any(|l| l.contains(text)), "nothing says {text:?}: {all:#?}");
    }

    /// Press keys and let go of them. Space only works when it comes up again.
    fn press(&mut self, keys: &str) {
        for key in keys.split(' ') {
            self.cx.simulate_keystrokes(key);
            self.cx.simulate_event(KeyUpEvent { keystroke: Keystroke::parse(key.to_owned().leak()).unwrap() });
        }
        self.settle();
    }

    /// Press Tab until this has the keyboard.
    #[track_caller]
    fn tab_to(&mut self, label: &str) -> Node {
        for _ in 0..200 {
            self.cx.simulate_keystrokes("tab");
            // A label that ends in a space or a full stop is only the start of one. Tabs have shortcuts.
            let fits = |n: &Node| n.role != "Tab" && (n.label == label || label.ends_with([' ', '.']) && n.label.starts_with(label));
            if let Some(node) = self.focused().filter(fits) {
                return node;
            }
        }
        let all: Vec<String> = self.tree().1.into_iter().filter(|n| n.clickable).map(|n| n.label).collect();
        panic!("the Tab key never gets to {label:?}: {all:?}")
    }

    #[track_caller]
    fn use_control(&mut self, label: &str) {
        self.tab_to(label);
        self.press("space");
    }

    fn go(&mut self, page: Page) {
        self.shell.update(self.cx, |s, cx| s.go(page, cx));
        self.settle();
    }

    fn going(&mut self) -> u64 {
        self.shell.read_with(self.cx, |s, _| s.model.sum.going)
    }
}

/// Paths are shown the way the system writes them.
fn as_here(text: &str) -> String {
    if text.starts_with("~/") { text.replace('/', std::path::MAIN_SEPARATOR_STR) } else { text.to_owned() }
}

fn main_key(key: &str) -> String {
    format!("{}-{key}", if cfg!(target_os = "macos") { "cmd" } else { "ctrl" })
}

#[gpui::test]
fn everything_has_a_name_and_the_keyboard_reaches_it(cx: &mut TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let mut screen = Screen::open(common::made_up_computer(temp.path(), true), cx);
    let all = Page::ALL.iter().map(|(page, name)| (*page, *name, false)).chain([(Page::Clean, "Look inside", true)]);
    for (page, name, inside) in all {
        screen.go(page);
        if inside {
            screen.use_control("Look inside before you clean");
        }
        let (_, nodes) = screen.tree();
        for node in &nodes {
            let silent = ["GenericContainer", "Unknown", "Window", "Pane"].contains(&node.role.as_str());
            assert!(silent || !node.label.trim().is_empty(), "{name}: a {} without a name", node.role);
        }
        // Lines of the long list are reached with the arrow keys, and the map says what the list does.
        let by_tab = |n: &&Node| n.clickable && !["TreeItem", "Image"].contains(&n.role.as_str());
        let mut missing: HashSet<String> = nodes.iter().filter(by_tab).map(|n| format!("{} {}", n.role, n.label)).collect();
        assert!(missing.len() >= Page::ALL.len(), "{name}: {missing:?}");
        for _ in 0..90 {
            screen.cx.simulate_keystrokes("tab");
            if let Some(n) = screen.focused() {
                missing.remove(&format!("{} {}", n.role, n.label));
                // Once drawn again, it is in sight.
                screen.settle();
                let at = screen.cx.update(|_, cx| cx.global::<Follow>().at);
                assert!(at.top() >= px(0.) && at.bottom() <= px(HIGH), "{name}: {} is out of sight at {at:?}", n.label);
            }
        }
        assert!(missing.is_empty(), "{name}: the Tab key never gets to {missing:#?}");
    }
}

#[gpui::test]
fn ticks_change_the_total(cx: &mut TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let mut screen = Screen::open(common::made_up_computer(temp.path(), true), cx);
    let before = screen.going();
    screen.must_say("157 GB can go.");
    assert_eq!(screen.tab_to("Remove Rust target folders").toggled, "True");
    screen.press("space");
    assert!(screen.going() < before);
    assert_eq!(screen.focused().unwrap().toggled, "False");
    screen.press("space");
    assert_eq!(screen.going(), before);
    // Never ticked by itself, but a person can. Its space comes back later, and the page says so.
    assert_eq!(screen.tab_to("Remove Finished Git worktrees").toggled, "False");
    screen.press("space");
    screen.must_say("12 GB more follows after 7 days on hold.");
    // This one belongs to Android Studio.
    assert!(!screen.tree().1.iter().any(|n| n.label == "Remove Android emulators" && n.clickable));
}

#[gpui::test]
fn look_inside_works_with_the_arrow_keys(cx: &mut TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let mut screen = Screen::open(common::made_up_computer(temp.path(), true), cx);
    let before = screen.going();
    screen.use_control("Look inside before you clean");
    screen.must_say("157 GB in 31 places");
    screen.tab_to("Folders.");
    screen.press("home down down");
    screen.must_say("~/code/ferrite/target");
    screen.press("space");
    let after = screen.going();
    assert_eq!(before - after, 7_900_000_000);
    // Close the group and open it again.
    screen.press("left left");
    assert!(!screen.says("~/code/raytrace"));
    screen.press("right");
    // Past the end and past the start.
    screen.press("end down pagedown home up pageup");
    // Find something.
    screen.press(&main_key("f"));
    screen.cx.simulate_input("tidepool");
    screen.settle();
    assert!(screen.says("~/code/tidepool-core/target") && !screen.says("~/code/relay/target,"));
    screen.cx.simulate_input("nothing like this ☃");
    screen.settle();
    screen.must_say("Nothing on the list matches that.");
    screen.press("escape");
    screen.must_say("can go.");
    assert_eq!(screen.going(), after);
}

#[gpui::test]
fn what_is_kept_is_written_down(cx: &mut TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let env = common::made_up_computer(temp.path(), false);
    let mut screen = Screen::open(env.clone(), cx);
    let keeps = || env.store().unwrap().keeps().unwrap();
    let before = screen.going();
    screen.press(&main_key("2"));
    screen.must_say("Nothing is off limits yet.");
    screen.tab_to("Folder or pattern to keep");
    screen.cx.simulate_input("~/code/relay*/**");
    screen.settle();
    screen.must_say("found in the last scan");
    screen.press("enter");
    assert!(matches!(&keeps()[..], [Kept { keep: Keep::Pattern(p), until: Until::Forever, .. }] if p.ends_with("/code/relay*/**")), "{:?}", keeps());
    let kept = screen.going();
    assert!(kept < before);
    screen.use_control("Stop keeping");
    assert!(keeps().is_empty());
    assert_eq!(screen.going(), before);

    // A whole kind, never. Then back to clean.
    screen.tab_to("Clean");
    screen.press("tab tab space");
    assert!(matches!(&keeps()[0].keep, Keep::Rule(r) if r.starts_with("rust")), "{:?}", keeps());
    assert!(screen.going() < before);
    screen.press("shift-tab space");
    assert!(keeps().is_empty() && env.store().unwrap().settings().unwrap().ask.iter().any(|r| r == "rust-target"));
    screen.press("shift-tab space");
    assert!(env.store().unwrap().settings().unwrap().ask.is_empty());
    assert_eq!(screen.going(), before);

    // Everything is not a sensible thing to keep.
    screen.tab_to("Folder or pattern to keep");
    screen.cx.simulate_input("**");
    screen.press("enter");
    assert!(keeps().is_empty());
}

#[gpui::test]
fn the_schedule_is_saved(cx: &mut TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let env = common::made_up_computer(temp.path(), false);
    let mut screen = Screen::open(env.clone(), cx);
    let settings = || env.store().unwrap().settings().unwrap();
    screen.press(&main_key("5"));
    screen.use_control("Monthly, Last Sunday");
    screen.must_say("Last Sunday at");
    screen.use_control("Downloads again, such as node_modules and package caches");
    screen.use_control("18:00");
    screen.use_control("40");
    let now = settings();
    assert_eq!((now.clean, now.downloads, now.hour, now.keep_free), (Every::Month, true, 18, Some(40_000_000_000)));
    screen.use_control("Off, Only by hand");
    assert_eq!(settings().clean, Every::Off);
    screen.must_say("Only when you ask.");
}

#[gpui::test]
fn the_panel_can_skip_the_next_cleanup(cx: &mut TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let env = common::made_up_computer(temp.path(), true);
    let store = env.store().unwrap();
    let settings = Settings { clean: Every::Week, ..store.settings().unwrap() };
    store.save_settings(&settings).unwrap();
    let next = || next_cleanup(&settings, store.mark("skip").unwrap(), now(), &TimeZone::system()).unwrap();
    let first = next();
    let mut screen = Screen::show(cx, byebytes_app::start::PANEL, |window, cx| Shell::panel(env.clone(), window, cx));
    screen.must_say("157 GB can go.");
    screen.must_say("Next cleanup: Sunday");
    for label in ["Clean 157 GB", "Skip this one", "Open Byebytes", "Settings"] {
        screen.tab_to(label);
        let at = screen.cx.update(|_, cx| cx.global::<Follow>().at);
        assert!(at.bottom() <= byebytes_app::start::PANEL.height, "{label} is out of sight at {at:?}");
    }
    screen.use_control("Skip this one");
    assert!(next() - first >= 6 * DAY, "{first} {}", next());
}

#[gpui::test]
fn stats_answer_questions_and_change_nothing(cx: &mut TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let env = common::made_up_computer(temp.path(), true);
    let mut screen = Screen::open(env.clone(), cx);
    screen.press(&main_key("4"));
    screen.must_say("Your disk is full in");
    screen.must_say("Free space, last 90 days");
    screen.must_say("removed in a year");
    screen.use_control("Ask");
    assert!(screen.shell.read_with(screen.cx, |s, _| s.answer.as_ref().unwrap().as_ref().unwrap().rows.len() == 5));
    screen.tab_to("Question in SQL");
    screen.press(&main_key("a"));
    screen.cx.simulate_input("DELETE FROM removals");
    screen.press("enter");
    assert!(screen.shell.read_with(screen.cx, |s, _| s.answer.as_ref().unwrap().is_err()));
    assert!(env.store().unwrap().totals().unwrap().removed > 0);
}

#[gpui::test]
fn an_empty_computer_is_not_a_problem(cx: &mut TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let mut env = common::made_up_computer(temp.path(), false);
    env.data = temp.path().join("new");
    let mut screen = Screen::open(env, cx);
    for (page, _) in Page::ALL {
        screen.go(page);
    }
    screen.go(Page::Stats);
    screen.must_say("No history yet.");
    screen.go(Page::Worktrees);
    screen.must_say("No worktree is finished.");
    // The program is missing. The window says so and goes on.
    screen.press(&main_key("r"));
    screen.must_say("no-such-program could not start");
    screen.use_control("Close");
    assert!(!screen.says("no-such-program"));
}

#[gpui::test]
fn any_size_of_window_can_be_drawn(cx: &mut TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let mut screen = Screen::open(common::made_up_computer(temp.path(), true), cx);
    for (wide, high) in [(980., 620.), (1., 1.), (300., 4000.), (5000., 200.), (3840., 2160.)] {
        screen.cx.simulate_resize(size(px(wide), px(high)));
        for (page, _) in Page::ALL {
            screen.go(page);
        }
    }
}

// With the real program, on a throwaway home folder.

fn program() -> PathBuf {
    let name = format!("byebytes{}", std::env::consts::EXE_SUFFIX);
    let here = std::env::current_exe().unwrap();
    let found = here.ancestors().map(|a| a.join(&name)).find(|p| p.is_file());
    found.unwrap_or_else(|| panic!("{name} is not built yet. Run: cargo build -p byebytes"))
}

fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
    fs::OpenOptions::new().append(true).open(path).unwrap().set_modified(SystemTime::now() - Duration::from_secs(30 * DAY)).unwrap();
}

#[gpui::test]
fn a_real_cleanup_takes_only_what_was_ticked(cx: &mut TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let base = bb_scan::real_path(temp.path()).unwrap();
    let mut env = common::made_up_computer(&base, false);
    env.home = base.join("person");
    env.data = base.join("history");
    env.program.path = program();
    env.program.vars =
        vec![("HOME", env.home.clone()), ("USERPROFILE", env.home.clone()), ("BYEBYTES_DATA", env.data.clone()), ("BYEBYTES_ONLY_INSIDE", base.clone())];
    // Windows needs these to start anything at all.
    for name in ["PATH", "SystemRoot", "SYSTEMDRIVE", "TEMP", "TMP", "PATHEXT"] {
        env.program.vars.extend(std::env::var_os(name).map(|v| (name, v.into())));
    }
    let app = |name: &str| env.home.join("code").join(name);
    for name in ["one", "two"] {
        write(&app(name).join("Cargo.toml"), "[package]");
        write(&app(name).join(".gitignore"), "target/\n");
        write(&app(name).join("src/main.rs"), "fn main() {}");
        write(&app(name).join("target/CACHEDIR.TAG"), "Signature: 8a477f597d28d172789f06886806bc55");
        write(&app(name).join("target/debug/app"), &"a program ".repeat(20_000));
        assert!(Command::new("git").arg("-C").arg(app(name)).args(["init", "-q"]).status().unwrap().success());
    }
    env.store().unwrap().save_settings(&bb_store::Settings { unused_days: 0, ..Default::default() }).unwrap();

    let mut screen = Screen::open(env.clone(), cx);
    let wait = |screen: &mut Screen, what: &str, done: fn(&Shell) -> bool| {
        let start = Instant::now();
        while !screen.shell.read_with(screen.cx, |s, _| done(s)) {
            let state = screen.shell.read_with(screen.cx, |s, _| format!("{:?} {:?} {:?}", s.phase, s.looking, s.problem));
            assert!(start.elapsed() < Duration::from_secs(30), "{what} never ended: {state}");
            std::thread::sleep(Duration::from_millis(10));
            screen.settle();
        }
    };
    wait(&mut screen, "the first look", |s| s.looking.is_none() && !s.model.rows.is_empty());
    assert_eq!(screen.shell.read_with(screen.cx, |s, _| (s.problem.clone(), s.model.rows.len())), (None, 2));

    // Keep the first one off the list, and clean.
    screen.use_control("Look inside before you clean");
    screen.tab_to("Folders.");
    screen.press("home down space");
    let left = screen.shell.read_with(screen.cx, |s, _| s.model.rows.iter().find(|r| !r.ticked).unwrap().path.clone());
    screen.use_control("Clean ");
    wait(&mut screen, "the cleanup", |s| matches!(s.phase, Phase::Done(_)));
    screen.must_say("Everything you wrote is still here.");
    assert_eq!(screen.shell.read_with(screen.cx, |s, _| s.problem.clone()), None);
    for name in ["one", "two"] {
        assert_eq!(app(name).join("target").exists(), app(name).join("target") == left, "{name}");
        assert!(app(name).join("src/main.rs").exists());
    }
    assert_eq!(env.store().unwrap().totals().unwrap().removed, 1);
    // Look again, and only the one that was left is there.
    screen.use_control("Look again");
    wait(&mut screen, "the second look", |s| s.looking.is_none() && matches!(s.phase, Phase::Ready));
    screen.settle();
    assert_eq!(screen.shell.read_with(screen.cx, |s, _| s.model.rows.iter().map(|r| r.path.clone()).collect::<Vec<_>>()), [left]);
}
