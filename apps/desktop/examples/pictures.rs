//! Saves a picture of every page, in dark and light, from a made-up computer.
//!
//!     cargo run -p byebytes-app --example pictures -- <folder>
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
        bb_store::{Asleep, now},
        talk::Needs,
    };
    use bb_scan::{Part, Size};
    use byebytes_app::{
        prepare,
        shell::{Done, Page, Phase, Shell, Topic, Waking},
        theme::Theme,
    };
    use gpui::{AppContext, Context, VisualTestAppContext, Window, px, size};
    use std::{path::PathBuf, rc::Rc, time::Duration};

    const GB: u64 = 1_000_000_000;
    let to = PathBuf::from(std::env::args().nth(1).unwrap_or("pictures".into()));
    let only = std::env::args().nth(2);
    std::fs::create_dir_all(&to).unwrap();
    let temp = tempfile::tempdir().unwrap();
    let env = common::made_up_computer(temp.path(), true);
    let mut cx = VisualTestAppContext::new(gpui_platform::current_platform(false));
    cx.update(prepare);
    let for_window = env.clone();
    let window = cx.open_offscreen_window(size(px(1280.), px(900.)), |window, cx| cx.new(|cx| Shell::new(for_window, window, cx))).unwrap();

    type Pose = fn(&mut Shell, &mut Window, &mut Context<Shell>);
    let poses: &[(&str, Pose)] = &[
        ("clean", |s, _, cx| s.go(Page::Clean, cx)),
        ("hover", |s, _, cx| {
            s.go(Page::Clean, cx);
            s.hover = Some(1);
        }),
        ("cleaning", |s, _, cx| {
            s.go(Page::Clean, cx);
            s.phase = Phase::Cleaning(Done { removed: 61 * GB, held: 0, left: vec![] });
        }),
        ("inside", |s, window, cx| {
            s.phase = Phase::Ready;
            s.look_inside(0, Some(0), window, cx);
        }),
        ("sleep", |s, window, cx| {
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
    for (theme, mode) in [(Theme::dark(), "dark"), (Theme::light(), "light")] {
        for (name, pose) in poses.iter().filter(|(name, _)| only.as_ref().is_none_or(|o| o == name)) {
            cx.update_window(window.into(), |_, window, cx| {
                window.root::<Shell>().flatten().unwrap().update(cx, |shell, cx| {
                    shell.problem = None;
                    shell.inside = false;
                    shell.hover = None;
                    shell.sleepy = None;
                    shell.waking = None;
                    shell.agent = Some(true);
                    shell.disk = (31 * GB, 494 * GB);
                    shell.set_theme(theme, cx);
                    shell.lay_out();
                    pose(shell, window, cx);
                });
            })
            .unwrap();
            settle(&mut cx);
            cx.update_window(window.into(), |_, window, cx| {
                window.root::<Shell>().flatten().unwrap().update(cx, |shell, cx| {
                    shell.problem = None;
                    // The folders are empty, so say what would be in one.
                    if let Some((path, _)) = shell.list.parts.clone() {
                        let part =
                            |name: &str, mb: u64| Part { name: Some(name.into()), size: Size { used: mb * 1_000_000, files: mb * 4, ..Size::default() } };
                        let parts = vec![part("debug/deps", 5150), part("debug/incremental", 3470), part("release/deps", 1900), part("doc", 680)];
                        shell.list.parts = Some((path, Some(Rc::new(parts))));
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
    for (theme, mode) in [(Theme::dark(), "dark"), (Theme::light(), "light")] {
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
                shell.set_theme(theme, cx);
                shell.lay_out();
            });
        })
        .unwrap();
        settle(&mut cx);
        cx.capture_screenshot(panel.into()).unwrap().save(to.join(format!("panel-{mode}.png"))).unwrap();
        println!("panel-{mode}");
    }
    std::process::exit(0);
}
