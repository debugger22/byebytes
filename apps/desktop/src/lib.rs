//! The Byebytes window. It shows what the last scan found, and asks the `byebytes` program to do
//! the work. It never touches a file itself.

/// `Cmd` on a Mac, `Ctrl` everywhere else.
macro_rules! main_key {
    ($key:literal) => {
        if cfg!(target_os = "macos") { concat!("cmd-", $key) } else { concat!("ctrl-", $key) }
    };
}

mod blocks;
pub mod control;
mod fade;
mod files;
mod input;
pub mod map;
pub mod model;
mod pages;
mod parts;
pub mod progress;
pub mod shell;
pub mod start;
mod stats;
pub mod theme;
mod words;
pub mod work;

use gpui::{App, Menu, MenuItem, OsAction};
pub use start::open;

/// Fonts, keys and menus. Once for the whole app.
pub fn prepare(cx: &mut App) {
    let motion = cx.background_executor().spawn(async { bb_platform::less_motion() });
    cx.spawn(async move |cx| {
        let less = motion.await;
        cx.update(|cx| cx.set_reduce_motion(less));
    })
    .detach();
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
