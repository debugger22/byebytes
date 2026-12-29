//! How long the window takes to open, and to draw while the map changes and a long list scrolls. It opens a real window
//! for a moment.
//!
//!     cargo run --release -p byebytes-app --example speed -- 100000
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

#[path = "../tests/common/mod.rs"]
mod common;

use byebytes_app::{open, prepare, shell::Shell};
use gpui::{App, AppContext, Window, point, px};
use std::{
    fs,
    time::{Duration, Instant},
};

const FRAMES: usize = 240;

fn main() {
    let rows: usize = std::env::args().nth(1).and_then(|n| n.parse().ok()).unwrap_or(0);
    let temp = tempfile::tempdir().unwrap();
    let env = common::made_up_computer(temp.path(), true);
    if rows > 0 {
        let mut report = common::report(&env.home, &env.rules);
        let one = report.items.first().unwrap().clone();
        for i in 0..rows {
            let path = env.home.join(format!("many/{}/p{i}/target", i % 100));
            fs::create_dir_all(&path).unwrap();
            report.items.push(bb_scan::Item { path, ..one.clone() });
        }
        fs::write(env.data.join("report.json"), serde_json::to_vec(&report).unwrap()).unwrap();
    }
    let start = Instant::now();
    gpui_platform::application().run(move |cx: &mut App| {
        prepare(cx);
        let opened = open(env, 1280., 900., cx);
        cx.spawn(async move |cx| {
            let window = opened.await.unwrap();
            // Until the last scan is on the screen. This does not wait for the system to ask for a frame,
            // because a window behind others is never asked.
            while !cx.update_window(window.into(), |_, window, cx| draw_first(start, window, cx)).unwrap() {
                cx.background_executor().timer(Duration::from_millis(1)).await;
            }
            cx.update_window(window.into(), |_, window, cx| draw_more(window, cx)).unwrap();
        })
        .detach();
    });
}

fn draw_first(start: Instant, window: &mut Window, cx: &mut App) -> bool {
    let rows = window.root::<Shell>().flatten().unwrap().read(cx).model.rows.len();
    if rows > 0 {
        window.draw(cx).clear(cx);
        println!("open with {rows} rows: {} ms", start.elapsed().as_millis());
    }
    rows > 0
}

fn draw_more(window: &mut Window, cx: &mut App) {
    let shell = window.root::<Shell>().flatten().unwrap();
    measure("map", window, cx, |frame, cx| {
        shell.update(cx, |s, cx| {
            s.point_at(Some(frame % s.map.tiles.len()), cx);
            cx.notify();
        });
    });
    shell.update(cx, |s, cx| s.look_inside(0, None, window, cx));
    window.draw(cx).clear(cx);
    measure("list", window, cx, |frame, cx| {
        shell.update(cx, |s, cx| {
            s.list.scroll.0.borrow().base_handle.set_offset(point(px(0.), px(-(frame as f32) * 700.)));
            cx.notify();
        });
    });
    cx.quit();
}

/// Only the work of drawing. The system decides how often a window in the background is shown.
fn measure(what: &str, window: &mut Window, cx: &mut App, change: impl Fn(usize, &mut App)) {
    let mut times = vec![];
    for frame in 0..FRAMES {
        change(frame, cx);
        let start = Instant::now();
        window.draw(cx).clear(cx);
        times.push(start.elapsed());
    }
    times.sort();
    println!("{what}: middle {:?}, 1 in 100 over {:?}, longest {:?}", times[FRAMES / 2], times[FRAMES * 99 / 100], times[FRAMES - 1]);
}
