//! Keep: what Byebytes never touches.

use super::{line, page, quiet};
use crate::{
    map::group_number,
    model::Fate,
    model::Kind,
    parts::{Look, button, heading, headline, path, say, say_code, segments, swatch},
    shell::{Shell, on},
    theme::{LEAD, SMALL, TITLE},
    words::{many, short, size},
};
use bb_engine::bb_store::{Keep, Kept, Until, now};
use bb_rules::Group;
use gpui::{Context, IntoElement, PathPromptOptions, SharedString, div, prelude::*, px};
use std::path::Path;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Clean,
    Ask,
    Never,
}

/// A kind can be in two groups, such as builds and release builds. The choice is for both.
fn is_twice(kinds: &[Kind], at: usize) -> bool {
    kinds.get(at).is_some_and(|k| kinds.iter().take(at).any(|other| other.name == k.name && !other.tool_only))
}

impl Shell {
    pub fn keep_page(&self, cx: &Context<Self>) -> impl IntoElement {
        let t = &self.theme;
        let kept = self.model.sum.kept;
        let title = if self.known.keeps.is_empty() && kept == 0 { "Nothing is off limits yet.".into() } else { format!("{} is off limits.", size(kept)) };
        page("keep-page", cx).child(
            div()
                .max_w(px(1500.))
                .mx_auto()
                .flex()
                .flex_col()
                .gap(px(30.))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .child(headline("title", &[title], TITLE, t))
                        .child(say("sub", "Nothing you keep is ever removed, by hand or on a schedule.").text_size(px(LEAD)).text_color(t.ink2)),
                )
                .child(
                    div()
                        .flex()
                        .items_start()
                        .gap(px(48.))
                        .child(div().flex_1().min_w_0().flex().flex_col().gap(px(30.)).child(self.folders_and_patterns(cx)).child(self.without_asking(cx)))
                        .child(self.by_kind(cx)),
                ),
        )
    }

    /// How many rows of the last scan a new entry would keep.
    fn would_keep(&self, text: &str) -> Option<(u64, u64)> {
        let keep = bb_engine::keep::read(text, &self.env.home)?;
        let kept = Kept { keep, added: now(), until: Until::Forever };
        Some(self.covered(&kept))
    }

    fn covered(&self, kept: &Kept) -> (u64, u64) {
        let rows = self.model.rows.iter().filter(|r| !matches!(r.fate, Fate::Gone | Fate::Held));
        let hits = rows.filter(|r| {
            let rules = self.model.kinds.get(r.kind).map(|k| k.rules.as_slice()).unwrap_or_default();
            rules.iter().any(|rule| bb_engine::keep::covers_one(kept, &r.path, rule, None, r.changed))
        });
        hits.fold((0, 0), |(n, bytes), r| (n + 1, bytes + r.frees))
    }

    fn folders_and_patterns(&self, cx: &Context<Self>) -> impl IntoElement {
        let t = &self.theme;
        let typed = self.add.read(cx).text().to_owned();
        let found = self.would_keep(&typed);
        let note = match found {
            _ if typed.trim().is_empty() => "`*` is any name, `**` any folders. Try `~/code/relay/**`.".into(),
            None => "That would keep everything. Add a name to it.".into(),
            Some((0, _)) => "Nothing from the last scan matches yet. It will still protect future files.".into(),
            Some((n, bytes)) => format!("Keeps {} found in the last scan, {}.", many(n, "place"), size(bytes)),
        };
        let choose = on(cx, |_, _, cx| {
            let asked = cx.prompt_for_paths(PathPromptOptions { files: false, directories: true, multiple: true, prompt: Some("Keep".into()) });
            cx.spawn(async move |this, cx| {
                let Ok(Ok(Some(paths))) = asked.await else { return };
                let _ = this.update(cx, |this, cx| {
                    let keep = |p: &Path| Keep::Path(bb_scan::real_path(p).unwrap_or_else(|| p.to_owned()));
                    this.change(move |store| paths.iter().try_for_each(|p| store.keep(&keep(p), Until::Forever).map(|_| ())), true, cx);
                });
            })
            .detach();
        });
        let entries = self.known.keeps.iter().filter(|k| !matches!(k.keep, Keep::Rule(_))).enumerate();
        div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(heading("folders", "Folders and patterns"))
            .child(
                div()
                    .flex()
                    .gap(px(10.))
                    .child(div().flex_1().min_w_0().child(self.add.clone()))
                    .child(button("add", "Keep", Look::Solid, found.is_some(), t, {
                        on(cx, |this, _, cx| {
                            let text = this.add.read(cx).text().to_owned();
                            this.keep_text(&text, cx);
                        })
                    }))
                    .child(button("choose", "Choose a folder", Look::Plain, true, t, choose)),
            )
            .child(say_code("note", &note, t.ink2))
            .child(div().children(entries.map(|(i, kept)| {
                let name = match &kept.keep {
                    Keep::Path(p) => short(p, &self.env.home),
                    Keep::Pattern(p) => short(Path::new(p), &self.env.home),
                    Keep::Rule(r) => r.clone(),
                };
                let until = match kept.until {
                    Until::Forever => "Always".into(),
                    Until::NextBuild => "Until the next build".into(),
                    Until::Time(end) => format!("{} more", many(end.saturating_sub(now()).div_ceil(86_400), "day")),
                };
                let bytes = self.covered(kept).1;
                let keep = kept.keep.clone();
                line(t)
                    .id(("kept", i))
                    .gap(px(18.))
                    .min_h(px(50.))
                    .child(div().flex_1().min_w_0().py(px(7.)).child(path(name.clone())).child(quiet(until, t).text_size(px(SMALL))))
                    .child(
                        div().flex_none().w(px(70.)).text_right().map(|d| if bytes > 0 { d.child(size(bytes)) } else { d.text_color(t.ink2).child("Nothing") }),
                    )
                    .child(
                        button(("stop", i), "Stop keeping", Look::Small, true, t, on(cx, move |this, _, cx| this.stop_keeping(keep.clone(), cx)))
                            .aria_description(SharedString::from(name)),
                    )
            })))
    }

    fn without_asking(&self, cx: &Context<Self>) -> impl IntoElement {
        let t = &self.theme;
        let this = cx.entity().downgrade();
        let always = || quiet("Always on", t).flex_none();
        let row = |id: &'static str, text: &'static str| line(t).min_h(px(46.)).child(say(id, text).flex_1().min_w_0());
        div()
            .flex()
            .flex_col()
            .child(heading("always", "Kept without asking").mb(px(8.)))
            .child(row("recent", "Projects worked on recently").gap(px(12.)).child(segments(
                "recent-days",
                "How long a project counts as in use",
                &[(0u64, "Off"), (3, "3 days"), (14, "14 days"), (60, "60 days")],
                self.known.settings.unused_days,
                t,
                move |days, _, cx| {
                    let _ = this.update(cx, |this, cx| {
                        this.change(
                            |store| {
                                let mut settings = store.settings()?;
                                settings.unused_days = days;
                                store.save_settings(&settings)
                            },
                            false,
                            cx,
                        );
                    });
                },
            )))
            .child(row("in-use", "Anything a build, editor or agent is using").gap(px(12.)).child(always()))
            .child(row("unsaved", "Worktrees with work that is only on this computer").gap(px(12.)).child(always()))
            .child(div().border_t_1().border_color(t.line))
            .child(
                say_code(
                    "team",
                    "For a whole team, commit an empty `.byebyteskeep` file. Its folder is then kept on every computer that has the repo.",
                    t.ink2,
                )
                .mt(px(12.))
                .max_w(px(600.)),
            )
    }

    fn by_kind(&self, cx: &Context<Self>) -> impl IntoElement {
        let t = &self.theme;
        let words = "Clean is ticked for you and runs on a schedule. Ask waits for you to tick it. Never stays off every list.";
        div()
            .flex_none()
            .w(gpui::relative(0.40))
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(heading("kinds", "By kind"))
            .child(say("kinds-how", words).text_color(t.ink2))
            .child(div().children(self.model.kinds.iter().enumerate().filter(|(i, k)| !k.tool_only && !is_twice(&self.model.kinds, *i)).map(|(i, kind)| {
                let has = |list: &[String]| kind.rules.iter().any(|r| list.contains(r));
                let never = self.known.keeps.iter().any(|k| matches!(&k.keep, Keep::Rule(r) if kind.rules.contains(r)));
                // Nothing that needs a look is ever cleaned by itself, so that is not a choice here.
                let look = matches!(kind.group, Group::Look | Group::Report);
                let mode = if never {
                    Mode::Never
                } else if look || has(&self.known.settings.ask) {
                    Mode::Ask
                } else {
                    Mode::Clean
                };
                let choices: &[(Mode, &str)] =
                    if look { &[(Mode::Ask, "Ask"), (Mode::Never, "Never")] } else { &[(Mode::Clean, "Clean"), (Mode::Ask, "Ask"), (Mode::Never, "Never")] };
                let (this, rules) = (cx.entity().downgrade(), kind.rules.clone());
                line(t)
                    .id(("mode", i))
                    .gap(px(12.))
                    .min_h(px(48.))
                    .child(swatch(group_number(kind.group), t))
                    .child(div().flex_1().min_w_0().py(px(6.)).child(SharedString::from(kind.name.clone())))
                    .child(segments("mode", &kind.name, choices, mode, t, move |mode, _, cx| {
                        let rules = rules.clone();
                        let _ = this.update(cx, |this, cx| this.set_mode(&rules, mode, cx));
                    }))
            })))
    }

    fn set_mode(&mut self, rules: &[String], mode: Mode, cx: &mut Context<Self>) {
        let rules = rules.to_vec();
        self.change(
            move |store| {
                let mut settings = store.settings()?;
                settings.ask.retain(|r| !rules.contains(r));
                if mode == Mode::Ask {
                    settings.ask.extend(rules.iter().cloned());
                }
                store.save_settings(&settings)?;
                store.stop_waiting(&rules)?;
                for rule in rules {
                    let keep = Keep::Rule(rule);
                    if mode == Mode::Never {
                        store.keep(&keep, Until::Forever)?
                    } else {
                        store.stop_keeping(&keep)?
                    };
                }
                Ok(())
            },
            false,
            cx,
        );
    }
}
