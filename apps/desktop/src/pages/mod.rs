//! One file for each page.

mod clean;
mod inside;
mod keep;
mod news;
mod palette;
mod panel;
mod rules;
mod schedule;
mod stats;
mod worktrees;

pub use palette::shortcut;

use crate::{control::Follow, theme::Theme};
use gpui::{App, Div, FontWeight, Role, SharedString, Stateful, div, prelude::*, px};

/// A page that scrolls when the window is small.
fn page(id: &'static str, cx: &App) -> Stateful<Div> {
    div().id(id).size_full().overflow_y_scroll().track_scroll(&cx.global::<Follow>().scroll).px(px(28.)).pt(px(28.)).pb(px(32.))
}

fn quiet(text: impl Into<SharedString>, t: &Theme) -> Div {
    div().text_color(t.ink2).child(text.into())
}

fn strong(text: impl Into<SharedString>) -> Div {
    div().font_weight(FontWeight::BOLD).child(text.into())
}

/// A heading the size of the text, for the parts of a section.
fn small_heading(text: &'static str) -> Stateful<Div> {
    strong(text).id(text).role(Role::Heading).aria_level(3).aria_label(text)
}

/// One line of a list, with a hairline above it.
fn line(t: &Theme) -> Div {
    div().flex().items_center().w_full().border_t_1().border_color(t.line)
}
