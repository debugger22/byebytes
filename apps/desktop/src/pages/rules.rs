//! Rules: what Byebytes knows, and what it left alone.

use super::{line, page, quiet, strong};
use crate::{
    model::From,
    parts::{heading, headline, mono, path, say, say_code},
    shell::Shell,
    theme::{LEAD, SMALL, TITLE},
    words::{count, short, size},
};
use bb_engine::WORKTREE;
use gpui::{Context, FontWeight, IntoElement, Role, SharedString, Window, div, prelude::*, px};
use std::collections::{BTreeSet, HashMap};

/// The stack that worktrees belong to.
const GIT: &str = "Git and agents";

const EXAMPLE: &str = "[[rule]]
id          = \"rust-target\"
folder      = [\"target\"]
beside      = [\"Cargo.toml\"]
contains    = [\"CACHEDIR.TAG\"]
git_ignored = true
group       = \"rebuild\"";

impl Shell {
    /// Bytes found by each family of rules.
    fn found_by_stack(&self) -> HashMap<&'static str, u64> {
        let stacks: HashMap<&str, &'static str> = self.env.rules.rules().iter().map(|r| (r.id.as_str(), r.stack)).collect();
        let mut found: HashMap<&'static str, u64> = HashMap::new();
        for row in &self.model.rows {
            let rule = match row.from {
                From::Item(i) => self.model.report.items.get(i).map_or("", |i| i.rule.as_str()),
                From::Tree(_) => WORKTREE,
            };
            *found.entry(stacks.get(rule).copied().unwrap_or(GIT)).or_default() += row.frees;
        }
        found
    }

    pub fn rules_page(&self, window: &Window, cx: &Context<Self>) -> impl IntoElement {
        let t = &self.theme;
        // The table and the example fit side by side only in a wide window.
        let is_wide = window.viewport_size().width >= px(1180.);
        let rules = self.env.rules.rules();
        let title = format!("{} rules, built in.", rules.len());
        let words = "They are part of the app, and change only when you update it.";
        let found = self.found_by_stack();
        let mut stacks: Vec<(&'static str, BTreeSet<&str>, usize)> = vec![];
        for rule in rules {
            match stacks.iter_mut().find(|s| s.0 == rule.stack) {
                Some(s) => {
                    s.1.insert(&rule.name);
                    s.2 += 1;
                }
                None => stacks.push((rule.stack, BTreeSet::from([rule.name.as_str()]), 1)),
            }
        }
        if let Some(git) = stacks.iter_mut().find(|s| s.0 == GIT) {
            git.1.insert("Finished Git worktrees");
        }
        stacks.sort_by_key(|s| std::cmp::Reverse(found.get(s.0).copied().unwrap_or(0)));
        let cells = |a: gpui::Div, b: gpui::Div, c: gpui::Div, d: gpui::Div| {
            [a.flex_none().w(gpui::relative(0.24)), b.flex_1().min_w_0(), c.flex_none().w(px(44.)).text_right(), d.flex_none().w(px(84.)).text_right()]
        };
        let small = |text: &'static str| quiet(text, t).text_size(px(SMALL)).font_weight(FontWeight::SEMIBOLD);
        let table = div()
            .id("stacks")
            .role(Role::List)
            .aria_label("Rules by stack")
            .child(div().flex().gap(px(16.)).py(px(6.)).children(cells(small("Stack"), small("Looks for"), small("Rules"), small("Found here"))))
            .children(stacks.iter().enumerate().map(|(i, (stack, names, n))| {
                let mut names: Vec<&str> = names.iter().copied().collect();
                names.sort_by_key(|n| n.to_lowercase());
                let names = names.join(", ");
                let bytes = found.get(stack).copied().unwrap_or(0);
                let here = if bytes == 0 { "Nothing".into() } else { size(bytes) };
                line(t)
                    .id(("stack", i))
                    .role(Role::ListItem)
                    .aria_label(SharedString::from(format!("{stack}: {names}. {n} rules, {here} found")))
                    .items_start()
                    .gap(px(16.))
                    .py(px(10.))
                    .children(cells(strong(*stack), quiet(names, t), quiet(count(*n as u64), t), div().when(bytes == 0, |d| d.text_color(t.ink2)).child(here)))
            }));
        let left_alone = &self.model.report.left_alone;
        let alone = div().children(left_alone.iter().take(12).enumerate().map(|(i, one)| {
            line(t)
                .id(("alone", i))
                .gap(px(16.))
                .py(px(8.))
                .child(path(short(&one.path, &self.env.home)).flex_1())
                .child(quiet(format!("Looked like {}, but {}", one.looked_like, one.reason), t).flex_1().min_w_0().truncate().text_size(px(SMALL)))
        }));
        page("rules-page", cx).child(
            div()
                .max_w(px(1400.))
                .mx_auto()
                .flex()
                .flex_col()
                .gap(px(34.))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .child(headline("title", &[title], TITLE, t))
                        .child(say("sub", words).text_size(px(LEAD)).text_color(t.ink2)),
                )
                .child(
                    div()
                        .flex()
                        .items_start()
                        .gap(px(48.))
                        .when(!is_wide, |d| d.flex_col().gap(px(34.)))
                        .child(
                            div()
                                .w_full()
                                .min_w_0()
                                .when(is_wide, |d| d.flex_1())
                                .flex()
                                .flex_col()
                                .gap(px(8.))
                                .child(heading("covered", "What is covered"))
                                .child(table),
                        )
                        .child(
                            div()
                                .flex_none()
                                .w(px(380.))
                                .flex()
                                .flex_col()
                                .gap(px(12.))
                                .child(heading("example", "What a rule checks"))
                                .child(
                                    div()
                                        .id("example-text")
                                        .role(Role::Label)
                                        .aria_label(EXAMPLE)
                                        .p(px(16.))
                                        .rounded(px(10.))
                                        .bg(t.code)
                                        .text_color(t.code_ink)
                                        .flex()
                                        .flex_col()
                                        .children(EXAMPLE.lines().map(mono)),
                                )
                                .child(say_code(
                                    "example-how",
                                    "The name alone is never enough. A `target` folder with your own files in it does not match.",
                                    t.ink2,
                                )),
                        ),
                )
                .when(!left_alone.is_empty(), |d| {
                    let words = format!(
                        "{} looked right by name, but a check failed. Byebytes leaves them where they are.",
                        crate::words::many(left_alone.len() as u64, "folder")
                    );
                    d.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(8.))
                            .child(heading("alone", "Left alone in the last scan"))
                            .child(say("alone-how", words).text_color(t.ink2))
                            .child(alone),
                    )
                }),
        )
    }
}
