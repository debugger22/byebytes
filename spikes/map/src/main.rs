//! Phase 0: 512 glowing blocks in GPUI, with frame times. Draws only; touches no files.
use gpui::{
    App, BorderStyle, Bounds, BoxShadow, Context, Corners, Hsla, Render, Rgba, Window,
    WindowBounds, WindowKind, WindowOptions, canvas, div, linear_color_stop, linear_gradient,
    point, prelude::*, px, quad, rgb, size,
};
use std::{
    cell::RefCell,
    rc::Rc,
    time::{Duration, Instant},
};

const COLS: usize = 32;
const ROWS: usize = 16;
const GOING: usize = 162;

fn mix(a: u32, b: u32, t: f32) -> Hsla {
    let (a, b): (Rgba, Rgba) = (rgb(a), rgb(b));
    let f = |x: f32, y: f32| x + (y - x) * t;
    Rgba {
        r: f(a.r, b.r),
        g: f(a.g, b.g),
        b: f(a.b, b.b),
        a: 1.0,
    }
    .into()
}

struct Map {
    start: Instant,
    last: Option<Instant>,
    frames: Vec<Duration>,
    paint: Rc<RefCell<Vec<Duration>>>,
    seconds: f32,
    glow: bool,
    panel: bool,
}

impl Render for Map {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = Instant::now();
        if let Some(last) = self.last.replace(now) {
            self.frames.push(now - last);
        }
        if !self.panel
            && self.frames.len() == 1
            && let Some(gpu) = window.gpu_specs()
        {
            println!(
                "graphics: {}, software only: {}",
                gpu.device_name, gpu.is_software_emulated
            );
        }
        if self.panel && self.frames.len() == 1 {
            println!(
                "panel: second frame {} ms after the program started",
                self.start.elapsed().as_millis()
            );
            if let Some(click) = std::env::var("SPIKE_CLICKED")
                .ok()
                .and_then(|v| v.parse::<u128>().ok())
            {
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_millis();
                println!("panel: {} ms after the click", now - click);
            }
            cx.quit();
        }
        if self.start.elapsed().as_secs_f32() > self.seconds {
            self.report();
            cx.quit();
        }
        window.request_animation_frame();
        // Blocks leave over three seconds, then the loop starts again.
        let phase = self.start.elapsed().as_secs_f32() % 4.0;
        let (glow, paint_log) = (self.glow, self.paint.clone());
        div()
            .size_full()
            .bg(linear_gradient(
                155.0,
                linear_color_stop(rgb(0x3A1436), 0.0),
                linear_color_stop(rgb(0x17163A), 0.78),
            ))
            .p(px(24.))
            .child(
                canvas(
                    |_, _, _| {},
                    move |area, _, window, _| {
                        let t0 = Instant::now();
                        let step =
                            (area.size.width / COLS as f32).min(area.size.height / ROWS as f32);
                        let side = step - px(4.);
                        for i in 0..COLS * ROWS {
                            let (c, r) = (i / ROWS, i % ROWS);
                            let mut origin = area.origin + point(step * c as f32, step * r as f32);
                            let mut side = side;
                            let going = i < GOING;
                            let t = if going {
                                ((phase - i as f32 * 0.014) / 0.7).clamp(0.0, 1.0)
                            } else {
                                0.0
                            };
                            if t >= 1.0 {
                                continue;
                            }
                            let (a, b): (Hsla, Hsla) = if i < 83 {
                                let f = i as f32 / 83.0;
                                (
                                    mix(0xFF9466, 0xFF3D8F, f),
                                    mix(0xFF7A5C, 0xFF3D8F, (f + 0.25).min(1.0)),
                                )
                            } else if going {
                                let f = (i - 83) as f32 / 79.0;
                                (
                                    mix(0x7B6DFF, 0x24CDF2, f),
                                    mix(0x5B8DFF, 0x24CDF2, (f + 0.25).min(1.0)),
                                )
                            } else {
                                (rgb(0x3B3B6B).into(), rgb(0x3B3B6B).into())
                            };
                            let fade = 1.0 - t;
                            if t > 0.0 {
                                origin = origin + point(px(26.0 * t), px(-46.0 * t * t));
                                side = side * (1.0 - 0.35 * t);
                            }
                            let block = Bounds::new(origin, size(side, side));
                            let radii = Corners::all(px(5.));
                            if going && glow {
                                window.paint_drop_shadows(
                                    block,
                                    radii,
                                    &[BoxShadow {
                                        color: a.opacity(0.45 * fade),
                                        offset: point(px(0.), px(0.)),
                                        blur_radius: px(12.),
                                        spread_radius: px(0.),
                                        inset: false,
                                    }],
                                );
                            }
                            window.paint_quad(quad(
                                block,
                                radii,
                                linear_gradient(
                                    135.0,
                                    linear_color_stop(a.opacity(fade), 0.0),
                                    linear_color_stop(b.opacity(fade), 1.0),
                                ),
                                px(0.),
                                gpui::transparent_black(),
                                BorderStyle::default(),
                            ));
                        }
                        paint_log.borrow_mut().push(t0.elapsed());
                    },
                )
                .size_full(),
            )
    }
}

impl Map {
    fn report(&self) {
        let ms = |mut v: Vec<Duration>| {
            v.sort();
            let at = |p: f32| v[((v.len() - 1) as f32 * p) as usize].as_secs_f64() * 1000.0;
            format!(
                "middle {:.2}, 95th {:.2}, 99th {:.2}, worst {:.2} ms",
                at(0.5),
                at(0.95),
                at(0.99),
                at(1.0)
            )
        };
        // The first half second is start-up.
        let frames: Vec<_> = self.frames.iter().copied().skip(30).collect();
        if frames.len() < 10 {
            println!("too few frames: {}", self.frames.len());
            return;
        }
        let total: Duration = frames.iter().sum();
        let slow = frames
            .iter()
            .filter(|f| f.as_secs_f64() > 1.0 / 58.0)
            .count();
        println!(
            "glow {}: {:.1} frames a second over {:.1} s",
            self.glow,
            frames.len() as f64 / total.as_secs_f64(),
            total.as_secs_f64()
        );
        println!("  time between frames: {}", ms(frames.clone()));
        println!("  slower than 60 a second: {slow} of {}", frames.len());
        println!("  drawing 512 blocks:  {}", ms(self.paint.borrow().clone()));
    }
}

fn main() {
    let start = Instant::now();
    let panel = std::env::var("SPIKE_MODE").is_ok_and(|m| m == "panel");
    let glow = std::env::var("SPIKE_GLOW").map_or(true, |g| g != "0");
    let seconds = std::env::var("SPIKE_SECONDS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(8.0);
    gpui_platform::application().run(move |cx: &mut App| {
        let (w, h) = if panel { (380., 520.) } else { (1240., 680.) };
        let bounds = Bounds::centered(None, size(px(w), px(h)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                kind: WindowKind::PopUp,
                focus: false,
                // GPUI limits unfocused windows to 30 frames a second. Off here, to see what it can do.
                inactive_frame_interval: None,
                ..Default::default()
            },
            move |_, cx| {
                cx.new(|_| Map {
                    start,
                    last: None,
                    frames: vec![],
                    paint: Default::default(),
                    seconds,
                    glow,
                    panel,
                })
            },
        )
        .detach_and_log_err(cx);
    });
}
