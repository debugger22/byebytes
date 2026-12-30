//! Starting: the window, once, or the small panel that belongs to the icon in the menu bar or tray.

use crate::{
    prepare,
    shell::{Env, Page, Shell},
};
use gpui::{
    ActivationPolicy, App, Bounds, DisplayId, Global, Pixels, Size, Task, TitlebarOptions, WindowBackgroundAppearance, WindowBounds, WindowHandle, WindowKind,
    WindowOptions, point, prelude::*, px, size,
};
use std::fs;

pub const PANEL: Size<Pixels> = Size { width: px(380.), height: px(520.) };

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Start {
    Window(Option<Page>),
    /// Beside an icon: which screen it is on, and where on that screen.
    Panel(u64, Bounds<Pixels>),
}

impl Start {
    /// `byebytes-app`, `byebytes-app schedule` or `byebytes-app panel 1 1200 0 24 24`.
    pub fn parse(args: &[String]) -> Self {
        let page = Page::ALL.iter().map(|(page, _)| *page).find(|p| args.first().is_some_and(|a| a == p.word()));
        if args.first().is_some_and(|a| a == "panel") {
            let n = |i: usize| px(args.get(i).and_then(|a| a.parse::<f32>().ok()).filter(|n| n.is_finite()).unwrap_or(0.));
            let screen = args.get(1).and_then(|a| a.parse().ok()).unwrap_or(0);
            return Self::Panel(screen, Bounds::new(point(n(2), n(3)), size(n(4), n(5))));
        }
        Self::Window(page)
    }
}

/// Below the icon, or above it when the bar is at the bottom, and never off the screen.
fn beside(icon: Bounds<Pixels>, screen: Bounds<Pixels>) -> Bounds<Pixels> {
    let gap = px(6.);
    let x = icon.center().x - PANEL.width / 2.;
    let y = if icon.center().y < screen.center().y { icon.bottom() + gap } else { icon.top() - PANEL.height - gap };
    let inside = |at: Pixels, from: Pixels, room: Pixels| at.min(from + room - gap).max(from + gap);
    let x = inside(x, screen.left(), screen.size.width - PANEL.width);
    Bounds::new(point(x, inside(y, screen.top(), screen.size.height - PANEL.height)), PANEL)
}

pub fn open(env: Env, wide: f32, high: f32, cx: &mut App) -> Task<Result<WindowHandle<Shell>, String>> {
    // Smaller on a small screen, with some of the desktop around it.
    let room = cx.primary_display().map_or(size(px(wide), px(high)), |d| d.visible_bounds().size);
    let wanted = size(px(wide).min(room.width - px(40.)).max(px(640.)), px(high).min(room.height - px(40.)).max(px(480.)));
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, wanted, cx))),
        window_min_size: Some(size(px(980.).min(wanted.width), px(620.).min(wanted.height))),
        titlebar: Some(TitlebarOptions {
            title: Some("Byebytes".into()),
            // Only the Mac draws its window buttons over the app's own header.
            appears_transparent: cfg!(target_os = "macos"),
            traffic_light_position: Some(point(px(20.), px(20.))),
        }),
        app_id: Some("dev.byebytes.app".into()),
        ..WindowOptions::default()
    };
    let opened = cx.open_window(options, |window, cx| cx.new(|cx| Shell::new(env, window, cx)));
    cx.spawn(async move |_| opened.await.map_err(|e| e.to_string()))
}

pub fn open_panel(env: Env, screen: u64, mut icon: Bounds<Pixels>, cx: &mut App) -> Task<Result<WindowHandle<Shell>, String>> {
    let display = cx.find_display(DisplayId::new(screen)).or_else(|| cx.primary_display());
    // Windows counts from the corner of the first screen, and the Mac from the corner of each.
    icon.origin += display.as_ref().map_or(point(px(0.), px(0.)), |d| d.bounds().origin);
    let screen = display.as_ref().map_or(Bounds::new(point(px(0.), px(0.)), size(px(1280.), px(800.))), |d| d.visible_bounds());
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(beside(icon, screen))),
        titlebar: None,
        kind: WindowKind::PopUp,
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        display_id: display.map(|d| d.id()),
        // For the round corners.
        window_background: WindowBackgroundAppearance::Transparent,
        app_id: Some("dev.byebytes.panel".into()),
        ..WindowOptions::default()
    };
    let opened = cx.open_window(options, |window, cx| cx.new(|cx| Shell::panel(env, window, cx)));
    cx.spawn(async move |_| opened.await.map_err(|e| e.to_string()))
}

/// Run until the last window closes.
pub fn run(args: &[String]) -> Result<(), String> {
    let (env, start) = (Env::here()?, Start::parse(args));
    // Asked now, because Linux forgets the name once the file is replaced.
    let own = std::env::current_exe().ok();
    let lock = match start {
        Start::Window(page) => match only_one(&env)? {
            Some(lock) => Some(lock),
            // There is a window already. Ask it to come to the front.
            None => return fs::write(env.data.join(ASK), page.unwrap_or(Page::Clean).word()).map_err(|e| e.to_string()),
        },
        Start::Panel(..) => None,
    };
    gpui_platform::application().run(move |cx: &mut App| {
        prepare(cx);
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        let opened = match start {
            Start::Window(_) => open(env, 1280., 900., cx),
            Start::Panel(screen, icon) => {
                // No icon in the Dock.
                cx.set_activation_policy(ActivationPolicy::Accessory);
                open_panel(env, screen, icon, cx)
            }
        };
        // Until the app quits.
        cx.set_global(OnlyOne(lock));
        cx.set_global(Own(own));
        cx.spawn(async move |cx| match opened.await {
            Ok(window) => {
                let _ = window.update(cx, |shell, window, cx| {
                    if let Start::Window(Some(page)) = start {
                        shell.go(page, cx);
                    }
                    cx.activate(true);
                    window.activate_window();
                });
            }
            Err(e) => {
                eprintln!("byebytes: the window could not open: {e}");
                cx.update(|cx| cx.quit());
            }
        })
        .detach();
    });
    Ok(())
}

/// Where this program is. After an update the new one is there.
struct Own(Option<std::path::PathBuf>);

impl Global for Own {}

/// Close this window and open the one of the version that was installed a moment ago.
pub fn restart(cx: &mut App) {
    let Some(program) = cx.try_global::<Own>().and_then(|own| own.0.clone()) else { return };
    // Let go of the file first, or the new window thinks that this one is still open.
    cx.set_global(OnlyOne(None));
    let mut command = std::process::Command::new(program);
    // It stays when this one ends.
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    if command.spawn().is_ok() {
        cx.quit();
    }
}

/// The file that says there is a window.
struct OnlyOne(#[expect(dead_code, reason = "it is only held")] Option<fs::File>);

impl Global for OnlyOne {}

/// Written by a second start, and read by the window that is open.
pub const ASK: &str = "window.open";

fn only_one(env: &Env) -> Result<Option<fs::File>, String> {
    let problem = |e: std::io::Error| format!("{}: {e}", env.data.display());
    bb_platform::create_private(&env.data).map_err(problem)?;
    let lock = fs::OpenOptions::new().create(true).truncate(false).write(true).open(env.data.join("window.lock")).map_err(problem)?;
    Ok(lock.try_lock().is_ok().then_some(lock))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
        Bounds::new(point(px(x), px(y)), size(px(w), px(h)))
    }

    #[test]
    fn words_after_the_name() {
        let parse = |text: &str| Start::parse(&text.split_whitespace().map(str::to_owned).collect::<Vec<_>>());
        assert_eq!(parse(""), Start::Window(None));
        assert_eq!(parse("schedule"), Start::Window(Some(Page::Schedule)));
        assert_eq!(parse("-psn_0_1234"), Start::Window(None));
        assert_eq!(parse("panel 3 1200 0 24 22.5"), Start::Panel(3, area(1200., 0., 24., 22.5)));
        assert_eq!(parse("panel x NaN x"), Start::Panel(0, area(0., 0., 0., 0.)));
    }

    #[test]
    fn the_panel_is_always_on_the_screen() {
        let screen = area(0., 25., 1440., 875.);
        // The menu bar on a Mac: below the icon.
        let at = beside(area(1000., 0., 24., 24.), screen);
        assert_eq!((at.center().x, at.top()), (px(1012.), px(31.)));
        // The taskbar on Windows: above it, and inside the right edge.
        let at = beside(area(1400., 870., 24., 24.), screen);
        assert_eq!((at.right(), at.bottom()), (px(1434.), px(864.)));
        for icon in [area(-500., -500., 1., 1.), area(9000., 9000., 1., 1.), area(0., 0., 0., 0.)] {
            let at = beside(icon, screen);
            assert!(at.left() >= screen.left() && at.right() <= screen.right() && at.top() >= screen.top() && at.bottom() <= screen.bottom(), "{at:?}");
        }
    }

    #[test]
    fn a_second_window_is_not_opened() {
        let temp = tempfile::tempdir().unwrap();
        let env = Env { home: temp.path().into(), data: temp.path().join("data"), ..Env::here().unwrap() };
        let first = only_one(&env).unwrap();
        assert!(first.is_some() && only_one(&env).unwrap().is_none());
        drop(first);
        assert!(only_one(&env).unwrap().is_some());
    }
}
