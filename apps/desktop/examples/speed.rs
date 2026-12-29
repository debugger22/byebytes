//! How long the window takes to open, and to draw while a long list scrolls. It opens a real window
//! for a moment.
//!
//!     cargo run --release -p byebytes-app --example speed -- 100000
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

#[path = "../tests/common/mod.rs"]
mod common;

use byebytes_app::{open, prepare, shell::Shell};
use gpui::{App, Entity, Window, point, px};
use std::{fs, time::Instant};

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
            window.update(cx, |_, window, cx| wait(start, cx.entity(), window)).unwrap();
        })
        .detach();
    });
}

/// Until the first frame that shows the last scan.
fn wait(start: Instant, shell: Entity<Shell>, window: &mut Window) {
    window.refresh();
    window.on_next_frame(move |window, cx| {
        if shell.read(cx).model.rows.is_empty() {
            return wait(start, shell, window);
        }
        println!("open with {} rows: {} ms", shell.read(cx).model.rows.len(), start.elapsed().as_millis());
        shell.update(cx, |s, cx| s.look_inside(0, None, window, cx));
        window.draw(cx).clear(cx);
        scroll(&shell, window, cx);
    });
}

/// Only the work of drawing. The system decides how often a window in the background is shown.
fn scroll(shell: &Entity<Shell>, window: &mut Window, cx: &mut App) {
    let mut times = vec![];
    for frame in 0..FRAMES {
        shell.update(cx, |s, cx| {
            s.list.scroll.0.borrow().base_handle.set_offset(point(px(0.), px(-(frame as f32) * 700.)));
            cx.notify();
        });
        let start = Instant::now();
        window.draw(cx).clear(cx);
        times.push(start.elapsed());
    }
    times.sort();
    println!("drawing: middle {:?}, 1 in 100 over {:?}, longest {:?}", times[FRAMES / 2], times[FRAMES * 99 / 100], times[FRAMES - 1]);
    cx.quit();
}
