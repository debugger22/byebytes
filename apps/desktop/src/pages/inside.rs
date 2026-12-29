//! Look inside: every folder on the list, what is in it, and why it is there.

use super::{line, quiet, small_heading, strong};
use crate::{
    blocks::Blocks,
    control::{Follow, control},
    fade,
    map::group_number,
    model::{Bundle, Fate, Kind, Row, Sum},
    parts::{Look, Tick, button, heading, headline, mono, path, say, say_code, segments, tick_box},
    shell::{Entry, Scope, Shell, on},
    theme::{HEADING, LEAD, SMALL, TITLE, mix},
    words::{ago, count, exact, many, short, size},
};
use bb_engine::bb_store::{Keep, Until, now};
use bb_rules::Group;
use gpui::{
    AnyElement, ClickEvent, Context, FontWeight, IntoElement, KeyDownEvent, MouseButton, Role, SharedString, Toggled, Window, canvas, div, prelude::*, px,
    uniform_list,
};
use std::path::Path;

const ROW: f32 = 38.;
/// The columns on the right, the same for groups and folders.
const WHEN: f32 = 104.;
const SIZE: f32 = 70.;
/// How many blocks a folder is drawn with, at most.
const BLOCKS: u64 = 160;

fn tick_of(sum: &Sum) -> Tick {
    let free = sum.all_count - sum.kept_count;
    match () {
        () if free == 0 => Tick::Fixed,
        () if sum.going_count == 0 => Tick::Off,
        () if sum.going_count == free => Tick::On,
        () => Tick::Some,
    }
}

fn places(sum: &Sum) -> String {
    let free = sum.all_count - sum.kept_count;
    match () {
        () if free == 0 => "Kept".into(),
        () if sum.going_count == 0 || sum.going_count == free => many(sum.all_count, "place"),
        () => format!("{} of {}", count(sum.going_count), many(sum.all_count, "place")),
    }
}

impl Shell {
    pub fn inside_page(&self, window: &Window, cx: &Context<Self>) -> impl IntoElement {
        let t = &self.theme;
        let sum = &self.model.sum;
        let title = format!("{} in {}", size(sum.going), many(sum.going_count, "place"));
        let top = div()
            .flex()
            .items_end()
            .justify_between()
            .gap(px(32.))
            .child(div().flex_1().min_w_0().flex().flex_col().gap(px(8.)).child(headline("title", &[title], TITLE, t)).child(
                say("sub", "Untick a folder to skip it this time. Keep it, and Byebytes never touches it again.").text_size(px(LEAD)).text_color(t.ink2),
            ))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .gap(px(10.))
                    .child(
                        button("back", "Back to the map", Look::Plain, true, t, {
                            on(cx, |this, _, cx| {
                                this.inside = false;
                                cx.notify();
                            })
                        })
                        .h(px(48.)),
                    )
                    .child(self.clean_button(cx)),
            );
        let tools = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .child(div().flex_1().min_w_0().child(self.find.clone()))
            .child(segments("group", "Together by", &[(false, "Kind"), (true, "Project")], self.list.by_project, t, {
                let this = cx.entity().downgrade();
                move |by_project, _, cx| {
                    let _ = this.update(cx, |this, cx| this.group_by(by_project, cx));
                }
            }))
            .child(segments("sort", "Order", &[(false, "Largest"), (true, "Oldest")], self.list.by_age, t, {
                let this = cx.entity().downgrade();
                move |by_age, _, cx| {
                    let _ = this.update(cx, |this, cx| {
                        this.list.by_age = by_age;
                        this.list_again(cx);
                    });
                }
            }));
        let left = div().flex_1().min_w_0().h_full().flex().flex_col().gap(px(12.)).child(tools).child(self.long_list(window, cx));
        let right = div()
            .id("facts")
            .flex_none()
            .w(gpui::relative(0.40))
            .h_full()
            .overflow_y_scroll()
            .track_scroll(&cx.global::<Follow>().scroll)
            .pb(px(28.))
            .children(self.in_view(cx));
        div()
            .size_full()
            .max_w(px(1500.))
            .mx_auto()
            .px(px(28.))
            .pt(px(26.))
            .flex()
            .flex_col()
            .gap(px(22.))
            .child(top)
            .child(div().flex().flex_1().min_h_0().gap(px(40.)).child(left).child(right))
    }

    /// Everything about the line of the list that someone is on.
    fn in_view(&self, cx: &Context<Self>) -> Option<AnyElement> {
        if let Some(project) = &self.sleepy {
            return Some(self.sleep_box(project, cx).into_any_element());
        }
        Some(match self.list.entries.get(self.list.at)? {
            Entry::Row(r) => self.folder(self.model.rows.get(*r)?, cx).into_any_element(),
            Entry::Kind(k) => self.whole_kind(self.model.kinds.get(*k)?, &self.found_in(self.list.at)).into_any_element(),
            Entry::Project(p) => self.whole_project(self.list.bundles.get(*p)?, &self.found_in(self.list.at), cx).into_any_element(),
        })
    }

    /// The rows of a group. While someone searches, only those that match.
    fn found_in(&self, group: usize) -> Vec<usize> {
        let is_row = |e: &&Entry| matches!(e, Entry::Row(_));
        let below: Vec<usize> =
            self.list.entries.iter().skip(group + 1).take_while(is_row).filter_map(|e| if let Entry::Row(r) = e { Some(*r) } else { None }).collect();
        match self.list.entries.get(group) {
            _ if !below.is_empty() => below,
            Some(Entry::Kind(k)) => self.model.kinds.get(*k).map(|k| k.rows.clone().collect()).unwrap_or_default(),
            Some(Entry::Project(p)) => self.list.bundles.get(*p).map(|b| b.rows.clone()).unwrap_or_default(),
            _ => vec![],
        }
    }

    fn long_list(&self, window: &Window, cx: &Context<Self>) -> AnyElement {
        let t = &self.theme;
        let total = self.list.entries.len();
        if total == 0 {
            let words = if self.model.rows.is_empty() { "Nothing to remove was found." } else { "Nothing on the list matches that. Try part of a path." };
            return say("none", words).text_color(t.ink2).into_any_element();
        }
        let ink = t.ink;
        div()
            .id("list")
            .role(Role::Tree)
            .aria_label("Folders. Space ticks, the arrow keys move and open.")
            .track_focus(&self.list.focus)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                if !event.keystroke.modifiers.modified() && this.list_key(&event.keystroke.key, cx) {
                    cx.stop_propagation();
                }
            }))
            .relative()
            .flex_1()
            .min_h_0()
            .child(
                uniform_list(
                    "entries",
                    total,
                    cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                        range.filter_map(|at| this.list.entries.get(at).map(|e| (at, *e))).map(|(at, entry)| this.entry(at, entry, cx)).collect::<Vec<_>>()
                    }),
                )
                .track_scroll(&self.list.scroll)
                .size_full(),
            )
            .when(self.list.focus.is_focused(window) && window.last_input_was_keyboard(), |d| {
                d.child(div().absolute().inset(px(-4.)).rounded(px(11.)).border_2().border_color(ink.opacity(0.5)))
            })
            .into_any_element()
    }

    fn entry(&self, at: usize, entry: Entry, cx: &Context<Self>) -> AnyElement {
        let t = &self.theme;
        let now_here = self.list.at == at;
        let base = div()
            .id(("entry", at))
            .role(Role::TreeItem)
            .aria_selected(now_here)
            .aria_position_in_set(at + 1)
            .aria_size_of_set(self.list.entries.len())
            .when(now_here && self.inside, |d| d.aria_active_descendant().bg(t.selected).rounded(px(6.)))
            .h(px(ROW))
            .w_full()
            .flex()
            .items_center()
            .gap(px(12.))
            .px(px(8.))
            .cursor_pointer()
            .child(fade::hover(t.hover, 6.));
        let line = match entry {
            Entry::Kind(k) => self.model.kinds.get(k).map(|kind| {
                let free = kind.sum.all_count - kind.sum.kept_count;
                let state = if kind.tool_only { Tick::Fixed } else { tick_of(&kind.sum) };
                let note = match () {
                    () if kind.tool_only && free > 0 => "Use its own tool".into(),
                    () => places(&kind.sum),
                };
                self.group_entry(base, at, entry, &kind.name, note, &kind.sum, state, group_number(kind.group), cx).into_any_element()
            }),
            Entry::Project(p) => self.list.bundles.get(p).map(|bundle| {
                let sum = self.model.sum_of(&bundle.rows);
                let state = if bundle.rows.iter().any(|r| self.can_tick(*r)) { tick_of(&sum) } else { Tick::Fixed };
                self.group_entry(base, at, entry, &bundle.name, places(&sum), &sum, state, 0, cx).into_any_element()
            }),
            Entry::Row(r) => self.model.rows.get(r).map(|row| self.row_entry(base, at, r, row, cx).into_any_element()),
        };
        line.unwrap_or_else(|| div().into_any_element())
    }

    fn can_tick(&self, row: usize) -> bool {
        self.model.rows.get(row).is_some_and(|r| r.fate == Fate::Free && self.model.kinds.get(r.kind).is_some_and(|k| !k.tool_only))
    }

    #[expect(clippy::too_many_arguments, reason = "a line is made of this much")]
    fn group_entry(
        &self,
        base: gpui::Stateful<gpui::Div>,
        at: usize,
        entry: Entry,
        name: &str,
        note: String,
        sum: &Sum,
        state: Tick,
        group: usize,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let t = &self.theme;
        let open = self.is_open(entry) || !self.find.read(cx).text().trim().is_empty();
        let total = sum.shown();
        base.border_t_1()
            .border_color(t.line)
            .aria_label(SharedString::from(format!("{name}, {note}, {}", size(total))))
            .aria_expanded(open)
            .aria_toggled(if state == Tick::On { Toggled::True } else { Toggled::False })
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                window.focus(&this.list.focus, cx);
                this.go_to(at, cx);
                this.open_group(entry, !open, cx);
            }))
            .child(arrow(open, t.ink2))
            .child(self.box_for(at, state, group, cx, move |this, cx| match entry {
                Entry::Kind(k) => this.flip_kind(k, cx),
                Entry::Project(p) => this.flip_project(p, cx),
                Entry::Row(r) => this.flip_row(r, cx),
            }))
            .child(strong(name.to_owned()).flex_1().min_w_0().truncate())
            .child(quiet(note, t).flex_none().w(px(WHEN)).text_size(px(SMALL)))
            .child(strong(size(total)).flex_none().w(px(SIZE)).text_right().when(sum.going == 0, |d| d.text_color(t.ink2)))
    }

    fn row_entry(&self, base: gpui::Stateful<gpui::Div>, at: usize, r: usize, row: &Row, cx: &Context<Self>) -> impl IntoElement {
        let t = &self.theme;
        let kind = self.model.kinds.get(row.kind);
        let state = match row.fate {
            _ if kind.is_some_and(|k| k.tool_only) => Tick::Fixed,
            Fate::Free if row.ticked => Tick::On,
            Fate::Free => Tick::Off,
            _ => Tick::Fixed,
        };
        let when = match row.fate {
            Fate::Kept => "Kept".into(),
            Fate::Gone => "Removed".into(),
            Fate::Held => "On hold".into(),
            Fate::Free => row.when(now()),
        };
        // In a project, everything starts with the same folder.
        let inside = row.project.as_ref().filter(|_| self.list.by_project).and_then(|p| row.path.strip_prefix(p).ok());
        let name = inside.map_or_else(|| row.shown.clone(), |p| p.display().to_string());
        // Below the box and the name of its group.
        base.pl(px(32.))
            .when(row.fate != Fate::Free, |d| d.opacity(0.72))
            .aria_label(SharedString::from(format!("{}, {when}, {}", row.shown, exact(row.frees))))
            .aria_toggled(if state == Tick::On { Toggled::True } else { Toggled::False })
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                window.focus(&this.list.focus, cx);
                this.go_to(at, cx);
            }))
            .child(self.box_for(at, state, kind.map_or(0, |k| group_number(k.group)), cx, move |this, cx| this.flip_row(r, cx)))
            .child(path(name).flex_1())
            .child(quiet(when, t).flex_none().w(px(WHEN)).text_size(px(SMALL)))
            .child(div().flex_none().w(px(SIZE)).text_right().child(exact(row.frees)))
    }

    /// The box in a line of the list. The keyboard and screen readers use the line itself.
    fn box_for(&self, at: usize, state: Tick, group: usize, cx: &Context<Self>, flip: impl Fn(&mut Self, &mut Context<Self>) + 'static) -> impl IntoElement {
        let t = &self.theme;
        div()
            .id(("box", at))
            .p(px(6.))
            .m(px(-6.))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .when(state != Tick::Fixed, |d| {
                d.on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    cx.stop_propagation();
                    flip(this, cx);
                }))
            })
            .child(tick_box(state, t.mark(group), t))
    }

    fn folder(&self, row: &Row, cx: &Context<Self>) -> impl IntoElement {
        let t = &self.theme;
        let (facts, notes, back) = self.facts(row);
        let kind = self.model.kinds.get(row.kind);
        let list_of = row.path.clone();
        let used = if row.is_shared { "shared by your projects".into() } else { format!("last used {}", ago(row.changed, now()).to_lowercase()) };
        let head = div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(
                div()
                    .flex()
                    .justify_between()
                    .items_baseline()
                    .gap(px(16.))
                    .child(
                        mono(row.shown.clone())
                            .id("path")
                            .role(Role::Heading)
                            .aria_label(SharedString::from(row.shown.clone()))
                            .flex_1()
                            .min_w_0()
                            .text_size(px(LEAD))
                            .font_weight(FontWeight::SEMIBOLD),
                    )
                    .child(div().flex_none().text_size(px(HEADING)).line_height(px(30.)).font_weight(FontWeight::SEMIBOLD).child(exact(row.frees))),
            )
            .child(say("meta", format!("{}, {used}", many(row.files, "file"))).text_color(t.ink2));
        let again = kind.is_some_and(|k| !k.tool_only && matches!(k.group, Group::Rebuild | Group::Download)) && row.fate == Fate::Free;
        let project = row.project.clone().filter(|_| again && !self.is_busy());
        let buttons = div()
            .flex()
            .flex_wrap()
            .gap(px(8.))
            .children(self.open_and_copy(&row.path, cx))
            .child(button("save", "Save the file list", Look::Small, true, t, on(cx, move |this, _, cx| this.save_file_list(list_of.clone(), cx))))
            .children(project.map(|project| self.sleep_button(&project, cx)));
        let why = div().flex_1().min_w(px(236.)).flex().flex_col().gap(px(5.)).child(small_heading("Why it is on the list")).children(
            facts.iter().map(|f| (f, false)).chain(notes.iter().map(|n| (n, true))).enumerate().map(|(i, (text, note))| {
                let color = if note { t.amber_text } else { t.mark(1) };
                say(("fact", i), text.clone()).flex().items_start().gap(px(8.)).map(|d| {
                    // The mark goes in front of the words.
                    div().flex().gap(px(8.)).child(fact_mark(note, color)).child(d.flex_1().min_w_0())
                })
            }),
        );
        let how = kind.map(super::clean::how).unwrap_or_default();
        let command = back.clone();
        let back = div()
            .flex_1()
            .min_w(px(236.))
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(small_heading("To get it back"))
            .when(!back.is_empty(), |d| {
                d.child(
                    div()
                        .flex()
                        .items_start()
                        .gap(px(8.))
                        .child(mono(back).min_w_0().px(px(10.)).py(px(4.)).rounded(px(7.)).bg(t.code).text_color(t.code_ink))
                        .child(self.copy_button("copy-command", "Copy", command, cx)),
                )
            })
            .child(say_code("how", &how, t.ink2).text_size(px(SMALL)));
        div()
            .flex()
            .flex_col()
            .gap(px(20.))
            .child(head)
            .child(self.made_of(row))
            .child(buttons)
            .child(div().flex().flex_wrap().gap_x(px(32.)).gap_y(px(20.)).child(why).child(back))
            .child(self.keep_box(row, cx))
    }

    fn copy_button(&self, id: &'static str, label: &'static str, text: String, cx: &Context<Self>) -> impl IntoElement {
        let is_done = self.copied.as_ref().is_some_and(|c| *c == text);
        // Wide enough for both, so nothing beside it moves.
        button(id, if is_done { "Copied" } else { label }, Look::Small, true, &self.theme, on(cx, move |this, _, cx| this.copy(text.clone(), cx)))
            .min_w(px(74.))
    }

    fn open_and_copy(&self, folder: &Path, cx: &Context<Self>) -> Vec<AnyElement> {
        let (open, text) = (folder.to_owned(), folder.display().to_string());
        vec![
            button("open", "Open the folder", Look::Small, true, &self.theme, on(cx, move |_, _, cx| cx.reveal_path(&open))).into_any_element(),
            self.copy_button("copy-path", "Copy path", text, cx).into_any_element(),
        ]
    }

    fn sleep_button(&self, project: &Path, cx: &Context<Self>) -> AnyElement {
        let label = format!("Put {} to sleep", project.file_name().unwrap_or_default().to_string_lossy());
        let project = project.to_owned();
        button("sleepy", label, Look::Small, true, &self.theme, {
            on(cx, move |this, _, cx| {
                this.sleepy = Some(project.clone());
                cx.notify();
            })
        })
        .into_any_element()
    }

    /// The name and size of a group, as large as those of one folder.
    fn group_head(&self, name: &str, sum: &Sum) -> impl IntoElement {
        div()
            .flex()
            .justify_between()
            .gap(px(16.))
            .child(heading("group-name", name.to_owned()).flex_1().min_w_0())
            .child(heading("group-size", size(sum.shown())).flex_none())
    }

    fn whole_kind(&self, kind: &Kind, found: &[usize]) -> impl IntoElement {
        let t = &self.theme;
        // Its own sum is known already. With 100,000 folders, adding them up for every frame would show.
        let sum = if found.len() == kind.rows.len() { kind.sum } else { self.model.sum_of(found) };
        let one = |r: &Row| Slice { name: r.shown.clone(), note: r.when(now()), used: r.frees, group: group_number(kind.group) };
        let lines = first_few(found, sum.all, |r| self.model.rows.get(*r).map(one));
        div()
            .flex()
            .flex_col()
            .gap(px(20.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(self.group_head(&kind.name, &sum))
                    .child(say_code("group-how", &super::clean::how(kind), t.ink2).text_size(px(LEAD))),
            )
            .child(self.slices(&kind.name, lines, false))
    }

    fn whole_project(&self, bundle: &Bundle, found: &[usize], cx: &Context<Self>) -> impl IntoElement {
        let t = &self.theme;
        let rows: Vec<&Row> = found.iter().filter_map(|r| self.model.rows.get(*r)).collect();
        let sum = self.model.sum_of(found);
        let last = ago(rows.iter().filter_map(|r| r.changed).max(), now()).to_lowercase();
        let (about, name) = match &bundle.project {
            Some(p) => (format!("Last used {last}. Everything here can be made again."), short(p, &self.env.home)),
            None => ("Caches and tools that no single project owns.".into(), String::new()),
        };
        let lines = first_few(&rows, sum.all, |r| {
            let kind = self.model.kinds.get(r.kind)?;
            let inside = bundle.project.as_ref().and_then(|p| r.path.strip_prefix(p).ok());
            let name = inside.map_or_else(|| r.shown.clone(), |p| p.display().to_string());
            Some(Slice { name, note: kind.name.clone(), used: r.frees, group: group_number(kind.group) })
        });
        let project = bundle.project.clone();
        let is_kept = sum.left() == 0;
        let buttons = project.filter(|_| !self.is_busy()).map(|project| {
            let keep = project.clone();
            div()
                .flex()
                .flex_wrap()
                .gap(px(8.))
                .children(self.open_and_copy(&project, cx))
                .when(!self.sleeps(&project).is_empty(), |d| d.child(self.sleep_button(&project, cx)))
                .when(!is_kept, |d| {
                    d.child(button("keep-project", "Keep all of it", Look::Small, true, t, {
                        on(cx, move |this, _, cx| this.keep(Keep::Path(keep.clone()), Until::Forever, cx))
                    }))
                })
        });
        div()
            .flex()
            .flex_col()
            .gap(px(20.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(self.group_head(&bundle.name, &sum))
                    .when(!name.is_empty(), |d| d.child(mono(name).text_color(t.ink2)))
                    .child(say("group-how", if is_kept { "You keep all of it.".into() } else { about }).text_size(px(LEAD)).text_color(t.ink2)),
            )
            .child(self.slices(&bundle.name, lines, true))
            .children(buttons)
    }

    /// Everything that goes when a project sleeps, before it does.
    fn sleep_box(&self, project: &Path, cx: &Context<Self>) -> impl IntoElement {
        let t = &self.theme;
        let rows = self.sleeps(project);
        let name = project.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let total: u64 = rows.iter().map(|r| r.frees).sum();
        let words = "Removes everything a build or an install makes again. What you wrote stays, and so does everything in Git.";
        let more = rows.len().saturating_sub(12);
        let project = project.to_owned();
        div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(
                div()
                    .flex()
                    .justify_between()
                    .gap(px(16.))
                    .child(heading("sleep-title", format!("Put {name} to sleep?")))
                    .child(heading("sleep-size", size(total))),
            )
            .child(say("sleep-how", words).text_size(px(LEAD)).text_color(t.ink2))
            .child(
                div()
                    .children(rows.iter().take(12).enumerate().map(|(i, row)| {
                        line(t)
                            .id(("goes", i))
                            .role(Role::ListItem)
                            .aria_label(SharedString::from(format!("{}, {}", row.shown, exact(row.frees))))
                            .gap(px(14.))
                            .min_h(px(38.))
                            .child(mono(row.shown.clone()).flex_1().min_w_0().truncate())
                            .child(div().flex_none().child(exact(row.frees)))
                    }))
                    .when(more > 0, |d| d.child(line(t).min_h(px(38.)).child(quiet(format!("and {more} more"), t)))),
            )
            .child(say("sleep-back", "It is on the first page afterwards. Waking it shows you what runs before anything does.").text_color(t.ink2))
            .child(
                div()
                    .flex()
                    .gap(px(10.))
                    .child(button("sleep-yes", "Put to sleep", Look::Solid, !self.is_busy(), t, on(cx, move |this, _, cx| this.put_to_sleep(&project, cx))))
                    .child(button("sleep-no", "Not now", Look::Plain, true, t, {
                        on(cx, |this, _, cx| {
                            this.sleepy = None;
                            cx.notify();
                        })
                    })),
            )
    }

    /// The folder as blocks, by what is in it.
    fn made_of(&self, row: &Row) -> AnyElement {
        let t = &self.theme;
        let group = self.model.kinds.get(row.kind).map_or(0, |k| group_number(k.group));
        let parts = match &self.list.parts {
            Some((path, Some(parts))) if *path == row.path => parts.clone(),
            _ => return div().h(px(120.)).child(quiet("Looking inside", t)).into_any_element(),
        };
        let name = |p: &bb_scan::Part| p.name.as_ref().map_or("Loose files".into(), |n| n.display().to_string());
        let one = |p: &bb_scan::Part| Slice { name: name(p), note: many(p.size.files, "file"), used: p.size.used, group };
        let lines = first_few(&parts, parts.iter().map(|p| p.size.used).sum(), |p| Some(one(p)));
        self.slices(&row.shown, lines, false).into_any_element()
    }

    /// Something as blocks, by what is in it, with a line for each of the largest.
    fn slices(&self, whole: &str, lines: Vec<Slice>, by_group: bool) -> impl IntoElement {
        let t = &self.theme;
        let total: u64 = lines.iter().map(|l| l.used).sum();
        let unit = one_block(total);
        // From one end of the group's colours to the other, or each in the colour of its own group.
        let last = (lines.len().max(2) - 1) as f32;
        let color = |i: usize, group: usize| {
            if by_group { t.mark(group).opacity(1. - 0.45 * i as f32 / last) } else { mix(t.group(group).0, t.group(group).1, i as f32 / last) }
        };
        let colors: Vec<gpui::Hsla> = lines.iter().enumerate().map(|(i, l)| color(i, l.group)).collect();
        let blocks = lines.iter().zip(&colors).flat_map(|(l, c)| std::iter::repeat_n(*c, ((l.used + unit / 2) / unit) as usize));
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(div().id("made-of").role(Role::Image).aria_label(SharedString::from(format!("What is inside {whole}"))).child(Blocks(blocks.collect())))
            .child(quiet(format!("One block is {}", size(unit)), t).text_size(px(SMALL)))
            .child(div().children(lines.into_iter().zip(colors).enumerate().map(|(i, (one, color))| {
                line(t)
                    .id(("part", i))
                    .role(Role::ListItem)
                    .aria_label(SharedString::from(format!("{}, {}, {}", one.name, one.note, exact(one.used)).trim_start_matches(", ").to_owned()))
                    .gap(px(10.))
                    .min_h(px(34.))
                    .child(div().flex_none().size(px(13.)).rounded(px(4.)).bg(color))
                    .map(|d| match one.name.is_empty() {
                        true => d.child(quiet(one.note, t).flex_1()),
                        false => {
                            d.child(path(one.name).flex_1()).child(quiet(one.note, t).flex_none().max_w(gpui::relative(0.45)).truncate().text_size(px(SMALL)))
                        }
                    })
                    .child(div().flex_none().w(px(SIZE)).text_right().child(exact(one.used)))
            })))
    }

    fn keep_box(&self, row: &Row, cx: &Context<Self>) -> impl IntoElement {
        let t = &self.theme;
        let frame = div().p(px(16.)).rounded(px(14.)).bg(t.raise).border_1().border_color(t.line).flex().flex_col().items_start().gap(px(12.));
        if row.fate == Fate::Kept {
            return frame.child(self.why_kept(row, cx));
        }
        if row.fate != Fate::Free {
            return frame.child(strong(if row.fate == Fate::Held { "It is on hold. You can still put it back." } else { "It is gone." }));
        }
        let project = row.project.clone();
        let kind = self.model.kinds.get(row.kind);
        let mut scopes = vec![(Scope::This, "Only this".to_owned())];
        if let Some(p) = &project {
            scopes.push((Scope::Project, format!("Everything in {}", p.file_name().unwrap_or_default().to_string_lossy())));
        }
        if let Some(k) = kind {
            scopes.push((Scope::Kind, format!("All {}", k.name)));
        }
        let (path, rules) = (row.path.clone(), kind.map(|k| k.rules.clone()).unwrap_or_default());
        let this = cx.entity().downgrade();
        frame
            .child(small_heading("Want to keep it?"))
            .child(div().id("scope").role(Role::RadioGroup).aria_label("What to keep").flex().flex_col().children(scopes.into_iter().enumerate().map(
                |(i, (scope, label))| {
                    let on = self.list.scope == scope;
                    control(("scope", i), Role::RadioButton, label.clone(), t)
                        .aria_toggled(if on { Toggled::True } else { Toggled::False })
                        .rounded(px(6.))
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .min_h(px(30.))
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            this.list.scope = scope;
                            cx.notify();
                        }))
                        .child(radio(on, t))
                        .child(SharedString::from(label))
                },
            )))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(10.))
                    .child(segments(
                        "until",
                        "How long",
                        &[(0u8, "Always"), (1, "Until the next build"), (2, "30 days")],
                        match self.list.until {
                            Until::Forever => 0,
                            Until::NextBuild => 1,
                            Until::Time(_) => 2,
                        },
                        t,
                        move |until, _, cx| {
                            let _ = this.update(cx, |this, cx| {
                                this.list.until = [Until::Forever, Until::NextBuild].get(usize::from(until)).copied().unwrap_or(Until::Time(0));
                                cx.notify();
                            });
                        },
                    ))
                    .child(button(
                        "keep-it",
                        "Keep",
                        Look::Solid,
                        true,
                        t,
                        on(cx, move |this, _, cx| {
                            let until = if let Until::Time(_) = this.list.until { Until::Time(now() + 30 * 86_400) } else { this.list.until };
                            match (this.list.scope, project.clone()) {
                                (Scope::Kind, _) => {
                                    let rules = rules.clone();
                                    this.change(move |store| rules.iter().try_for_each(|r| store.keep(&Keep::Rule(r.clone()), until).map(|_| ())), true, cx);
                                }
                                (Scope::Project, Some(project)) => this.keep(Keep::Path(project), until, cx),
                                _ => this.keep(Keep::Path(path.clone()), until, cx),
                            }
                        }),
                    )),
            )
    }

    fn why_kept(&self, row: &Row, cx: &Context<Self>) -> impl IntoElement {
        let t = &self.theme;
        let repo = if let crate::model::From::Tree(i) = row.from { self.model.report.worktrees.get(i).map(|w| w.repo.as_path()) } else { None };
        let rules = self.model.kinds.get(row.kind).map(|k| k.rules.clone()).unwrap_or_default();
        let covers = |k: &&bb_engine::bb_store::Kept| rules.iter().any(|rule| bb_engine::keep::covers_one(k, &row.path, rule, repo, row.changed));
        let by = self.known.keeps.iter().find(covers);
        let words = match by.map(|k| &k.keep) {
            Some(Keep::Path(p)) => format!("Kept by {}.", short(p, &self.env.home)),
            Some(Keep::Pattern(p)) => format!("Kept by {}.", short(std::path::Path::new(p), &self.env.home)),
            Some(Keep::Rule(_)) => "Kept, because this kind is set to Never.".into(),
            None => format!("Kept by a {} file in the project.", bb_engine::KEEP_FILE),
        };
        let keep = by.map(|k| k.keep.clone());
        div()
            .flex()
            .flex_col()
            .items_start()
            .gap(px(12.))
            .child(strong(words))
            .children(keep.map(|keep| button("stop", "Stop keeping it", Look::Small, true, t, on(cx, move |this, _, cx| this.stop_keeping(keep.clone(), cx)))))
    }
}

/// One part of a folder, a kind or a project.
struct Slice {
    name: String,
    note: String,
    used: u64,
    group: usize,
}

/// How much one block stands for: 1, 2 or 5 MB, or 10, 100, 1000 and so on times that.
/// However much there is, there are never many more than `BLOCKS` of them.
fn one_block(total: u64) -> u64 {
    let mut unit = 1_000_000;
    loop {
        for times in [1, 2, 5] {
            if total / (unit * times) <= BLOCKS {
                return unit * times;
            }
        }
        unit *= 10;
    }
}

/// Up to six by name, and the rest together. This runs for every frame, so it looks at no more than those.
fn first_few<T>(all: &[T], total: u64, one: impl Fn(&T) -> Option<Slice>) -> Vec<Slice> {
    let few = if all.len() > 7 { 6 } else { all.len() };
    let mut lines: Vec<Slice> = all.iter().take(few).filter_map(&one).collect();
    if let Some(next) = all.get(few).and_then(one) {
        let used = total.saturating_sub(lines.iter().map(|l| l.used).sum());
        lines.push(Slice { name: String::new(), note: format!("and {} more", count((all.len() - few) as u64)), used, group: next.group });
    }
    lines
}

pub fn radio(on: bool, t: &crate::theme::Theme) -> impl IntoElement {
    div()
        .flex_none()
        .size(px(16.))
        .rounded_full()
        .border_1()
        .border_color(if on { t.mark(0) } else { t.ink2 })
        .flex()
        .items_center()
        .justify_center()
        .when(on, |d| d.child(div().size(px(9.)).rounded_full().bg(t.mark(0))))
}

fn arrow(open: bool, color: gpui::Hsla) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |area, (), window, _| {
            let at = |x: f32, y: f32| area.origin + gpui::point(px(x), px(y));
            let mut path = gpui::PathBuilder::stroke(px(1.8));
            let points = if open { [(2., 4.), (6., 8.), (10., 4.)] } else { [(4., 2.), (8., 6.), (4., 10.)] };
            for (i, (x, y)) in points.into_iter().enumerate() {
                if i == 0 { path.move_to(at(x, y)) } else { path.line_to(at(x, y)) }
            }
            if let Ok(path) = path.build() {
                window.paint_path(path, color);
            }
        },
    )
    .flex_none()
    .size(px(12.))
}

fn fact_mark(note: bool, color: gpui::Hsla) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |area, (), window, _| {
            let at = |x: f32, y: f32| area.origin + gpui::point(px(x), px(y + 3.));
            let mut path = gpui::PathBuilder::stroke(px(2.));
            let strokes: &[&[(f32, f32)]] = if note { &[&[(8., 3.), (8., 9.)], &[(8., 12.), (8., 13.5)]] } else { &[&[(3., 8.5), (6.2, 11.7), (13., 5.)]] };
            for stroke in strokes {
                for (i, (x, y)) in stroke.iter().enumerate() {
                    if i == 0 { path.move_to(at(*x, *y)) } else { path.line_to(at(*x, *y)) }
                }
            }
            if let Ok(path) = path.build() {
                window.paint_path(path, color);
            }
        },
    )
    .flex_none()
    .size(px(16.))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn there_are_never_too_many_blocks() {
        const MB: u64 = 1_000_000;
        assert_eq!([0, 3 * MB, 11_200 * MB].map(one_block), [MB, MB, 100 * MB]);
        for total in [1, 999 * MB, 157_000 * MB, 1_120_000_000 * MB, u64::MAX] {
            assert!(total / one_block(total) <= BLOCKS, "{total}");
        }
    }

    #[test]
    fn the_rest_is_one_line() {
        let one = |used: &u64| Some(Slice { name: "a".into(), note: String::new(), used: *used, group: 0 });
        let of = |all: &[u64]| first_few(all, all.iter().sum(), one).iter().map(|l| (l.name.len(), l.used)).collect::<Vec<_>>();
        assert_eq!(of(&[]), []);
        assert_eq!(of(&[7, 6, 5, 4, 3, 2, 1]).len(), 7);
        assert_eq!(of(&[8, 7, 6, 5, 4, 3, 2, 1]), [(1, 8), (1, 7), (1, 6), (1, 5), (1, 4), (1, 3), (0, 3)]);
    }
}
