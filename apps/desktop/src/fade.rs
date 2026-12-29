//! Hover the way the web does it: a colour fades in and out instead of switching, and can turn around
//! halfway. A pointer that only passes through leaves next to nothing behind.

use gpui::{Hitbox, HitboxBehavior, Hsla, IntoElement, MouseMoveEvent, Styled, Window, canvas, fill, px};
use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};

/// How long the pointer has to stay on something before anything else on the page answers to it.
pub const REST: Duration = Duration::from_millis(100);
/// After three times this many seconds a change is as good as done.
const PACE: f32 = 0.05;

/// The time since the last frame, while something fades. The first frame of a change takes none.
#[derive(Clone, Copy, Default)]
pub struct Clock(Option<Instant>);

impl Clock {
    pub fn passed(&self) -> f32 {
        self.0.map_or(0., |t| t.elapsed().as_secs_f32())
    }

    pub fn go_on(&mut self, is_fading: bool) {
        self.0 = is_fading.then(Instant::now);
    }
}

/// Where something is after some seconds on its way to a new value.
pub fn toward(now: f32, to: f32, seconds: f32) -> f32 {
    let next = to + (now - to) * (-seconds / PACE).exp();
    if (next - to).abs() < 0.01 { to } else { next }
}

/// The first child of something: colours it while the pointer is on it.
pub fn hover(color: Hsla, radius: f32) -> impl IntoElement {
    light(color, radius, |hitbox, window| hitbox.is_hovered(window))
}

/// The first child of something: colours it while this is so.
pub fn chosen(is_so: bool, color: Hsla, radius: f32) -> impl IntoElement {
    light(color, radius, move |_, _| is_so)
}

fn light(color: Hsla, radius: f32, is_lit: impl Fn(&Hitbox, &Window) -> bool + 'static) -> impl IntoElement {
    canvas(
        |area, window, _| window.insert_hitbox(area, HitboxBehavior::Normal),
        move |area, hitbox, window, cx| {
            let state = window.use_keyed_state("light", cx, |_, _| Rc::new(Cell::new((None::<f32>, Clock::default())))).read(cx).clone();
            let lit = is_lit(&hitbox, window);
            let to = if lit { 1. } else { 0. };
            let (before, mut clock) = state.get();
            // What is there from the start does not fade in.
            let now = if cx.reduce_motion() { to } else { toward(before.unwrap_or(to), to, clock.passed()) };
            clock.go_on(now != to);
            state.set((Some(now), clock));
            if now > 0. {
                window.paint_quad(fill(area, color.opacity(now)).corner_radii(px(radius)));
            }
            if now != to {
                window.request_animation_frame();
            }
            let view = window.current_view();
            window.on_mouse_event(move |_: &MouseMoveEvent, phase, window, cx| {
                if phase.capture() && is_lit(&hitbox, window) != lit {
                    cx.notify(view);
                }
            });
        },
    )
    .absolute()
    .inset_0()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_quick_pass_hardly_shows() {
        // Two frames on it, then off again.
        let seen = toward(toward(0., 1., 0.), 1., 0.016);
        assert!(seen < 0.3, "{seen}");
        assert!(toward(seen, 0., 0.016) < seen);
        // It arrives, in steps of any size.
        assert_eq!(toward(0., 1., 0.25), 1.);
        let steps = (0..16).fold(0., |now, _| toward(now, 1., 0.016));
        assert_eq!(steps, 1.);
        let (one, two) = (toward(0., 1., 0.04), toward(toward(0., 1., 0.02), 1., 0.02));
        assert!((one - two).abs() < 0.001);
    }
}
