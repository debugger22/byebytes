//! Go anywhere by typing. It also shows every shortcut. Nothing here removes anything: that always
//! takes the big button.

use crate::{
    control::control,
    fade,
    model::Bundle,
    parts::say,
    shell::{Entry, Page, Shell, on},
    theme::SMALL,
    words::size,
};
use bb_engine::bb_store::Shade;
use gpui::{AnyElement, Context, IntoElement, KeyDownEvent, MouseButton, Role, SharedString, Window, div, point, prelude::*, px};
use std::rc::Rc;

/// More than this do not fit, and say that more should be typed.
const MOST: usize = 9;

type Act = Rc<dyn Fn(&mut Shell, &mut Window, &mut Context<Shell>)>;

#[derive(Clone)]
pub struct Command {
    pub name: String,
    pub note: String,
    act: Act,
}

fn command(name: impl Into<String>, note: impl Into<String>, act: impl Fn(&mut Shell, &mut Window, &mut Context<Shell>) + 'static) -> Command {
    Command { name: name.into(), note: note.into(), act: Rc::new(act) }
}

/// `⌘F` on a Mac, `Ctrl F` elsewhere.
pub fn shortcut(key: &str) -> String {
    if cfg!(target_os = "macos") { format!("⌘{key}") } else { format!("Ctrl {key}") }
}

/// How well a name fits what was typed: the start of it, the start of a word, or anywhere.
fn fits(name: &str, typed: &str) -> Option<u8> {
    let (name, typed) = (name.to_lowercase(), typed.trim().to_lowercase());
    let word = || name.split(|c: char| !c.is_alphanumeric()).any(|w| w.starts_with(&typed));
    match () {
        () if name.starts_with(&typed) => Some(0),
        () if word() => Some(1),
        () if typed.split_whitespace().all(|part| name.contains(part)) => Some(2),
        () => None,
    }
}

impl Shell {
    fn commands(&self) -> Vec<Command> {
        let mut all: Vec<Command> = vec![];
        for (i, (page, name)) in Page::ALL.into_iter().enumerate() {
            all.push(command(name, shortcut(&(i + 1).to_string()), move |s, _, cx| s.go(page, cx)));
        }
        all.push(command("Find a folder or project", shortcut("F"), |s, window, cx| s.find_folder(window, cx)));
        all.push(command("Look inside, by project", "", |s, window, cx| {
            s.inside_by(true, cx);
            window.focus(&s.list.focus, cx);
        }));
        if self.looking.is_some() {
            all.push(command("Stop looking", String::new(), |s, _, cx| s.stop_look(cx)));
        } else if !self.is_busy() {
            all.push(command("Look again", shortcut("R"), |s, _, cx| s.look(cx)));
        }
        for (shade, name) in [(Shade::Dark, "Dark colours"), (Shade::Light, "Light colours"), (Shade::Computer, "Same colours as the computer")] {
            if self.known.settings.shade != shade {
                all.push(command(name, "", move |s, window, cx| s.choose_shade(shade, window, cx)));
            }
        }
        all.push(command("Export the history as CSV", "", |s, _, cx| s.export(cx)));
        all.push(command("Show history.db", "", |s, _, cx| cx.reveal_path(&s.env.file())));
        for bundle in self.list.bundles.iter().filter(|b| b.project.is_some()) {
            let (Bundle { name, rows, .. }, wanted) = (bundle, bundle.project.clone());
            all.push(command(name.clone(), size(self.model.sum_of(rows).left()), move |s, window, cx| {
                s.inside_by(true, cx);
                let at = s.list.bundles.iter().position(|b| b.project == wanted).map(Entry::Project);
                s.open_at(at, window, cx);
            }));
        }
        for (i, kind) in self.model.kinds.iter().enumerate() {
            all.push(command(kind.name.clone(), size(kind.sum.left()), move |s, window, cx| s.look_inside(i, None, window, cx)));
        }
        all
    }

    pub fn command_names(&self) -> Vec<String> {
        self.commands().into_iter().map(|c| c.name).collect()
    }

    /// What fits, the best first.
    fn found(&self, cx: &Context<Self>) -> Vec<Command> {
        let typed = self.command.read(cx).text().to_owned();
        let mut all: Vec<(u8, Command)> = self.commands().into_iter().filter_map(|c| Some((fits(&c.name, &typed)?, c))).collect();
        all.sort_by_key(|c| c.0);
        all.into_iter().map(|c| c.1).collect()
    }

    pub fn open_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_panel || self.palette.is_some() {
            return;
        }
        self.before = window.focused(cx);
        self.palette = Some(0);
        self.command.update(cx, |input, cx| input.set("", cx));
        window.focus(&gpui::Focusable::focus_handle(&self.command, cx), cx);
        cx.notify();
    }

    /// Whether it was open.
    pub fn close_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let was_open = self.palette.take().is_some();
        if let Some(before) = self.before.take().filter(|_| was_open) {
            window.focus(&before, cx);
        }
        cx.notify();
        was_open
    }

    /// One line down or up, and around at the ends.
    pub fn next_command(&mut self, down: bool, cx: &mut Context<Self>) {
        let count = self.found(cx).len().clamp(1, MOST);
        self.palette = self.palette.map(|at| if down { (at + 1) % count } else { (at + count - 1) % count });
        cx.notify();
    }

    pub fn run_command(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(command) = self.found(cx).get(at).cloned() {
            self.close_palette(window, cx);
            (command.act)(self, window, cx);
        }
    }

    pub fn palette_box(&self, at: usize, cx: &Context<Self>) -> AnyElement {
        let t = &self.theme;
        let found = self.found(cx);
        let (count, more) = (found.len().min(MOST), found.len().saturating_sub(MOST));
        let rows = found.into_iter().take(MOST).enumerate().map(|(i, one)| {
            let label = if one.note.is_empty() { one.name.clone() } else { format!("{}, {}", one.name, one.note) };
            control(("command", i), Role::ListBoxOption, label, t)
                .tab_stop(false)
                .aria_selected(i == at)
                .flex()
                .items_center()
                .gap(px(16.))
                .h(px(36.))
                .px(px(12.))
                .rounded(px(8.))
                .cursor_pointer()
                .map(|d| if i == at { d.bg(t.chosen).text_color(t.on_chosen) } else { d.child(fade::hover(t.hover, 8.)) })
                .on_click(on(cx, move |this, window, cx| this.run_command(i, window, cx)))
                .child(div().flex_1().min_w_0().truncate().child(SharedString::from(one.name)))
                .child(div().flex_none().text_size(px(SMALL)).when(i != at, |d| d.text_color(t.ink2)).child(SharedString::from(one.note)))
        });
        let last = match (count, more) {
            (0, _) => Some("Nothing is called that. Try the name of a page, a project or a tool.".to_owned()),
            (_, 0) => None,
            _ => Some(format!("{more} more. Type to narrow it down.")),
        };
        let shadow = gpui::BoxShadow {
            color: gpui::black().opacity(if t.dark { 0.5 } else { 0.14 }),
            offset: point(px(0.), px(12.)),
            blur_radius: px(36.),
            spread_radius: px(0.),
            inset: false,
        };
        div()
            .id("palette-back")
            .absolute()
            .inset_0()
            .occlude()
            .bg(gpui::black().opacity(if t.dark { 0.45 } else { 0.18 }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    this.close_palette(window, cx);
                }),
            )
            .flex()
            .flex_col()
            .items_center()
            .pt(px(96.))
            .px(px(28.))
            .child(
                div()
                    .id("palette")
                    .role(Role::Dialog)
                    .aria_label("Go to")
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                        if let key @ ("down" | "up") = event.keystroke.key.as_str() {
                            this.next_command(key == "down", cx);
                            cx.stop_propagation();
                        }
                    }))
                    .w_full()
                    .max_w(px(560.))
                    .p(px(10.))
                    .rounded(px(16.))
                    .bg(t.solid)
                    .border_1()
                    .border_color(t.line)
                    .shadow(vec![shadow])
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(self.command.clone())
                    .child(div().id("commands").role(Role::ListBox).aria_label("Places to go").flex().flex_col().children(rows))
                    .children(last.map(|text| say("rest", text).px(px(12.)).pb(px(4.)).text_size(px(SMALL)).text_color(t.ink2))),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::fits;

    #[test]
    fn the_best_name_comes_first() {
        assert_eq!(
            [fits("Stats", "st"), fits("Gradle downloads", "down"), fits("storefront", "front"), fits("Keep", "xyz")],
            [Some(0), Some(1), Some(2), None]
        );
        assert_eq!(fits("Anything", ""), Some(0));
        assert_eq!(fits("Rust target folders", "rust fold"), Some(2));
    }
}
