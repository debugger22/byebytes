//! Worktrees: which ones are finished, and what the others still hold.

use super::{line, page, quiet, strong};
use crate::{
    model::{Fate, From, Row},
    parts::{Look, Tick, button, check, heading, headline, path, say},
    shell::{Shell, on},
    theme::{LEAD, SMALL, TITLE},
    words::{ago, exact, many, short, size},
};
use bb_engine::{bb_store::now, talk::Ticked};
use bb_scan::Worktree;
use gpui::{Context, Div, FontWeight, IntoElement, Role, SharedString, div, prelude::*, px};
use std::{collections::HashSet, path::Path};

/// Agents keep their worktrees in folders of their own.
fn made_by(path: &Path) -> &'static str {
    let text = path.to_string_lossy().replace('\\', "/");
    let has = |part: &str| text.contains(part);
    match () {
        () if has("/.claude/") => "Claude Code",
        () if has("/.codex/") => "Codex",
        () if has("/.cursor/") => "Cursor",
        () if has("/conductor/") => "Conductor",
        () if has("/.gemini/") => "Gemini",
        () => "You",
    }
}

/// `relay-agent-3` for a worktree in the project `relay`.
fn name_of(tree: &Worktree) -> String {
    let last = |p: &Path| p.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let (own, repo) = (last(&tree.path), last(&tree.repo));
    if own.starts_with(&repo) { own } else { format!("{repo}-{own}") }
}

fn sentence(text: &str) -> String {
    let mut letters = text.chars();
    letters.next().map(|c| c.to_uppercase().collect::<String>() + letters.as_str()).unwrap_or_default()
}

impl Shell {
    /// Finished worktrees that can go, whatever is ticked on the first page.
    fn finished(&self) -> Vec<&Worktree> {
        self.free_trees().map(|(_, tree)| tree).collect()
    }

    fn free_trees(&self) -> impl Iterator<Item = (&Row, &Worktree)> {
        let rows = self.model.rows.iter().filter(|r| r.fate == Fate::Free);
        rows.filter_map(|r| if let From::Tree(i) = r.from { self.model.report.worktrees.get(i).map(|w| (r, w)) } else { None })
    }

    /// Finished ones that will go. What someone used lately stays, unless a person ticks it.
    fn going_trees(&self) -> HashSet<&Path> {
        self.free_trees().filter(|(row, w)| row.recent == self.trees_flipped.contains(&w.path)).map(|(_, w)| w.path.as_path()).collect()
    }

    pub fn worktrees_page(&self, cx: &Context<Self>) -> impl IntoElement {
        let t = &self.theme;
        let finished = self.finished();
        let busy: Vec<&Worktree> = self.model.report.worktrees.iter().filter(|w| !w.finished && !w.missing).collect();
        let ticks = self.going_trees();
        let going: Vec<&Worktree> = finished.iter().copied().filter(|w| ticks.contains(w.path.as_path())).collect();
        let recent = self.free_trees().filter(|(row, w)| row.recent && !ticks.contains(w.path.as_path())).count() as u64;
        let frees: u64 = going.iter().map(|w| w.size.frees).sum();
        let title = match finished.len() as u64 {
            0 => "No worktree is finished.".into(),
            1 => "1 worktree is finished.".into(),
            n => format!("{n} worktrees are finished."),
        };
        let words = if finished.is_empty() {
            "A worktree is finished when nothing in it is uncommitted, and every commit is also somewhere else.".into()
        } else {
            let days = many(self.known.settings.unused_days, "day");
            let left_out = match recent {
                0 => String::new(),
                1 => format!(" One was used in the last {days}, so it is not ticked."),
                n => format!(" {n} were used in the last {days}, so they are not ticked."),
            };
            let frees = if going.is_empty() { String::new() } else { format!(" What is ticked frees {} after 7 days on hold.", size(frees)) };
            format!("Nothing in them is only here, and the branches stay in Git.{frees}{left_out}")
        };
        let ticked = Ticked { items: vec![], worktrees: going.iter().map(|w| (*w).clone()).collect() };
        let top = div()
            .flex()
            .items_end()
            .justify_between()
            .gap(px(32.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(headline("title", &[title], TITLE, t))
                    .child(say("sub", words).max_w(px(640.)).text_size(px(LEAD)).text_color(t.ink2)),
            )
            .when(!finished.is_empty(), |d| {
                let on_now = !going.is_empty() && !self.is_busy();
                let label = format!("Remove {}", many(going.len() as u64, "worktree"));
                d.child(button("remove", label, Look::Main, on_now, t, on(cx, move |this, _, cx| this.remove(ticked.clone(), cx))))
            });
        page("trees-page", cx).child(
            div()
                .max_w(px(1400.))
                .mx_auto()
                .flex()
                .flex_col()
                .gap(px(30.))
                .child(top)
                .when(!finished.is_empty(), |d| d.child(self.table("finished", &finished, true, cx)))
                .when(!busy.is_empty(), |d| {
                    let title = if busy.len() == 1 { "1 still holds work".into() } else { format!("{} still hold work", busy.len()) };
                    d.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .child(heading("busy-title", title))
                            .child(say("busy-how", "Byebytes will not remove these. Commit and push, and they move up to the list above.").text_color(t.ink2))
                            .child(self.table("busy", &busy, false, cx)),
                    )
                }),
        )
    }

    fn table(&self, id: &'static str, trees: &[&Worktree], ticks: bool, cx: &Context<Self>) -> impl IntoElement {
        let t = &self.theme;
        let going = self.going_trees();
        let cells = |first: Div, by: Div, state: Div, when: Div, bytes: Div| {
            [
                first.flex_1().min_w_0(),
                by.flex_none().w(px(104.)),
                state.flex_none().w(gpui::relative(0.26)).min_w_0(),
                when.flex_none().w(px(112.)),
                bytes.flex_none().w(px(66.)).text_right(),
            ]
        };
        let small = |text: &'static str| quiet(text, t).text_size(px(SMALL)).font_weight(FontWeight::SEMIBOLD);
        // Without boxes to tick, the names start at the edge like everything else.
        let head = div().flex().gap(px(12.)).py(px(6.)).when(ticks, |d| d.child(div().flex_none().w(px(16.)))).children(cells(
            small("Worktree"),
            small("Made by"),
            small("State of the work"),
            small("Last touched"),
            small("Size"),
        ));
        div()
            .id(id)
            .role(Role::List)
            .aria_label(if ticks { "Finished worktrees" } else { "Worktrees that still hold work" })
            .flex()
            .flex_col()
            .child(head)
            .children(trees.iter().enumerate().map(|(i, tree)| {
                let name = name_of(tree);
                let place = short(&tree.path, &self.env.home);
                let state = match tree.reasons.first() {
                    None => "Everything is in Git".into(),
                    Some(why) if tree.reasons.len() == 1 => sentence(why.text()),
                    Some(why) => format!("{}, and {} more", sentence(why.text()), tree.reasons.len() - 1),
                };
                let first_file = tree.examples.first().map(|f| format!("Such as {f}"));
                let when = ago(tree.size.changed, now());
                let folder = tree.path.clone();
                let on_now = going.contains(folder.as_path());
                let label = format!("{name}, {}, {state}, {when}, {}", made_by(&tree.path), exact(tree.size.frees));
                line(t)
                    .id(("tree", i))
                    .role(Role::ListItem)
                    .aria_label(SharedString::from(label))
                    .items_start()
                    .gap(px(12.))
                    .py(px(10.))
                    .when(ticks, |d| {
                        let tick = if on_now { Tick::On } else { Tick::Off };
                        d.child(div().flex_none().w(px(16.)).pt(px(3.)).child(check(
                            ("tree-tick", i),
                            SharedString::from(format!("Remove {name}")),
                            tick,
                            t.mark(2),
                            t,
                            on(cx, move |this, _, cx| {
                                if !this.trees_flipped.remove(&folder) {
                                    this.trees_flipped.insert(folder.clone());
                                }
                                cx.notify();
                            }),
                        )))
                    })
                    .children(cells(
                        div().child(strong(name).truncate()).child(path(place).text_color(t.ink2)),
                        div().child(made_by(&tree.path)),
                        div()
                            .map(|d| if ticks { d.child(SharedString::from(state)) } else { d.child(strong(state).text_color(t.amber_text)) })
                            .children(first_file.map(|f| quiet(f, t).text_size(px(SMALL)).truncate())),
                        div().child(SharedString::from(when)),
                        div().child(exact(tree.size.frees)),
                    ))
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agents_are_known_by_their_folders() {
        for (path, who) in [
            ("/me/code/relay/.claude/worktrees/agent-3", "Claude Code"),
            ("/me/.cursor/worktrees/ferrite/simd", "Cursor"),
            ("/me/.codex/worktrees/a1/x", "Codex"),
            ("/me/code/relay-fix", "You"),
        ] {
            assert_eq!(made_by(Path::new(path)), who);
        }
        assert_eq!(sentence("has new files"), "Has new files");
        assert_eq!(sentence(""), "");
    }
}
