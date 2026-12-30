//! Saves a picture of every page, in dark and light, from a made-up computer.
//!
//!     cargo run -p byebytes-app --example pictures -- <folder> [page or "all"] [width height]
#![allow(clippy::unwrap_used)]

#[cfg(target_os = "macos")]
#[path = "../tests/common/mod.rs"]
mod common;

#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("Pictures can only be taken on a Mac.");
}

#[cfg(target_os = "macos")]
fn main() {
    use bb_engine::{
        bb_store::{self, Asleep, Shade, now},
        talk::Needs,
    };
    use bb_scan::{Part, Size, Step};
    use byebytes_app::{
        model::Fate,
        prepare,
        progress::{Before, Looking},
        shell::{Done, Entry, Page, Phase, Shell, Topic, Updating, Waking},
    };
    use gpui::{AppContext, Context, VisualTestAppContext, Window, px, size};
    use std::{collections::HashMap, path::PathBuf, time::Duration};

    const GB: u64 = 1_000_000_000;
    let to = PathBuf::from(std::env::args().nth(1).unwrap_or("pictures".into()));
    let only = std::env::args().nth(2).filter(|o| o != "all");
    let side = |at, usual: f32| px(std::env::args().nth(at).map_or(usual, |n| n.parse().unwrap()));
    std::fs::create_dir_all(&to).unwrap();
    let temp = tempfile::tempdir().unwrap();
    let env = common::made_up_computer(temp.path(), true);
    let mut cx = VisualTestAppContext::new(gpui_platform::current_platform(false));
    cx.update(prepare);
    let for_window = env.clone();
    let window = cx.open_offscreen_window(size(side(3, 1280.), side(4, 900.)), |window, cx| cx.new(|cx| Shell::new(for_window, window, cx))).unwrap();

    type Pose = fn(&mut Shell, &mut Window, &mut Context<Shell>);
    let poses: &[(&str, Pose)] = &[
        ("clean", |s, _, cx| s.go(Page::Clean, cx)),
        ("hover", |s, _, cx| {
            s.go(Page::Clean, cx);
            s.point_at(Some(1), cx);
        }),
        ("cleaning", |s, _, cx| {
            s.go(Page::Clean, cx);
            s.map.expect(&s.model);
            let rows: Vec<_> = s.model.rows.iter().filter(|r| r.ticked).step_by(2).map(|r| r.path.clone()).collect();
            rows.iter().for_each(|path| s.map.went(path, false));
            s.phase = Phase::Cleaning(Done { removed: 61 * GB, ..Done::default() });
        }),
        ("looking", |s, _, cx| {
            s.go(Page::Clean, cx);
            let mut looking = Looking::start(Before { folders: 412_000, files: 3_000_000, steps: [2., 3., 20.] });
            looking.hear(412_000, 1_800_000, Step::Measuring);
            s.looking = Some(looking);
        }),
        ("looking-after", |s, _, cx| {
            s.go(Page::Clean, cx);
            let gone: HashMap<_, _> = s.model.rows.iter().filter(|r| r.ticked).map(|r| (r.path.clone(), Fate::Gone)).collect();
            s.model.set_fate(&gone);
            s.phase = Phase::Done(Done { removed: 157 * GB, ..Done::default() });
            s.disk.0 = 188 * GB;
            s.lay_out(cx);
            let mut looking = Looking::start(Before { folders: 412_000, files: 3_000_000, steps: [2., 3., 20.] });
            looking.hear(206_000, 0, Step::Finding);
            s.looking = Some(looking);
        }),
        ("looked", |s, _, cx| {
            s.go(Page::Clean, cx);
            s.said = Some("Looked again, and found 2.1 GB more".into());
        }),
        ("holds", |s, _, cx| {
            s.go(Page::Clean, cx);
            let one = |id: i64, path: &str, mb: u64, days: u64| bb_store::Removal {
                id,
                cleanup: 1,
                what: bb_store::NewRemoval {
                    rule: "worktree".into(),
                    name: "Finished worktrees".into(),
                    path: s.env.home.join(path),
                    repo: None,
                    device: 0,
                    number: 0,
                    files: 0,
                    frees: mb * 1_000_000,
                    hold_until: Some(now() + days * 86_400),
                },
                state: bb_store::State::Held,
                place: PathBuf::new(),
                reason: None,
                changed: now(),
            };
            s.known.held =
                vec![one(1, "code/trees/seat-preview", 765, 6), one(2, "code/trees/eta-slide", 144, 6), one(3, "code/relay/web/node_modules", 412, 2)];
            s.hold_problem = Some((2, "It changed while it was on hold. Put it back to see what is new".into()));
            s.topic = Topic::Held;
        }),
        ("inside", |s, window, cx| {
            s.phase = Phase::Ready;
            s.look_inside(0, Some(0), window, cx);
        }),
        ("kind", |s, window, cx| {
            s.inside_by(false, cx);
            s.open_at(Some(Entry::Kind(0)), window, cx);
        }),
        ("project", |s, window, cx| {
            s.inside_by(true, cx);
            s.open_at(Some(Entry::Project(0)), window, cx);
        }),
        ("menu", |s, window, cx| {
            s.group_by(false, cx);
            s.go(Page::Clean, cx);
            s.open_palette(window, cx);
        }),
        ("done", |s, _, cx| {
            s.go(Page::Clean, cx);
            let gone: HashMap<_, _> = s.model.rows.iter().filter(|r| r.ticked).map(|r| (r.path.clone(), Fate::Gone)).collect();
            s.model.set_fate(&gone);
            s.phase = Phase::Done(Done { removed: 157 * GB, ..Done::default() });
            s.disk.0 = 188 * GB;
            s.lay_out(cx);
        }),
        ("sleep", |s, window, cx| {
            s.phase = Phase::Ready;
            s.look_inside(0, Some(0), window, cx);
            s.sleepy = Some(s.env.home.join("code/relay"));
        }),
        ("asleep", |s, _, cx| {
            s.go(Page::Clean, cx);
            let at = |name: &str| s.env.home.join("code").join(name);
            let one = |name: &str, days: u64, gb: u64| Asleep { project: at(name), since: now() - days * 86_400, freed: gb * GB };
            s.known.asleep = vec![one("storefront", 3, 9), one("archive/raytrace", 41, 5)];
            let steps = vec![("npm ci".into(), at("storefront")), ("bundle install".into(), at("storefront/api"))];
            s.waking = Some(Waking { project: at("storefront"), ask: Some(Needs { steps, ..Needs::default() }), says: String::new() });
            s.topic = Topic::Asleep;
        }),
        ("news", |s, _, cx| {
            s.go(Page::Clean, cx);
            s.known.newer = bb_store::Version::parse("0.2.0").ok();
            s.known.waiting = s.model.kinds.iter().take(3).flat_map(|k| k.rules.clone()).collect();
        }),
        ("news-installed", |s, _, cx| {
            s.go(Page::Clean, cx);
            s.known.newer = bb_store::Version::parse("0.2.0").ok();
            s.updating = Some(Updating::Installed);
        }),
        ("news-failed", |s, _, cx| {
            s.go(Page::Clean, cx);
            s.known.newer = bb_store::Version::parse("0.2.0").ok();
            s.updating = Some(Updating::Failed("it was installed as a package. Install the new package the same way".into()));
        }),
        ("keep", |s, _, cx| s.go(Page::Keep, cx)),
        ("worktrees", |s, _, cx| s.go(Page::Worktrees, cx)),
        ("stats", |s, _, cx| {
            s.go(Page::Stats, cx);
            s.ask_history(cx);
        }),
        ("schedule", |s, _, cx| s.go(Page::Schedule, cx)),
        ("rules", |s, _, cx| s.go(Page::Rules, cx)),
    ];
    let settle = |cx: &mut VisualTestAppContext| {
        for _ in 0..4 {
            cx.advance_clock(Duration::from_millis(400));
            cx.run_until_parked();
        }
    };
    // The first scan has to be there before anybody can strike a pose.
    settle(&mut cx);
    for (shade, mode) in [(Shade::Dark, "dark"), (Shade::Light, "light")] {
        for (name, pose) in poses.iter().filter(|(name, _)| only.as_ref().is_none_or(|o| o == name)) {
            cx.update_window(window.into(), |_, window, cx| {
                window.root::<Shell>().flatten().unwrap().update(cx, |shell, cx| {
                    shell.problem = None;
                    shell.palette = None;
                    shell.inside = false;
                    (shell.hover, shell.over) = (None, None);
                    shell.sleepy = None;
                    shell.waking = None;
                    (shell.looking, shell.said) = (None, None);
                    shell.topic = Topic::Kind(0);
                    (shell.known.asleep, shell.known.newer, shell.known.waiting) = Default::default();
                    (shell.known.held, shell.hold_problem) = Default::default();
                    shell.updating = None;
                    shell.phase = Phase::Ready;
                    shell.agent = Some(true);
                    shell.disk = (31 * GB, 494 * GB);
                    let back = shell.model.rows.iter().filter(|r| r.fate == Fate::Gone).map(|r| (r.path.clone(), Fate::Free)).collect();
                    shell.model.set_fate(&back);
                    shell.choose_shade(shade, window, cx);
                    shell.lay_out(cx);
                    pose(shell, window, cx);
                });
            })
            .unwrap();
            settle(&mut cx);
            // Tiles leave in real time, and so does everything that fades.
            std::thread::sleep(Duration::from_millis(if ["cleaning", "hover"].contains(name) { 330 } else { 0 }));
            cx.update_window(window.into(), |_, window, cx| {
                window.root::<Shell>().flatten().unwrap().update(cx, |shell, cx| {
                    shell.problem = None;
                    // The folders are empty, so say what would be in one.
                    if let Some((path, _)) = shell.list.parts.clone() {
                        let part =
                            |name: &str, mb: u64| Part { name: Some(name.into()), size: Size { used: mb * 1_000_000, files: mb * 4, ..Size::default() } };
                        let parts = vec![part("debug/deps", 5150), part("debug/incremental", 3470), part("release/deps", 1900), part("doc", 680)];
                        shell.list.parts = Some((path, Some(std::sync::Arc::new(parts))));
                    }
                    cx.notify();
                });
            })
            .unwrap();
            settle(&mut cx);
            cx.capture_screenshot(window.into()).unwrap().save(to.join(format!("{name}-{mode}.png"))).unwrap();
            println!("{name}-{mode}");
        }
    }
    // The small panel of the icon in the menu bar.
    for (shade, mode) in [(Shade::Dark, "dark"), (Shade::Light, "light")] {
        if only.as_ref().is_some_and(|o| o != "panel") {
            break;
        }
        let env = env.clone();
        let panel = cx.open_offscreen_window(byebytes_app::start::PANEL, |window, cx| cx.new(|cx| Shell::panel(env, window, cx))).unwrap();
        settle(&mut cx);
        cx.update_window(panel.into(), |_, window, cx| {
            window.root::<Shell>().flatten().unwrap().update(cx, |shell, cx| {
                shell.problem = None;
                shell.disk = (31 * GB, 494 * GB);
                shell.choose_shade(shade, window, cx);
                shell.lay_out(cx);
            });
        })
        .unwrap();
        settle(&mut cx);
        cx.capture_screenshot(panel.into()).unwrap().save(to.join(format!("panel-{mode}.png"))).unwrap();
        println!("panel-{mode}");
    }
    std::process::exit(0);
}
