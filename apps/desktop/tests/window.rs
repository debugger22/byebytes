//! The window, used the way a person without a mouse or a screen would: by what a screen reader says,
//! and with the keyboard. Only the map is also tried with a pointer, because it finds its tiles itself.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

mod common;

use bb_store::{Every, Keep, Kept, Settings, Shade, Until, next_cleanup, now};
use byebytes_app::{
    control::Follow,
    shell::{Env, Page, Phase, Shell},
};
use common::DAY;
use gpui::{Context, Entity, KeyUpEvent, Keystroke, Modifiers, Pixels, Size, TestAppContext, VisualTestContext, Window, point, px, size};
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
        let label = as_here(label);
        for _ in 0..200 {
            self.cx.simulate_keystrokes("tab");
            // A label that ends in a space or a full stop is only the start of one. Tabs have shortcuts.
            let fits = |n: &Node| n.role != "Tab" && (n.label == label || label.ends_with([' ', '.']) && n.label.starts_with(&label));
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
        // Lines of the long list are reached with the arrow keys.
        let by_tab = |n: &&Node| n.clickable && n.role != "TreeItem";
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
fn a_worktree_someone_just_used_is_not_ticked(cx: &mut TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    // Without a history, everything is as it is on the first day.
    let mut screen = Screen::open(common::made_up_computer(temp.path(), false), cx);
    screen.go(Page::Worktrees);
    screen.must_say("7 worktrees are finished.");
    screen.must_say("One was used in the last 14 days, so it is not ticked.");
    screen.must_say("Remove 6 worktrees");
    assert_eq!(screen.tab_to("Remove relay-agent-3").toggled, "False");
    screen.press("space");
    screen.must_say("Remove 7 worktrees");
    screen.press("space");
    screen.must_say("Remove 6 worktrees");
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
fn a_project_is_one_line_with_all_that_it_takes(cx: &mut TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let env = common::made_up_computer(temp.path(), false);
    let mut screen = Screen::open(env.clone(), cx);
    let before = screen.going();
    screen.use_control("Look inside before you clean");
    screen.use_control("Project");
    screen.must_say("storefront-v1, 2 places, 8.7 GB");
    screen.tab_to("Folders.");
    screen.press("end");
    screen.must_say("Shared by every project");
    // Untick everything in the first one, and tick it again.
    screen.press("home space");
    assert!(screen.going() < before);
    screen.press("space");
    assert_eq!(screen.going(), before);
    // Open it. Its folders are named from the project on.
    screen.press("right down");
    screen.must_say("Why it is on the list");
    screen.press("left");
    let project = screen.shell.read_with(screen.cx, |s, _| s.list.bundles[0].project.clone()).unwrap();
    screen.use_control("Copy path");
    screen.must_say("Copied");
    assert_eq!(screen.cx.read_from_clipboard().unwrap().text().unwrap(), project.display().to_string());
    screen.use_control("Keep all of it");
    assert!(matches!(&env.store().unwrap().keeps().unwrap()[..], [Kept { keep: Keep::Path(p), .. }] if *p == project));
    screen.must_say("You keep all of it.");
    assert!(screen.going() < before);
    // A search shows only what it found, on both sides.
    screen.press(&main_key("f"));
    screen.cx.simulate_input("svelte");
    screen.settle();
    assert!(screen.says(".svelte-kit") && !screen.says("node_modules, Kept"));
}

#[gpui::test]
fn typing_gets_you_anywhere(cx: &mut TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let mut screen = Screen::open(common::made_up_computer(temp.path(), true), cx);
    let open = |screen: &mut Screen<'_>, text: &str| {
        screen.press(&main_key("k"));
        screen.must_say("Places to go");
        screen.cx.simulate_input(text);
        screen.settle();
    };
    let page = |screen: &mut Screen<'_>| screen.shell.read_with(screen.cx, |s, _| (s.page, s.inside, s.palette));
    open(&mut screen, "sched");
    screen.press("enter");
    assert_eq!(page(&mut screen), (Page::Schedule, false, None));
    // The arrows and Tab stay inside, and go around at the ends.
    open(&mut screen, "");
    screen.press("up down down tab shift-tab enter");
    assert_eq!(page(&mut screen).0, Page::Keep);
    // A project opens with everything in it.
    open(&mut screen, "storefront-v1");
    screen.press("enter");
    assert_eq!(page(&mut screen), (Page::Clean, true, None));
    screen.must_say("node_modules, 8 months ago");
    // So does a kind.
    open(&mut screen, "gradle downloads");
    screen.press("enter");
    screen.must_say("Gradle downloads, 1 place, 12 GB");
    // Nothing by that name does nothing, and Escape closes only the menu.
    open(&mut screen, "no such thing");
    screen.must_say("Nothing is called that.");
    screen.press("enter escape");
    assert_eq!(page(&mut screen), (Page::Clean, true, None));
    assert!(screen.focused().is_some(), "the keyboard is back where it was");
    // Nothing in the menu removes anything.
    let names = screen.shell.read_with(screen.cx, |s, _| s.command_names());
    assert!(names.iter().all(|n| !n.starts_with("Clean ") || n == "Clean up"), "{names:?}");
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
    screen.use_control("Downloads again, like node_modules and package caches");
    screen.use_control("18:00");
    screen.use_control("40");
    let now = settings();
    assert_eq!((now.clean, now.downloads, now.hour, now.keep_free), (Every::Month, true, 18, Some(40_000_000_000)));
    screen.use_control("Off, Only by hand");
    assert_eq!(settings().clean, Every::Off);
    screen.must_say("Only when you ask.");

    // It installs newer versions by itself, until someone says no. It can only install what it looks for.
    assert!(settings().install && settings().updates);
    screen.use_control("Install them by itself, once a day");
    assert!(!settings().install && settings().updates);
    screen.use_control("When a newer version is out");
    screen.use_control("Install them by itself, once a day");
    assert!(settings().install && settings().updates);
}

#[gpui::test]
fn the_colours_are_remembered_and_the_schedule_is_left_alone(cx: &mut TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let env = common::made_up_computer(temp.path(), true);
    let store = env.store().unwrap();
    let before = store.mark("settings").unwrap();
    let mut screen = Screen::open(env.clone(), cx);
    let is_dark = |screen: &mut Screen<'_>| screen.shell.read_with(screen.cx, |s, _| s.theme.dark);
    assert!(is_dark(&mut screen), "dark until someone chooses");
    // Another program changes the schedule while the window is open.
    store.save_settings(&Settings { hour: 13, ..store.settings().unwrap() }).unwrap();
    screen.use_control("Light");
    assert_eq!(screen.focused().unwrap().toggled, "True");
    assert!(!is_dark(&mut screen));
    let now = store.settings().unwrap();
    assert_eq!((now.shade, now.hour, now.clean), (Shade::Light, 13, Every::Week));
    assert_eq!(store.mark("settings").unwrap(), before, "the agent would skip a cleanup that is due");
}

#[gpui::test]
fn the_window_and_the_panel_open_in_the_chosen_colours(cx: &mut TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let env = common::made_up_computer(temp.path(), true);
    let store = env.store().unwrap();
    store.save_settings(&Settings { shade: Shade::Light, ..store.settings().unwrap() }).unwrap();
    // Before anything else is read, so it never flashes.
    cx.update(byebytes_app::prepare);
    for panel in [false, true] {
        let env = env.clone();
        let (shell, cx) = cx.add_window_view(move |window, cx| if panel { Shell::panel(env, window, cx) } else { Shell::new(env, window, cx) });
        assert!(!shell.read_with(cx, |s, _| s.theme.dark), "panel: {panel}");
    }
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
fn tiles_can_be_left_out_without_a_mouse(cx: &mut TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let mut screen = Screen::open(common::made_up_computer(temp.path(), true), cx);
    let before = screen.going();
    let map = "Folders by size. The arrow keys move, Space ticks.";
    assert_eq!(screen.tab_to(map).role, "ListBox");
    // Nothing is chosen yet, so there is nothing to tick.
    screen.press("space");
    assert_eq!(screen.going(), before);
    screen.press("right");
    screen.must_say("~/code/relay/target, 11.2 GB, 3 weeks ago");
    let tile = |screen: &mut Screen| screen.tree().1.into_iter().find(|n| n.role == "ListBoxOption").unwrap();
    assert_eq!(tile(&mut screen).toggled, "True");
    screen.press("space");
    assert_eq!((before - screen.going(), tile(&mut screen).toggled.as_str()), (11_200_000_000, "False"));
    screen.must_say("146 GB can go.");
    screen.press("space");
    assert_eq!(screen.going(), before);
    // What is kept stays that way.
    screen.press("end");
    screen.must_say("GB, kept");
    screen.press("space");
    assert_eq!(screen.going(), before);
    // From one to the next, there is always somewhere to go.
    for key in ["left", "up", "left", "down", "left", "left", "up", "right", "home"] {
        screen.press(key);
        tile(&mut screen);
    }
    screen.must_say("~/code/relay/target, 11.2 GB");
    // Android Studio has to do this one, and a tile does not pretend otherwise.
    let emulator = screen.shell.read_with(screen.cx, |s, _| s.map.tiles.iter().position(|t| t.note.contains("its own tool")).unwrap());
    screen.shell.update_in(screen.cx, |s, window, cx| s.flip_tile(emulator, window, cx));
    screen.settle();
    assert_eq!(screen.going(), before);
    screen.must_say("Remove these in Android Studio");
}

#[gpui::test]
fn a_click_leaves_out_the_tile_below_the_pointer(cx: &mut TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let mut screen = Screen::open(common::made_up_computer(temp.path(), true), cx);
    let before = screen.going();
    let (place, tiles) = screen.shell.read_with(screen.cx, |s, _| (s.place.get(), s.map.tiles.clone()));
    let middle = |at: &byebytes_app::map::Spot| place.origin + point(place.size.width * (at.x + at.w / 2.), place.size.height * (at.y + at.h / 2.));
    for name in ["ferrite", "gradle", "kmp-shared"] {
        let tile = tiles.iter().find(|t| t.name == name).unwrap();
        screen.cx.simulate_mouse_move(middle(&tile.at), None, Modifiers::default());
        screen.settle();
        screen.must_say(&format!("{}, {}", tile.says, tile.note));
        screen.cx.simulate_click(middle(&tile.at), Modifiers::default());
        screen.settle();
        let left_out = before - screen.going();
        assert!(left_out.abs_diff(tile.space() as u64) < 1_000_000, "{name}: {left_out}");
        screen.cx.simulate_click(middle(&tile.at), Modifiers::default());
        screen.settle();
        assert_eq!(screen.going(), before, "{name}");
    }
    // Away from the map, nothing is chosen any more.
    screen.cx.simulate_mouse_move(point(px(5.), px(5.)), None, Modifiers::default());
    screen.settle();
    screen.must_say("Filled ones go, outlined ones stay.");
    // After a cleanup, a filled tile is easily taken for something that is gone.
    screen.shell.update(screen.cx, |s, cx| {
        s.phase = Phase::Done(Default::default());
        cx.notify();
    });
    screen.settle();
    screen.must_say("The rest is still on your disk. Filled tiles are ticked for the next cleanup.");
    assert!(screen.tree().1.iter().all(|n| n.role != "ListBoxOption"));
}

#[gpui::test]
fn nothing_flickers_when_the_pointer_only_passes_through(cx: &mut TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let mut screen = Screen::open(common::made_up_computer(temp.path(), true), cx);
    let place = screen.shell.read_with(screen.cx, |s, _| s.place.get());
    let on_map = |x: f32, y: f32| place.origin + point(place.size.width * x, place.size.height * y);
    let seen = |screen: &mut Screen| screen.shell.read_with(screen.cx, |s, _| (s.over, s.hover, s.topic));
    let go = |screen: &mut Screen, to, ms| {
        screen.cx.simulate_mouse_move(to, None, Modifiers::default());
        screen.cx.executor().advance_clock(Duration::from_millis(ms));
        screen.cx.run_until_parked();
    };
    let before = seen(&mut screen);
    // Across the whole map, and down the list on the left.
    for i in 0..30 {
        go(&mut screen, on_map(i as f32 / 30., 0.3), 16);
        assert_eq!(seen(&mut screen), before);
    }
    for i in 0..30 {
        go(&mut screen, point(px(150.), px(390. + i as f32 * 10.)), 16);
        assert_eq!(seen(&mut screen), before);
    }
    go(&mut screen, point(px(5.), px(5.)), 200);
    assert_eq!(seen(&mut screen), before);
    // It answers as soon as the pointer rests, and stays while it crosses to the next tile.
    go(&mut screen, on_map(0.1, 0.1), 110);
    let first = seen(&mut screen);
    assert!(first.0.is_some() && first.1.is_some());
    go(&mut screen, on_map(0.354, 0.1), 60);
    assert_eq!(seen(&mut screen), first);
    go(&mut screen, on_map(0.40, 0.1), 60);
    assert_eq!(seen(&mut screen), first);
    go(&mut screen, on_map(0.401, 0.1), 60);
    let second = seen(&mut screen);
    assert!(second.0.is_some() && second.0 != first.0 && second.1 != first.1);
    // Leaving takes as long as coming.
    go(&mut screen, point(px(5.), px(5.)), 60);
    assert_eq!(seen(&mut screen), second);
    go(&mut screen, point(px(6.), px(5.)), 60);
    assert_eq!(seen(&mut screen), before);
    // A click does not wait.
    let all = screen.going();
    screen.cx.simulate_mouse_move(on_map(0.1, 0.1), None, Modifiers::default());
    screen.cx.simulate_click(on_map(0.1, 0.1), Modifiers::default());
    assert!(screen.going() < all);
}

#[gpui::test]
fn stats_answer_questions_and_change_nothing(cx: &mut TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let env = common::made_up_computer(temp.path(), true);
    let mut screen = Screen::open(env.clone(), cx);
    screen.press(&main_key("4"));
    screen.must_say("Your disk will be full in");
    screen.must_say("Free space, last 90 days");
    screen.must_say("removed in a year");
    screen.must_say("more than a week ago");
    // The made-up folders are as large as 30 days ago, so there is nothing to show for a month.
    screen.use_control("Month");
    screen.must_say("Nothing grew since a month ago");
    screen.use_control("Day");
    screen.must_say("more than yesterday");
    screen.use_control("Ask");
    assert!(screen.shell.read_with(screen.cx, |s, _| s.answer.as_ref().unwrap().as_ref().unwrap().rows.len() == 5));
    screen.tab_to("Question in SQL");
    screen.press(&main_key("a"));
    screen.cx.simulate_input("DELETE FROM removals");
    screen.press("enter");
    assert!(screen.shell.read_with(screen.cx, |s, _| s.answer.as_ref().unwrap().is_err()));
    assert!(env.store().unwrap().totals().unwrap().removed > 0);
    // A folder that grew opens in the long list.
    screen.use_control("Week");
    screen.use_control("~/.ollama/models, AI models, 3.4 GB more");
    screen.must_say("Why it is on the list");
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
fn an_update_is_told_about_and_its_rules_wait(cx: &mut TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let env = common::made_up_computer(temp.path(), true);
    {
        let store = env.store().unwrap();
        store.set_newest(&bb_store::Version::new(99, 0, 0)).unwrap();
        bb_engine::meet(&store, &env.rules).unwrap();
        // As if the version before this one had only shown Rust's build folders.
        let reach = r#"{"group":"look","folder":["target"]}"#.into();
        store.meet(&[bb_store::Met { rule: "rust-target".into(), reach, waits: false }]).unwrap();
    }
    let mut screen = Screen::open(env.clone(), cx);
    screen.must_say("Byebytes 99.0.0 is out.");
    screen.must_say("New since the last version: Rust target folders. Nothing there is cleaned by itself until you allow it.");
    screen.use_control("See what is new");
    assert_eq!(screen.cx.opened_url().unwrap(), "https://github.com/debugger22/byebytes/releases/tag/v99.0.0");

    screen.use_control("Decide");
    let page = screen.shell.read_with(screen.cx, |s, _| s.page);
    assert_eq!(page, Page::Keep);
    assert_eq!(env.store().unwrap().settings().unwrap().ask, ["rust-target"]);
    screen.use_control("Clean");
    screen.settle();
    assert!(env.store().unwrap().settings().unwrap().ask.is_empty());
    screen.go(Page::Clean);
    screen.must_say("Byebytes 99.0.0 is out.");
    assert!(!screen.says("New since the last version"));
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

/// A person's computer with nothing on it yet, and the real program.
fn real_computer(base: &Path) -> Env {
    let mut env = common::made_up_computer(base, false);
    env.home = base.join("person");
    env.data = base.join("history");
    env.program.path = program();
    env.program.vars =
        vec![("HOME", env.home.clone()), ("USERPROFILE", env.home.clone()), ("BYEBYTES_DATA", env.data.clone()), ("BYEBYTES_ONLY_INSIDE", base.to_owned())];
    // Windows needs these to start anything at all.
    for name in ["SystemRoot", "SYSTEMDRIVE", "TEMP", "TMP", "PATHEXT"] {
        env.program.vars.extend(std::env::var_os(name).map(|v| (name, v.into())));
    }
    // Made-up programs come first, so no test ever starts a real package manager.
    let path = std::env::var_os("PATH").unwrap_or_default();
    env.program.vars.push(("PATH", std::env::join_paths(std::iter::once(base.join("bin")).chain(std::env::split_paths(&path))).unwrap().into()));
    fs::create_dir_all(&env.data).unwrap();
    env.store().unwrap().save_settings(&Settings { unused_days: 0, ..Default::default() }).unwrap();
    env
}

impl Screen<'_> {
    #[track_caller]
    fn wait(&mut self, what: &str, done: impl Fn(&Shell) -> bool) {
        let start = Instant::now();
        while !self.shell.read_with(self.cx, |s, _| done(s)) {
            let state = self.shell.read_with(self.cx, |s, _| format!("{:?} {:?} {:?} {:?}", s.phase, s.looking, s.waking, s.problem));
            assert!(start.elapsed() < Duration::from_secs(30), "{what} never ended: {state}");
            std::thread::sleep(Duration::from_millis(10));
            self.settle();
        }
    }

    fn problem(&mut self) -> Option<String> {
        self.shell.read_with(self.cx, |s, _| s.problem.clone())
    }
}

/// The rows on the screen and the scan they came from change at the same moment. A click right after
/// a new scan arrives must take what is ticked, and not whatever is at the same place in the new scan.
#[gpui::test]
fn a_new_scan_never_changes_what_a_click_takes(cx: &mut TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let env = common::made_up_computer(temp.path(), false);
    let mut screen = Screen::open(env, cx);
    let ticked = |s: &Shell| s.model.rows.iter().filter(|r| r.ticked).map(|r| r.path.clone()).collect::<Vec<_>>();
    let going = |s: &Shell| s.model.going().0.into_iter().map(|i| i.path).chain(s.model.going().1.into_iter().map(|w| w.path)).collect::<Vec<_>>();
    let before = screen.shell.read_with(screen.cx, |s, _| (ticked(s), going(s)));
    assert!(!before.0.is_empty());
    assert_eq!(before.0, before.1);
    // The same folders in another order, as after their sizes changed.
    screen.shell.update(screen.cx, |s, cx| {
        let mut report = (*s.model.report).clone();
        report.items.reverse();
        s.new_report(report, cx);
        assert_eq!((ticked(s), going(s)), before, "before the new rows are ready");
    });
    screen.settle();
    let after = screen.shell.read_with(screen.cx, |s, _| (ticked(s), going(s)));
    assert_eq!(after.0, after.1);
    let sorted = |mut paths: Vec<std::path::PathBuf>| {
        paths.sort();
        paths
    };
    assert_eq!(sorted(after.0), sorted(before.0), "the same folders stay ticked");
}

#[gpui::test]
fn a_real_cleanup_takes_only_what_was_ticked(cx: &mut TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let base = bb_scan::real_path(temp.path()).unwrap();
    let env = real_computer(&base);
    let app = |name: &str| env.home.join("code").join(name);
    for name in ["one", "two"] {
        write(&app(name).join("Cargo.toml"), "[package]");
        write(&app(name).join(".gitignore"), "target/\n");
        write(&app(name).join("src/main.rs"), "fn main() {}");
        write(&app(name).join("target/CACHEDIR.TAG"), "Signature: 8a477f597d28d172789f06886806bc55");
        write(&app(name).join("target/debug/app"), &"a program ".repeat(20_000));
        assert!(Command::new("git").arg("-C").arg(app(name)).args(["init", "-q"]).status().unwrap().success());
    }

    let mut screen = Screen::open(env.clone(), cx);
    screen.wait("the first look", |s| s.looking.is_none() && !s.model.rows.is_empty());
    assert_eq!(screen.shell.read_with(screen.cx, |s, _| (s.problem.clone(), s.model.rows.len())), (None, 2));

    // Keep the first one off the list, and clean.
    screen.use_control("Look inside before you clean");
    screen.tab_to("Folders.");
    screen.press("home down space");
    let left = screen.shell.read_with(screen.cx, |s, _| s.model.rows.iter().find(|r| !r.ticked).unwrap().path.clone());
    screen.use_control("Clean ");
    screen.wait("the cleanup", |s| matches!(s.phase, Phase::Done(_)));
    screen.must_say("Everything you wrote is still here.");
    assert_eq!(screen.problem(), None);
    // The tile has left, its space is free, and the other one is still on the map.
    screen.wait("the map", |s| s.map.tiles.len() == 2 && s.map.tiles.iter().any(|t| t.note == "free again"));
    for name in ["one", "two"] {
        assert_eq!(app(name).join("target").exists(), app(name).join("target") == left, "{name}");
        assert!(app(name).join("src/main.rs").exists());
    }
    assert_eq!(env.store().unwrap().totals().unwrap().removed, 1);
    // Look again, and only the one that was left is there.
    screen.use_control("Look again");
    // The scan shows at once, and says what came of it when it is over.
    assert!(screen.shell.read_with(screen.cx, |s, _| s.looking.is_some()));
    screen.must_say("Stop");
    screen.wait("the second look", |s| s.looking.is_none() && matches!(s.phase, Phase::Ready));
    assert_eq!(screen.shell.read_with(screen.cx, |s, _| s.said.clone()).as_deref(), Some("Looked again, and nothing changed"));
    screen.settle();
    assert_eq!(screen.shell.read_with(screen.cx, |s, _| s.model.rows.iter().map(|r| r.path.clone()).collect::<Vec<_>>()), [left]);
}

/// A hold that cannot be deleted says why in its own line, where the button is. It used to say so
/// only at the top of the window, far from a long list.
#[gpui::test]
fn a_hold_that_cannot_go_says_why_beside_its_button(cx: &mut TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let base = bb_scan::real_path(temp.path()).unwrap();
    let env = real_computer(&base);
    let app = env.home.join("code/app");
    write(&app.join("src/main.rs"), "fn main() {}");
    let git = |folder: &Path, args: &[&str]| {
        let who = ["-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false"];
        assert!(Command::new("git").arg("-C").arg(folder).args(who).args(args).status().unwrap().success(), "git {args:?}");
    };
    git(&app, &["init", "-q", "-b", "main"]);
    git(&app, &["add", "."]);
    git(&app, &["commit", "-qm", "first"]);
    let tree = env.home.join("code/trees/done");
    git(&app, &["worktree", "add", "-q", "-b", "done", tree.to_str().unwrap()]);
    let mut command = Command::new(&env.program.path);
    command.env_clear().envs(env.program.vars.iter().map(|(name, value)| (name, value))).args(["worktree", "done"]).arg(&tree);
    let held = command.output().unwrap();
    assert!(held.status.success(), "{held:?}");
    let place = env.store().unwrap().in_state(bb_store::State::Held).unwrap()[0].place.clone();
    write(&place.join("notes.txt"), "an idea");

    let mut screen = Screen::open(env.clone(), cx);
    screen.wait("the first look", |s| s.looking.is_none() && s.loaded);
    screen.use_control("On hold, ");
    screen.use_control("Delete now");
    screen.wait("the answer", |s| s.pending.is_none() && s.hold_problem.is_some());
    screen.must_say("It changed while it was on hold. Put it back to see what is new");
    assert_eq!(screen.problem(), None);
    assert!(place.join("notes.txt").exists());

    fs::remove_file(place.join("notes.txt")).unwrap();
    screen.use_control("Delete now");
    screen.wait("the delete", |s| s.pending.is_none() && s.known.held.is_empty());
    assert_eq!(screen.shell.read_with(screen.cx, |s, _| s.hold_problem.clone()), None);
    assert!(!place.exists() && !screen.says("On hold"));
}

/// One click gets the newer version. This copy was built here, and no installer put it anywhere, so
/// it says why it cannot, in the same line, and where to get it.
#[gpui::test]
fn a_newer_version_is_one_click_away(cx: &mut TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let base = bb_scan::real_path(temp.path()).unwrap();
    let env = real_computer(&base);
    fs::create_dir_all(&env.home).unwrap();
    env.store().unwrap().set_newest(&bb_store::Version::new(99, 0, 0)).unwrap();
    let mut screen = Screen::open(env.clone(), cx);
    screen.wait("the first look", |s| s.looking.is_none() && s.loaded);
    screen.must_say("Byebytes 99.0.0 is out.");
    screen.use_control("Update now");
    screen.wait("the answer", |s| matches!(s.updating, Some(byebytes_app::shell::Updating::Failed(_))));
    screen.must_say("Byebytes 99.0.0 is out, and could not install itself: this copy ");
    assert!(!screen.says("Update now"));
    assert_eq!(screen.problem(), None);
    screen.use_control("Get it here");
    assert_eq!(screen.cx.opened_url().unwrap(), "https://github.com/debugger22/byebytes/releases/tag/v99.0.0");
}

#[gpui::test]
fn a_project_sleeps_and_wakes(cx: &mut TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let base = bb_scan::real_path(temp.path()).unwrap();
    let env = real_computer(&base);
    let app = env.home.join("code/shop");
    let npm = base.join(if cfg!(windows) { "bin/npm.cmd" } else { "bin/npm" });
    let script = if cfg!(windows) {
        "@if exist broken echo npm error no network 1>&2\r\n@if exist broken exit /b 4\r\n@mkdir node_modules\r\n@echo {}> node_modules\\.package-lock.json\r\n"
    } else {
        "#!/bin/sh\nif [ -e broken ]; then echo npm error no network >&2; exit 4; fi\nmkdir node_modules && echo '{}' > node_modules/.package-lock.json\n"
    };
    write(&npm, script);
    #[cfg(unix)]
    fs::set_permissions(&npm, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    for (file, text) in [("package.json", "{}"), ("package-lock.json", "{}"), (".gitignore", "node_modules/\ntarget/\n"), ("Cargo.toml", "[package]")] {
        write(&app.join(file), text);
    }
    write(&app.join("node_modules/.package-lock.json"), "{}");
    write(&app.join("target/CACHEDIR.TAG"), "Signature: 8a477f597d28d172789f06886806bc55");
    write(&env.home.join("code/other/Cargo.toml"), "[package]");
    write(&env.home.join("code/other/.gitignore"), "target/\n");
    write(&env.home.join("code/other/target/CACHEDIR.TAG"), &format!("Signature: 8a477f597d28d172789f06886806bc55{}", " ".repeat(9000)));
    for name in ["shop", "other"] {
        assert!(Command::new("git").arg("-C").arg(env.home.join("code").join(name)).args(["init", "-q"]).status().unwrap().success());
    }

    let mut screen = Screen::open(env.clone(), cx);
    screen.wait("the first look", |s| s.looking.is_none() && !s.model.rows.is_empty());
    screen.use_control("Look inside before you clean");
    screen.use_control("Find a folder or project");
    screen.cx.simulate_input("shop/target".replace('/', std::path::MAIN_SEPARATOR_STR).as_str());
    screen.settle();
    screen.tab_to("Folders.");
    screen.press("home down");
    screen.use_control("Put shop to sleep");
    // Nothing goes before a person has seen all of it.
    screen.must_say("Put shop to sleep?");
    screen.must_say("~/code/shop/node_modules");
    screen.must_say("~/code/shop/target");
    assert!(app.join("node_modules").exists());
    screen.use_control("Put to sleep");
    screen.wait("falling asleep", |s| matches!(s.phase, Phase::Done(_)));
    assert_eq!(screen.problem(), None);
    assert!(!app.join("node_modules").exists() && !app.join("target").exists() && app.join("package.json").exists());
    assert!(env.home.join("code/other/target").exists());

    screen.use_control("Asleep, 1 project");
    screen.use_control("Wake");
    screen.wait("the question", |s| s.waking.is_some() || s.problem.is_some());
    screen.settle();
    screen.must_say("npm ci, in ~");
    assert!(!app.join("node_modules").exists(), "it only asks");
    screen.use_control("Not now");
    assert!(!screen.says("npm ci"));

    // An install that fails says why, and the project stays on the list.
    write(&app.join("broken"), "");
    screen.use_control("Wake");
    screen.wait("the question", |s| s.waking.is_some());
    screen.use_control("Run and wake");
    screen.wait("the install that fails", |s| s.waking.is_none());
    assert!(screen.problem().unwrap().contains("npm error no network"));
    fs::remove_file(app.join("broken")).unwrap();
    screen.use_control("Wake");
    // It was allowed before, so it starts at once.
    screen.wait("the install", |s| s.known.asleep.is_empty());
    assert!(app.join("node_modules/.package-lock.json").exists());
    screen.wait("the look after it", |s| s.looking.is_none() && s.waking.is_none());
    screen.settle();
    assert!(!screen.says("Asleep"));
}
