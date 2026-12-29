#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use byebytes_app::{open, prepare, shell::Env};
use gpui::App;

fn main() {
    let env = match Env::here() {
        Ok(env) => env,
        Err(e) => {
            eprintln!("byebytes: {e}");
            std::process::exit(1);
        }
    };
    gpui_platform::application().run(move |cx: &mut App| {
        prepare(cx);
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        let opened = open(env, 1280., 860., cx);
        cx.spawn(async move |cx| {
            let opened = opened.await;
            cx.update(|cx| match opened {
                Ok(_) => cx.activate(true),
                Err(e) => {
                    eprintln!("byebytes: the window could not open: {e}");
                    cx.quit();
                }
            });
        })
        .detach();
    });
}
