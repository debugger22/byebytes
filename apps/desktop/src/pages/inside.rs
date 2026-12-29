//! Look inside: every folder on the list, what is in it, and why it is there.

use super::{line, quiet, strong};
use crate::{
    control::{Follow, control},
    map::group_number,
    model::{Fate, Kind, Row},
    parts::{Look, Tick, button, heading, headline, mono, say, segments, swatch, tick_box},
    shell::{Entry, Scope, Shell, on},
    theme::mix,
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
/// How many blocks a folder is drawn with, at most.
const BLOCKS: u64 = 160;

impl Shell {
    pub fn inside_page(&self, window: &Window, cx: &Context<Self>) -> impl IntoElement {
        let t = &self.theme;
        let sum = &self.model.sum;
        let title = format!("{} in {}", size(sum.going), many(sum.going_count, "place"));
        let top =
            div()
                .flex()
                .items_end()
                .justify_between()
                .gap(px(32.))
                .child(div().flex_1().min_w_0().flex().flex_col().gap(px(8.)).child(headline("title", &[title], 48., t)).child(
                    say("sub", "Untick a folder to skip it this time. Keep it, and Byebytes never touches it again.").text_size(px(16.)).text_color(t.ink2),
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
        let tools = div().flex().items_center().gap(px(10.)).child(div().flex_1().min_w_0().child(self.find.clone())).child(segments(
            "sort",
            "Order",
            &[(false, "Largest"), (true, "Oldest")],
            self.list.by_age,
            t,
            {
                let this = cx.entity().downgrade();
                move |by_age, _, cx| {
                    let _ = this.update(cx, |this, cx| {
                        this.list.by_age = by_age;
                        this.list_again(cx);
                    });
                }
            },
        ));
        let left = div().flex_1().min_w_0().h_full().flex().flex_col().gap(px(12.)).child(tools).child(self.long_list(window, cx));
        let right = div()
            .id("facts")
            .flex_none()
            .w(gpui::relative(0.40))
            .h_full()
            .overflow_y_scroll()
            .track_scroll(&cx.global::<Follow>().scroll)
            .pb(px(28.))
            .children(self.row_in_view().and_then(|r| self.model.rows.get(r).map(|row| (r, row))).map(|(r, row)| match &self.sleepy {
                Some(project) => self.sleep_box(project, cx).into_any_element(),
                None => self.folder(r, row, cx).into_any_element(),
            }));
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
            .flex_1()
            .min_h_0()
            .rounded(px(8.))
            .when(self.list.focus.is_focused(window) && window.last_input_was_keyboard(), |d| d.shadow(crate::parts::ring(ink.opacity(0.5))))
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
            .into_any_element()
    }

    fn entry(&self, at: usize, entry: Entry, cx: &Context<Self>) -> AnyElement {
        let t = &self.theme;
        let now_here = self.list.at == at;
        let hover = t.hover;
        let base = div()
            .id(("entry", at))
            .role(Role::TreeItem)
            .aria_selected(now_here)
            .aria_position_in_set(at + 1)
            .aria_size_of_set(self.list.entries.len())
            .when(now_here && self.inside, |d| d.aria_active_descendant())
            .h(px(ROW))
            .w_full()
            .flex()
            .items_center()
            .gap(px(12.))
            .px(px(8.))
            .cursor_pointer()
            .hover(move |s| s.bg(hover));
        match entry {
            Entry::Kind(k) => self
                .model
                .kinds
                .get(k)
                .map_or_else(|| div().into_any_element(), |kind| self.kind_entry(base.when(now_here, |d| d.bg(t.hover)), at, k, kind, cx).into_any_element()),
            Entry::Row(r) => self.model.rows.get(r).map_or_else(
                || div().into_any_element(),
                |row| self.row_entry(base.rounded(px(8.)).when(now_here, |d| d.bg(t.selected)), at, r, row, cx).into_any_element(),
            ),
        }
    }

    fn kind_entry(&self, base: gpui::Stateful<gpui::Div>, at: usize, k: usize, kind: &Kind, cx: &Context<Self>) -> impl IntoElement {
        let t = &self.theme;
        let sum = &kind.sum;
        let free = sum.all_count - sum.kept_count;
        let state = match () {
            () if kind.tool_only || free == 0 => Tick::Fixed,
            () if sum.going_count == 0 => Tick::Off,
            () if sum.going_count == free => Tick::On,
            () => Tick::Some,
        };
        let open = self.list.open.contains(&kind.name);
        let places = many(sum.all_count, "place");
        let note = match () {
            () if free == 0 => "Kept".into(),
            () if kind.tool_only => format!("{places}, only its own tool can remove them"),
            () if sum.going_count == 0 => format!("{places}, not ticked"),
            () if sum.going_count == free => places,
            () => format!("{} of {places}", count(sum.going_count)),
        };
        let total = if sum.going > 0 { sum.going } else { sum.left() };
        base.border_t_1()
            .border_color(t.line)
            .aria_label(SharedString::from(format!("{}, {note}, {}", kind.name, size(total))))
            .aria_expanded(open)
            .aria_toggled(if state == Tick::On { Toggled::True } else { Toggled::False })
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                window.focus(&this.list.focus, cx);
                this.go_to(at, cx);
                this.open_kind(k, !open, cx);
            }))
            .child(self.box_for(at, state, group_number(kind.group), cx, move |this, cx| this.flip_kind(k, cx)))
            .child(swatch(group_number(kind.group), t))
            .child(strong(kind.name.clone()).flex_none())
            .child(arrow(open, t.ink2))
            .child(quiet(note, t).flex_1().min_w_0().truncate().text_size(px(14.)))
            .child(strong(size(total)).flex_none().when(sum.going == 0, |d| d.text_color(t.ink2)))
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
            Fate::Free => ago(row.changed, now()),
        };
        base.pl(px(36.))
            .when(row.fate != Fate::Free, |d| d.opacity(0.72))
            .aria_label(SharedString::from(format!("{}, {when}, {}", row.shown, exact(row.frees))))
            .aria_toggled(if state == Tick::On { Toggled::True } else { Toggled::False })
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                window.focus(&this.list.focus, cx);
                this.go_to(at, cx);
            }))
            .child(self.box_for(at, state, kind.map_or(0, |k| group_number(k.group)), cx, move |this, cx| this.flip_row(r, cx)))
            .child(mono(row.shown.clone()).flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis_middle())
            .child(quiet(when, t).flex_none().w(px(106.)).text_size(px(14.)))
            .child(div().flex_none().w(px(66.)).text_right().text_size(px(14.)).child(exact(row.frees)))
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

    fn folder(&self, r: usize, row: &Row, cx: &Context<Self>) -> impl IntoElement {
        let t = &self.theme;
        let (facts, notes, back) = self.facts(row);
        let kind = self.model.kinds.get(row.kind);
        let path = row.path.clone();
        let list_of = row.path.clone();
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
                            .text_size(px(16.))
                            .font_weight(FontWeight::SEMIBOLD),
                    )
                    .child(div().flex_none().text_size(px(26.)).line_height(px(32.)).font_weight(FontWeight::SEMIBOLD).child(exact(row.frees))),
            )
            .child(say("meta", format!("{}, last used {}", many(row.files, "file"), ago(row.changed, now()).to_lowercase())).text_color(t.ink2));
        let again = kind.is_some_and(|k| !k.tool_only && matches!(k.group, Group::Rebuild | Group::Download)) && row.fate == Fate::Free;
        let project = self.project_of(r).filter(|_| again && !self.is_busy());
        let buttons = div()
            .flex()
            .flex_wrap()
            .gap(px(8.))
            .child(button("open", "Open the folder", Look::Small, true, t, on(cx, move |_, _, cx| cx.reveal_path(&path))))
            .child(button("save", "Save the full file list", Look::Small, true, t, on(cx, move |this, _, cx| this.save_file_list(list_of.clone(), cx))))
            .children(project.map(|project| {
                let label = format!("Put {} to sleep", project.file_name().unwrap_or_default().to_string_lossy());
                button("sleepy", label, Look::Small, true, t, {
                    on(cx, move |this, _, cx| {
                        this.sleepy = Some(project.clone());
                        cx.notify();
                    })
                })
            }));
        let why = div().flex_1().min_w_0().flex().flex_col().gap(px(5.)).child(strong("Why it is on the list")).children(
            facts.iter().map(|f| (f, false)).chain(notes.iter().map(|n| (n, true))).enumerate().map(|(i, (text, note))| {
                let color = if note { t.amber_text } else { t.mark(1) };
                say(("fact", i), text.clone()).flex().items_start().gap(px(8.)).map(|d| {
                    // The mark goes in front of the words.
                    div().flex().gap(px(8.)).child(fact_mark(note, color)).child(d.flex_1().min_w_0())
                })
            }),
        );
        let how = kind.map(super::clean::how).unwrap_or_default();
        let back = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(strong("To get it back"))
            .when(!back.is_empty(), |d| d.child(div().flex().child(mono(back).px(px(10.)).py(px(4.)).rounded(px(7.)).bg(t.code).text_color(t.code_ink))))
            .child(say("how", how).text_size(px(14.)).text_color(t.ink2));
        div()
            .flex()
            .flex_col()
            .gap(px(20.))
            .child(head)
            .child(self.made_of(row, cx))
            .child(buttons)
            .child(div().flex().gap(px(32.)).child(why).child(back))
            .child(self.keep_box(r, row, cx))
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
            .child(say("sleep-how", words).text_size(px(16.)).text_color(t.ink2))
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
    fn made_of(&self, row: &Row, _: &Context<Self>) -> impl IntoElement {
        let t = &self.theme;
        let group = self.model.kinds.get(row.kind).map_or(0, |k| group_number(k.group));
        let parts = match &self.list.parts {
            Some((path, Some(parts))) if *path == row.path => parts.clone(),
            _ => return div().h(px(120.)).child(quiet("Looking inside", t)),
        };
        let whole: u64 = parts.iter().map(|p| p.size.used).sum();
        let unit = [1u64, 2, 5, 10, 20, 50, 100, 200, 500, 1000, 2000, 5000]
            .map(|mb| mb * 1_000_000)
            .into_iter()
            .find(|u| whole / u <= BLOCKS)
            .unwrap_or(10_000_000_000);
        // Up to six by name, and the rest together.
        let shown = parts.len().min(if parts.len() > 7 { 6 } else { 7 });
        let (first, rest) = parts.split_at(shown);
        let mut lines: Vec<(String, u64, u64)> =
            first.iter().map(|p| (p.name.as_ref().map_or("Loose files".into(), |n| n.display().to_string()), p.size.used, p.size.files)).collect();
        if !rest.is_empty() {
            lines.push((format!("{} more", count(rest.len() as u64)), rest.iter().map(|p| p.size.used).sum(), rest.iter().map(|p| p.size.files).sum()));
        }
        let (from, to) = t.group(group);
        let last = (lines.len().max(2) - 1) as f32;
        let color = move |i: usize| mix(from, to, i as f32 / last);
        let blocks: Vec<usize> = lines.iter().enumerate().flat_map(|(i, l)| std::iter::repeat_n(i, ((l.1 + unit / 2) / unit) as usize)).collect();
        let label = format!("What is inside {}", row.shown);
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(
                div()
                    .id("made-of")
                    .role(Role::Image)
                    .aria_label(SharedString::from(label))
                    .flex()
                    .flex_wrap()
                    .gap(px(3.))
                    .children(blocks.into_iter().map(|i| div().flex_none().size(px(18.)).rounded(px(4.)).bg(color(i)))),
            )
            .child(quiet(format!("One block is {}", size(unit)), t).text_size(px(14.)))
            .child(div().children(lines.into_iter().enumerate().map(|(i, (name, used, files))| {
                line(t)
                    .id(("part", i))
                    .role(Role::ListItem)
                    .aria_label(SharedString::from(format!("{name}, {}, {}", many(files, "file"), exact(used))))
                    .gap(px(10.))
                    .min_h(px(34.))
                    .child(div().flex_none().size(px(13.)).rounded(px(4.)).bg(color(i)))
                    .child(mono(name).flex_1().min_w_0().truncate())
                    .child(quiet(many(files, "file"), t).flex_none().text_size(px(14.)))
                    .child(div().flex_none().w(px(70.)).text_right().child(exact(used)))
            })))
    }

    fn keep_box(&self, r: usize, row: &Row, cx: &Context<Self>) -> impl IntoElement {
        let t = &self.theme;
        let frame = div().p(px(16.)).rounded(px(14.)).bg(t.raise).border_1().border_color(t.line).flex().flex_col().items_start().gap(px(12.));
        if row.fate == Fate::Kept {
            return frame.child(self.why_kept(row, cx));
        }
        if row.fate != Fate::Free {
            return frame.child(strong(if row.fate == Fate::Held { "It is on hold. You can still put it back." } else { "It is gone." }));
        }
        let project = self.project_of(r);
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
            .child(strong("Want to keep it?"))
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
