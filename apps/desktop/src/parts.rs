//! The few controls every screen is made of. Each one can be reached with Tab, used with Space or
//! Enter, and read by a screen reader.

use crate::{
    control::{Control, control},
    theme::{CODE, HEADING, LEAD, MONO, SMALL, Theme, glow},
};
use gpui::{
    AnyElement, App, ClickEvent, ElementId, FontWeight, Hsla, IntoElement, Role, SharedString, Stateful, TextRun, Toggled, Window, canvas, div, point,
    prelude::*, px,
};

pub type Click = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Look {
    /// The one big thing to do on a screen.
    Main,
    Plain,
    /// Filled with the text colour.
    Solid,
    Small,
}

pub fn button(id: impl Into<ElementId>, label: impl Into<SharedString>, look: Look, on: bool, t: &Theme, click: Click) -> Control {
    let label = label.into();
    let (hover, dark) = (t.hover, t.dark);
    let base = control(id, Role::Button, label.clone(), t).flex().flex_none().items_center().justify_center().font_weight(FontWeight::SEMIBOLD);
    let base = match look {
        Look::Main => {
            let base = base.h(px(48.)).px(px(24.)).rounded(px(12.)).text_size(px(LEAD)).font_weight(FontWeight::BOLD);
            if on { base.bg(t.main_button()).text_color(t.on_button).shadow(glow(t.button_shadow, 14., 4.)) } else { base.bg(t.hover) }
        }
        Look::Plain => base.h(px(40.)).px(px(16.)).rounded(px(12.)).border_1().border_color(t.free).hover(move |s| s.bg(hover)),
        Look::Solid => {
            let base = base.h(px(40.)).px(px(22.)).rounded(px(12.));
            if on { base.bg(t.ink).text_color(t.bg) } else { base.bg(t.hover) }
        }
        Look::Small => base.h(px(30.)).px(px(12.)).rounded(px(8.)).border_1().border_color(t.free).text_size(px(SMALL)).hover(move |s| s.bg(hover)),
    };
    let base = if on {
        base.cursor_pointer().on_click(click).active(move |s| s.opacity(if dark { 0.8 } else { 0.7 }))
    } else {
        base.tab_stop(false).text_color(t.ink2)
    };
    base.child(label)
}

/// A link inside or under text.
pub fn link(id: impl Into<ElementId>, label: impl Into<SharedString>, t: &Theme, click: Click) -> Control {
    let label = label.into();
    control(id, Role::Link, label.clone(), t)
        .flex_none()
        .rounded(px(4.))
        .text_color(t.link)
        .font_weight(FontWeight::SEMIBOLD)
        .underline()
        .cursor_pointer()
        .on_click(click)
        .child(label)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tick {
    On,
    Some,
    Off,
    /// It cannot be ticked.
    Fixed,
}

/// Just the box. The caller makes it a control.
pub fn tick_box(state: Tick, color: Hsla, t: &Theme) -> impl IntoElement {
    let on = matches!(state, Tick::On | Tick::Some);
    let mark = if t.dark { t.on_button } else { gpui::white() };
    div()
        .flex_none()
        .size(px(16.))
        .rounded(px(3.))
        .when(on, |d| d.bg(color))
        .when(!on, |d| d.border_1().border_color(if state == Tick::Fixed { t.ink2.opacity(0.35) } else { color }))
        .child(
            canvas(
                |_, _, _| {},
                move |area, _, window, _| {
                    let at = |x: f32, y: f32| area.origin + point(px(x), px(y));
                    let mut line = gpui::PathBuilder::stroke(px(2.2));
                    match state {
                        Tick::On => {
                            line.move_to(at(3.6, 8.4));
                            line.line_to(at(6.7, 11.4));
                            line.line_to(at(12.4, 4.8));
                        }
                        Tick::Some => {
                            line.move_to(at(4., 8.));
                            line.line_to(at(12., 8.));
                        }
                        Tick::Off | Tick::Fixed => return,
                    }
                    if let Ok(path) = line.build() {
                        window.paint_path(path, mark);
                    }
                },
            )
            .size_full(),
        )
}

pub fn check(id: impl Into<ElementId>, label: impl Into<SharedString>, state: Tick, color: Hsla, t: &Theme, click: Click) -> Control {
    let toggled = match state {
        Tick::On => Toggled::True,
        Tick::Some => Toggled::Mixed,
        Tick::Off | Tick::Fixed => Toggled::False,
    };
    let base = control(id, Role::CheckBox, label, t).aria_toggled(toggled).flex_none().rounded(px(4.));
    let base = if state == Tick::Fixed { base.tab_stop(false) } else { base.cursor_pointer().on_click(click) };
    base.child(tick_box(state, color, t))
}

/// A few choices side by side, of which one is on.
pub fn segments<T: Copy + PartialEq + 'static>(
    id: &'static str,
    label: &str,
    choices: &[(T, &str)],
    now: T,
    t: &Theme,
    pick: impl Fn(T, &mut Window, &mut App) + Clone + 'static,
) -> AnyElement {
    let count = choices.len();
    div()
        .id(SharedString::from(format!("{id} {label}")))
        .role(Role::RadioGroup)
        .aria_label(SharedString::from(label.to_owned()))
        .flex()
        .flex_none()
        .gap(px(2.))
        .p(px(2.))
        .rounded(px(10.))
        .border_1()
        .border_color(t.free)
        .children(choices.iter().enumerate().map(|(i, (value, name))| {
            let (value, on, hover, pick) = (*value, *value == now, t.hover, pick.clone());
            control(("choice", i), Role::RadioButton, SharedString::from((*name).to_owned()), t)
                .aria_toggled(if on { Toggled::True } else { Toggled::False })
                .aria_position_in_set(i + 1)
                .aria_size_of_set(count)
                .h(px(28.))
                .px(px(11.))
                .flex()
                .items_center()
                .rounded(px(7.))
                .text_size(px(SMALL))
                .font_weight(FontWeight::SEMIBOLD)
                .cursor_pointer()
                .map(|d| if on { d.bg(t.chosen).text_color(t.on_chosen) } else { d.text_color(t.ink2).hover(move |s| s.bg(hover)) })
                .on_click(move |_, window, cx| pick(value, window, cx))
                .child(SharedString::from((*name).to_owned()))
        }))
        .into_any_element()
}

pub fn swatch(group: usize, t: &Theme) -> impl IntoElement {
    div().flex_none().size(px(16.)).rounded(px(4.)).bg(t.swatch(group))
}

/// Large text, set tighter than the font's own spacing. The library cannot do that by itself, so
/// each letter is placed by hand.
pub fn headline(id: impl Into<ElementId>, lines: &[String], size: f32, t: &Theme) -> AnyElement {
    let color = t.ink;
    let all = lines.join(" ");
    let height = px((size * 1.02).round());
    div()
        .id(id)
        .role(Role::Heading)
        .aria_level(1)
        .aria_label(SharedString::from(all))
        .flex()
        .flex_col()
        .w_full()
        .children(lines.iter().map(|line| {
            let text = line.clone();
            canvas(
                |_, _, _| {},
                move |area, (), window, cx| {
                    // Letters are placed one by one, so two of them may not be joined into one.
                    let features = gpui::FontFeatures(std::sync::Arc::new(vec![("liga".into(), 0)]));
                    let font = gpui::Font { weight: FontWeight::SEMIBOLD, features, ..gpui::font(crate::theme::UI) };
                    let run = |len| TextRun { len, font: font.clone(), color, background_color: None, underline: None, strikethrough: None };
                    let whole = window.text_system().shape_line(text.clone().into(), px(size), &[run(text.len())], None);
                    for (n, (at, letter)) in text.char_indices().enumerate() {
                        let letter = letter.to_string();
                        let shaped = window.text_system().shape_line(letter.clone().into(), px(size), &[run(letter.len())], None);
                        let x = whole.x_for_index(at) - px(size * 0.035 * n as f32);
                        let _ = shaped.paint(area.origin + point(x, px(0.)), height, gpui::TextAlign::Left, None, window, cx);
                    }
                },
            )
            .w_full()
            .h(height)
        }))
        .into_any_element()
}

pub fn heading(id: impl Into<ElementId>, text: impl Into<SharedString>) -> Stateful<gpui::Div> {
    let text = text.into();
    div()
        .id(id)
        .role(Role::Heading)
        .aria_level(2)
        .aria_label(text.clone())
        .text_size(px(HEADING))
        .line_height(px(30.))
        .font_weight(FontWeight::SEMIBOLD)
        .child(text)
}

/// A paragraph a screen reader can find.
pub fn say(id: impl Into<ElementId>, text: impl Into<SharedString>) -> Stateful<gpui::Div> {
    let text = text.into();
    div().id(id).role(Role::Label).aria_label(text.clone()).child(text)
}

pub fn mono(text: impl Into<SharedString>) -> gpui::Div {
    div().font_family(MONO).text_size(px(CODE)).child(text.into())
}

/// A path on one line. Without enough room it loses its middle, because both ends say the most.
pub fn path(text: impl Into<SharedString>) -> gpui::Div {
    mono(text).min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis_middle()
}

/// Like `say`, with everything between backticks in the code font.
pub fn say_code(id: impl Into<ElementId>, text: &str, color: Hsla) -> Stateful<gpui::Div> {
    let mut runs = vec![];
    let mut run = |family: &'static str, len| {
        if len > 0 {
            runs.push(TextRun { len, font: gpui::font(family), color, background_color: None, underline: None, strikethrough: None });
        }
    };
    for (i, part) in text.split('`').enumerate() {
        if i % 2 == 0 {
            run(crate::theme::UI, part.len());
            continue;
        }
        // A space as wide as a letter tears the words of a command apart.
        for word in part.split_inclusive(' ') {
            let letters = word.trim_end_matches(' ').len();
            run(MONO, letters);
            run(crate::theme::UI, word.len() - letters);
        }
    }
    let plain = SharedString::from(text.replace('`', ""));
    div().id(id).role(Role::Label).aria_label(plain.clone()).child(gpui::StyledText::new(plain).with_runs(runs))
}
