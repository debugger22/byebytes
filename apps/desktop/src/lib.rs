//! The Byebytes window. It shows what the last scan found, and asks the `byebytes` program to do
//! the work. It never touches a file itself.

/// `Cmd` on a Mac, `Ctrl` everywhere else.
macro_rules! main_key {
    ($key:literal) => {
        if cfg!(target_os = "macos") { concat!("cmd-", $key) } else { concat!("ctrl-", $key) }
    };
}

pub mod control;
mod files;
mod input;
mod map;
pub mod model;
mod pages;
mod parts;
pub mod shell;
mod stats;
pub mod theme;
mod words;
pub mod work;

use gpui::{App, Bounds, Menu, MenuItem, OsAction, Task, TitlebarOptions, WindowBounds, WindowHandle, WindowOptions, point, prelude::*, px, size};
use shell::{Env, Shell};

/// Fonts, keys and menus. Once for the whole app.
pub fn prepare(cx: &mut App) {
    theme::add_fonts(cx);
    cx.default_global::<control::Follow>();
    cx.bind_keys(shell::keys());
    cx.bind_keys(input::keys());
    cx.on_action(|_: &shell::Quit, cx| cx.quit());
    cx.set_menus([
        Menu::new("Byebytes").items([MenuItem::action("Quit Byebytes", shell::Quit)]),
        Menu::new("Edit").items([
            MenuItem::os_action("Cut", input::Cut, OsAction::Cut),
            MenuItem::os_action("Copy", input::Copy, OsAction::Copy),
            MenuItem::os_action("Paste", input::Paste, OsAction::Paste),
            MenuItem::os_action("Select All", input::SelectAll, OsAction::SelectAll),
            MenuItem::separator(),
            MenuItem::action("Find", shell::Find),
        ]),
        Menu::new("View").items([
            MenuItem::action("Clean up", shell::Page1),
            MenuItem::action("Keep", shell::Page2),
            MenuItem::action("Worktrees", shell::Page3),
            MenuItem::action("Stats", shell::Page4),
            MenuItem::action("Schedule", shell::Page5),
            MenuItem::action("Rules", shell::Page6),
            MenuItem::separator(),
            MenuItem::action("Look again", shell::LookAgain),
        ]),
        Menu::new("Window").items([MenuItem::action("Close", shell::CloseWindow)]),
    ]);
}

pub fn open(env: Env, wide: f32, high: f32, cx: &mut App) -> Task<Result<WindowHandle<Shell>, String>> {
    let bounds = Bounds::centered(None, size(px(wide), px(high)), cx);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(size(px(980.), px(620.))),
        titlebar: Some(TitlebarOptions {
            title: Some("Byebytes".into()),
            // Only the Mac draws its window buttons over the app's own header.
            appears_transparent: cfg!(target_os = "macos"),
            traffic_light_position: Some(point(px(20.), px(20.))),
        }),
        app_id: Some("sh.byebytes.app".into()),
        ..WindowOptions::default()
    };
    let opened = cx.open_window(options, |window, cx| cx.new(|cx| Shell::new(env, window, cx)));
    cx.spawn(async move |_| opened.await.map_err(|e| e.to_string()))
}
